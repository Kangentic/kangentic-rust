//! Starts real programs: `ssh` on this computer, and a host's shell.
//!
//! How a program and all it started are ended is passed in. The rules for that belong to every program the app
//! starts, not to this crate.

use std::fs::File;
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use bytes::BytesMut;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::error::RemoteError;
use crate::lock;
use crate::node_error::{file_error, start_error};
use crate::process::{
    ProgramEvent, ProgramExit, ProgramInput, ProgramStart, ProgramStarter, ProgramStop,
    ProgramWrite, ProgramWriter, ProgramWrites, RunningProgram, StopMode,
};

#[cfg(windows)]
mod job;
#[cfg(unix)]
pub(crate) mod session;

/// The most of a program's output that is read at once.
const READ_BYTES: usize = 64 * 1024;
/// Events nobody has taken yet. With more than these waiting, the program waits too.
const WAITING_EVENTS: usize = 64;

/// A started program, for whoever ends it.
#[derive(Debug, Clone)]
pub struct ProgramTree {
    pub pid: u32,
    /// It leads a process group with its own id.
    pub leads_group: bool,
    has_ended: Arc<AtomicBool>,
}

impl ProgramTree {
    /// Whether the program itself has ended. What it started can still run.
    #[must_use]
    pub fn has_ended(&self) -> bool {
        self.has_ended.load(Ordering::Acquire)
    }
}

/// Ends a program and all it started. It is called on any thread and must not block.
pub type StopTree = Arc<dyn Fn(ProgramTree, StopMode) + Send + Sync>;

pub struct SystemPrograms {
    stop_tree: StopTree,
}

impl SystemPrograms {
    #[must_use]
    pub fn new(stop_tree: StopTree) -> Self {
        Self { stop_tree }
    }

    async fn run(
        start: ProgramStart,
        writes: ProgramWrites,
        events: mpsc::Sender<ProgramEvent>,
        stop: Arc<TreeStop>,
    ) {
        let leads_group = start.leads_group;
        let started = tokio::task::spawn_blocking(move || Self::spawn(&start)).await;
        let mut child = match started {
            Ok(Ok(child)) => child,
            Ok(Err(error)) => return tell(&events, ProgramEvent::Failed(error)).await,
            Err(_) => return,
        };
        let has_ended = Arc::new(AtomicBool::new(false));
        // It has a pid until it was waited for, which happens below.
        if let Some(pid) = child.id() {
            stop.started(ProgramTree {
                pid,
                leads_group,
                has_ended: Arc::clone(&has_ended),
            });
        }
        if let Some(input) = child.stdin.take() {
            tokio::spawn(give(input, writes));
        }
        let output = child.stdout.take().map(|output| {
            let events = events.clone();
            tokio::spawn(async move {
                read(output, &events, ProgramEvent::Output).await;
                tell(&events, ProgramEvent::OutputEnded).await;
            })
        });
        let errors = child.stderr.take().map(|errors| {
            let events = events.clone();
            tokio::spawn(async move {
                read(errors, &events, ProgramEvent::ErrorOutput).await;
                tell(&events, ProgramEvent::ErrorOutputEnded).await;
            })
        });
        let ended = child.wait().await;
        has_ended.store(true, Ordering::Release);
        let exit = match ended {
            Ok(status) => exit_of(status),
            Err(error) => {
                return tell(
                    &events,
                    ProgramEvent::Failed(file_error(&error, "wait", None)),
                )
                .await;
            }
        };
        tell(&events, ProgramEvent::Exited(exit.clone())).await;
        finished(output).await;
        finished(errors).await;
        tell(&events, ProgramEvent::Closed(exit)).await;
    }

    fn spawn(start: &ProgramStart) -> Result<Child, RemoteError> {
        let input = match &start.input {
            ProgramInput::Closed => Stdio::null(),
            ProgramInput::Written => Stdio::piped(),
            ProgramInput::File(path) => {
                let shown = path.to_string_lossy();
                let file =
                    File::open(path).map_err(|error| file_error(&error, "open", Some(&shown)))?;
                Stdio::from(file)
            }
        };
        let mut command = Command::new(&start.program);
        command
            .args(&start.args)
            .env_clear()
            .envs(&start.env)
            .stdin(input)
            .stdout(if start.reads_output {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stderr(Stdio::piped());
        if let Some(folder) = &start.folder {
            command.current_dir(folder);
        }
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(unix)]
        if start.leads_group {
            session::lead_a_session(command.as_std_mut());
        }
        let child = command
            .spawn()
            .map_err(|error| start_error(&error, &start.program))?;
        #[cfg(windows)]
        if !start.leads_group
            && let Some(handle) = child.raw_handle()
            && let Err(error) = job::end_with_this_program(handle)
        {
            // It runs all the same. Only a crash of this program would leave it behind.
            tracing::warn!(%error, "a started program does not end with this one");
        }
        Ok(child)
    }
}

impl ProgramStarter for SystemPrograms {
    /// The start itself blocks, so it is made on a blocking thread, and its failure is a
    /// [`ProgramEvent::Failed`].
    fn start(&self, start: ProgramStart) -> Result<RunningProgram, RemoteError> {
        let (events, receiver) = mpsc::channel(WAITING_EVENTS);
        let (writer, writes) = ProgramWriter::new();
        let input = (start.input == ProgramInput::Written).then_some(writer);
        let stop = Arc::new(TreeStop {
            stop_tree: Arc::clone(&self.stop_tree),
            state: Mutex::new(Stopping::NotStarted(None)),
        });
        tokio::spawn(Self::run(start, writes, events, Arc::clone(&stop)));
        Ok(RunningProgram {
            events: receiver,
            input,
            stop,
        })
    }
}

struct TreeStop {
    stop_tree: StopTree,
    state: Mutex<Stopping>,
}

enum Stopping {
    /// The program is still being started. A stop that came meanwhile waits for it.
    NotStarted(Option<StopMode>),
    Started(ProgramTree),
}

impl TreeStop {
    fn started(&self, tree: ProgramTree) {
        let before = std::mem::replace(&mut *lock(&self.state), Stopping::Started(tree.clone()));
        if let Stopping::NotStarted(Some(mode)) = before {
            (self.stop_tree)(tree, mode);
        }
    }
}

impl ProgramStop for TreeStop {
    fn stop(&self, mode: StopMode) {
        let tree = match &mut *lock(&self.state) {
            Stopping::NotStarted(Some(StopMode::TreeNow)) => return,
            Stopping::NotStarted(waiting) => {
                *waiting = Some(mode);
                return;
            }
            Stopping::Started(tree) => tree.clone(),
        };
        (self.stop_tree)(tree, mode);
    }
}

/// Whoever listened may be gone, and the program is still waited for.
async fn tell(events: &mpsc::Sender<ProgramEvent>, event: ProgramEvent) {
    let _ = events.send(event).await;
}

async fn finished(reading: Option<JoinHandle<()>>) {
    if let Some(reading) = reading {
        // It fails only when the reader panicked, and the program's end is told all the same.
        let _ = reading.await;
    }
}

/// Read a pipe to its end, or until nobody listens. A pipe that breaks has ended. Something the program left
/// running can hold it open without a word, so it is closed as soon as the listener is gone.
async fn read(
    mut pipe: impl AsyncRead + Unpin,
    events: &mpsc::Sender<ProgramEvent>,
    event: fn(bytes::Bytes) -> ProgramEvent,
) {
    let mut buffer = BytesMut::new();
    loop {
        buffer.reserve(READ_BYTES);
        let read = tokio::select! {
            read = pipe.read_buf(&mut buffer) => read,
            () = events.closed() => return,
        };
        if matches!(read, Ok(0) | Err(_)) {
            return;
        }
        if events.send(event(buffer.split().freeze())).await.is_err() {
            return;
        }
    }
}

/// Give the program its input. What a program that stopped reading is given is lost.
async fn give(input: ChildStdin, mut writes: ProgramWrites) {
    let mut input = Some(input);
    while let Some(ProgramWrite::Bytes(bytes)) = writes.next().await {
        if let Some(pipe) = &mut input {
            let written = match pipe.write_all(&bytes).await {
                Ok(()) => pipe.flush().await,
                Err(error) => Err(error),
            };
            if written.is_err() {
                input = None;
            }
        }
        writes.taken(bytes.len());
    }
}

#[cfg(unix)]
fn exit_of(status: ExitStatus) -> ProgramExit {
    use std::os::unix::process::ExitStatusExt;
    match (status.code(), status.signal()) {
        (Some(code), _) => ProgramExit::Code(code.into()),
        // Node gives a signal it has no name for as the exit code 0.
        (None, signal) => signal
            .and_then(session::signal_name)
            .map_or(ProgramExit::Code(0), |name| {
                ProgramExit::Signal(name.to_owned())
            }),
    }
}

/// Windows has no signals. Its codes are 32 bits without a sign, as Node gives them.
#[cfg(not(unix))]
fn exit_of(status: ExitStatus) -> ProgramExit {
    let code = status.code().unwrap_or_default();
    ProgramExit::Code(code.cast_unsigned().into())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bytes::Bytes;

    use super::*;

    type Stops = Arc<Mutex<Vec<StopMode>>>;

    fn programs() -> (SystemPrograms, Stops) {
        let stops = Stops::default();
        let kept = Arc::clone(&stops);
        let stop_tree = Arc::new(move |_tree, mode| lock(&kept).push(mode));
        (SystemPrograms::new(stop_tree), stops)
    }

    /// This test program, asked for what `args` say.
    fn itself(args: &[&str], input: ProgramInput) -> ProgramStart {
        ProgramStart {
            program: std::env::current_exe()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            folder: None,
            env: std::env::vars().collect(),
            input,
            reads_output: true,
            leads_group: false,
        }
    }

    async fn all_of(mut program: RunningProgram) -> Vec<ProgramEvent> {
        let mut events = Vec::new();
        while let Some(event) = program.events.recv().await {
            events.push(event);
        }
        events
    }

    fn output_of(events: &[ProgramEvent]) -> String {
        let bytes: Vec<u8> = events
            .iter()
            .filter_map(|event| match event {
                ProgramEvent::Output(bytes) => Some(bytes.as_ref()),
                _ => None,
            })
            .flatten()
            .copied()
            .collect();
        String::from_utf8(bytes).unwrap()
    }

    const ECHO: &str = "system_programs::tests::gives_back_its_input";
    /// Set for a program a test starts, so a run of every ignored test passes these over.
    const IS_STARTED: &str = "KANGENTIC_TEST_PROGRAM";

    /// Not a test of its own. It is the program the next one starts.
    #[test]
    #[ignore = "it reads its input, which only the test below gives it"]
    fn gives_back_its_input() {
        if std::env::var_os(IS_STARTED).is_none() {
            return;
        }
        let text = std::io::read_to_string(std::io::stdin()).unwrap();
        println!("given <{text}>");
        let folder = std::env::current_dir().unwrap();
        println!("in <{}>", folder.canonicalize().unwrap().display());
    }

    // runs-here: it starts only this test program, which lists its tests or echoes its input, and ends nothing.
    #[tokio::test]
    async fn starts_a_program_and_tells_its_end() {
        let (programs, stops) = programs();
        let mut echo = itself(
            &["--exact", ECHO, "--ignored", "--nocapture"],
            ProgramInput::Written,
        );
        echo.env.insert(IS_STARTED.to_owned(), "1".to_owned());
        let program = programs.start(echo).unwrap();
        let input = program.input.clone().unwrap();
        input.write(Bytes::from_static(b"one "));
        input.write(Bytes::from_static(b"two"));
        input.end();
        let events = all_of(program).await;
        assert!(output_of(&events).contains("given <one two>"));
        assert_eq!(input.waiting_bytes(), 0);
        assert!(events.contains(&ProgramEvent::OutputEnded));
        assert!(events.contains(&ProgramEvent::ErrorOutputEnded));
        assert!(events.contains(&ProgramEvent::Exited(ProgramExit::Code(0))));
        assert_eq!(
            events.last(),
            Some(&ProgramEvent::Closed(ProgramExit::Code(0)))
        );
        assert_eq!(*lock(&stops), []);
    }

    #[tokio::test]
    async fn lets_go_of_a_silent_pipe_once_nobody_listens() {
        let (_silent, pipe) = tokio::io::duplex(64);
        let (events, listener) = mpsc::channel(1);
        let reading = tokio::spawn(async move { read(pipe, &events, ProgramEvent::Output).await });
        drop(listener);
        tokio::time::timeout(std::time::Duration::from_secs(5), reading)
            .await
            .unwrap()
            .unwrap();
    }

    // runs-here: no program of that name exists, so none is started.
    #[tokio::test]
    async fn says_why_a_program_did_not_start() {
        let (programs, stops) = programs();
        let missing = ProgramStart {
            program: "kangentic-no-such-program".to_owned(),
            ..itself(&[], ProgramInput::Closed)
        };
        let program = programs.start(missing).unwrap();
        program.stop.stop(StopMode::TreeNow);
        let events = all_of(program).await;
        let [ProgramEvent::Failed(error)] = events.as_slice() else {
            panic!("{events:?}");
        };
        assert_eq!(error.message, "spawn kangentic-no-such-program ENOENT");
        assert_eq!(*lock(&stops), [], "nothing was there to stop");

        let folder = tempfile::tempdir().unwrap();
        let file: PathBuf = folder.path().join("missing.tar.gz");
        let program = programs
            .start(itself(&[], ProgramInput::File(file)))
            .unwrap();
        let events = all_of(program).await;
        let [ProgramEvent::Failed(error)] = events.as_slice() else {
            panic!("{events:?}");
        };
        assert!(
            error
                .message
                .starts_with("ENOENT: no such file or directory, open '")
        );
    }

    // runs-here: it starts only this test program to list its tests, and the stop is a fake.
    #[tokio::test]
    async fn a_stop_waits_for_the_start() {
        let (programs, stops) = programs();
        let program = programs
            .start(itself(&["--list"], ProgramInput::Closed))
            .unwrap();
        program.stop.stop(StopMode::Tree);
        program.stop.stop(StopMode::TreeNow);
        program.stop.stop(StopMode::Tree);
        assert_eq!(*lock(&stops), []);
        all_of(program).await;
        assert_eq!(*lock(&stops), [StopMode::TreeNow]);
    }

    // runs-here: it starts only this test program, which echoes its input, and ends nothing.
    #[tokio::test]
    async fn a_program_reads_a_file_as_its_input_in_the_folder_it_is_given() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("input");
        std::fs::write(&file, "from a file").unwrap();
        let (programs, _stops) = programs();
        let mut echo = itself(
            &["--exact", ECHO, "--ignored", "--nocapture"],
            ProgramInput::File(file),
        );
        echo.env.insert(IS_STARTED.to_owned(), "1".to_owned());
        echo.folder = Some(folder.path().to_string_lossy().into_owned());
        let program = programs.start(echo).unwrap();
        assert!(program.input.is_none());
        let events = all_of(program).await;
        assert!(output_of(&events).contains("given <from a file>"));
        let there = folder.path().canonicalize().unwrap();
        assert!(output_of(&events).contains(&format!("in <{}>", there.display())));
    }

    // runs-here: it starts only this test program to list its tests, and the stop is a fake.
    #[tokio::test]
    async fn whoever_ends_a_program_can_see_that_it_ended_by_itself() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&seen);
        let programs = SystemPrograms::new(Arc::new(move |tree: ProgramTree, _| {
            lock(&kept).push(tree.has_ended());
        }));
        let mut list = itself(&["--list"], ProgramInput::Closed);
        list.reads_output = false;
        let mut program = programs.start(list).unwrap();
        let stop = Arc::clone(&program.stop);
        let mut events = Vec::new();
        while let Some(event) = program.events.recv().await {
            events.push(event);
        }
        assert_eq!(output_of(&events), "", "its output is not read");
        stop.stop(StopMode::Tree);
        assert_eq!(*lock(&seen), [true]);
    }

    // runs-here: it starts only this test program to list its tests, and ends nothing.
    #[tokio::test]
    async fn input_for_a_program_that_does_not_read_it_does_not_stay_waiting() {
        let (programs, _stops) = programs();
        let program = programs
            .start(itself(&["--list"], ProgramInput::Written))
            .unwrap();
        let input = program.input.clone().unwrap();
        input.write(Bytes::from(vec![b'x'; 4 * 1024 * 1024]));
        input.end();
        all_of(program).await;
        let taken = async {
            while input.waiting_bytes() > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(30), taken)
            .await
            .unwrap();
    }
}
