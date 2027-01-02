//! Temp folders on the real disk, where a test lets calls fail, and the app's own worktrees over it.

use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::which::look_up_on_path;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files, SystemFiles};
use kangentic_agent_common::process::{Processes, SystemProcesses};
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_agent_launch::disk::{Disk, OpenFile};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_git_core::diff::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::error::PlainError;
use kangentic_git_core::process::spawn_with_abort::ShellLaunch;
use kangentic_git_core::process::zombie_reaper::{ReapedProcess, WorktreeHolder};
use kangentic_git_core::{Git, GitParts};
use kangentic_git_worktrees::disk::{DiskError, LinkKind, WorktreeDisk};
use kangentic_git_worktrees::removal::worktree_removal::WorktreeProcesses;
use kangentic_git_worktrees::worktree_copy::worktree_copy_client::{
    WorktreeCopyClient, worktree_copy_policy_options,
};
use kangentic_git_worktrees::worktrees::{AppFiles, Worktrees, WorktreesParts};
use kangentic_pr::registry::WorktreePullRequests;
use serde_json::{Map, Value};
use tokio::time::Instant;

use crate::projects::directory_move::FolderRenames;

/// The stand-ins of the retrieval service look for theirs here.
pub(super) use super::retrieval_folders::Folders;

/// A temp folder by its real path, which goes with it.
pub(super) struct TempFolder {
    path: String,
    _folder: tempfile::TempDir,
}

impl TempFolder {
    pub(super) fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = SystemFiles
            .real_path(folder.path().to_str().unwrap())
            .unwrap();
        Self {
            path,
            _folder: folder,
        }
    }

    /// A path in it, given with `/`.
    pub(super) fn at(&self, relative: &str) -> String {
        let parts: Vec<&str> = std::iter::once(self.path.as_str())
            .chain(relative.split('/'))
            .collect();
        Platform::current().join(&parts)
    }

    pub(super) fn write(&self, relative: &str, contents: &str) {
        let path = self.at(relative);
        std::fs::create_dir_all(Path::new(&path).parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    pub(super) fn exists(&self, relative: &str) -> bool {
        std::fs::symlink_metadata(self.at(relative)).is_ok()
    }

    pub(super) fn set_read_only(&self, relative: &str) {
        let path = self.at(relative);
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(path, permissions).unwrap();
    }
}

struct Fault {
    call: &'static str,
    name: &'static str,
    code: &'static str,
    times: usize,
}

#[derive(Default)]
struct Plays {
    faults: Vec<Fault>,
    /// What ends with one of these is nothing the system knows.
    unknown: Vec<&'static str>,
    calls: Vec<&'static str>,
}

/// The real disk, with calls that fail. Each has the name Node has for it. A clone is the same one.
#[derive(Clone, Default)]
pub(super) struct FaultyDisk(Arc<Mutex<Plays>>);

impl FaultyDisk {
    /// This call fails so many times on a path that ends with `name`.
    pub(super) fn fail_times(
        &self,
        call: &'static str,
        name: &'static str,
        code: &'static str,
        times: usize,
    ) {
        self.0.lock().unwrap().faults.push(Fault {
            call,
            name,
            code,
            times,
        });
    }

    pub(super) fn fail_always(&self, call: &'static str, name: &'static str, code: &'static str) {
        self.fail_times(call, name, code, usize::MAX);
    }

    /// A path that ends with `name` is neither a file nor a folder nor a link, nor anything else with a name.
    pub(super) fn make_unknown(&self, name: &'static str) {
        self.0.lock().unwrap().unknown.push(name);
    }

    /// Nothing fails from now on.
    pub(super) fn heal(&self) {
        self.0.lock().unwrap().faults.clear();
    }

    /// How often this was called.
    pub(super) fn count(&self, call: &str) -> usize {
        let plays = self.0.lock().unwrap();
        plays.calls.iter().filter(|known| **known == call).count()
    }

    fn check(&self, call: &'static str, path: &str) -> io::Result<()> {
        let mut plays = self.0.lock().unwrap();
        plays.calls.push(call);
        let mut faults = plays.faults.iter_mut();
        let fault = faults
            .find(|fault| fault.call == call && fault.times > 0 && path.ends_with(fault.name));
        fault.map_or(Ok(()), |fault| {
            fault.times -= 1;
            Err(system_error(fault.code))
        })
    }
}

/// The system's error with this code.
fn system_error(code: &str) -> io::Error {
    #[cfg(windows)]
    let number = match code {
        "ENOENT" => 2,
        "EPERM" => 5,
        "EXDEV" => 17,
        "EBUSY" => 32,
        "ENOSPC" => 112,
        "ENOTEMPTY" => 145,
        "EACCES" => 1920,
        other => panic!("no number for {other}"),
    };
    #[cfg(unix)]
    let number = match code {
        "ENOENT" => libc::ENOENT,
        "EPERM" => libc::EPERM,
        "EXDEV" => libc::EXDEV,
        "EBUSY" => libc::EBUSY,
        "ENOSPC" => libc::ENOSPC,
        "ENOTEMPTY" => libc::ENOTEMPTY,
        "EACCES" => libc::EACCES,
        other => panic!("no number for {other}"),
    };
    io::Error::from_raw_os_error(number)
}

macro_rules! on_the_real_disk {
    ($($call:literal fn $name:ident($first:ident: &str $(, $argument:ident: $type:ty)*) -> $answer:ty;)+) => {
        $(fn $name(&self, $first: &str $(, $argument: $type)*) -> io::Result<$answer> {
            self.check($call, $first)?;
            SystemFiles.$name($first $(, $argument)*)
        })+
    };
}

impl Files for FaultyDisk {
    on_the_real_disk! {
        "stat" fn stat(path: &str) -> FileStat;
        "realpath" fn real_path(path: &str) -> String;
        "stat" fn identity(path: &str) -> FileIdentity;
        "read" fn read(path: &str) -> Vec<u8>;
        "read" fn read_start(path: &str, length: usize) -> Vec<u8>;
        "write" fn write(path: &str, contents: &[u8]) -> ();
        "copyfile" fn copy(from: &str, to: &str) -> ();
        "rename" fn rename(from: &str, to: &str) -> ();
        "unlink" fn remove_file(path: &str) -> ();
        "rmdir" fn remove_directory(path: &str) -> ();
        "rm" fn remove_tree(path: &str) -> ();
        "mkdir" fn create_directories(path: &str) -> ();
        "mkdir" fn create_private_directory(path: &str) -> ();
        "chmod" fn make_private(directory: &str) -> ();
        "mkdtemp" fn create_temp_directory(prefix: &str) -> String;
    }

    fn link_stat(&self, path: &str) -> io::Result<FileStat> {
        self.check("lstat", path)?;
        let mut stat = SystemFiles.link_stat(path)?;
        let plays = self.0.lock().unwrap();
        if plays.unknown.iter().any(|name| path.ends_with(name)) {
            stat.kind = EntryKind::Other;
            stat.mode = None;
        }
        Ok(stat)
    }

    /// In the order of the alphabet. Each Linux disk has one of its own, and it decides what is copied before a fault.
    fn names_in(&self, directory: &str) -> io::Result<Vec<String>> {
        self.check("scandir", directory)?;
        let mut names = SystemFiles.names_in(directory)?;
        names.sort_unstable();
        Ok(names)
    }

    fn is_executable(&self, path: &str) -> bool {
        SystemFiles.is_executable(path)
    }
}

impl Disk for FaultyDisk {
    on_the_real_disk! {
        "append" fn append(path: &str, contents: &[u8]) -> ();
        "open" fn open(path: &str) -> Box<dyn OpenFile>;
    }

    /// In the order of the alphabet, as `names_in`.
    fn entries_in(&self, folder: &str) -> io::Result<Vec<(String, EntryKind)>> {
        self.check("scandir", folder)?;
        let mut entries = SystemFiles.entries_in(folder)?;
        entries.sort_unstable_by(|(one, _), (other, _)| one.cmp(other));
        Ok(entries)
    }
}

impl WorktreeDisk for FaultyDisk {
    on_the_real_disk! {
        "readlink" fn read_link(path: &str) -> String;
        "symlink" fn make_link(target: &str, link: &str, kind: LinkKind) -> ();
        "unlink" fn unlink(path: &str) -> ();
        "chmod" fn set_mode(path: &str, mode: u32) -> ();
        "lstat" fn is_read_only(path: &str) -> bool;
        "utime" fn set_times(path: &str, modified_ns: i128, accessed_ns: Option<i128>) -> ();
        "stat" fn accessed_ns(path: &str) -> i128;
        "mkdir" fn make_directory(path: &str) -> ();
    }
}

/// A clock that goes with the time of tokio, which a test can wind on.
pub(super) struct TokioClock(Instant);

impl TokioClock {
    pub(super) fn new() -> Self {
        Self(Instant::now())
    }
}

impl Clock for TokioClock {
    fn now_ms(&self) -> i64 {
        i64::try_from(self.0.elapsed().as_millis()).unwrap()
    }
}

/// What the worktrees have of the app, for a test that asks it for a small file at most.
pub(super) struct Unasked;

impl Telemetry for Unasked {
    fn track_event(&self, _: &str, _: Map<String, Value>) {}

    fn report_handled_error(&self, _: HandledError) {}

    fn redact_event_text(&self, _: &str) -> String {
        unreachable!()
    }
}

impl ErrorReports for Unasked {
    fn report_handled_error(&self, _: &Caught, _: ReportDetails) -> bool {
        unreachable!()
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

impl AppFiles for Unasked {
    fn read_file_tracked<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<String, DiskError>> {
        let text = std::fs::read_to_string(path);
        let text = text.map_err(|error| DiskError::new(&error, "open", path));
        Box::pin(async { text })
    }

    fn open_read_blocking_rename<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ()> {
        unreachable!()
    }

    fn safe_write_json(&self, _: &str, _: &Value, _: &'static str) -> bool {
        unreachable!()
    }
}

impl WorktreeProcesses for Unasked {
    fn reap<'a>(&'a self, _: &'a str, _: Duration) -> BoxFuture<'a, Vec<ReapedProcess>> {
        unreachable!()
    }

    fn holders<'a>(&'a self, _: &'a str, _: Duration) -> BoxFuture<'a, Vec<WorktreeHolder>> {
        unreachable!()
    }
}

/// The app's worktrees on this disk.
pub(super) fn worktrees_on(disk: &FaultyDisk) -> Worktrees {
    worktrees_starting(disk, Arc::new(SystemProcesses))
}

/// The same, where these start the programs.
pub(super) fn worktrees_starting(disk: &FaultyDisk, programs: Arc<dyn Processes>) -> Worktrees {
    let platform = Platform::current();
    let files = Arc::new(SystemFiles);
    let policy = |options| UtilityRestartPolicy::new(options, Arc::new(Unasked), Arc::default());
    let git = Git::new(GitParts {
        off_main: Arc::new(OffMain::new(programs, platform, None)),
        files: files.clone(),
        platform,
        environment: Arc::new(process_environment),
        current_directory: Arc::new(|| None),
        look_up: look_up_on_path(files, Arc::new(process_environment), platform),
        clock: Arc::new(TokioClock::new()),
        reports: Arc::new(Unasked),
        start_line_count_worker: Arc::new(|| Err(PlainError::new("no worker"))),
        line_count_policy: policy(line_count_policy_options()),
        resolve_shell_launch: Arc::new(|command: &str| ShellLaunch {
            file: command.to_owned(),
            args: Vec::new(),
            shell: true,
        }),
    });
    let disk: Arc<dyn WorktreeDisk> = Arc::new(disk.clone());
    Worktrees::new(WorktreesParts {
        git,
        pull_requests: Arc::new(WorktreePullRequests::default()),
        directory_moves: Arc::new(FolderRenames { disk: disk.clone() }),
        app_files: Arc::new(Unasked),
        processes: Arc::new(Unasked),
        telemetry: Arc::new(Unasked),
        copy_client: Arc::new(WorktreeCopyClient::new(
            Arc::new(|| Err(PlainError::new("no worker"))),
            policy(worktree_copy_policy_options()),
            disk.clone(),
            platform,
        )),
        disk,
        worktree_folders_of: |_| HashSet::new(),
    })
}
