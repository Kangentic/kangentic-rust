//! What only Unix has: sessions and signals.

use std::os::unix::process::CommandExt;
use std::process::Command;

/// Start the program as the leader of a session and a group of its own, as Node's `detached` does.
pub(crate) fn lead_a_session(command: &mut Command) {
    // SAFETY: the closure runs between fork and exec. It makes one system call and touches no memory another
    // thread could have held a lock on.
    unsafe {
        command.pre_exec(|| {
            rustix::process::setsid()?;
            Ok(())
        });
    }
}

/// The name of a signal that ended a program, with Linux's numbers.
pub(super) fn signal_name(signal: i32) -> String {
    let name = match signal {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        8 => "SIGFPE",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        14 => "SIGALRM",
        15 => "SIGTERM",
        24 => "SIGXCPU",
        25 => "SIGXFSZ",
        31 => "SIGSYS",
        other => return format!("signal {other}"),
    };
    name.to_owned()
}
