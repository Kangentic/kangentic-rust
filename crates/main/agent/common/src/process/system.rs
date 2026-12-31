//! This computer's processes, over tokio.

use std::fs::File;
use std::io;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use kangentic_run_guard::{Fence, NotEnded};
#[cfg(unix)]
use kangentic_run_guard::{OwnChildren, ProcessSignal};
use kangentic_shared_domain::file_call::{system_error, with_text};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStdin, Command};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use super::{
    Child, ChildEvent, ChildHandle, ChildStdio, ExitStatus, NodeError, Processes, Signal,
    SignalError, SignalTarget, SpawnOptions, launch,
};
use crate::{Platform, lock};

/// Starts real programs, and ends real processes that are behind the [`Fence`] of this program.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemProcesses;

impl Processes for SystemProcesses {
    /// Has to be called inside a tokio runtime.
    fn spawn(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        let (events, receiver) = mpsc::unbounded_channel();
        let program = if options.shell {
            first_word(command)
        } else {
            command
        };
        let started = if ends_by_number(program) {
            Err(failure(command, "EPERM"))
        } else {
            start_program(command, args, options)
        };
        let handle = match started {
            Ok(child) => run(child, options.detached, events),
            Err(failure) => {
                let status = ExitStatus {
                    code: failure.exit_code,
                    signal: None,
                };
                // The receiver is right here, so both arrive.
                let _ = events.send(ChildEvent::Failed(failure.error));
                let _ = events.send(ChildEvent::Close(status.clone()));
                has_no_process(status)
            }
        };
        Child {
            handle,
            events: receiver,
        }
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        send_signal(target, signal)
    }

    /// Takes hold of the process within the call, so its number stays its own. The rest is done away from the caller's thread,
    /// because it reads the list of all processes.
    fn end_tree(&self, pid: u32) -> Child {
        let (events, receiver) = mpsc::unbounded_channel();
        end_held_tree(pid, move |code| {
            let status = ExitStatus {
                code: Some(code),
                signal: None,
            };
            // Nobody may be listening.
            let _ = events.send(ChildEvent::Exit(status.clone()));
            let _ = events.send(ChildEvent::Close(status));
        });
        Child {
            handle: has_no_process(ExitStatus::default()),
            events: receiver,
        }
    }
}

/// A child without a process of its own.
fn has_no_process(status: ExitStatus) -> Arc<dyn ChildHandle> {
    Arc::new(RunningChild {
        pid: None,
        state: Arc::new(Mutex::new(Ending {
            status,
            killed_by: None,
            is_over: true,
        })),
        stdin: Mutex::new(None),
    })
}

/// The program of a line for a shell.
fn first_word(line: &str) -> &str {
    let line = line.trim_start();
    match line.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next().unwrap_or_default(),
        None => line.split_whitespace().next().unwrap_or_default(),
    }
}

/// `taskkill` follows the numbers of parents, which Windows gives out again, so it could end a program of somebody else.
/// [`Processes::end_tree`] is there for it.
fn ends_by_number(command: &str) -> bool {
    let name = Platform::Windows.basename(command).to_ascii_lowercase();
    matches!(name.as_str(), "taskkill" | "taskkill.exe")
}

/// Tells what `taskkill` says when it ended the process, when it may not, and when there is none.
#[cfg(windows)]
fn end_held_tree(pid: u32, tell: impl FnOnce(i64) + Send + 'static) {
    match Fence::here().hold_tree(pid) {
        Ok(tree) => {
            let work = move || tell(i64::from(!tree.end().is_root_gone));
            match tokio::runtime::Handle::try_current() {
                Ok(runtime) => drop(runtime.spawn_blocking(work)),
                Err(_) => work(),
            }
        }
        Err(NotEnded::Gone) => tell(128),
        Err(_) => tell(1),
    }
}

/// Elsewhere nobody asks for it, because a tree there is ended through its group.
#[cfg(unix)]
fn end_held_tree(_pid: u32, tell: impl FnOnce(i64) + Send + 'static) {
    tell(1);
}

/// Electron tells how much memory a process has only on Windows.
#[cfg(not(windows))]
impl crate::utility_process::commit_ceiling::ProcessMemory for SystemProcesses {
    fn private_kilobytes(&self, _pid: u32) -> Option<u64> {
        None
    }
}

struct StartFailure {
    error: NodeError,
    /// Node gives a child that could not start the number of the error as its exit code.
    exit_code: Option<i64>,
}

/// Node throws for most errors. For these it hands out a child, which then tells.
const TOLD_BY_THE_CHILD: [(&str, i64, i64); 5] = [
    ("ENOENT", -2, -4058),
    ("EACCES", -13, -4092),
    (
        "EAGAIN",
        if cfg!(target_os = "macos") { -35 } else { -11 },
        -4088,
    ),
    ("EMFILE", -24, -4066),
    ("ENFILE", -23, -4061),
];

fn failure(file: &str, code: &str) -> StartFailure {
    let told = TOLD_BY_THE_CHILD.iter().find(|(name, ..)| *name == code);
    StartFailure {
        error: NodeError {
            message: match told {
                Some(_) => format!("spawn {file} {code}"),
                None => format!("spawn {code}"),
            },
            code: Some(code.to_owned()),
        },
        exit_code: told.map(|(_, posix, windows)| if cfg!(windows) { *windows } else { *posix }),
    }
}

fn start_program(
    command: &str,
    args: &[String],
    options: &SpawnOptions,
) -> Result<tokio::process::Child, StartFailure> {
    let comspec = std::env::var("ComSpec").ok();
    let launch = launch::launch(
        command,
        args,
        options,
        Platform::current(),
        comspec.as_deref(),
    );
    let mut program = program(&launch, options)?;
    if let Some(cwd) = &options.cwd {
        program.current_dir(cwd);
    }
    let output = || match options.stdio {
        ChildStdio::Pipe => Stdio::piped(),
        ChildStdio::Ignore => Stdio::null(),
    };
    let stdin = match &options.stdin_file {
        Some(file) if options.stdio == ChildStdio::Pipe => File::open(file)
            .map_err(|error| StartFailure {
                error: file_error(&error, "open", file),
                exit_code: None,
            })?
            .into(),
        _ => output(),
    };
    program
        .stdin(stdin)
        .stdout(output())
        .stderr(output())
        .spawn()
        .map_err(|error| failure(&launch.file, code_of(&error)))
}

/// The error Node throws when a call such as `open` fails on a file.
pub(crate) fn file_error(error: &io::Error, call: &str, path: &str) -> NodeError {
    let code = code_of(error);
    NodeError {
        message: call_text(code, &format!("{call} '{path}'")),
        code: Some(code.to_owned()),
    }
}

/// The error of a failed call on files, in Node's words. `call` is the call with its paths.
pub(crate) fn named_call(error: io::Error, call: &str) -> io::Error {
    let text = call_text(code_of(&error), call);
    with_text(error, text)
}

/// The words Node has for a code, before the call and its paths.
pub(crate) fn call_text(code: &str, call: &str) -> String {
    format!("{code}: {}, {call}", describe(code))
}

/// Node's words for an error on a file.
fn describe(code: &str) -> &'static str {
    match code {
        "ENOENT" => "no such file or directory",
        "EEXIST" => "file already exists",
        "EXDEV" => "cross-device link not permitted",
        "EIO" => "i/o error",
        "EDQUOT" => "disk quota exceeded",
        "EACCES" => "permission denied",
        "EPERM" => "operation not permitted",
        "EISDIR" => "illegal operation on a directory",
        "EBUSY" => "resource busy or locked",
        "EMFILE" => "too many open files",
        "ENFILE" => "file table overflow",
        "ENOTDIR" => "not a directory",
        "ENOTEMPTY" => "directory not empty",
        "ENAMETOOLONG" => "name too long",
        "ELOOP" => "too many symbolic links encountered",
        "ETXTBSY" => "text file is busy",
        "ENOSPC" => "no space left on device",
        "EROFS" => "read-only file system",
        "ENOMEM" => "not enough memory",
        "EINVAL" => "invalid argument",
        _ => "unknown error",
    }
}

#[cfg(windows)]
fn program(launch: &launch::Launch<'_>, options: &SpawnOptions) -> Result<Command, StartFailure> {
    use super::windows;

    if launch::is_batch_file(&launch.file) && !launch.verbatim {
        return Err(failure(&launch.file, "EINVAL"));
    }
    let mut environment = launch::windows_environment(&options.env);
    let has = |environment: &[(&str, &str)], name: &str| {
        environment
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case(name))
    };
    let own: Vec<(&str, String)> = launch::REQUIRED_WINDOWS_VARIABLES
        .into_iter()
        .filter(|name| !has(&environment, name))
        .filter_map(|name| Some((name, std::env::var(name).ok()?)))
        .collect();
    environment.extend(own.iter().map(|(name, value)| (*name, value.as_str())));
    let path = environment
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("PATH"))
        .map_or("", |(_, value)| value);
    let here = std::env::current_dir().unwrap_or_default();
    let cwd = match &options.cwd {
        Some(cwd) => Platform::Windows.resolve_from(&*here.to_string_lossy(), &[cwd]),
        None => here.to_string_lossy().into_owned(),
    };
    let search_cwd = std::env::var_os("NoDefaultCurrentDirectoryInExePath").is_none();
    let file =
        launch::find_windows_program(&launch.file, &cwd, path, search_cwd, windows::is_program)
            .ok_or_else(|| failure(&launch.file, "ENOENT"))?;
    let mut program = Command::new(file);
    program.env_clear().envs(environment);
    for arg in &launch.args {
        if launch.verbatim {
            program.raw_arg(&**arg);
        } else {
            program.raw_arg(&*launch::quote_windows_argument(arg));
        }
    }
    program.creation_flags(windows::creation_flags(options.detached));
    Ok(program)
}

#[cfg(unix)]
#[expect(
    clippy::unnecessary_wraps,
    reason = "on Windows some programs are refused here"
)]
fn program(launch: &launch::Launch<'_>, options: &SpawnOptions) -> Result<Command, StartFailure> {
    let mut program = Command::new(&*launch.file);
    program
        .args(launch.args.iter().map(|arg| &**arg))
        .env_clear()
        .envs(&options.env);
    if options.detached {
        // SAFETY: `setsid` may be called between fork and exec, and touches no memory of this process.
        unsafe {
            program.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
    Ok(program)
}

/// Follows a child that started until its output has ended. On Windows one that is not detached ends with this
/// process, as with libuv.
fn run(
    mut child: tokio::process::Child,
    detached: bool,
    events: UnboundedSender<ChildEvent>,
) -> Arc<dyn ChildHandle> {
    #[cfg(windows)]
    if let Some(process) = child.raw_handle().filter(|_| !detached) {
        super::windows::end_with_this_process(process);
    }
    #[cfg(not(windows))]
    let _ = detached;
    let state = Arc::new(Mutex::new(Ending::default()));
    let pid = child.id();
    #[cfg(unix)]
    if let Some(pid) = pid {
        OwnChildren::note(pid);
    }
    // Nobody may be listening, here and below. The child is followed all the same.
    let _ = events.send(ChildEvent::Spawned);
    let stdin = child.stdin.take().map(|stdin| {
        let (chunks, waiting) = mpsc::unbounded_channel();
        tokio::spawn(feed(stdin, waiting, events.clone()));
        chunks
    });
    let stdout = tokio::spawn(read(
        child.stdout.take(),
        ChildEvent::Stdout,
        events.clone(),
    ));
    let stderr = tokio::spawn(read(
        child.stderr.take(),
        ChildEvent::Stderr,
        events.clone(),
    ));
    let ending = Arc::clone(&state);
    tokio::spawn(async move {
        let result = child.wait().await;
        let status = {
            let mut ending = lock(&ending);
            ending.is_over = true;
            ending.status = exit_status(result.ok(), ending.killed_by);
            ending.status.clone()
        };
        let _ = events.send(ChildEvent::Exit(status.clone()));
        // Neither task is ever cancelled, and neither can fail.
        let _ = tokio::join!(stdout, stderr);
        let _ = events.send(ChildEvent::Close(status));
    });
    Arc::new(RunningChild {
        pid,
        state,
        stdin: Mutex::new(stdin),
    })
}

async fn read(
    stream: Option<impl AsyncRead + Unpin>,
    event: fn(Vec<u8>) -> ChildEvent,
    events: UnboundedSender<ChildEvent>,
) {
    let Some(mut stream) = stream else {
        return;
    };
    let mut buffer = vec![0; 64 * 1024];
    while let Ok(count @ 1..) = stream.read(&mut buffer).await {
        let _ = events.send(event(buffer[..count].to_vec()));
    }
}

async fn feed(
    mut stdin: ChildStdin,
    mut chunks: UnboundedReceiver<Vec<u8>>,
    events: UnboundedSender<ChildEvent>,
) {
    while let Some(chunk) = chunks.recv().await {
        if let Err(error) = stdin.write_all(&chunk).await {
            let code = code_of(&error);
            let _ = events.send(ChildEvent::StdinFailed(NodeError {
                message: format!("write {code}"),
                code: Some(code.to_owned()),
            }));
            return;
        }
    }
}

#[derive(Default)]
struct Ending {
    status: ExitStatus,
    killed_by: Option<Signal>,
    is_over: bool,
}

struct RunningChild {
    pid: Option<u32>,
    state: Arc<Mutex<Ending>>,
    /// Gone once the input has ended.
    stdin: Mutex<Option<UnboundedSender<Vec<u8>>>>,
}

impl ChildHandle for RunningChild {
    fn pid(&self) -> Option<u32> {
        self.pid
    }

    fn exit_status(&self) -> ExitStatus {
        lock(&self.state).status.clone()
    }

    fn write_stdin(&self, chunk: &[u8]) {
        if let Some(stdin) = &*lock(&self.stdin) {
            // The child stopped reading, which it has told already.
            let _ = stdin.send(chunk.to_vec());
        }
    }

    fn end_stdin(&self) {
        lock(&self.stdin).take();
    }

    fn kill(&self, signal: Signal) -> bool {
        // Held over the signal: while the child is not over, its number is not given to another process.
        let mut state = lock(&self.state);
        let Some(pid) = self.pid.filter(|_| !state.is_over) else {
            return false;
        };
        let sent = send_signal(SignalTarget::Process(pid), Some(signal)).is_ok();
        if sent {
            state.killed_by = Some(signal);
        }
        sent
    }
}

/// Windows has no signals. A child that was ended says so by the signal it was sent, as in Node.
#[cfg(windows)]
fn exit_status(status: Option<std::process::ExitStatus>, killed_by: Option<Signal>) -> ExitStatus {
    match killed_by {
        Some(signal) => ExitStatus {
            code: None,
            signal: Some(signal.to_string()),
        },
        None => ExitStatus {
            code: status
                .and_then(|status| status.code())
                .map(|code| i64::from(code.cast_unsigned())),
            signal: None,
        },
    }
}

#[cfg(unix)]
fn exit_status(status: Option<std::process::ExitStatus>, _killed_by: Option<Signal>) -> ExitStatus {
    use std::os::unix::process::ExitStatusExt;

    let signal = status.and_then(|status| status.signal());
    ExitStatus {
        code: status.and_then(|status| status.code()).map(i64::from),
        signal: signal.map(|number| match number {
            libc::SIGHUP => "SIGHUP".to_owned(),
            libc::SIGINT => "SIGINT".to_owned(),
            libc::SIGQUIT => "SIGQUIT".to_owned(),
            libc::SIGILL => "SIGILL".to_owned(),
            libc::SIGTRAP => "SIGTRAP".to_owned(),
            libc::SIGABRT => "SIGABRT".to_owned(),
            libc::SIGBUS => "SIGBUS".to_owned(),
            libc::SIGFPE => "SIGFPE".to_owned(),
            libc::SIGKILL => "SIGKILL".to_owned(),
            libc::SIGUSR1 => "SIGUSR1".to_owned(),
            libc::SIGSEGV => "SIGSEGV".to_owned(),
            libc::SIGUSR2 => "SIGUSR2".to_owned(),
            libc::SIGPIPE => "SIGPIPE".to_owned(),
            libc::SIGALRM => "SIGALRM".to_owned(),
            libc::SIGTERM => "SIGTERM".to_owned(),
            libc::SIGXCPU => "SIGXCPU".to_owned(),
            libc::SIGXFSZ => "SIGXFSZ".to_owned(),
            libc::SIGVTALRM => "SIGVTALRM".to_owned(),
            libc::SIGPROF => "SIGPROF".to_owned(),
            libc::SIGIO => "SIGIO".to_owned(),
            libc::SIGSYS => "SIGSYS".to_owned(),
            other => format!("SIG{other}"),
        }),
    }
}

#[cfg(windows)]
fn send_signal(target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
    match target {
        SignalTarget::Process(pid) => super::windows::kill(pid, signal.is_some()),
        SignalTarget::Group(_) => Err(SignalError::NoSuchProcess),
    }
}

#[cfg(unix)]
fn send_signal(target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
    let Some(signal) = signal else {
        return ask_whether_it_runs(target);
    };
    let signal = match signal {
        Signal::Interrupt => ProcessSignal::Interrupt,
        Signal::Terminate => ProcessSignal::Terminate,
        Signal::Kill => ProcessSignal::Kill,
    };
    let sent = match target {
        SignalTarget::Process(pid) => Fence::here().signal(pid, signal, || true),
        SignalTarget::Group(leader) => Fence::here().signal_group(leader, signal),
    };
    sent.map_err(|why| match why {
        NotEnded::Gone => SignalError::NoSuchProcess,
        NotEnded::Outside | NotEnded::NoFence | NotEnded::Refused => SignalError::NotPermitted,
    })
}

/// Asks, and sends nothing.
#[cfg(unix)]
fn ask_whether_it_runs(target: SignalTarget) -> Result<(), SignalError> {
    let (pid, is_group) = match target {
        SignalTarget::Process(pid) => (pid, false),
        SignalTarget::Group(pid) => (pid, true),
    };
    // 0 and -1 stand for groups of processes nobody asked for.
    let pid = libc::pid_t::try_from(pid)
        .ok()
        .filter(|pid| *pid > 0 && !(is_group && *pid == 1))
        .ok_or(SignalError::NoSuchProcess)?;
    // SAFETY: `kill` takes two numbers and touches no memory. Signal 0 only asks.
    if unsafe { libc::kill(if is_group { -pid } else { pid }, 0) } == 0 {
        Ok(())
    } else if io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) {
        Err(SignalError::NotPermitted)
    } else {
        Err(SignalError::NoSuchProcess)
    }
}

/// `uv_translate_sys_error` for what starting a program or writing to it can end in.
#[cfg(windows)]
pub(crate) fn code_of(error: &io::Error) -> &'static str {
    match system_error(error).raw_os_error() {
        Some(2 | 3 | 15 | 123 | 126 | 161 | 203 | 267) => "ENOENT",
        Some(1) => "EISDIR",
        Some(4) => "EMFILE",
        Some(17) => "EXDEV",
        Some(80 | 183) => "EEXIST",
        Some(5 | 1314) => "EPERM",
        Some(740 | 998 | 1920) => "EACCES",
        Some(8 | 14 | 1450) => "ENOMEM",
        Some(19) => "EROFS",
        Some(39 | 112) => "ENOSPC",
        Some(32 | 33 | 231) => "EBUSY",
        Some(87) => "EINVAL",
        Some(109) => "EPIPE",
        Some(232) => "EPIPE",
        Some(145) => "ENOTEMPTY",
        Some(206) => "ENAMETOOLONG",
        Some(1921) => "ELOOP",
        _ => "UNKNOWN",
    }
}

#[cfg(unix)]
pub(crate) fn code_of(error: &io::Error) -> &'static str {
    match system_error(error).raw_os_error() {
        Some(libc::ENOENT) => "ENOENT",
        Some(libc::EACCES) => "EACCES",
        Some(libc::EAGAIN) => "EAGAIN",
        Some(libc::EMFILE) => "EMFILE",
        Some(libc::ENFILE) => "ENFILE",
        Some(libc::EPERM) => "EPERM",
        Some(libc::E2BIG) => "E2BIG",
        Some(libc::ENOEXEC) => "ENOEXEC",
        Some(libc::ENOTDIR) => "ENOTDIR",
        Some(libc::ENOTEMPTY) => "ENOTEMPTY",
        Some(libc::EISDIR) => "EISDIR",
        Some(libc::EEXIST) => "EEXIST",
        Some(libc::EBUSY) => "EBUSY",
        Some(libc::EXDEV) => "EXDEV",
        Some(libc::EIO) => "EIO",
        Some(libc::EDQUOT) => "EDQUOT",
        Some(libc::ENOMEM) => "ENOMEM",
        Some(libc::EPIPE) => "EPIPE",
        Some(libc::EINVAL) => "EINVAL",
        Some(libc::ENAMETOOLONG) => "ENAMETOOLONG",
        Some(libc::ELOOP) => "ELOOP",
        Some(libc::ETXTBSY) => "ETXTBSY",
        Some(libc::ENOSPC) => "ENOSPC",
        Some(libc::EROFS) => "EROFS",
        _ => "UNKNOWN",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::child_env::child_process_env;

    async fn all(mut child: Child) -> Vec<ChildEvent> {
        let mut events = Vec::new();
        while let Some(event) = child.events.recv().await {
            let is_last = matches!(event, ChildEvent::Close(_));
            events.push(event);
            if is_last {
                break;
            }
        }
        events
    }

    fn output(events: &[ChildEvent]) -> String {
        let bytes: Vec<u8> = events
            .iter()
            .filter_map(|event| match event {
                ChildEvent::Stdout(chunk) => Some(chunk.as_slice()),
                _ => None,
            })
            .flatten()
            .copied()
            .collect();
        String::from_utf8(bytes).unwrap()
    }

    fn exited(code: i64) -> ExitStatus {
        ExitStatus {
            code: Some(code),
            signal: None,
        }
    }

    // runs-here: Node prints its own arguments and one variable, reads its input and ends by itself.
    #[tokio::test]
    async fn hands_over_arguments_environment_input_and_exit_code() {
        let script = "process.stdin.on('data', (text) => process.stdout.write(JSON.stringify([process.argv.slice(1), process.env.PORT_TEST, String(text)]))).on('end', () => process.exit(7))";
        let odd = [
            "",
            "a b",
            r#"say "hi""#,
            r"C:\folder\",
            r"C:\with space\",
            r#"\\"x"#,
            "é😀",
            "%PATH%",
            "^&|",
        ];
        let args: Vec<String> = ["-e", script, "--"]
            .iter()
            .chain(&odd)
            .map(|arg| (*arg).to_owned())
            .collect();
        let options = SpawnOptions {
            env: child_process_env([("PORT_TEST", Some("välue"))]),
            ..SpawnOptions::default()
        };
        let child = SystemProcesses.spawn("node", &args, &options);
        assert!(child.handle.pid().is_some());
        assert_eq!(child.handle.exit_status(), ExitStatus::default());
        child.handle.write_stdin("ín".as_bytes());
        child.handle.end_stdin();
        let handle = Arc::clone(&child.handle);
        let events = all(child).await;
        assert_eq!(events[0], ChildEvent::Spawned);
        assert_eq!(events[events.len() - 1], ChildEvent::Close(exited(7)));
        assert!(events.contains(&ChildEvent::Exit(exited(7))));
        assert_eq!(
            output(&events),
            serde_json::json!([odd, "välue", "ín"]).to_string()
        );
        assert_eq!(handle.exit_status(), exited(7));
        assert!(!handle.kill(Signal::Kill));
    }

    // runs-here: The shell prints one word and ends by itself.
    #[tokio::test]
    async fn runs_a_line_of_the_shell() {
        let options = SpawnOptions {
            shell: true,
            ..SpawnOptions::default()
        };
        let events = all(SystemProcesses.spawn("echo one&& exit 3", &[], &options)).await;
        assert_eq!(output(&events).trim_end(), "one");
        assert_eq!(events[events.len() - 1], ChildEvent::Close(exited(3)));
    }

    // runs-here: No program has these names, so nothing starts.
    #[tokio::test]
    async fn tells_of_a_program_that_is_not_there_as_node() {
        let options = SpawnOptions::default();
        let child = SystemProcesses.spawn("no-such-program-here", &[], &options);
        assert_eq!(child.handle.pid(), None);
        let number = if cfg!(windows) { -4058 } else { -2 };
        assert_eq!(
            all(child).await,
            [
                ChildEvent::Failed(NodeError {
                    message: "spawn no-such-program-here ENOENT".to_owned(),
                    code: Some("ENOENT".to_owned()),
                }),
                ChildEvent::Close(exited(number)),
            ]
        );
        if cfg!(windows) {
            let events =
                all(SystemProcesses.spawn("no-such-program-here.cmd", &[], &options)).await;
            let refused = NodeError {
                message: "spawn EINVAL".to_owned(),
                code: Some("EINVAL".to_owned()),
            };
            assert_eq!(
                events,
                [
                    ChildEvent::Failed(refused),
                    ChildEvent::Close(ExitStatus::default())
                ]
            );
        }
    }

    // runs-here: It starts nothing.
    #[test]
    fn tells_of_a_file_as_node() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("none").join("a.md");
        let error = std::fs::write(&path, "").unwrap_err();
        let path = path.to_str().unwrap();
        assert_eq!(
            file_error(&error, "open", path).message,
            format!("ENOENT: no such file or directory, open '{path}'")
        );
    }

    // runs-here: It is refused, and nothing starts.
    #[tokio::test]
    async fn starts_no_taskkill() {
        for (command, shell) in [
            ("taskkill", false),
            (r"C:\Windows\System32\TASKKILL.exe", false),
            ("taskkill /pid 1", true),
            (r#""C:\Windows\System32\taskkill.exe" /pid 1"#, true),
        ] {
            let options = SpawnOptions {
                shell,
                ..SpawnOptions::default()
            };
            let child = SystemProcesses.spawn(command, &[], &options);
            assert_eq!(child.handle.pid(), None);
            assert!(matches!(all(child).await[0], ChildEvent::Failed(_)));
        }
    }

    // runs-here: No process has the first number. The second is this test itself, which no fence lets it end.
    #[tokio::test]
    async fn says_as_taskkill_that_a_process_is_not_there_or_may_not_be_ended() {
        let gone = if cfg!(windows) { 128 } else { 1 };
        for (pid, code) in [(0x7FFF_FFF0, gone), (std::process::id(), 1)] {
            let told = all(SystemProcesses.end_tree(pid)).await;
            assert_eq!(
                told,
                [
                    ChildEvent::Exit(exited(code)),
                    ChildEvent::Close(exited(code))
                ],
                "{pid}"
            );
        }
    }

    // runs-here: It asks whether this test's own process is there, and sends nothing.
    #[test]
    fn sees_a_process_that_is_there() {
        let own = SignalTarget::Process(std::process::id());
        assert_eq!(SystemProcesses.signal(own, None), Ok(()));
        assert_eq!(
            SystemProcesses.signal(SignalTarget::Process(0x7FFF_FFF0), None),
            Err(SignalError::NoSuchProcess)
        );
    }

    #[tokio::test]
    #[ignore = "needs the VM"]
    async fn ends_a_child_and_names_the_signal() {
        let args = ["-e", "setInterval(() => {}, 1000)"].map(str::to_owned);
        let child = SystemProcesses.spawn("node", &args, &SpawnOptions::default());
        assert!(child.handle.kill(Signal::Terminate));
        let killed = ExitStatus {
            code: None,
            signal: Some("SIGTERM".to_owned()),
        };
        assert_eq!(all(child).await.last(), Some(&ChildEvent::Close(killed)));
    }

    // runs-here: Node copies the file it was given and ends by itself. The other file is not there, so nothing starts.
    #[tokio::test]
    async fn reads_a_file_as_its_input_and_tells_of_one_that_is_not_there() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder
            .path()
            .join("prompt.md")
            .to_string_lossy()
            .into_owned();
        std::fs::write(&file, "from a file").unwrap();
        let args = ["-e", "process.stdin.pipe(process.stdout)"].map(str::to_owned);
        let options = SpawnOptions {
            env: child_process_env([]),
            stdin_file: Some(file.clone()),
            ..SpawnOptions::default()
        };
        let events = all(SystemProcesses.spawn("node", &args, &options)).await;
        assert_eq!(output(&events), "from a file");

        std::fs::remove_file(&file).unwrap();
        let child = SystemProcesses.spawn("node", &args, &options);
        assert_eq!(child.handle.pid(), None);
        let missing = NodeError {
            message: format!("ENOENT: no such file or directory, open '{file}'"),
            code: Some("ENOENT".to_owned()),
        };
        assert_eq!(all(child).await[0], ChildEvent::Failed(missing));
    }

    // The numbers and names are those of libuv, which Node hands on.
    // runs-here: It starts nothing.
    #[cfg(windows)]
    #[test]
    fn names_an_error_of_windows_as_node() {
        for (number, code) in [
            (1, "EISDIR"),
            (17, "EXDEV"),
            (80, "EEXIST"),
            (183, "EEXIST"),
            (2, "ENOENT"),
            (267, "ENOENT"),
            (4, "EMFILE"),
            (5, "EPERM"),
            (1314, "EPERM"),
            (740, "EACCES"),
            (998, "EACCES"),
            (1920, "EACCES"),
            (145, "ENOTEMPTY"),
            (1921, "ELOOP"),
            (8, "ENOMEM"),
            (14, "ENOMEM"),
            (19, "EROFS"),
            (39, "ENOSPC"),
            (112, "ENOSPC"),
            (32, "EBUSY"),
            (231, "EBUSY"),
            (87, "EINVAL"),
            (109, "EPIPE"),
            (232, "EPIPE"),
            (206, "ENAMETOOLONG"),
            (999_999, "UNKNOWN"),
        ] {
            let error = io::Error::from_raw_os_error(number);
            assert_eq!(code_of(&error), code, "{number}");
            // The disk words its errors, and whoever asks for the code gets the same one.
            let worded = with_text(error, "w".to_owned());
            assert_eq!(code_of(&worded), code, "{number}");
        }
    }

    // runs-here: It starts nothing.
    #[cfg(unix)]
    #[test]
    fn names_an_error_of_the_system_as_node() {
        for (number, code) in [
            (libc::ENOENT, "ENOENT"),
            (libc::EACCES, "EACCES"),
            (libc::EAGAIN, "EAGAIN"),
            (libc::EMFILE, "EMFILE"),
            (libc::ENFILE, "ENFILE"),
            (libc::EPERM, "EPERM"),
            (libc::E2BIG, "E2BIG"),
            (libc::ENOEXEC, "ENOEXEC"),
            (libc::ENOTDIR, "ENOTDIR"),
            (libc::ENOTEMPTY, "ENOTEMPTY"),
            (libc::EISDIR, "EISDIR"),
            (libc::ENOMEM, "ENOMEM"),
            (libc::EPIPE, "EPIPE"),
            (libc::EINVAL, "EINVAL"),
            (libc::ENAMETOOLONG, "ENAMETOOLONG"),
            (libc::ELOOP, "ELOOP"),
            (libc::ETXTBSY, "ETXTBSY"),
            (libc::ENOSPC, "ENOSPC"),
            (libc::EROFS, "EROFS"),
            (libc::EEXIST, "EEXIST"),
            (libc::EBUSY, "EBUSY"),
            (libc::EXDEV, "EXDEV"),
            (libc::EIO, "EIO"),
            (libc::EDQUOT, "EDQUOT"),
            (0, "UNKNOWN"),
        ] {
            let error = io::Error::from_raw_os_error(number);
            assert_eq!(code_of(&error), code, "{number}");
            // The disk words its errors, and whoever asks for the code gets the same one.
            let worded = with_text(error, "w".to_owned());
            assert_eq!(code_of(&worded), code, "{number}");
        }
    }

    // runs-here: It starts nothing.
    #[cfg(windows)]
    #[test]
    fn names_the_signal_a_child_was_ended_with_or_else_its_code_without_a_sign() {
        use std::os::windows::process::ExitStatusExt;

        let crashed = std::process::ExitStatus::from_raw(0xC000_0005);
        assert_eq!(exit_status(Some(crashed), None), exited(3_221_225_477));
        let ended = ExitStatus {
            code: None,
            signal: Some("SIGKILL".to_owned()),
        };
        assert_eq!(exit_status(Some(crashed), Some(Signal::Kill)), ended);
        // A group is a thing of Unix.
        assert_eq!(
            SystemProcesses.signal(SignalTarget::Group(0x7FFF_FFF0), None),
            Err(SignalError::NoSuchProcess)
        );
    }

    // runs-here: It starts nothing.
    #[cfg(unix)]
    #[test]
    fn names_the_signal_that_ended_a_child() {
        use std::os::unix::process::ExitStatusExt;

        for (number, name) in [
            (libc::SIGHUP, "SIGHUP"),
            (libc::SIGINT, "SIGINT"),
            (libc::SIGQUIT, "SIGQUIT"),
            (libc::SIGILL, "SIGILL"),
            (libc::SIGTRAP, "SIGTRAP"),
            (libc::SIGABRT, "SIGABRT"),
            (libc::SIGBUS, "SIGBUS"),
            (libc::SIGFPE, "SIGFPE"),
            (libc::SIGKILL, "SIGKILL"),
            (libc::SIGUSR1, "SIGUSR1"),
            (libc::SIGSEGV, "SIGSEGV"),
            (libc::SIGUSR2, "SIGUSR2"),
            (libc::SIGPIPE, "SIGPIPE"),
            (libc::SIGALRM, "SIGALRM"),
            (libc::SIGTERM, "SIGTERM"),
            (libc::SIGXCPU, "SIGXCPU"),
            (libc::SIGXFSZ, "SIGXFSZ"),
            (libc::SIGVTALRM, "SIGVTALRM"),
            (libc::SIGPROF, "SIGPROF"),
            (libc::SIGIO, "SIGIO"),
            (libc::SIGSYS, "SIGSYS"),
            (40, "SIG40"),
        ] {
            let ended = std::process::ExitStatus::from_raw(number);
            let status = exit_status(Some(ended), None);
            assert_eq!(status.signal.as_deref(), Some(name));
            assert_eq!(status.code, None);
        }
        let ran = std::process::ExitStatus::from_raw(3 << 8);
        assert_eq!(exit_status(Some(ran), None), exited(3));
    }

    // runs-here: It asks, and sends nothing.
    #[cfg(unix)]
    #[test]
    fn says_of_a_process_of_somebody_else_that_it_may_not_be_signalled() {
        // SAFETY: The call takes nothing and cannot fail.
        let own = unsafe { libc::getuid() };
        // In a container the first process may be of the same user. macOS has no such file, and there it is of root.
        let about = std::fs::read_to_string("/proc/1/status").unwrap_or_default();
        let owner = about
            .lines()
            .find_map(|line| line.strip_prefix("Uid:"))
            .and_then(|users| users.split_whitespace().next()?.parse().ok())
            .unwrap_or(0);
        let expected = if own == 0 || own == owner {
            Ok(())
        } else {
            Err(SignalError::NotPermitted)
        };
        assert_eq!(
            SystemProcesses.signal(SignalTarget::Process(1), None),
            expected
        );
        assert_eq!(
            SystemProcesses.signal(SignalTarget::Group(0x7FFF_FFF0), None),
            Err(SignalError::NoSuchProcess)
        );
    }

    // runs-here: `cat` prints one line about itself and ends.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_detached_child_leads_a_session_of_its_own() {
        let options = SpawnOptions {
            env: child_process_env([]),
            detached: true,
            ..SpawnOptions::default()
        };
        let args = ["/proc/self/stat".to_owned()];
        let events = all(SystemProcesses.spawn("cat", &args, &options)).await;
        let line = output(&events);
        // The number, the name in brackets, the state, the parent, the group and the session.
        let number = line.split(' ').next().unwrap();
        let session = line.rsplit(')').next().unwrap().split_whitespace().nth(3);
        assert_eq!(session, Some(number));
    }

    // runs-here: It is this test's own number, and nothing is done to it.
    #[cfg(not(windows))]
    #[test]
    fn says_nothing_of_the_memory_of_a_process_elsewhere_than_on_windows() {
        use crate::utility_process::commit_ceiling::ProcessMemory;

        assert_eq!(SystemProcesses.private_kilobytes(std::process::id()), None);
    }

    #[cfg(unix)]
    #[tokio::test]
    #[ignore = "needs the VM"]
    async fn interrupts_a_child_of_its_own() {
        let args = ["-e", "setInterval(() => {}, 1000)"].map(str::to_owned);
        let child = SystemProcesses.spawn("node", &args, &SpawnOptions::default());
        let pid = child.handle.pid().unwrap();
        let interrupted =
            SystemProcesses.signal(SignalTarget::Process(pid), Some(Signal::Interrupt));
        assert_eq!(interrupted, Ok(()));
        let ended = ExitStatus {
            code: None,
            signal: Some("SIGINT".to_owned()),
        };
        assert_eq!(all(child).await.last(), Some(&ChildEvent::Close(ended)));
    }
}
