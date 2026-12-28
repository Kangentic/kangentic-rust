use std::io;
use std::os::unix::process::CommandExt;
use std::process::Command;

use super::Detached;

pub(super) fn spawn_free(command: &mut Command) -> io::Result<Detached> {
    // A group of its own, so what a terminal sends to the window's group does not reach it.
    let mut child = command.process_group(0).spawn()?;
    let pid = child.id();
    // Someone has to take note of its end, or it stays in the process list for as long as this one runs.
    std::thread::spawn(move || child.wait());
    Ok(Detached {
        pid,
        free_of_job: true,
    })
}
