//! What the terminal host costs with many busy agents, on a computer where no agent may start.
//!
//! ```text
//! cargo run --release -p kangentic-pty-host --example host_replay -- busy 8 20 40 80
//! cargo run --release -p kangentic-pty-host --example host_replay -- flood
//! ```
//!
//! It is the real host with the real screens, the real link and windows that read. Only what starts a terminal is
//! another: it plays the lines of `scripts/port-bench/mock-terminal-agent.js` at the same ten redraws a second. It
//! can start no program, so it may run anywhere. No program we ship has it.
//!
//! `busy` measures after a minute of output for each terminal, played in a few seconds, because a terminal keeps what
//! it printed and would otherwise look small. The windows are in this process too, and hold next to nothing.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

#[cfg(windows)]
mod replay {
    use std::cell::{Cell, RefCell};
    use std::fmt::Write as _;
    use std::io;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use futures_util::FutureExt as _;
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::clock::SystemClock;
    use kangentic_agent_common::files::SystemFiles;
    use kangentic_agent_common::process::SystemProcesses;
    use kangentic_agent_common::utility_process::stderr_tail::StderrTail;
    use kangentic_core_link::{JoinFrom, Role, TerminalEvent, Window};
    use kangentic_diagnostics::clock::SystemMeasuringClock;
    use kangentic_diagnostics::event_loop_lag::LagMonitor;
    use kangentic_diagnostics::round_trip_probe::RoundTripProbe;
    use kangentic_pty_host::core::terminal::{
        StartFailure, StartedTerminal, Terminal, TerminalExit, TerminalFeed, TerminalStart,
        TerminalStarter,
    };
    use kangentic_pty_host::core::{CoreDeps, CoreParts, PromptDrafts};
    use kangentic_pty_host::entry::{CoreWiring, HostParts, RemoteParts, run_host};
    use kangentic_pty_host::host_link::{LauncherParts, LinkLauncher, Outbox, SnapshotOf};
    use kangentic_pty_host::host_transport::{HostLauncher as _, HostNews};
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
    use serde_json::json;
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

    /// `drawLines()` of the mock agent.
    fn lines(step: u64) -> String {
        let mut text = String::new();
        for row in 4..u64::from(ROWS) {
            let number = step + row;
            let line = format!(
                "{number} reading src/renderer/file-{}.ts and checking {} lines of it",
                number % 97,
                number * 7
            );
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

    struct Played {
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
            if let (Some(output), "F") = (output, data) {
                tokio::spawn(async move {
                    let line =
                        "the quick brown fox jumps over the lazy dog \x1b[32m0123456789\x1b[0m\r\n";
                    let piece = line.repeat(64 * 1024 / line.len()).into_bytes();
                    let mut left = FLOOD;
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

    /// Plays what an agent prints. `file` says which: `busy`, or `quiet` for one that waits for its flood.
    struct Player;

    impl TerminalStarter for Player {
        fn start(&self, start: TerminalStart<'_>) -> Result<StartedTerminal, StartFailure> {
            let (output, chunks) = mpsc::channel(8);
            let (exited, exit) = oneshot::channel();
            let (_, input_failed) = oneshot::channel();
            if start.file == "busy" {
                let output = output.clone();
                tokio::spawn(async move {
                    let mut step = 0;
                    while output.send(lines(step).into_bytes()).await.is_ok() {
                        step += 1;
                        if step >= FILL || IS_PACED.load(Ordering::Relaxed) {
                            tokio::time::sleep(REDRAW).await;
                        }
                    }
                });
            }
            Ok(StartedTerminal {
                terminal: Rc::new(Played {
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

    /// Reads a terminal as a window does, and counts what comes.
    async fn read(guard: RunGuard, session: String, count: impl Fn(usize) + Send + 'static) {
        let window = Window::connect(&guard, Role::Terminals).await.unwrap();
        let question = SnapshotOf {
            session_id: session,
            settle: false,
        };
        let place = window.request(&question).await.unwrap().place.unwrap();
        let (mut view, _input) = window
            .join_terminal(place.terminal, JoinFrom::Offset(place.offset))
            .await
            .unwrap();
        tokio::spawn(async move {
            let _open = (&window, &_input);
            while let Ok(event) = view.next().await {
                match event {
                    TerminalEvent::Output { bytes, .. } => count(bytes.len()),
                    TerminalEvent::Ended => return,
                    TerminalEvent::Gap { .. } => println!("output was lost"),
                }
            }
        });
    }

    pub async fn run(words: Vec<String>) {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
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
        });
        let (sender, mut news) = mpsc::unbounded_channel();
        let stderr = StderrTail::new("", Platform::current());
        let host = launcher
            .start(&stderr, Box::new(move |news| drop(sender.send(news))))
            .unwrap();
        host.post(ToHost::Init(HostInit {
            projects_dir: folder.path().join("projects").to_str().unwrap().to_owned(),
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
        let mut sessions = 0_u64;
        let mut spawn = async |file: &str| {
            sessions += 1;
            let params = json!({
                "ptyId": sessions, "sessionId": format!("session-{sessions}"), "projectId": "project-1",
                "agentName": null, "transient": false, "file": file, "args": [], "cwd": "/mock/project", "env": {},
                "cols": COLUMNS, "rows": ROWS, "carryoverFromSessionId": null, "agentSessionIdKnown": false,
            });
            let request = HostRequest::read("spawn", params).unwrap();
            host.post(ToHost::Request {
                id: sessions,
                request,
            })
            .unwrap();
            wait_for(Some(sessions)).await;
            format!("session-{sessions}")
        };

        if words.first().is_some_and(|word| word == "flood") {
            let session = spawn("quiet").await;
            let (counted, mut counts) = mpsc::unbounded_channel();
            read(guard.clone(), session.clone(), move |bytes| {
                let _ = counted.send(bytes);
            })
            .await;
            let started = Instant::now();
            let write = HostCommand::Write {
                pty_id: 1,
                data: "F".to_owned(),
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
        for word in words.iter().skip(1) {
            let wanted: u64 = word.parse().unwrap();
            IS_PACED.store(false, Ordering::Relaxed);
            for index in last.0..wanted {
                let session = spawn("busy").await;
                // Eight are on screen, as in the bench.
                if index < 8 {
                    read(guard.clone(), session, |_| {}).await;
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
