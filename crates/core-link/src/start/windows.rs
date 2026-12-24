use std::io;
use std::os::windows::io::{AsRawHandle, RawHandle};
use std::os::windows::process::CommandExt;
use std::process::Command;

use windows::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation};
use windows::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW,
};

use super::Detached;

pub(super) fn spawn_free(command: &mut Command) -> io::Result<Detached> {
    keep_own_output();
    let detached = CREATE_NEW_PROCESS_GROUP.0 | CREATE_NO_WINDOW.0;
    let (child, free_of_job) = match command
        .creation_flags(detached | CREATE_BREAKAWAY_FROM_JOB.0)
        .spawn()
    {
        // A job that lets nothing out refuses the start.
        Err(source) if source.kind() == io::ErrorKind::PermissionDenied => {
            (command.creation_flags(detached).spawn()?, false)
        }
        started => (started?, true),
    };
    Ok(Detached {
        pid: child.id(),
        free_of_job,
    })
}

/// Windows gives a new process every handle marked for it, whatever its own output is set to. This
/// process's output is marked when whoever started it reads that output through a pipe, and they would
/// then wait until the detached process ends too. `Stdio::inherit` marks a copy of its own, so nothing
/// else this process starts loses its output.
fn keep_own_output() {
    let own: [RawHandle; 3] = [
        io::stdin().as_raw_handle(),
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
    ];
    for handle in own {
        // SAFETY: only a flag of this process's own handle changes. A window with no console has no such
        // handles, and the call then fails, which leaves nothing to keep.
        let _ = unsafe { SetHandleInformation(HANDLE(handle), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) };
    }
}
