//! macOS: a program in a terminal of its own with no `fork` of this process, as node-pty does it there.
//!
//! A `fork` copies a process with many threads as only one of them saw it, and is slow and at times deadly there.
//! `posix_spawn` starts a program afresh, but cannot give it a terminal that rules it. So a small helper is started
//! in the terminal. It takes the terminal for itself, goes into the folder and becomes the program. The helper is a
//! mode of `agent-hook`, which ships with the app and is much smaller than the app's own program.

use std::ffi::{CStr, CString, OsStr, OsString, c_char, c_int, c_short};
use std::fs::File;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;

use super::{Program, close_on_exec, settings, window_size};

/// What the helper is started with first. The folder, the program and its arguments follow.
pub const HELPER_ARGUMENT: &str = "--in-this-terminal";

static HELPER: OnceLock<CString> = OnceLock::new();

/// Starts every program in a terminal through this one from now on. Without it they are started by `forkpty`.
pub fn use_terminal_helper(program: &Path) {
    if program.is_file()
        && let Ok(program) = CString::new(program.as_os_str().as_bytes())
    {
        // Another thread was first with the same one.
        let _ = HELPER.set(program);
    }
}

pub(super) fn helper() -> Option<&'static CStr> {
    HELPER.get().map(CString::as_c_str)
}

/// `spawn-helper.cc`: what the helper does with the arguments after [`HELPER_ARGUMENT`]. It comes back only when it
/// could not become the program, and then says nothing, as there.
pub fn become_program(arguments: impl Iterator<Item = OsString>) {
    let texts: Vec<CString> = arguments
        .map_while(|argument| CString::new(argument.as_bytes()).ok())
        .collect();
    let [folder, program @ ..] = texts.as_slice() else {
        return;
    };
    let Some(file) = program.first() else {
        return;
    };
    let list = super::pointers(program);
    // SAFETY: this is the only thread of a process that was started for this. Each text ends with a zero, and so
    // does the list, whose texts live through the call. `ttyname` is asked once, and its answer used at once.
    unsafe {
        let terminal = libc::ttyname(libc::STDIN_FILENO);
        if !terminal.is_null() {
            // A process without a terminal that rules it gets the first one it opens.
            libc::close(libc::open(terminal, libc::O_RDWR));
        }
        if !folder.is_empty() && libc::chdir(folder.as_ptr()) == -1 {
            return;
        }
        // Rust's own start ignores it, and the program would inherit that.
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        libc::execvp(file.as_ptr(), list.as_ptr());
    }
}

/// `TIOCPTYGNAME` of `<sys/ttycom.h>`: the name of a terminal's other end. `ptsname` is not for several threads.
const NAME_OF_TERMINAL: libc::c_ulong = 0x4080_7453;
/// `POSIX_SPAWN_SETSID` of `<sys/spawn.h>`.
const SETSID: c_int = 0x0400;

fn failed(what: &str, error: &io::Error) -> io::Error {
    // `strerror`, without the number that Rust puts behind it.
    let code = error.raw_os_error().unwrap_or_default();
    // SAFETY: it gives a text of the C library, which is copied at once.
    let text = unsafe { CStr::from_ptr(libc::strerror(code)) };
    io::Error::other(format!("{what}: {}", text.to_string_lossy()))
}

/// What a call that answers -1 says.
fn check(what: &str, answer: c_int) -> io::Result<c_int> {
    if answer == -1 {
        Err(failed(what, &io::Error::last_os_error()))
    } else {
        Ok(answer)
    }
}

/// What a call of the `posix_spawn` family says, which answers the error itself.
fn check_spawn(what: &str, answer: c_int) -> io::Result<()> {
    if answer == 0 {
        Ok(())
    } else {
        Err(failed(what, &io::Error::from_raw_os_error(answer)))
    }
}

/// Our end of a new terminal, and the program's.
fn open_terminal(columns: u32, rows: u32) -> io::Result<(OwnedFd, OwnedFd)> {
    let (settings, size) = (settings(), window_size(columns, rows));
    let mut name = [0 as c_char; 128];
    // SAFETY: each descriptor is open when it is used, and one value takes it. `name` has the 128 bytes that the
    // question for it writes, zero included. `settings` and `size` live through the calls that read them.
    unsafe {
        let ours = check("posix_openpt failed", libc::posix_openpt(libc::O_RDWR))?;
        let ours = OwnedFd::from_raw_fd(ours);
        // Without the mark a program that starts later may get this end too.
        close_on_exec(ours.as_raw_fd()).ok();
        check("grantpt failed", libc::grantpt(ours.as_raw_fd()))?;
        check("unlockpt failed", libc::unlockpt(ours.as_raw_fd()))?;
        let named = libc::ioctl(ours.as_raw_fd(), NAME_OF_TERMINAL, name.as_mut_ptr());
        check("ioctl(TIOCPTYGNAME) failed", named)?;
        let flags = libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC;
        let theirs = check("open slave pty failed", libc::open(name.as_ptr(), flags))?;
        let theirs = OwnedFd::from_raw_fd(theirs);
        let set = libc::tcsetattr(theirs.as_raw_fd(), libc::TCSANOW, &raw const settings);
        check("tcsetattr failed", set)?;
        let sized = libc::ioctl(theirs.as_raw_fd(), libc::TIOCSWINSZ, &raw const size);
        check("ioctl(TIOCSWINSZ) failed", sized)?;
        Ok((ours, theirs))
    }
}

/// What the new process does with its descriptors.
struct Actions(libc::posix_spawn_file_actions_t);

impl Actions {
    /// The terminal as its input, output and errors.
    fn in_terminal(terminal: &OwnedFd) -> io::Result<Self> {
        let mut actions = MaybeUninit::uninit();
        // SAFETY: the first call fills the value, which is taken as filled only when it says so. The others only add
        // to it.
        unsafe {
            let made = libc::posix_spawn_file_actions_init(actions.as_mut_ptr());
            check_spawn("posix_spawn_file_actions_init failed", made)?;
            let mut actions = Self(actions.assume_init());
            for descriptor in [libc::STDIN_FILENO, libc::STDOUT_FILENO, libc::STDERR_FILENO] {
                let from = terminal.as_raw_fd();
                let added =
                    libc::posix_spawn_file_actions_adddup2(&raw mut actions.0, from, descriptor);
                check_spawn("posix_spawn_file_actions_adddup2 failed", added)?;
            }
            Ok(actions)
        }
    }
}

impl Drop for Actions {
    fn drop(&mut self) {
        // SAFETY: it was made in `in_terminal`, and is not used after this.
        unsafe { libc::posix_spawn_file_actions_destroy(&raw mut self.0) };
    }
}

/// How the new process begins.
struct Attributes(libc::posix_spawnattr_t);

impl Attributes {
    /// With no other descriptor of this process, every signal as a program expects it, and a session of its own.
    fn fresh() -> io::Result<Self> {
        let flags = libc::POSIX_SPAWN_CLOEXEC_DEFAULT
            | libc::POSIX_SPAWN_SETSIGDEF
            | libc::POSIX_SPAWN_SETSIGMASK
            | SETSID;
        let flags = c_short::try_from(flags).unwrap_or_default();
        let mut attributes = MaybeUninit::uninit();
        // SAFETY: the first call fills the value, which is taken as filled only when it says so. Zeros are a value of
        // a `sigset_t`, and `signals` lives through the calls that read it.
        unsafe {
            let made = libc::posix_spawnattr_init(attributes.as_mut_ptr());
            check_spawn("posix_spawnattr_init failed", made)?;
            let mut attributes = Self(attributes.assume_init());
            let place = &raw mut attributes.0;
            let set = libc::posix_spawnattr_setflags(place, flags);
            check_spawn("posix_spawnattr_setflags failed", set)?;
            let mut signals: libc::sigset_t = std::mem::zeroed();
            libc::sigfillset(&raw mut signals);
            let set = libc::posix_spawnattr_setsigdefault(place, &raw const signals);
            check_spawn("posix_spawnattr_setsigdefault failed", set)?;
            libc::sigemptyset(&raw mut signals);
            let set = libc::posix_spawnattr_setsigmask(place, &raw const signals);
            check_spawn("posix_spawnattr_setsigmask failed", set)?;
            Ok(attributes)
        }
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: it was made in `fresh`, and is not used after this.
        unsafe { libc::posix_spawnattr_destroy(&raw mut self.0) };
    }
}

/// `pty_posix_spawn`: starts the program through the helper. Gives its pid, which stays the same when the helper
/// becomes the program, and the end of the terminal that is ours.
///
/// The original first opens descriptors until the three lowest are taken. Rust's own start does that for every
/// program.
pub(super) fn spawn_into_terminal(
    helper: &CStr,
    program: &Program,
    columns: u32,
    rows: u32,
) -> io::Result<(libc::pid_t, File)> {
    let mode = CString::new(OsStr::new(HELPER_ARGUMENT).as_bytes())?;
    // `args` begins with the program and ends with a zero.
    let mut arguments = vec![helper.as_ptr(), mode.as_ptr(), program.folder.as_ptr()];
    arguments.extend(&program.args);
    let (ours, theirs) = open_terminal(columns, rows)?;
    let (actions, attributes) = (Actions::in_terminal(&theirs)?, Attributes::fresh()?);
    let mut pid = 0;
    loop {
        // SAFETY: every pointer is to a value that lives through the call. The lists end with a zero, and `program`
        // holds their texts.
        let answer = unsafe {
            libc::posix_spawn(
                &raw mut pid,
                helper.as_ptr(),
                &raw const actions.0,
                &raw const attributes.0,
                arguments.as_ptr().cast(),
                program.env.as_ptr().cast(),
            )
        };
        if answer != libc::EINTR {
            check_spawn("posix_spawn failed", answer)?;
            return Ok((pid, File::from(ours)));
        }
    }
}
