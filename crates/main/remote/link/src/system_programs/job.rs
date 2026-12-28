//! Windows ends the programs this one started when it is gone, also after a crash.
//!
//! Node does this for every program that is not `detached`: it puts them in a job that closes with the process.
//! What such a program starts itself is not in the job.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::sync::OnceLock;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::core::PCWSTR;

/// Have Windows end this child when this program is gone.
///
/// `child` is the handle of a child that is still held.
pub(super) fn end_with_this_program(child: RawHandle) -> io::Result<()> {
    let job = job()?;
    // SAFETY: the job is never closed, and the caller holds the child, so both handles are open.
    unsafe { AssignProcessToJobObject(HANDLE(job.as_raw_handle()), HANDLE(child)) }?;
    Ok(())
}

/// The one job of this program. Nothing closes it but the end of the program, and that ends what is in it.
fn job() -> io::Result<&'static OwnedHandle> {
    static JOB: OnceLock<OwnedHandle> = OnceLock::new();
    if let Some(job) = JOB.get() {
        return Ok(job);
    }
    // When two threads get here at once, the second job is closed again while it is empty.
    let made = make_job()?;
    Ok(JOB.get_or_init(|| made))
}

fn make_job() -> io::Result<OwnedHandle> {
    // SAFETY: no attributes and no name are asked for. The handle is new and belongs to this program alone.
    let job = unsafe {
        let handle = CreateJobObjectW(None, PCWSTR::null())?;
        OwnedHandle::from_raw_handle(handle.0)
    };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK
        | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK
        | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
        | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let size = u32::try_from(size_of_val(&limits)).map_err(io::Error::other)?;
    // SAFETY: `limits` is the structure this class of information names, and `size` is its size.
    unsafe {
        SetInformationJobObject(
            HANDLE(job.as_raw_handle()),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size,
        )
    }?;
    Ok(job)
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use windows::Win32::System::JobObjects::IsProcessInJob;

    use super::*;

    const WAITS: &str = "system_programs::job::tests::waits_for_a_while";
    const LEAVES: &str = "system_programs::job::tests::leaves_a_program_running";

    /// Set for a program a test starts, so a run of every ignored test passes these over.
    const IS_STARTED: &str = "KANGENTIC_TEST_PROGRAM";

    fn is_started() -> bool {
        std::env::var_os(IS_STARTED).is_some()
    }

    fn itself(args: &[&str]) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(args).env(IS_STARTED, "1");
        command
    }

    // runs-here: it starts only this test program to list its tests, which ends by itself.
    #[test]
    fn a_child_is_in_the_job() {
        let mut child = itself(&["--list"]).stdout(Stdio::null()).spawn().unwrap();
        end_with_this_program(child.as_raw_handle()).unwrap();
        let mut in_job = false.into();
        let job = HANDLE(job().unwrap().as_raw_handle());
        // SAFETY: both handles are open during the call, and `in_job` receives the answer.
        unsafe { IsProcessInJob(HANDLE(child.as_raw_handle()), Some(job), &raw mut in_job) }
            .unwrap();
        assert!(in_job.as_bool());
        assert!(child.wait().unwrap().success());
    }

    #[test]
    #[ignore = "needs the VM"]
    fn waits_for_a_while() {
        if is_started() {
            std::thread::sleep(Duration::from_secs(30));
        }
    }

    #[test]
    #[ignore = "needs the VM"]
    fn leaves_a_program_running() {
        if !is_started() {
            return;
        }
        let child = itself(&["--exact", WAITS, "--ignored"]).spawn().unwrap();
        end_with_this_program(child.as_raw_handle()).unwrap();
        // As in a crash: nothing is cleaned up.
        std::process::exit(3);
    }

    /// The program that was left holds the same output, so the read ends only once both are gone.
    #[test]
    #[ignore = "needs the VM"]
    fn a_child_ends_with_a_program_that_crashed() {
        let started = Instant::now();
        let output = itself(&["--exact", LEAVES, "--ignored", "--nocapture"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(3));
        assert!(started.elapsed() < Duration::from_secs(20));
    }
}
