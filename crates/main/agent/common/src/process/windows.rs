//! The calls into Windows that starting, ending and measuring a process take.

use std::ffi::c_void;
use std::mem::size_of;
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::ptr;
use std::sync::OnceLock;

use kangentic_run_guard::{Fence, NotEnded};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, GetLastError, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS, OpenProcess,
    PROCESS_ACCESS_RIGHTS, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    WaitForSingleObject,
};

use super::{SignalError, SystemProcesses};
use crate::utility_process::commit_ceiling::ProcessMemory;

/// Whether a path is something to start: there, and not a folder. An app's alias in `WindowsApps` cannot be
/// opened, and counts.
pub(super) fn is_program(path: &str) -> bool {
    std::fs::symlink_metadata(path)
        .is_ok_and(|metadata| metadata.file_attributes() & FILE_ATTRIBUTE_DIRECTORY == 0)
}

/// Shows no console, also where [`SpawnOptions::windows_hide`](super::SpawnOptions) is off. A few git runs of the
/// original leave it off, and use the console the app was started from. This app has none, so Windows would open
/// a terminal window for each of them.
///
/// Node also hides the first window of a program that has windows, which Rust cannot ask for.
pub(super) const fn creation_flags(detached: bool) -> u32 {
    if detached {
        DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
    } else {
        CREATE_NO_WINDOW
    }
}

fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Result<OwnedHandle, SignalError> {
    // SAFETY: The call takes numbers only.
    let handle = unsafe { OpenProcess(access, 0, pid) };
    if handle.is_null() {
        // SAFETY: The call reads this thread's last error, which the call above set.
        let code = unsafe { GetLastError() };
        return Err(if code == ERROR_ACCESS_DENIED {
            SignalError::NotPermitted
        } else {
            SignalError::NoSuchProcess
        });
    }
    // SAFETY: The handle is open, and nothing else owns it.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// `uv_kill`: ends a process, or only looks whether it runs. What is not behind the fence is not ended, and counts as not
/// permitted.
pub(super) fn kill(pid: u32, end: bool) -> Result<(), SignalError> {
    if end {
        return Fence::here().end(pid, None).map_err(|why| match why {
            NotEnded::Gone => SignalError::NoSuchProcess,
            NotEnded::Outside | NotEnded::NoFence | NotEnded::Refused => SignalError::NotPermitted,
        });
    }
    if pid == 0 {
        return Err(SignalError::NoSuchProcess);
    }
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE)?;
    // SAFETY: The handle is open until `process` is dropped, and has the right to wait.
    if unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } == WAIT_OBJECT_0 {
        return Err(SignalError::NoSuchProcess);
    }
    Ok(())
}

/// Puts a child in a job that Windows ends together with this process, as libuv does. What the child itself
/// starts is not in it.
pub(super) fn end_with_this_process(process: RawHandle) {
    static JOB: OnceLock<Option<OwnedHandle>> = OnceLock::new();
    if let Some(job) = JOB.get_or_init(create_job) {
        // SAFETY: Both handles are open. A child that cannot join runs on without the job, as with libuv.
        unsafe { AssignProcessToJobObject(job.as_raw_handle(), process) };
    }
}

fn create_job() -> Option<OwnedHandle> {
    // SAFETY: Both arguments may be missing.
    let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
    if handle.is_null() {
        return None;
    }
    // SAFETY: The handle is open, and nothing else owns it.
    let job = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK
        | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK
        | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
        | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: The structure is the one this class takes, and its size goes with it.
    let set = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            ptr::from_ref(&limits).cast::<c_void>(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    (set != 0).then_some(job)
}

impl ProcessMemory for SystemProcesses {
    fn private_kilobytes(&self, pid: u32) -> Option<u64> {
        let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
        let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        // SAFETY: The longer structure starts with the shorter one, and the call is told how long it is.
        let read = unsafe {
            K32GetProcessMemoryInfo(
                process.as_raw_handle(),
                ptr::from_mut(&mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
                size,
            )
        };
        (read != 0).then_some(counters.PrivateUsage as u64 / 1024)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // runs-here: It only reads how much memory this test's own process has.
    #[test]
    fn measures_a_process() {
        assert!(
            SystemProcesses
                .private_kilobytes(std::process::id())
                .unwrap()
                > 100
        );
        assert_eq!(SystemProcesses.private_kilobytes(0x7FFF_FFF0), None);
    }

    #[test]
    fn no_program_gets_a_console_that_shows() {
        assert_eq!(creation_flags(false), CREATE_NO_WINDOW);
        assert_eq!(
            creation_flags(true),
            DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
        );
    }

    // runs-here: The numbers are of no process, so there is nothing that could be ended.
    #[test]
    fn says_of_a_number_that_no_process_has_that_it_is_gone() {
        for (pid, end) in [(0, true), (0x7FFF_FFF0, false), (0, false)] {
            assert_eq!(
                kill(pid, end),
                Err(SignalError::NoSuchProcess),
                "{pid} {end}"
            );
        }
    }

    /// A process that runs is never taken for one that is gone, whoever owns it. Number 4 is the system's.
    // runs-here: It asks, and sends nothing.
    #[test]
    fn counts_a_process_of_the_system_as_running() {
        assert_ne!(kill(4, false), Err(SignalError::NoSuchProcess));
    }

    /// Its number is still known while somebody holds on to it, and it runs no more all the same.
    // runs-here: It starts this test program, which lists its tests and ends by itself.
    #[test]
    fn says_that_a_process_that_ended_runs_no_more() {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--list")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        child.wait().unwrap();
        assert_eq!(kill(child.id(), false), Err(SignalError::NoSuchProcess));
    }
}
