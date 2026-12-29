//! Terminals on macOS and Linux: `forkpty`, with the settings node-pty gives a terminal. macOS has `spawned` for it.
//!
//! The terminal is read and written on the thread that starts it, without waiting. So it is let go of the
//! moment nobody reads it any more, which is what tells a program that still has it open. A thread waits for
//! the program to end.

#[cfg(target_os = "macos")]
pub mod spawned;

use std::ffi::{CString, c_char, c_int};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::thread;

use kangentic_agent_common::shared::child_env::Environment;
use kangentic_remote_link::error::RemoteError;
use kangentic_run_guard::{Fence, OwnChildren, ProcessSignal};
use tokio::io::unix::AsyncFd;
use tokio::sync::{mpsc, oneshot};

use super::exec_path::exec_candidates;
use super::{READ_BYTES, READS_AHEAD, check_size, cut_size, size_or_default};
use crate::core::terminal::{
    StartFailure, StartedTerminal, Terminal, TerminalExit, TerminalFeed, TerminalStart,
};
use crate::protocol::RawArguments;

/// Everything the new process needs, made before the `fork`: nothing may be allocated after it.
struct Program {
    folder: CString,
    /// The files to try, each with a list of arguments for the case that it is a script without a first line
    /// that names its shell.
    candidates: Vec<(CString, Vec<*const c_char>)>,
    args: Vec<*const c_char>,
    env: Vec<*const c_char>,
    /// No descriptor of this process has this number or a higher one.
    descriptors: RawFd,
    /// What the pointers point to.
    _texts: Vec<CString>,
}

/// As C reads it: up to the first zero.
fn c_text(text: &str) -> CString {
    let bytes = text.split('\0').next().unwrap_or_default();
    CString::new(bytes).unwrap_or_default()
}

/// The pointers to `texts`, with a zero at the end. They hold as long as the texts do.
fn pointers(texts: &[CString]) -> Vec<*const c_char> {
    let texts = texts.iter().map(|text| text.as_ptr());
    texts.chain([std::ptr::null()]).collect()
}

impl Program {
    fn new(file: &str, args: &[String], folder: &str, env: &Environment) -> Self {
        let arg_texts: Vec<CString> = [file]
            .into_iter()
            .chain(args.iter().map(String::as_str))
            .map(c_text)
            .collect();
        let env_texts: Vec<CString> = env
            .iter()
            .map(|(name, value)| c_text(&format!("{name}={value}")))
            .collect();
        let shell = c_text("/bin/sh");
        let arg_list = pointers(&arg_texts);
        let candidates = exec_candidates(file, env)
            .iter()
            .map(|path| {
                let path = c_text(path);
                let mut as_script = vec![shell.as_ptr(), path.as_ptr()];
                as_script.extend(&arg_list[1..]);
                (path, as_script)
            })
            .collect();
        Self {
            folder: c_text(folder),
            candidates,
            args: arg_list,
            env: pointers(&env_texts),
            descriptors: descriptor_limit(),
            _texts: arg_texts
                .into_iter()
                .chain(env_texts)
                .chain([shell])
                .collect(),
        }
    }

    /// Becomes the program, or ends with 1.
    ///
    /// # Safety
    /// Only in a process that `fork` just made.
    unsafe fn run(&self, signals: &libc::sigset_t) -> ! {
        // SAFETY: the caller promises a new process with only this thread, so its signals, descriptors, folder and
        // `errno` are used by nobody else. Only calls that are safe after a `fork` are made, and nothing is
        // allocated. Every pointer is to a text or list that `self` holds, and each list ends with a zero.
        unsafe {
            // A program would inherit an ignored signal, and this process ignores SIGPIPE.
            for signal in 1..=LAST_SIGNAL {
                libc::signal(signal, libc::SIG_DFL);
            }
            libc::pthread_sigmask(libc::SIG_SETMASK, signals, std::ptr::null_mut());
            if libc::chdir(self.folder.as_ptr()) == -1 {
                fail(c"chdir(2) failed.");
            }
            close_inherited_when_it_runs(self.descriptors);
            let mut was_denied = false;
            for (path, as_script) in &self.candidates {
                libc::execve(path.as_ptr(), self.args.as_ptr(), self.env.as_ptr());
                let mut error = errno();
                if error == libc::ENOEXEC {
                    libc::execve(as_script[0], as_script.as_ptr(), self.env.as_ptr());
                    error = errno();
                }
                if error == libc::EACCES {
                    was_denied = true;
                } else if !SKIPPED.contains(&error) {
                    // It is the one that is told, also when an earlier file was denied.
                    fail(c"execvp(3) failed.");
                }
            }
            if was_denied {
                set_errno(libc::EACCES);
            }
            fail(c"execvp(3) failed.")
        }
    }
}

/// The errors after which `execvp` tries the next folder, beside `EACCES`.
const SKIPPED: &[c_int] = if cfg!(target_os = "macos") {
    &[libc::ENOENT, libc::ENOTDIR, libc::ELOOP, libc::ENAMETOOLONG]
} else {
    &[
        libc::ENOENT,
        libc::ENOTDIR,
        libc::ESTALE,
        libc::ENODEV,
        libc::ETIMEDOUT,
    ]
};

const LAST_SIGNAL: c_int = if cfg!(target_os = "macos") { 31 } else { 64 };

/// The place of `errno` of this thread.
fn errno_place() -> *mut c_int {
    #[cfg(target_os = "macos")]
    // SAFETY: it takes nothing, and the place is this thread's own.
    let place = unsafe { libc::__error() };
    #[cfg(not(target_os = "macos"))]
    // SAFETY: as above.
    let place = unsafe { libc::__errno_location() };
    place
}

fn errno() -> c_int {
    // SAFETY: the place is always there.
    unsafe { *errno_place() }
}

fn set_errno(error: c_int) {
    // SAFETY: the place is always there, and only this thread uses it.
    unsafe { *errno_place() = error };
}

/// Ends a process that could not become a program. On Linux it says why, on the terminal. On macOS node-pty has
/// a helper that says nothing.
///
/// # Safety
/// Only in a process that `fork` just made.
unsafe fn fail(what: &'static std::ffi::CStr) -> ! {
    // SAFETY: the text ends with a zero, and the caller promises a process that may end like this.
    unsafe {
        if cfg!(target_os = "linux") {
            libc::perror(what.as_ptr());
        }
        libc::_exit(1)
    }
}

/// How far to look for open descriptors. It is asked before the `fork`.
fn descriptor_limit() -> RawFd {
    // SAFETY: it takes a number and gives one.
    limit_of(unsafe { libc::sysconf(libc::_SC_OPEN_MAX) })
}

/// `answer` is -1 when there is no limit.
fn limit_of(answer: libc::c_long) -> RawFd {
    const MOST: libc::c_long = 65_536;
    let limit = if answer < 0 {
        MOST
    } else {
        answer.clamp(16, MOST)
    };
    RawFd::try_from(limit).unwrap_or(RawFd::MAX)
}

/// `pty_close_inherited_fds()`: leaves the program only its terminal. On macOS node-pty's `posix_spawn` does this.
///
/// # Safety
/// Only in a process that `fork` just made. Its program gets no descriptor but the first three.
unsafe fn close_inherited_when_it_runs(limit: RawFd) {
    // SAFETY: these calls take numbers and only mark descriptors, which the caller promises nobody needs.
    unsafe {
        #[cfg(target_os = "linux")]
        if libc::syscall(
            libc::SYS_close_range,
            3,
            libc::c_uint::MAX,
            libc::CLOSE_RANGE_CLOEXEC,
        ) == 0
        {
            return;
        }
        close_each_on_exec(3..limit);
    }
}

/// An open one can come after many that are closed, so all are asked.
///
/// # Safety
/// The program that starts next must need none of them.
unsafe fn close_each_on_exec(descriptors: std::ops::Range<RawFd>) {
    for descriptor in descriptors {
        // Most of these numbers are no open file, and need no mark.
        // SAFETY: the caller promises it.
        unsafe { close_on_exec(descriptor) }.ok();
    }
}

/// # Safety
/// The program that starts next must not need the descriptor.
unsafe fn close_on_exec(descriptor: RawFd) -> Result<(), ()> {
    // SAFETY: it takes numbers, and one that is no open descriptor is an error.
    let answer = unsafe { libc::fcntl(descriptor, libc::F_SETFD, libc::FD_CLOEXEC) };
    if answer == -1 { Err(()) } else { Ok(()) }
}

/// The settings of a new terminal.
fn settings() -> libc::termios {
    // SAFETY: it holds only numbers, for which zero is a value.
    let mut settings: libc::termios = unsafe { std::mem::zeroed() };
    settings.c_iflag =
        libc::ICRNL | libc::IXON | libc::IXANY | libc::IMAXBEL | libc::BRKINT | libc::IUTF8;
    settings.c_oflag = libc::OPOST | libc::ONLCR;
    settings.c_cflag = libc::CREAD | libc::CS8 | libc::HUPCL;
    settings.c_lflag = libc::ICANON
        | libc::ISIG
        | libc::IEXTEN
        | libc::ECHO
        | libc::ECHOE
        | libc::ECHOK
        | libc::ECHOKE
        | libc::ECHOCTL;
    let keys = [
        (libc::VEOF, 4),
        (libc::VEOL, 0xff),
        (libc::VEOL2, 0xff),
        (libc::VERASE, 0x7f),
        (libc::VWERASE, 23),
        (libc::VKILL, 21),
        (libc::VREPRINT, 18),
        (libc::VINTR, 3),
        (libc::VQUIT, 0x1c),
        (libc::VSUSP, 26),
        (libc::VSTART, 17),
        (libc::VSTOP, 19),
        (libc::VLNEXT, 22),
        (libc::VDISCARD, 15),
        (libc::VMIN, 1),
        (libc::VTIME, 0),
    ];
    for (key, value) in keys {
        settings.c_cc[key] = value;
    }
    #[cfg(target_os = "macos")]
    {
        settings.c_cc[libc::VDSUSP] = 25;
        settings.c_cc[libc::VSTATUS] = 20;
    }
    // SAFETY: both calls only change `settings`.
    unsafe {
        libc::cfsetispeed(&raw mut settings, libc::B38400);
        libc::cfsetospeed(&raw mut settings, libc::B38400);
    }
    settings
}

fn window_size(columns: u32, rows: u32) -> libc::winsize {
    libc::winsize {
        ws_col: cut_size(columns),
        ws_row: cut_size(rows),
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

/// Starts the program in a terminal of its own. Gives its pid and the end of the terminal that is ours.
fn fork_into_terminal(
    program: &Program,
    columns: u32,
    rows: u32,
) -> io::Result<(libc::pid_t, File)> {
    let mut settings = settings();
    let mut size = window_size(columns, rows);
    let mut terminal = -1;
    // SAFETY: every pointer is to a value that lives through its call, and zeros are a value of a `sigset_t`. The
    // new process has only this thread. It goes into `run` at once, which never comes back. All signals wait
    // meanwhile, so no handler of this process runs there.
    let pid = unsafe {
        let mut all: libc::sigset_t = std::mem::zeroed();
        let mut old: libc::sigset_t = std::mem::zeroed();
        let mut none: libc::sigset_t = std::mem::zeroed();
        libc::sigfillset(&raw mut all);
        libc::sigemptyset(&raw mut none);
        libc::pthread_sigmask(libc::SIG_SETMASK, &raw const all, &raw mut old);
        let pid = libc::forkpty(
            &raw mut terminal,
            std::ptr::null_mut(),
            &raw mut settings,
            &raw mut size,
        );
        if pid == 0 {
            // As node-pty has it: on macOS the program holds no signal back, elsewhere those this thread does.
            program.run(if cfg!(target_os = "macos") {
                &none
            } else {
                &old
            });
        }
        let error = errno();
        libc::pthread_sigmask(libc::SIG_SETMASK, &raw const old, std::ptr::null_mut());
        set_errno(error);
        pid
    };
    if pid == -1 {
        return Err(io::Error::other("forkpty(3) failed."));
    }
    // SAFETY: `forkpty` opened it for this process, and nothing else has it. Marking it changes nothing here.
    let terminal = unsafe {
        // Without the mark a program that starts later may get this end too.
        close_on_exec(terminal).ok();
        OwnedFd::from_raw_fd(terminal)
    };
    Ok((pid, File::from(terminal)))
}

fn set_nonblocking(terminal: &File) -> io::Result<()> {
    let descriptor = terminal.as_raw_fd();
    // SAFETY: the descriptor is open, and both calls take and give numbers.
    let is_refused = unsafe {
        let flags = libc::fcntl(descriptor, libc::F_GETFL);
        flags == -1 || libc::fcntl(descriptor, libc::F_SETFL, flags | libc::O_NONBLOCK) == -1
    };
    if is_refused {
        return Err(io::Error::other("Could not set master fd to nonblocking."));
    }
    Ok(())
}

/// Waits for the program, and says how it ended.
fn wait_for(pid: libc::pid_t) -> TerminalExit {
    let mut status = 0;
    // SAFETY: `status` lives through the call that fills it.
    while unsafe { libc::waitpid(pid, &raw mut status, 0) } == -1 && errno() == libc::EINTR {}
    TerminalExit {
        code: if libc::WIFEXITED(status) {
            libc::WEXITSTATUS(status).into()
        } else {
            0
        },
        signal: Some(if libc::WIFSIGNALED(status) {
            libc::WTERMSIG(status).into()
        } else {
            0
        }),
    }
}

type Shared = Arc<AsyncFd<File>>;

/// Reads until the terminal has no program any more, or nobody takes what is read.
async fn read_output(
    terminal: Shared,
    output: mpsc::Sender<Vec<u8>>,
    _is_over: oneshot::Sender<()>,
) {
    let mut buffer = vec![0; READ_BYTES];
    loop {
        // Not read before there is room, so the program is held up instead.
        let Ok(room) = output.reserve().await else {
            return;
        };
        let read = tokio::select! {
            read = terminal.async_io(tokio::io::Interest::READABLE, |mut terminal| terminal.read(&mut buffer)) => read,
            () = output.closed() => return,
        };
        // Linux says EIO once the last program has let go of the terminal.
        match read {
            Ok(length @ 1..) => room.send(buffer[..length].to_vec()),
            _ => return,
        }
    }
}

/// Writes in order until the terminal is let go of.
async fn write_input(
    terminal: Shared,
    mut input: mpsc::UnboundedReceiver<String>,
    mut is_over: oneshot::Receiver<()>,
) {
    loop {
        let next = tokio::select! {
            next = input.recv() => next,
            _ = &mut is_over => return,
        };
        let Some(text) = next else {
            return;
        };
        let mut rest = text.as_bytes();
        while !rest.is_empty() {
            let written = tokio::select! {
                written = terminal.async_io(tokio::io::Interest::WRITABLE, |mut terminal| terminal.write(rest)) => written,
                _ = &mut is_over => return,
            };
            match written {
                Ok(length) => rest = &rest[length..],
                Err(error) => {
                    tracing::error!("Unhandled pty write error {error}");
                    // node-pty forgets all that waits, and goes on with what comes later.
                    while input.try_recv().is_ok() {}
                    break;
                }
            }
        }
    }
}

struct PosixTerminal {
    pid: libc::pid_t,
    has_exited: Arc<AtomicBool>,
    /// Gone once nobody reads it any more.
    terminal: Weak<AsyncFd<File>>,
    input: mpsc::UnboundedSender<String>,
}

impl Terminal for PosixTerminal {
    fn pid(&self) -> u32 {
        self.pid.cast_unsigned()
    }

    fn write(&self, data: &str) -> io::Result<()> {
        let sent = self.input.send(data.to_owned());
        sent.map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    fn is_open(&self) -> bool {
        !self.input.is_closed()
    }

    fn resize(&self, columns: u32, rows: u32) -> io::Result<()> {
        check_size(columns, rows)?;
        let size = window_size(columns, rows);
        let terminal = self.terminal.upgrade();
        let descriptor = terminal
            .as_ref()
            .map_or(-1, |terminal| terminal.as_raw_fd());
        // SAFETY: `size` lives through the call, and a descriptor that is not open is an error.
        if unsafe { libc::ioctl(descriptor, libc::TIOCSWINSZ, &raw const size) } != -1 {
            return Ok(());
        }
        Err(resize_error(errno()))
    }

    fn kill(&self) -> Result<(), RemoteError> {
        if !self.has_exited.load(Ordering::SeqCst) {
            // It fails for a program that has ended meanwhile, and its exit is told on its own.
            Fence::here()
                .signal(self.pid(), ProcessSignal::HangUp, || true)
                .ok();
        }
        Ok(())
    }

    /// Nothing is left open here: the terminal goes when its last output is read.
    fn release(&self) {}
}

/// The errors that node-pty names.
fn resize_error(error: c_int) -> io::Error {
    let name = match error {
        libc::EBADF => ", EBADF",
        libc::EFAULT => ", EFAULT",
        libc::EINVAL => ", EINVAL",
        libc::ENOTTY => ", ENOTTY",
        _ => "",
    };
    io::Error::other(format!("ioctl(2) failed{name}"))
}

fn refused(message: impl Into<String>) -> StartFailure {
    StartFailure::Refused(RemoteError::new(message))
}

/// `new UnixTerminal(file, args, options)`
pub fn start_terminal(start: &TerminalStart<'_>) -> Result<StartedTerminal, StartFailure> {
    let RawArguments::List(args) = start.args else {
        return Err(refused("args as a string is not supported on unix."));
    };
    let mut env = start.env.clone();
    // `opt.cwd || process.cwd()`
    let cwd = if start.cwd.is_empty() {
        std::env::current_dir().map_err(|error| refused(error.to_string()))?
    } else {
        start.cwd.into()
    };
    let cwd = cwd.to_string_lossy();
    env.insert("PWD".to_owned(), cwd.clone().into_owned());
    if !start.name.is_empty() {
        env.insert("TERM".to_owned(), start.name.to_owned());
    } else if env.get("TERM").is_none_or(String::is_empty) {
        env.insert("TERM".to_owned(), "xterm".to_owned());
    }
    let file = if start.file.is_empty() {
        "sh"
    } else {
        start.file
    };
    let (columns, rows) = size_or_default(start.columns, start.rows);
    let program = Program::new(file, args, &cwd, &env);

    let refuse = |error: io::Error| refused(error.to_string());
    #[cfg(target_os = "macos")]
    let (pid, terminal) = match spawned::helper() {
        Some(helper) => spawned::spawn_into_terminal(helper, &program, columns, rows),
        None => fork_into_terminal(&program, columns, rows),
    }
    .map_err(refuse)?;
    #[cfg(not(target_os = "macos"))]
    let (pid, terminal) = fork_into_terminal(&program, columns, rows).map_err(refuse)?;
    OwnChildren::note(pid.cast_unsigned());
    let has_exited = Arc::new(AtomicBool::new(false));
    let (exit, exited) = oneshot::channel();
    let waited = Arc::clone(&has_exited);
    thread::Builder::new()
        .name("kangentic-terminal-wait".to_owned())
        .spawn(move || {
            let ended = wait_for(pid);
            waited.store(true, Ordering::SeqCst);
            let _ = exit.send(ended);
        })
        .map_err(refuse)?;
    set_nonblocking(&terminal).map_err(refuse)?;
    // SAFETY: `AsyncFd` owns the file from here on and gives it out only as a shared reference, so its descriptor
    // stays the same open one until it is taken off the list and closed.
    let terminal = unsafe { AsyncFd::register(terminal) };
    let terminal = Arc::new(terminal.map_err(|error| refuse(error.into()))?);

    let (chunk, chunks) = mpsc::channel(READS_AHEAD);
    let (input, texts) = mpsc::unbounded_channel();
    let (is_over, over) = oneshot::channel();
    // A failed write is only logged here, so nothing is ever told.
    let (_, input_failed) = oneshot::channel();
    tokio::task::spawn_local(read_output(Arc::clone(&terminal), chunk, is_over));
    let kept = Arc::downgrade(&terminal);
    tokio::task::spawn_local(write_input(terminal, texts, over));
    Ok(StartedTerminal {
        terminal: Rc::new(PosixTerminal {
            pid,
            has_exited,
            terminal: kept,
            input,
        }),
        feed: TerminalFeed {
            output: chunks,
            exited,
            input_failed,
        },
    })
}

/// Only the last of these starts a program. Those that need a terminal are `tests/real_terminals.rs` and `tests/node_pty.rs`.
#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::AtomicUsize;

    use tokio::task::LocalSet;

    use super::*;

    /// Two ends of a line that stands for a terminal: ours, and the program's.
    fn line() -> (Shared, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        // SAFETY: the file stays inside the `AsyncFd`, with its descriptor open, until that is dropped.
        let ours = unsafe { AsyncFd::register(File::from(OwnedFd::from(ours))) };
        (Arc::new(ours.unwrap()), theirs)
    }

    fn terminal_over(shared: &Shared) -> (PosixTerminal, mpsc::UnboundedReceiver<String>) {
        let (input, texts) = mpsc::unbounded_channel();
        let terminal = PosixTerminal {
            pid: 0,
            // So a kill asks for nothing.
            has_exited: Arc::new(AtomicBool::new(true)),
            terminal: Arc::downgrade(shared),
            input,
        };
        (terminal, texts)
    }

    // runs-here: it is refused before anything starts.
    #[test]
    fn takes_no_line_for_its_arguments() {
        let env = Environment::default();
        let failure = start_terminal(&TerminalStart {
            file: "sh",
            args: &RawArguments::Line("-c true".to_owned()),
            cwd: "/",
            env: &env,
            columns: 80,
            rows: 24,
            name: "xterm",
        });
        let words = "args as a string is not supported on unix.";
        assert_eq!(failure.err(), Some(refused(words)));
    }

    // runs-here: its terminal is a pair of sockets, and its program has ended.
    #[tokio::test]
    async fn a_terminal_that_is_let_go_of_takes_no_size_and_no_input() {
        let (shared, _theirs) = line();
        let (terminal, texts) = terminal_over(&shared);
        assert!(terminal.is_open());
        terminal.write("ls\r").unwrap();
        let resized = |columns, rows| terminal.resize(columns, rows).unwrap_err().to_string();
        // Linux says that a socket is no terminal. Each system has its own error for that.
        let refusal = resized(80, 24);
        if cfg!(target_os = "linux") {
            assert_eq!(refusal, "ioctl(2) failed, ENOTTY");
        } else {
            assert!(refusal.starts_with("ioctl(2) failed"), "{refusal}");
        }
        assert_eq!(resized(0, 24), check_size(0, 24).unwrap_err().to_string());
        drop(shared);
        assert_eq!(resized(80, 24), "ioctl(2) failed, EBADF");
        drop(texts);
        assert!(!terminal.is_open());
        let error = terminal.write("ls\r").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
        terminal.kill().unwrap();
    }

    #[test]
    fn names_the_errors_of_a_new_size() {
        let names = [
            libc::EBADF,
            libc::EFAULT,
            libc::EINVAL,
            libc::ENOTTY,
            libc::EIO,
        ];
        let names = names.map(|error| resize_error(error).to_string());
        let expected = [", EBADF", ", EFAULT", ", EINVAL", ", ENOTTY", ""];
        assert_eq!(names, expected.map(|name| format!("ioctl(2) failed{name}")));
    }

    #[test]
    fn looks_for_descriptors_up_to_the_limit() {
        assert_eq!(
            [-1, 0, 1024, 1 << 20].map(limit_of),
            [65_536, 16, 1024, 65_536]
        );
        assert!((16..=65_536).contains(&descriptor_limit()));
    }

    #[test]
    fn a_new_program_gets_none_of_the_descriptors() {
        let (one, _other) = UnixStream::pair().unwrap();
        let descriptor = one.as_raw_fd();
        // SAFETY: the descriptor is open, and the calls take and give numbers.
        let flags = |set: Option<c_int>| unsafe {
            match set {
                Some(flags) => libc::fcntl(descriptor, libc::F_SETFD, flags),
                None => libc::fcntl(descriptor, libc::F_GETFD),
            }
        };
        assert_eq!(flags(Some(0)), 0);
        assert_eq!(flags(None), 0);
        // SAFETY: no program that starts from here needs it.
        unsafe { close_each_on_exec(descriptor..descriptor + 1) };
        assert_eq!(flags(None), libc::FD_CLOEXEC);
        // SAFETY: there is no such descriptor.
        assert_eq!(unsafe { close_on_exec(-1) }, Err(()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_that_can_only_be_named_does_not_stop_waiting() {
        use std::os::unix::fs::OpenOptionsExt;
        let mut named = File::options();
        let named = named
            .read(true)
            .custom_flags(libc::O_PATH)
            .open("/")
            .unwrap();
        let error = set_nonblocking(&named).unwrap_err();
        assert_eq!(error.to_string(), "Could not set master fd to nonblocking.");
    }

    #[tokio::test]
    async fn nothing_is_read_that_nobody_takes() {
        use std::io::Write;
        let (shared, mut theirs) = line();
        theirs.write_all(b"kept").unwrap();
        let (output, chunks) = mpsc::channel(1);
        let (is_over, over) = oneshot::channel();
        drop(chunks);
        read_output(Arc::clone(&shared), output, is_over).await;
        assert!(over.await.is_err());
        let mut kept = [0; 8];
        assert_eq!(shared.get_ref().read(&mut kept).unwrap(), 4);
    }

    /// Counts the lines that are logged.
    struct Lines(Arc<AtomicUsize>);

    impl tracing::Subscriber for Lines {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }

        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

        fn event(&self, _: &tracing::Event<'_>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }

        fn enter(&self, _: &tracing::span::Id) {}

        fn exit(&self, _: &tracing::span::Id) {}
    }

    #[tokio::test]
    async fn a_failed_write_drops_what_waits_and_takes_what_comes_later() {
        let lines = Arc::new(AtomicUsize::new(0));
        let _listening = tracing::subscriber::set_default(Lines(Arc::clone(&lines)));
        let settle = async || {
            for _ in 0..50 {
                tokio::task::yield_now().await;
            }
            lines.load(Ordering::SeqCst)
        };
        let (shared, theirs) = line();
        let (input, texts) = mpsc::unbounded_channel();
        let (is_over, over) = oneshot::channel();
        drop(theirs);
        for text in ["one", "two", "three"] {
            input.send(text.to_owned()).unwrap();
        }
        let play = async {
            let writing = tokio::task::spawn_local(write_input(shared, texts, over));
            assert_eq!(settle().await, 1);
            input.send("later".to_owned()).unwrap();
            assert_eq!(settle().await, 2);
            assert!(!input.is_closed());
            drop(is_over);
            writing.await.unwrap();
            assert!(input.is_closed());
        };
        LocalSet::new().run_until(play).await;
    }

    /// Else a program that runs would count as ended.
    #[test]
    #[ignore = "needs the VM"]
    #[expect(
        clippy::zombie_processes,
        reason = "`wait_for` waits for it by its number"
    )]
    fn a_signal_does_not_end_the_wait_for_a_program() {
        use std::os::unix::thread::JoinHandleExt;
        use std::process::{Command, Stdio};
        use std::time::Duration;

        static HEARD: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn hear(_: c_int) {
            HEARD.fetch_add(1, Ordering::SeqCst);
        }

        // SAFETY: zeros are a value of a `sigaction`, and without a flag the call that a signal meets ends with an
        // error. The handler only counts, which it may at any moment.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = hear as *const () as libc::sighandler_t;
            let answer = libc::sigaction(libc::SIGUSR2, &raw const action, std::ptr::null_mut());
            assert_eq!(answer, 0);
        }
        let mut program = Command::new("sh")
            .args(["-c", "read line; exit 3"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let pid = program.id().cast_signed();
        let waiting = thread::spawn(move || wait_for(pid));
        for _ in 0..20 {
            thread::sleep(Duration::from_millis(5));
            // SAFETY: nobody has joined the thread, so its name still holds.
            unsafe { libc::pthread_kill(waiting.as_pthread_t(), libc::SIGUSR2) };
        }
        drop(program.stdin.take());
        let ended = waiting.join().unwrap();
        assert!(HEARD.load(Ordering::SeqCst) > 0);
        assert_eq!((ended.code, ended.signal), (3, Some(0)));
    }
}
