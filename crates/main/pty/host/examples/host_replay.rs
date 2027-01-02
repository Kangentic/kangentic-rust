//! What the terminal host costs with many busy agents, on a computer where no agent may start.
//!
//! ```text
//! cargo run --release -p kangentic-pty-host --example host_replay -- busy 8 20 40 80
//! cargo run --release -p kangentic-pty-host --example host_replay -- flood [shown]
//! cargo run --release -p kangentic-pty-host --example host_replay -- key [busy 80] [floods 1]
//! cargo run --release -p kangentic-pty-host --example host_replay -- serve <data folder>
//! ```
//!
//! It is the real host with the real screens, the real link and windows that read. Only what starts a terminal is
//! another: it plays the lines of `scripts/port-bench/mock-terminal-agent.js` at the same ten redraws a second. It
//! can start no program, so it may run anywhere. No program we ship has it.
//!
//! `busy` measures after a minute of output for each terminal, played in a few seconds, because a terminal keeps what
//! it printed and would otherwise look small. The windows are in this process too, and hold next to nothing.
//!
//! `flood shown` says that a window shows the terminal, as the app does. `key` types into a terminal that answers each
//! key at once, and says how long the way there and back took, beside that many others at work.
//!
//! `serve` is the host of a running app whose core may start no agent. The app's window finds it in that data folder and
//! shows its terminals. `scripts/port-bench/played.mjs --host` starts it, and tells it on its input what to do.
#![cfg_attr(windows, expect(clippy::unwrap_used, reason = "a measuring program"))]

#[cfg(windows)]
mod replay {
    mod agent;

    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::fmt::Write as _;
    use std::io;
    use std::path::Path;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use futures_util::FutureExt as _;
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::clock::SystemClock;
    use kangentic_agent_common::files::SystemFiles;
    use kangentic_agent_common::process::SystemProcesses;
    use kangentic_agent_common::utility_process::stderr_tail::StderrTail;
    use kangentic_core_link::{JoinFrom, Role, TerminalEvent, TerminalInput, Window};
    use kangentic_diagnostics::clock::SystemMeasuringClock;
    use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
    use kangentic_diagnostics::lag::round_trip_probe::RoundTripProbe;
    use kangentic_pty_host::core::terminal::{
        StartFailure, StartedTerminal, Terminal, TerminalExit, TerminalFeed, TerminalStart,
        TerminalStarter,
    };
    use kangentic_pty_host::core::{CoreDeps, CoreParts, PromptDrafts};
    use kangentic_pty_host::entry::{CoreWiring, HostParts, RemoteParts, run_host};
    use kangentic_pty_host::host_link::{LauncherParts, LinkLauncher, Outbox, SnapshotOf};
    use kangentic_pty_host::host_transport::{HostLauncher as _, HostNews, HostProcess};
    use kangentic_pty_host::protocol::{
        FromHost, HostCommand, HostInit, HostRequest, ToHost, WriteOrigin,
    };
    use kangentic_pty_host::spawn::own_executable::OwnExecutables;
    use kangentic_pty_host::spawn::service::LocalSpawnService;
    use kangentic_pty_host::spawn::starter::ProgramStarter;
    use kangentic_pty_screen_grid::ScreenGrid;
    use kangentic_remote_link::error::RemoteError;
    use kangentic_remote_link::process::{ProgramStart, RunningProgram};
    use kangentic_run_guard::RunGuard;
    use serde::Deserialize;
    use serde_json::json;
    use tokio::io::{AsyncBufReadExt as _, BufReader};
    use tokio::sync::{mpsc, oneshot};
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    const COLUMNS: u32 = 154;
    const ROWS: u32 = 37;
    const REDRAW: Duration = Duration::from_millis(100);
    /// The redraws of a minute.
    const FILL: u64 = 600;
    const WINDOW: Duration = Duration::from_secs(5);
    const FLOOD: usize = 64 * 1024 * 1024;
    const KEYS: usize = 200;
    /// Not a whole number of flushes, so the keys do not all fall at the same point of one.
    const KEY_GAP: Duration = Duration::from_millis(23);

    /// `drawLines()` of the mock agent.
    fn lines(step: u64, columns: usize, rows: u64) -> String {
        let mut text = String::new();
        for row in 4..rows {
            let number = step + row;
            let mut line = format!(
                "{number} reading src/renderer/file-{}.ts and checking {} lines of it",
                number % 97,
                number * 7
            );
            line.truncate(columns.saturating_sub(1));
            write!(
                text,
                "\x1b[{row};1H\x1b[3{}m{line}\x1b[0m\x1b[K",
                1 + number % 6
            )
            .unwrap();
        }
        text
    }

    /// Set when the terminals have printed their minute and go on at the pace of an agent.
    static IS_PACED: AtomicBool = AtomicBool::new(false);

    const LINE: &str = "the quick brown fox jumps over the lazy dog \x1b[32m0123456789\x1b[0m\r\n";

    struct Played {
        /// How much it prints for an `F`. `None` answers each key instead.
        flood: Option<usize>,
        output: RefCell<Option<mpsc::Sender<Vec<u8>>>>,
        exited: Cell<Option<oneshot::Sender<TerminalExit>>>,
    }

    impl Terminal for Played {
        fn pid(&self) -> u32 {
            // Nobody's: Windows gives out multiples of four.
            4_242_421
        }
        fn write(&self, data: &str) -> io::Result<()> {
            let output = self.output.borrow().clone();
            let Some(output) = output else { return Ok(()) };
            if self.flood.is_none() {
                let answer = format!("\x1b[1;1H> {data}").into_bytes();
                tokio::spawn(async move { drop(output.send(answer).await) });
            } else if let (Some(flood), "F") = (self.flood, data) {
                tokio::spawn(async move {
                    let piece = LINE.repeat(64 * 1024 / LINE.len()).into_bytes();
                    let mut left = flood;
                    while left > 0 {
                        let size = piece.len().min(left);
                        if output.send(piece[..size].to_vec()).await.is_err() {
                            return;
                        }
                        left -= size;
                    }
                });
            }
            Ok(())
        }
        fn is_open(&self) -> bool {
            true
        }
        fn resize(&self, _: u32, _: u32) -> io::Result<()> {
            Ok(())
        }
        fn kill(&self) -> Result<(), RemoteError> {
            self.output.borrow_mut().take();
            if let Some(exited) = self.exited.take() {
                let _ = exited.send(TerminalExit {
                    code: 0,
                    signal: None,
                });
            }
            Ok(())
        }
        fn release(&self) {}
    }

    /// Plays what an agent prints. `file` says which: `agent` for the one of `serve`, `busy`, `quiet` for one that waits for its flood, `endless` for one
    /// whose flood has no end, or `answers` for one that answers each key.
    struct Player;

    impl TerminalStarter for Player {
        fn start(&self, start: TerminalStart<'_>) -> Result<StartedTerminal, StartFailure> {
            if start.file == "agent" {
                return Ok(agent::start(start.columns, start.rows));
            }
            let (output, chunks) = mpsc::channel(8);
            let (exited, exit) = oneshot::channel();
            let (_, input_failed) = oneshot::channel();
            if start.file == "busy" {
                let output = output.clone();
                let (columns, rows) = (COLUMNS as usize, u64::from(ROWS));
                tokio::spawn(async move {
                    let mut step = 0;
                    while output
                        .send(lines(step, columns, rows).into_bytes())
                        .await
                        .is_ok()
                    {
                        step += 1;
                        if step >= FILL || IS_PACED.load(Ordering::Relaxed) {
                            tokio::time::sleep(REDRAW).await;
                        }
                    }
                });
            }
            Ok(StartedTerminal {
                terminal: Rc::new(Played {
                    flood: match start.file {
                        "answers" => None,
                        "endless" => Some(usize::MAX),
                        _ => Some(FLOOD),
                    },
                    output: RefCell::new(Some(output)),
                    exited: Cell::new(Some(exited)),
                }),
                feed: TerminalFeed {
                    output: chunks,
                    exited: exit,
                    input_failed,
                },
            })
        }
    }

    struct NoPrograms;

    impl kangentic_remote_link::process::ProgramStarter for NoPrograms {
        fn start(&self, _: ProgramStart) -> Result<RunningProgram, RemoteError> {
            Err(RemoteError::new("a replay starts no program"))
        }
    }

    struct NoDrafts;

    impl PromptDrafts for NoDrafts {
        fn record(&mut self, _: &str, _: &str, _: WriteOrigin) {}
        fn get(&self, _: &str) -> Option<String> {
            None
        }
        fn clear(&mut self, _: &str) {}
    }

    fn core_parts(wiring: CoreWiring) -> CoreParts<ScreenGrid> {
        let platform = Platform::current();
        let measuring = Arc::new(SystemMeasuringClock::default());
        let monitor = Arc::new(LagMonitor::new(Arc::clone(&measuring) as Arc<_>));
        let own = Arc::new(OwnExecutables::new(
            String::new(),
            None,
            platform,
            Arc::new(SystemFiles),
        ));
        // Nothing asks it for a program: a terminal of the replay has no agent and no process.
        let starter = ProgramStarter {
            processes: Arc::new(SystemProcesses),
            platform,
            own: Arc::clone(&own),
            list: Arc::new(|| async { Vec::new() }.boxed()),
            monitor: Arc::clone(&monitor),
        };
        CoreParts {
            new_grid: Box::new(ScreenGrid::new),
            drafts: Box::new(NoDrafts),
            create_app_nap: None,
            deps: CoreDeps {
                platform,
                clock: Arc::new(SystemClock),
                emit: Arc::clone(&wiring.emit),
                errors: wiring.errors,
                resolve_agent: Box::new(|_, _| None),
                transcripts: None,
                coalesce: Duration::from_millis(250),
                terminals: Box::new(Player),
                windows: Some(wiring.terminals),
                own,
                programs: Rc::new(LocalSpawnService::new(
                    wiring.emit,
                    Arc::new(|_| None),
                    starter,
                )),
                load_orphan_api: None,
                list_processes: Box::new(|| async { Vec::new() }.boxed_local()),
                list_before_kill: None,
                create_reaper: None,
                batch_started: Arc::new(|_| {}),
                is_alive: Rc::new(|_| true),
                own_pids: vec![std::process::id()],
                monitor,
                probe: Arc::new(RoundTripProbe::new(Arc::clone(&measuring) as Arc<_>, false)),
                probe_clock: measuring,
                trace: None,
            },
        }
    }

    #[derive(Clone, Copy)]
    struct Used {
        private: usize,
        commit: usize,
        processor: Duration,
        at: Instant,
    }

    fn used() -> Used {
        let mut memory = PROCESS_MEMORY_COUNTERS_EX2::default();
        let size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX2>()).unwrap();
        let [mut made, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: the handle is this process's own and needs no closing. Each place is a live value of the type the call
        // writes, and `size` is the size of the first.
        unsafe {
            let process = GetCurrentProcess();
            GetProcessMemoryInfo(
                process,
                (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(),
                size,
            )
            .unwrap();
            GetProcessTimes(
                process,
                &raw mut made,
                &raw mut ended,
                &raw mut kernel,
                &raw mut user,
            )
            .unwrap();
        }
        let ticks =
            |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
        Used {
            private: memory.PrivateWorkingSetSize,
            commit: memory.PrivateUsage,
            processor: Duration::from_nanos((ticks(kernel) + ticks(user)) * 100),
            at: Instant::now(),
        }
    }

    fn megabytes(bytes: usize) -> f64 {
        bytes as f64 / 1024.0 / 1024.0
    }

    /// Reads a terminal as a window does, and counts what comes. What it gives back types into the terminal.
    async fn read(
        guard: RunGuard,
        session: String,
        count: impl Fn(usize) + Send + 'static,
    ) -> TerminalInput {
        let window = Window::connect(&guard, Role::Terminals).await.unwrap();
        let question = SnapshotOf {
            session_id: session,
            settle: false,
            whole: false,
        };
        let place = window.request(&question).await.unwrap().place.unwrap();
        let (mut view, input) = window
            .join_terminal(place.terminal, JoinFrom::Offset(place.offset))
            .await
            .unwrap();
        tokio::spawn(async move {
            let _open = &window;
            while let Ok(event) = view.next().await {
                match event {
                    TerminalEvent::Output { bytes, .. } => count(bytes.len()),
                    TerminalEvent::Ended => return,
                    TerminalEvent::Gap { .. } => println!("output was lost"),
                }
            }
        });
        input
    }

    /// The milliseconds from a key until its answer: the middle, the slowest tenth and the slowest.
    async fn time_keys(
        input: &TerminalInput,
        answers: &mut mpsc::UnboundedReceiver<usize>,
    ) -> [f64; 3] {
        let mut times = Vec::new();
        for _ in 0..KEYS {
            let started = Instant::now();
            input.send(b"x").await.unwrap();
            answers.recv().await.unwrap();
            times.push(started.elapsed().as_secs_f64() * 1000.0);
            tokio::time::sleep(KEY_GAP).await;
        }
        times.sort_by(f64::total_cmp);
        [times[KEYS / 2], times[KEYS * 9 / 10], times[KEYS - 1]]
    }

    fn session(number: u64, session_id: &str, file: &str, (columns, rows): (u32, u32)) -> ToHost {
        let params = json!({
            "ptyId": number, "sessionId": session_id, "projectId": "project-1",
            "agentName": null, "transient": false, "file": file, "args": [], "cwd": "/mock/project", "env": {},
            "cols": columns, "rows": rows, "carryoverFromSessionId": null, "agentSessionIdKnown": false,
        });
        ToHost::Request {
            id: number,
            request: HostRequest::read("spawn", params).unwrap(),
        }
    }

    /// What `serve` is told, one in a line.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    enum Told {
        Start { id: String, columns: u32, rows: u32 },
        Resize { id: String, columns: u32, rows: u32 },
        Show(Vec<String>),
        Busy(bool),
    }

    /// Goes on until its input ends, which it also does when the script is gone.
    async fn serve(host: &dyn HostProcess) {
        println!("ready");
        let mut numbers = HashMap::new();
        let mut lines = BufReader::new(tokio::io::stdin()).lines();
        while let Some(line) = lines.next_line().await.unwrap() {
            let commands = match serde_json::from_str(&line).unwrap() {
                Told::Start { id, columns, rows } => {
                    let number = numbers.len() as u64 + 1;
                    host.post(session(number, &id, "agent", (columns, rows)))
                        .unwrap();
                    numbers.insert(id, number);
                    continue;
                }
                Told::Busy(is_busy) => {
                    agent::IS_BUSY.store(is_busy, Ordering::Relaxed);
                    continue;
                }
                Told::Resize { id, columns, rows } => vec![
                    HostCommand::ResizeBuffer {
                        session_id: id.clone(),
                        cols: columns,
                        rows,
                    },
                    HostCommand::ResizePty {
                        pty_id: numbers[&id],
                        cols: columns,
                        rows,
                    },
                    HostCommand::MarkResized { session_id: id },
                ],
                Told::Show(session_ids) => vec![HostCommand::SetRendererFocus {
                    renderer_id: 1,
                    session_ids,
                }],
            };
            for command in commands {
                host.post(ToHost::Command(command)).unwrap();
            }
        }
    }

    pub async fn run(words: Vec<String>) {
        let folder = tempfile::tempdir().unwrap();
        let is_served = words.first().is_some_and(|word| word == "serve");
        let data = if is_served {
            Path::new(&words[1])
        } else {
            folder.path()
        };
        let guard = RunGuard::new(data).unwrap();
        let outbox = Arc::<Outbox>::default();
        let parts = HostParts {
            make_core: Box::new(core_parts),
            remote: RemoteParts {
                connect_to: Arc::new(|_| Arc::new(|| Box::pin(std::future::pending()))),
                programs: Arc::new(NoPrograms),
                env: Arc::new(Default::default),
            },
        };
        tokio::spawn({
            let guard = guard.clone();
            async move { run_host(&guard, outbox, parts).await }
        });
        let launcher = LinkLauncher::new(LauncherParts {
            guard: guard.clone(),
            runtime: tokio::runtime::Handle::current(),
            start: Box::new(|| Ok(std::process::id())),
            is_alive: Arc::new(|_| true),
            exit_code: Arc::new(|_| None),
        });
        let (sender, mut news) = mpsc::unbounded_channel();
        let stderr = StderrTail::new("", Platform::current());
        let host = launcher
            .start(&stderr, Box::new(move |news| drop(sender.send(news))))
            .unwrap();
        host.post(ToHost::Init(HostInit {
            projects_dir: data.join("projects").to_str().unwrap().to_owned(),
            main_executable: None,
        }))
        .unwrap();
        let mut wait_for = async |id: Option<u64>| {
            while let Some(HostNews::Message(message)) = news.recv().await {
                match message {
                    FromHost::Ready if id.is_none() => return,
                    FromHost::Reply { id: of, answer } if Some(of) == id => {
                        answer.unwrap();
                        return;
                    }
                    _ => {}
                }
            }
        };
        wait_for(None).await;
        if is_served {
            return serve(&*host).await;
        }
        let mut sessions = 0_u64;
        let mut spawn = async |file: &str| {
            sessions += 1;
            let session_id = format!("session-{sessions}");
            host.post(session(sessions, &session_id, file, (COLUMNS, ROWS)))
                .unwrap();
            wait_for(Some(sessions)).await;
            session_id
        };

        // As the app says it when a window shows a terminal.
        let show = |session_ids: Vec<String>| {
            let command = HostCommand::SetRendererFocus {
                renderer_id: 1,
                session_ids,
            };
            host.post(ToHost::Command(command)).unwrap();
        };
        let count_of = |name: &str| -> u64 {
            let at = words.iter().position(|word| word == name);
            at.map_or(0, |at| words[at + 1].parse().unwrap())
        };
        if words.first().is_some_and(|word| word == "key") {
            let answering = spawn("answers").await;
            let (counted, mut answers) = mpsc::unbounded_channel();
            let typing = read(guard.clone(), answering.clone(), move |bytes| {
                let _ = counted.send(bytes);
            })
            .await;
            let mut shown = vec![answering];
            let mut inputs = Vec::new();
            IS_PACED.store(true, Ordering::Relaxed);
            for index in 0..count_of("busy") {
                let session = spawn("busy").await;
                if index < 8 {
                    inputs.push(read(guard.clone(), session.clone(), |_| {}).await);
                    shown.push(session);
                }
            }
            let flooded = Arc::new(AtomicUsize::new(0));
            for _ in 0..count_of("floods") {
                let session = spawn("endless").await;
                let flooded = Arc::clone(&flooded);
                let input = read(guard.clone(), session.clone(), move |bytes| {
                    flooded.fetch_add(bytes, Ordering::Relaxed);
                })
                .await;
                input.send(b"F").await.unwrap();
                inputs.push(input);
                shown.push(session);
            }
            show(shown);
            tokio::time::sleep(Duration::from_secs(1)).await;
            let (before, started) = (flooded.load(Ordering::Relaxed), Instant::now());
            let [middle, tenth, slowest] = time_keys(&typing, &mut answers).await;
            let rate = megabytes(flooded.load(Ordering::Relaxed) - before)
                / started.elapsed().as_secs_f64();
            println!(
                "key: middle {middle:.2} ms, slowest tenth {tenth:.2} ms, slowest {slowest:.2} ms, beside {rate:.1} MB a second"
            );
            return;
        }

        if words.first().is_some_and(|word| word == "flood") {
            let session = spawn("quiet").await;
            if words.iter().any(|word| word == "shown") {
                show(vec![session.clone()]);
            }
            let (counted, mut counts) = mpsc::unbounded_channel();
            let _typing = read(guard.clone(), session.clone(), move |bytes| {
                let _ = counted.send(bytes);
            })
            .await;
            let started = Instant::now();
            let write = HostCommand::Write {
                pty_id: 1,
                data: "F".to_owned(),
                quoted_session_ids: Vec::new(),
            };
            host.post(ToHost::Command(write)).unwrap();
            let mut read = 0;
            while read < FLOOD {
                read += counts.recv().await.unwrap();
            }
            let seconds = started.elapsed().as_secs_f64();
            println!(
                "flood: {:.1} MB a second, and the host holds {:.1} MB after it",
                megabytes(read) / seconds,
                megabytes(used().private)
            );
            return;
        }

        let empty = used();
        println!("terminals | private MB | commit MB | MB for each more | % of a core");
        println!(
            "0 | {:.1} | {:.1} | |",
            megabytes(empty.private),
            megabytes(empty.commit)
        );
        let mut last = (0, empty);
        let mut inputs = Vec::new();
        for word in words.iter().skip(1) {
            let wanted: u64 = word.parse().unwrap();
            IS_PACED.store(false, Ordering::Relaxed);
            for index in last.0..wanted {
                let session = spawn("busy").await;
                // Eight are on screen, as in the bench.
                if index < 8 {
                    inputs.push(read(guard.clone(), session, |_| {}).await);
                }
            }
            // The new ones print their minute.
            tokio::time::sleep(Duration::from_secs(4)).await;
            IS_PACED.store(true, Ordering::Relaxed);
            tokio::time::sleep(Duration::from_secs(1)).await;
            let before = used();
            tokio::time::sleep(WINDOW).await;
            let after = used();
            let percent = (after.processor - before.processor).as_secs_f64()
                / after.at.duration_since(before.at).as_secs_f64()
                * 100.0;
            println!(
                "{wanted} | {:.1} | {:.1} | {:.2} | {percent:.1}",
                megabytes(after.private),
                megabytes(after.commit),
                megabytes(after.private.saturating_sub(last.1.private)) / (wanted - last.0) as f64,
            );
            last = (wanted, after);
        }
    }
}

#[cfg(windows)]
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    replay::run(std::env::args().skip(1).collect()).await;
}

#[cfg(not(windows))]
fn main() {
    println!("away from Windows the test container runs the whole program");
}
