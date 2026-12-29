use std::io;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, ExitStatus};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use super::Detached;

pub(super) struct Ending(Receiver<Option<i64>>);

fn code_of(status: ExitStatus) -> Option<i64> {
    let of_signal = || status.signal().map(|signal| 128 + signal);
    status.code().or_else(of_signal).map(Into::into)
}

impl Ending {
    pub(super) fn code_within(&mut self, patience: Duration) -> Option<i64> {
        self.0.recv_timeout(patience).ok().flatten()
    }

    pub(super) fn code(self) -> Option<i64> {
        self.0.recv().ok().flatten()
    }
}

pub(super) fn spawn_free(command: &mut Command) -> io::Result<(Detached, Ending)> {
    // A group of its own, so what a terminal sends to the window's group does not reach it.
    let mut child = command.process_group(0).spawn()?;
    let pid = child.id();
    // Someone has to take note of its end, or it stays in the process list for as long as this one runs.
    let (ended, ending) = mpsc::channel();
    std::thread::spawn(move || {
        let code = child.wait().ok().and_then(code_of);
        // Mostly nobody asked for it.
        let _ = ended.send(code);
    });
    let started = Detached {
        pid,
        free_of_job: true,
    };
    Ok((started, Ending(ending)))
}
