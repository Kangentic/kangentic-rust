use std::io;
use std::os::windows::io::{AsRawHandle, RawHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, ExitStatus};
use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation};
use windows::Win32::System::JobObjects::IsProcessInJob;
use windows::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, WaitForSingleObject,
};

use super::Detached;

pub(super) struct Ending(Child);

fn code_of(status: ExitStatus) -> Option<i64> {
    status.code().map(|code| code.cast_unsigned().into())
}

impl Ending {
    pub(super) fn code_within(&mut self, patience: Duration) -> Option<i64> {
        let patience = u32::try_from(patience.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: the child keeps its handle open during the call.
        unsafe { WaitForSingleObject(HANDLE(self.0.as_raw_handle()), patience) };
        code_of(self.0.try_wait().ok().flatten()?)
    }

    pub(super) fn code(mut self) -> Option<i64> {
        code_of(self.0.wait().ok()?)
    }
}

pub(super) fn spawn_free(command: &mut Command) -> io::Result<(Detached, Ending)> {
    keep_own_output();
    let detached = CREATE_NEW_PROCESS_GROUP.0 | CREATE_NO_WINDOW.0;
    let child = match command
        .creation_flags(detached | CREATE_BREAKAWAY_FROM_JOB.0)
        .spawn()
    {
        // A job that lets nothing out refuses the start.
        Err(source) if source.kind() == io::ErrorKind::PermissionDenied => {
            command.creation_flags(detached).spawn()?
        }
        started => started?,
    };
    // Asked, because leaving one job can end in another around it that lets nothing out.
    let mut in_job = true.into();
    // SAFETY: `child` keeps its handle open during the call, and `in_job` receives the answer.
    let asked = unsafe { IsProcessInJob(HANDLE(child.as_raw_handle()), None, &raw mut in_job) };
    let started = Detached {
        pid: child.id(),
        free_of_job: asked.is_ok() && !in_job.as_bool(),
    };
    Ok((started, Ending(child)))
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
        // A window with no console has no such handles, and the call then fails, which leaves
        // nothing to keep.
        // SAFETY: only a flag of this process's own handle changes.
        let _ =
            unsafe { SetHandleInformation(HANDLE(handle), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) };
    }
}
