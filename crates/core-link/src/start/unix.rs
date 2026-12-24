use std::io;
use std::os::unix::process::CommandExt;
use std::process::Command;

use super::Detached;

pub(super) fn spawn_free(command: &mut Command) -> io::Result<Detached> {
    // A group of its own, so what a terminal sends to the window's group does not reach it.
    let child = command.process_group(0).spawn()?;
    Ok(Detached {
        pid: child.id(),
        free_of_job: true,
    })
}
