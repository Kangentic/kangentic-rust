//! The fence on Windows: a job.
//!
//! A program that a program in the job starts is in the job too, and none can leave, because the job does not let it. The one
//! exception is a program of the Microsoft Store, which Windows starts in a job of its own. The fence refuses those.
//!
//! The job of a preview has a name, so that each program of the preview can ask for it. **Only the supervisor keeps a handle to
//! it.** Windows ends all that is in the job when the last handle closes, so a supervisor that crashes takes its preview with it.
//! Everybody else opens the job for one question and closes it again.

use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, FILETIME, GetLastError, HANDLE, SetLastError,
    WAIT_OBJECT_0, WIN32_ERROR,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT,
    JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, OpenJobObjectW, QueryInformationJobObject,
    SetInformationJobObject,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};
use windows::core::{BOOL, HSTRING};

use super::{Behind, Fence, NotEnded, NotInAPreview, refused};
use crate::RunGuard;

/// `JOB_OBJECT_QUERY`: the right to ask what is in a job, and nothing else.
const JOB_OBJECT_QUERY: u32 = 0x0004;
/// Windows takes no longer name.
const LONGEST_NAME: usize = 259;
/// What `taskkill /F` gives a process as its exit code.
const EXIT_CODE: u32 = 1;
/// How often the list of processes is read for one tree. A program that starts others without an end does not hold this up.
const MOST_ROUNDS: usize = 32;
/// How long the job of a preview that just ended may still be there.
const NAME_IS_FREE_WITHIN: Duration = Duration::from_secs(5);

/// The name of the job of the preview with one data folder. A name is all it is: only being in that job counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct JobName(HSTRING);

impl JobName {
    /// A name has no `\` after its first part, and Windows tells `A` from `a` in it.
    pub(super) fn of(guard: &RunGuard) -> Self {
        let folder = guard.data_dir().to_string_lossy();
        let folder = folder
            .trim_start_matches(r"\\?\")
            .replace('\\', "/")
            .to_lowercase();
        Self(HSTRING::from(format!(
            r"Local\kangentic-rust-preview:{folder}"
        )))
    }

    /// The job, for one question. `None` when there is none.
    fn open(&self) -> Option<OwnedHandle> {
        // SAFETY: the name ends with a zero and lives through the call.
        let job = unsafe { OpenJobObjectW(JOB_OBJECT_QUERY, false, &self.0) }.ok()?;
        // SAFETY: the handle is open, and nothing else owns it.
        Some(unsafe { OwnedHandle::from_raw_handle(job.0) })
    }
}

/// Why there is no job around a preview.
#[derive(Debug, thiserror::Error)]
pub enum JobError {
    #[error("another program has the job of this preview already")]
    Taken,
    #[error("the path of the data folder is too long for the name of a job")]
    NameTooLong,
    #[error("Windows made no job for the preview: {0}")]
    Refused(#[from] io::Error),
}

impl From<windows::core::Error> for JobError {
    fn from(error: windows::core::Error) -> Self {
        Self::Refused(error.into())
    }
}

/// The job of a preview, for the program that holds the preview together. Dropping it ends all that is in the job, and so does the
/// end of that program, whichever way it comes.
#[derive(Debug)]
pub struct PreviewJobHolder {
    /// No child gets it, because it is not inherited.
    job: OwnedHandle,
}

impl PreviewJobHolder {
    /// # Errors
    /// When there is one of this name already, which only another program can have made, or Windows makes none.
    pub fn new(guard: &RunGuard) -> Result<Self, JobError> {
        let name = JobName::of(guard);
        if name.0.len() > LONGEST_NAME {
            return Err(JobError::NameTooLong);
        }
        // A preview that crashed right before may still be ending.
        let end = Instant::now() + NAME_IS_FREE_WITHIN;
        loop {
            match Self::named(&name) {
                Err(JobError::Taken) if Instant::now() < end => {
                    thread::sleep(Duration::from_millis(100))
                }
                made => return made,
            }
        }
    }

    fn named(name: &JobName) -> Result<Self, JobError> {
        // SAFETY: the name lives through the call. The error is set before it and read right after it, on this thread.
        let (job, code) = unsafe {
            SetLastError(WIN32_ERROR(0));
            let job = CreateJobObjectW(None, &name.0)?;
            (OwnedHandle::from_raw_handle(job.0), GetLastError())
        };
        if code == ERROR_ALREADY_EXISTS {
            return Err(JobError::Taken);
        }
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // Neither of the two limits that let a program leave.
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the job is open, and the structure is the one of this class, with its size.
        unsafe {
            SetInformationJobObject(
                raw(job.as_handle()),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast::<c_void>(),
                size_of_u32::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>(),
            )?;
        }
        Ok(Self { job })
    }

    /// Puts a program in the job, and all that it starts from here on. It has to wait with its first start until it hears that
    /// this was done.
    ///
    /// # Errors
    /// When Windows refuses. The program is outside then, and has to be ended by whoever started it.
    pub fn take_in(&self, process: BorrowedHandle<'_>) -> io::Result<()> {
        // SAFETY: both handles are open through the call.
        unsafe { AssignProcessToJobObject(raw(self.job.as_handle()), raw(process)) }
            .map_err(Into::into)
    }
}

/// Whether this program is in the job of that preview, and the job is one that nothing leaves.
pub(super) fn is_in_job_of(guard: &RunGuard) -> Result<(), NotInAPreview> {
    let missing = |missing| NotInAPreview { missing };
    let job = JobName::of(guard)
        .open()
        .ok_or_else(|| missing("there is no job for its data folder"))?;
    // SAFETY: it gives a constant that stands for this program, and needs no closing.
    let own = unsafe { GetCurrentProcess() };
    if !is_in(&job, own) {
        return Err(missing("this program is not in the job of its data folder"));
    }
    let limits = limits_of(&job).ok_or_else(|| missing("the job does not say what it allows"))?;
    if !holds_all(limits) {
        return Err(missing(
            "a program could leave the job, or live longer than it",
        ));
    }
    Ok(())
}

const fn holds_all(limits: JOB_OBJECT_LIMIT) -> bool {
    let leaves = JOB_OBJECT_LIMIT_BREAKAWAY_OK.0 | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK.0;
    limits.0 & JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE.0 != 0 && limits.0 & leaves == 0
}

fn limits_of(job: &OwnedHandle) -> Option<JOB_OBJECT_LIMIT> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    // SAFETY: the job is open, and the structure is the one of this class, with its size.
    unsafe {
        QueryInformationJobObject(
            Some(raw(job.as_handle())),
            JobObjectExtendedLimitInformation,
            (&raw mut limits).cast::<c_void>(),
            size_of_u32::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>(),
            None,
        )
    }
    .ok()?;
    Some(limits.BasicLimitInformation.LimitFlags)
}

fn is_in(job: &OwnedHandle, process: HANDLE) -> bool {
    let mut answer = BOOL::default();
    // SAFETY: both handles are open through the call, which writes one number into `answer`.
    let asked = unsafe { IsProcessInJob(process, Some(raw(job.as_handle())), &raw mut answer) };
    asked.is_ok() && answer.as_bool()
}

fn raw(handle: BorrowedHandle<'_>) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

fn size_of_u32<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(u32::MAX)
}

/// A process that is held open, so its number stays its own.
#[derive(Debug)]
struct Held {
    process: OwnedHandle,
    pid: u32,
    /// In steps of 100 nanoseconds since 1601.
    started: u64,
}

impl Held {
    fn open(pid: u32) -> Result<Self, NotEnded> {
        if pid == 0 {
            return Err(NotEnded::Gone);
        }
        let access = PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
        // SAFETY: it takes numbers only.
        let process = unsafe { OpenProcess(access, false, pid) }.map_err(|error| {
            if error.code() == ERROR_ACCESS_DENIED.to_hresult() {
                NotEnded::Refused
            } else {
                NotEnded::Gone
            }
        })?;
        // SAFETY: the handle is open, and nothing else owns it.
        let process = unsafe { OwnedHandle::from_raw_handle(process.0) };
        let started = start_of(process.as_handle()).ok_or(NotEnded::Refused)?;
        Ok(Self {
            process,
            pid,
            started,
        })
    }

    fn end(&self) -> Result<(), NotEnded> {
        end_open(self.process.as_handle())
    }
}

/// When a process started, as the readers of a task's processes write it down.
fn start_of(process: BorrowedHandle<'_>) -> Option<u64> {
    let [mut creation, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the handle is open, and the call writes one time into each of the four.
    unsafe {
        GetProcessTimes(
            raw(process),
            &raw mut creation,
            &raw mut exit,
            &raw mut kernel,
            &raw mut user,
        )
    }
    .ok()?;
    Some((u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
}

fn has_ended(process: BorrowedHandle<'_>) -> bool {
    // SAFETY: the handle is open. Without a time it only looks.
    unsafe { WaitForSingleObject(raw(process), 0) == WAIT_OBJECT_0 }
}

/// The only place that ends a process by a handle. [`Fence::check`] has said yes to exactly this one.
fn end_open(process: BorrowedHandle<'_>) -> Result<(), NotEnded> {
    if has_ended(process) {
        return Err(NotEnded::Gone);
    }
    // SAFETY: the handle is open, and Windows refuses one without the right.
    let ended = unsafe { TerminateProcess(raw(process), EXIT_CODE) };
    match ended {
        Ok(()) => Ok(()),
        // It ended by itself meanwhile.
        Err(_) if has_ended(process) => Err(NotEnded::Gone),
        Err(_) => Err(NotEnded::Refused),
    }
}

/// What became of a tree.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TreeEnd {
    pub ended: usize,
    /// Processes that are still there: outside the fence, or Windows did not end them. The log has each.
    pub refused: usize,
    /// Whether the one that it was asked for is gone.
    pub is_root_gone: bool,
}

impl TreeEnd {
    /// Counts what became of one process. Says whether it is gone.
    fn count(&mut self, pid: u32, ended: Result<(), NotEnded>) -> bool {
        match ended {
            Ok(()) => self.ended += 1,
            Err(NotEnded::Gone) => {}
            Err(why) => {
                refused(pid, why);
                self.refused += 1;
                return false;
            }
        }
        true
    }
}

/// A process that is held, and may be ended with all it started.
#[derive(Debug)]
pub struct Tree {
    root: Held,
    fence: &'static Fence,
}

impl Fence {
    /// The fence of a job that this program holds, for a proof that needs one of its own.
    #[doc(hidden)]
    #[must_use]
    pub fn around(guard: &RunGuard) -> Self {
        Self(Behind::Job(JobName::of(guard)))
    }

    /// Whether this very process may be ended.
    fn check(&self, process: BorrowedHandle<'_>) -> Result<(), NotEnded> {
        match &self.0 {
            Behind::Everything => Ok(()),
            Behind::Nothing => Err(NotEnded::NoFence),
            Behind::Job(name) => match name.open() {
                Some(job) if is_in(&job, raw(process)) => Ok(()),
                _ => Err(NotEnded::Outside),
            },
        }
    }

    /// Ends one process. `started` is when it started, where the caller knows it. A later process with its number is let be then.
    ///
    /// # Errors
    /// When it was not ended. The log has the refusal.
    pub fn end(&self, pid: u32, started: Option<u64>) -> Result<(), NotEnded> {
        let ended = Held::open(pid).and_then(|held| {
            if started.is_some_and(|started| started != held.started) {
                return Err(NotEnded::Gone);
            }
            self.check(held.process.as_handle())?;
            held.end()
        });
        ended.map_err(|why| refused(pid, why))
    }

    /// Ends the process of a handle that the caller has had since it started it.
    ///
    /// # Errors
    /// When it was not ended. The log has the refusal.
    pub fn end_held(&self, pid: u32, process: BorrowedHandle<'_>) -> Result<(), NotEnded> {
        let ended = self.check(process).and_then(|()| end_open(process));
        ended.map_err(|why| refused(pid, why))
    }

    /// Whether a process that this program just started is behind the fence, so that it can be ended later.
    #[must_use]
    pub fn holds(&self, process: BorrowedHandle<'_>) -> bool {
        self.check(process).is_ok()
    }

    /// Takes hold of a process, to end it with all it started. From here on its number stays its own.
    ///
    /// # Errors
    /// When it may not be ended. The log has the refusal.
    pub fn hold_tree(&'static self, pid: u32) -> Result<Tree, NotEnded> {
        let held = Held::open(pid).and_then(|root| {
            if has_ended(root.process.as_handle()) {
                return Err(NotEnded::Gone);
            }
            self.check(root.process.as_handle())?;
            Ok(root)
        });
        match held {
            Ok(root) => Ok(Tree { root, fence: self }),
            Err(why) => Err(refused(pid, why)),
        }
    }
}

impl Tree {
    /// Ends the process, then what it started, then what those started. This program itself goes last.
    ///
    /// `taskkill /T` follows the numbers of parents, which Windows gives out again. Here each parent is held while its children are
    /// looked for, and a child that started before its parent is another one's. A process that was ended cannot start any more, so
    /// the list is read until it has no new child.
    #[must_use = "a process outside the fence is still there"]
    pub fn end(self) -> TreeEnd {
        let own_pid = std::process::id();
        let mut done = TreeEnd::default();
        let mut is_own_among_them = false;
        let root_pid = self.root.pid;
        let mut seen = vec![root_pid];
        let mut held = vec![self.root];
        let mut next = 0;
        for _ in 0..MOST_ROUNDS {
            for process in &held[next..] {
                if process.pid == own_pid {
                    is_own_among_them = true;
                    continue;
                }
                let is_gone = done.count(process.pid, process.end());
                done.is_root_gone |= is_gone && process.pid == root_pid;
            }
            next = held.len();
            for (pid, parent_pid) in processes() {
                if seen.contains(&pid) {
                    continue;
                }
                let Some(parent) = held.iter().find(|parent| parent.pid == parent_pid) else {
                    continue;
                };
                let child = match Held::open(pid) {
                    Ok(child) if child.started < parent.started => continue,
                    Ok(child) => self.fence.check(child.process.as_handle()).map(|()| child),
                    Err(why) => Err(why),
                };
                // Once is enough for the log.
                seen.push(pid);
                match child {
                    Ok(child) => held.push(child),
                    Err(why) => {
                        done.count(pid, Err(why));
                    }
                }
            }
            if held.len() == next {
                break;
            }
        }
        // Nothing below runs when this works.
        if is_own_among_them {
            match self.fence.end(own_pid, None) {
                Ok(()) => {
                    done.ended += 1;
                    done.is_root_gone |= own_pid == root_pid;
                }
                Err(_) => done.refused += 1,
            }
        }
        done
    }
}

/// The number of each process and of its parent.
fn processes() -> Vec<(u32, u32)> {
    // SAFETY: it takes two numbers and gives a handle that nothing else owns.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    let Ok(snapshot) = snapshot else {
        return Vec::new();
    };
    // SAFETY: as above.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot.0) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of_u32::<PROCESSENTRY32W>(),
        ..PROCESSENTRY32W::default()
    };
    let mut found = Vec::new();
    // SAFETY: the list is open, and `entry` lives through the call and says its own size.
    let mut is_filled =
        unsafe { Process32FirstW(raw(snapshot.as_handle()), &raw mut entry) }.is_ok();
    while is_filled {
        found.push((entry.th32ProcessID, entry.th32ParentProcessID));
        // SAFETY: as above.
        is_filled = unsafe { Process32NextW(raw(snapshot.as_handle()), &raw mut entry) }.is_ok();
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PreviewJob;

    fn guard(folder: &std::path::Path) -> RunGuard {
        RunGuard::new(folder).unwrap()
    }

    /// The system's own process is nobody's to end, and the answer says that rather than that it is gone.
    // runs-here: it asks for a handle of process 4, which Windows refuses. Nothing is ended.
    #[test]
    fn a_process_that_may_not_be_touched_is_refused_and_not_called_gone() {
        assert_eq!(Held::open(4).err(), Some(NotEnded::Refused));
        assert_eq!(Held::open(0).err(), Some(NotEnded::Gone));
    }

    #[test]
    fn a_job_counts_only_when_nothing_leaves_it_and_nothing_outlives_it() {
        let kill = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        assert!(holds_all(kill));
        assert!(!holds_all(JOB_OBJECT_LIMIT(0)));
        assert!(!holds_all(kill | JOB_OBJECT_LIMIT_BREAKAWAY_OK));
        assert!(!holds_all(kill | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK));
    }

    /// The job is there, and this program is not in it.
    #[test]
    fn a_job_beside_this_program_opens_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let guard = guard(folder.path());
        let missing = |refused: Result<PreviewJob, NotInAPreview>| refused.unwrap_err().missing;
        assert_eq!(
            missing(PreviewJob::here(&guard)),
            "there is no job for its data folder"
        );
        let holder = PreviewJobHolder::new(&guard).unwrap();
        // What Windows says of the job itself: all in it end with it, and nothing leaves it.
        assert_eq!(
            limits_of(&holder.job),
            Some(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)
        );
        assert_eq!(
            missing(PreviewJob::here(&guard)),
            "this program is not in the job of its data folder"
        );
        assert!(matches!(
            PreviewJobHolder::named(&JobName::of(&guard)),
            Err(JobError::Taken)
        ));
        drop(holder);
        assert!(JobName::of(&guard).open().is_none());
    }

    /// Windows would cut the name, and two previews could then share one job.
    #[test]
    fn a_folder_too_long_for_a_name_gets_no_job() {
        let folder = tempfile::tempdir().unwrap();
        let part = "a".repeat(LONGEST_NAME / 2);
        let guard = guard(&folder.path().join(&part).join(&part));
        let refused = PreviewJobHolder::new(&guard).unwrap_err();
        assert!(matches!(refused, JobError::NameTooLong), "{refused}");
    }

    #[test]
    fn a_name_that_windows_does_not_take_makes_no_job() {
        let name = JobName(HSTRING::from(r"Local\one\more"));
        let refused = PreviewJobHolder::named(&name).unwrap_err();
        assert!(matches!(refused, JobError::Refused(_)), "{refused}");
    }

    #[test]
    fn a_preview_waits_until_the_one_before_it_is_gone() {
        let folder = tempfile::tempdir().unwrap();
        let guard = guard(folder.path());
        let before = PreviewJobHolder::new(&guard).unwrap();
        let ends = thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            drop(before);
        });
        assert!(PreviewJobHolder::new(&guard).is_ok());
        ends.join().unwrap();
    }

    // runs-here: every end is refused, and the process it asks about is this test itself.
    #[test]
    fn without_a_fence_nothing_is_ended() {
        let own = std::process::id();
        assert_eq!(Fence::here().end(own, None), Err(NotEnded::NoFence));
        assert_eq!(Fence::here().hold_tree(own).unwrap_err(), NotEnded::NoFence);
        assert!(!Fence::here().is_of_a_preview());
    }

    // runs-here: every end is refused, and the process it asks about is this test itself.
    #[test]
    fn a_program_outside_the_job_is_not_ended() {
        let folder = tempfile::tempdir().unwrap();
        let guard = guard(folder.path());
        let fence = Fence::around(&guard);
        // SAFETY: it gives a constant that stands for this program, and needs no closing.
        let own = unsafe { BorrowedHandle::borrow_raw(GetCurrentProcess().0) };
        let pid = std::process::id();
        for holder in [None, Some(PreviewJobHolder::new(&guard).unwrap())] {
            assert_eq!(fence.end(pid, None), Err(NotEnded::Outside));
            assert_eq!(fence.end_held(pid, own), Err(NotEnded::Outside));
            assert!(!fence.holds(own));
            drop(holder);
        }
        let started = start_of(own).unwrap();
        assert_eq!(fence.end(pid, Some(started + 1)), Err(NotEnded::Gone));
        assert_eq!(fence.end(0, None), Err(NotEnded::Gone));
    }

    #[test]
    fn an_end_that_windows_refused_is_counted() {
        let mut done = TreeEnd::default();
        assert!(done.count(7, Ok(())) && done.count(7, Err(NotEnded::Gone)));
        assert!(!done.count(7, Err(NotEnded::Refused)) && !done.count(7, Err(NotEnded::Outside)));
        assert_eq!((done.ended, done.refused), (1, 2));
    }

    #[test]
    fn the_list_has_this_program_and_its_parent() {
        let own = std::process::id();
        assert!(
            processes()
                .iter()
                .any(|(pid, parent)| *pid == own && *parent != 0)
        );
    }
}
