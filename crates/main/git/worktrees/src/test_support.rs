//! What the tests here share. Every folder is a temp folder, and git is the only program that runs.

use std::collections::HashSet;
use std::io;
use std::ops::Deref;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::which::look_up_on_path;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files, SystemFiles};
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, ExitStatus, NodeError, Processes, Signal, SignalError,
    SignalTarget, SpawnOptions, SystemProcesses,
};
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_agent_launch::disk::{Disk, OpenFile};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails, ReportLevel};
use kangentic_git_core::diff::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::error::{Cause, PlainError};
use kangentic_git_core::history::git_object_reader::{GitObjectRead, GitObjectReadOptions};
use kangentic_git_core::process::remote_git::{
    RemoteAnswer, RemoteGitResult, RemoteGitRunner, RemoteGitUnavailableError, RemoteLineCount,
    RemoteWorkingFile,
};
use kangentic_git_core::process::spawn_with_abort::ShellLaunch;
use kangentic_git_core::process::zombie_reaper::{ReapedProcess, WorktreeHolder};
use kangentic_git_core::{Git, GitParts};
use kangentic_shared_types::{PRState, Task};
use serde_json::Value;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use crate::disk::{DiskError, LinkKind, WorktreeDisk};
use crate::git::local_only_commits::PullRequests;
use crate::removal::worktree_removal::WorktreeProcesses;
use crate::state::work_state::{CreatePullRequestAvailability, PullRequestHeadLocation};
use crate::worktree_copy::worktree_copy_client::{
    WorktreeCopyClient, worktree_copy_policy_options,
};
use crate::worktrees::{AppFiles, DirectoryMoves, Worktrees, WorktreesParts};

/// The lines this thread writes to the log, each behind its level.
pub(crate) struct Log {
    lines: Arc<Mutex<Vec<String>>>,
    _listening: tracing::subscriber::DefaultGuard,
}

impl Log {
    pub fn listen() -> Self {
        kangentic_port_fixtures::keep_every_line();
        let lines = Arc::default();
        Self {
            _listening: tracing::subscriber::set_default(Lines(Arc::clone(&lines))),
            lines,
        }
    }

    /// The lines since the last call, with each time that was taken as `0ms`.
    pub fn take(&self) -> Vec<String> {
        let lines = self.take_with_times();
        lines.iter().map(|line| without_times(line)).collect()
    }

    /// The lines since the last call, for a test whose clock stands still.
    pub fn take_with_times(&self) -> Vec<String> {
        std::mem::take(&mut *self.lines.lock().unwrap())
    }

    /// Whether a line since the last [`Log::take`] is this one.
    pub fn assert_has(&self, line: &str) {
        let lines = self.take();
        assert!(
            lines.iter().any(|one| one == line),
            "{line}\nis not in\n{}",
            lines.join("\n")
        );
    }
}

fn without_times(line: &str) -> String {
    let mut words = String::new();
    let mut rest = line;
    while let Some(start) = rest.find(|character: char| character.is_ascii_digit()) {
        let digits = rest[start..]
            .find(|character: char| !character.is_ascii_digit())
            .unwrap_or(rest.len() - start);
        let (before, number) = (&rest[..start], &rest[start..start + digits]);
        rest = &rest[start + digits..];
        let is_time = rest.starts_with("ms") && before.ends_with([' ', '=']);
        words.push_str(before);
        words.push_str(if is_time { "0" } else { number });
    }
    words + rest
}

struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

/// Keeps every line.
struct Lines(Arc<Mutex<Vec<String>>>);

impl Subscriber for Lines {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut message = Message(String::new());
        event.record(&mut message);
        let line = format!("{} {}", event.metadata().level(), message.0);
        self.0.lock().unwrap().push(line);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// A temp folder by its real path, which goes with it.
pub(crate) struct TempFolder {
    path: String,
    _folder: tempfile::TempDir,
}

impl TempFolder {
    pub fn new() -> Self {
        let folder = tempfile::Builder::new()
            .prefix("git-worktrees-")
            .tempdir()
            .unwrap();
        let path = SystemFiles
            .real_path(folder.path().to_str().unwrap())
            .unwrap();
        Self {
            path,
            _folder: folder,
        }
    }

    pub fn path(&self) -> String {
        self.path.clone()
    }

    /// A path in it, given with `/`.
    pub fn at(&self, relative: &str) -> String {
        let parts: Vec<&str> = std::iter::once(self.path.as_str())
            .chain(relative.split('/'))
            .collect();
        Platform::current().join(&parts)
    }

    pub fn make_folder(&self, relative: &str) {
        std::fs::create_dir_all(self.at(relative)).unwrap();
    }

    pub fn write(&self, relative: &str, contents: &str) {
        let path = self.at(relative);
        std::fs::create_dir_all(Path::new(&path).parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    /// Whether something is there, a link that leads nowhere included.
    pub fn exists(&self, relative: &str) -> bool {
        std::fs::symlink_metadata(self.at(relative)).is_ok()
    }

    /// In the order of the alphabet. Linux lists a folder in one of its own.
    pub fn names_in(&self, relative: &str) -> Vec<String> {
        let mut names = SystemFiles.names_in(&self.at(relative)).unwrap();
        names.sort_unstable();
        names
    }

    pub fn set_read_only(&self, relative: &str) {
        let path = self.at(relative);
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(path, permissions).unwrap();
    }
}

/// Makes `link` lead to `target`, both in the folder.
pub(crate) fn make_link(folder: &TempFolder, target: &str, link: &str, kind: LinkKind) {
    let link = folder.at(link);
    std::fs::create_dir_all(Path::new(&link).parent().unwrap()).unwrap();
    SystemFiles
        .make_link(&folder.at(target), &link, kind)
        .unwrap();
}

/// A repository on the branch `main`, in a temp folder.
pub(crate) struct Repository(TempFolder);

impl Deref for Repository {
    type Target = TempFolder;

    fn deref(&self) -> &TempFolder {
        &self.0
    }
}

impl Repository {
    pub fn new() -> Self {
        let repository = Self(TempFolder::new());
        repository.git(&["init", "-q", "-b", "main"]);
        repository.configure();
        repository
    }

    pub fn new_bare() -> Self {
        let repository = Self(TempFolder::new());
        repository.git(&["init", "-q", "--bare", "-b", "main"]);
        repository
    }

    /// Written to the file, because a start of git is slow on a busy computer. No maintenance, because a
    /// newer git prunes worktrees behind a commit, and takes one that is only half made.
    fn configure(&self) {
        let path = self.at(".git/config");
        let settings = "[user]\n\temail = dev@example.com\n\tname = Dev\n\
                        [core]\n\tautocrlf = false\n[commit]\n\tgpgsign = false\n\
                        [maintenance]\n\tauto = false\n";
        let before = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, format!("{before}{settings}")).unwrap();
    }

    /// Runs git here, and gives what it printed.
    pub fn git(&self, args: &[&str]) -> String {
        git_in(&self.path(), args)
    }

    /// Commits everything.
    pub fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }

    /// Commits a new file, and gives the id of the commit.
    pub fn commit_file(&self, message: &str) -> String {
        self.write(&format!("{}.txt", message.replace(' ', "-")), message);
        self.commit(message);
        self.git(&["rev-parse", "HEAD"]).trim().to_owned()
    }

    /// A clone of it, in a temp folder of its own.
    pub fn clone_here(&self) -> Self {
        let clone = Self(TempFolder::new());
        clone.git(&["clone", "-q", &self.path(), "."]);
        clone.configure();
        clone
    }
}

/// How long a test waits at the most. One start of git was seen to take a second while other programs were built.
pub(crate) const LONG_ENOUGH: Duration = Duration::from_mins(10);

/// Shell code that waits until `condition` holds, in the folder of a checkout or of a work tree. It ends too when the
/// `.git` of that folder is gone: a test that is over takes its folder away, also before the loop saw what let it go
/// on, and its runtime waits for whatever git started. After some minutes it gives up.
pub(crate) fn waits_until(condition: &str) -> String {
    format!(
        "n=0; until {condition} || [ ! -e .git ]; do n=$((n+1)); [ $n -lt 5000 ] || exit 1; sleep 0.06; done >&2"
    )
}

/// Lets origin answer only when `condition` of the shell holds.
pub(crate) fn origin_waits_until(clone: &Repository, condition: &str) {
    let answers = format!("{}; git-upload-pack", waits_until(condition));
    clone.git(&["config", "remote.origin.uploadpack", &answers]);
}

/// The branch of a work tree as its own files say it, or nothing without one. For a wait beside a claim: git reads the
/// settings too, and on Windows that fails now and then while another git writes them.
pub(crate) fn branch_of(folder: &str) -> Option<String> {
    let link = std::fs::read_to_string(std::path::Path::new(folder).join(".git")).ok()?;
    let own = std::path::Path::new(folder).join(link.strip_prefix("gitdir:")?.trim());
    let head = std::fs::read_to_string(own.join("HEAD")).ok()?;
    Some(head.trim().strip_prefix("ref: refs/heads/")?.to_owned())
}

fn run_git(folder: &str, args: &[impl AsRef<std::ffi::OsStr>]) -> Output {
    Command::new("git")
        .args(args)
        .current_dir(folder)
        .output()
        .unwrap()
}

pub(crate) fn git_in(folder: &str, args: &[&str]) -> String {
    let output = run_git(folder, args);
    let complaint = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "git {args:?}: {complaint}");
    String::from_utf8(output.stdout).unwrap()
}

struct Fault {
    call: &'static str,
    name: String,
    code: &'static str,
    times: usize,
}

type Hook = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Plays {
    faults: Vec<Fault>,
    hooks: Vec<(&'static str, String, Hook)>,
    skipped: Vec<&'static str>,
    calls: Vec<(&'static str, String)>,
    lies_about_links: bool,
}

/// The real disk, with calls that fail. Each call has the name Node has for it. A clone is the same one.
#[derive(Clone, Default)]
pub(crate) struct FaultyDisk(Arc<Mutex<Plays>>);

impl FaultyDisk {
    /// This call fails on every path that ends with `name`.
    pub fn fail_always(&self, call: &'static str, name: &str, code: &'static str) {
        self.fail_times(call, name, code, usize::MAX);
    }

    /// This call fails so many times, and works after that.
    pub fn fail_times(&self, call: &'static str, name: &str, code: &'static str, times: usize) {
        let name = name.to_owned();
        self.0.lock().unwrap().faults.push(Fault {
            call,
            name,
            code,
            times,
        });
    }

    /// Nothing fails from now on.
    pub fn heal(&self) {
        self.0.lock().unwrap().faults.clear();
    }

    /// No call fails any more on a path that ends with `name`.
    pub fn allow(&self, name: &str) {
        let faults = &mut self.0.lock().unwrap().faults;
        faults.retain(|fault| fault.name != name);
    }

    /// Runs this once, before the first such call on a path that ends with `name`.
    pub fn on(&self, call: &'static str, name: &str, hook: impl FnOnce() + Send + 'static) {
        let hook = (call, name.to_owned(), Box::new(hook) as Hook);
        self.0.lock().unwrap().hooks.push(hook);
    }

    /// This call says it worked, and does nothing.
    pub fn skip(&self, call: &'static str) {
        self.0.lock().unwrap().skipped.push(call);
    }

    /// `lstat` says of a link to a folder that it is a folder, as Windows may.
    pub fn call_a_link_a_folder(&self, lies: bool) {
        self.0.lock().unwrap().lies_about_links = lies;
    }

    /// The paths of every such call.
    pub fn calls(&self, call: &str) -> Vec<String> {
        let plays = self.0.lock().unwrap();
        let calls = plays.calls.iter().filter(|(known, _)| *known == call);
        calls.map(|(_, path)| path.clone()).collect()
    }

    fn check(&self, call: &'static str, path: &str) -> io::Result<()> {
        let hook = {
            let mut plays = self.0.lock().unwrap();
            plays.calls.push((call, path.to_owned()));
            let found = plays
                .hooks
                .iter()
                .position(|(known, name, _)| *known == call && path.ends_with(name));
            found.map(|index| plays.hooks.remove(index).2)
        };
        if let Some(hook) = hook {
            hook();
        }
        let faults = &mut self.0.lock().unwrap().faults;
        let fault = faults
            .iter_mut()
            .find(|fault| fault.call == call && fault.times > 0 && path.ends_with(&fault.name));
        match fault {
            Some(fault) => {
                fault.times -= 1;
                Err(system_error(fault.code))
            }
            None => Ok(()),
        }
    }
}

/// The system's error with this code.
pub(crate) fn system_error(code: &str) -> io::Error {
    #[cfg(windows)]
    let number = match code {
        "ENOENT" => 2,
        "EPERM" => 5,
        "EBUSY" => 32,
        "ENOTEMPTY" => 145,
        "EACCES" => 1920,
        "ENAMETOOLONG" => 206,
        "EEXIST" => 183,
        "EXDEV" => 17,
        // A file system that does not know the question (ERROR_INVALID_FUNCTION).
        "EISDIR" => 1,
        "ENOSPC" => 112,
        "ELOOP" => 1921,
        // A network share that is out of reach (ERROR_BAD_NETPATH).
        "UNKNOWN" => 53,
        // No number of Windows has this code.
        "ENOTDIR" => return io::ErrorKind::NotADirectory.into(),
        other => panic!("no number for {other}"),
    };
    #[cfg(unix)]
    let number = match code {
        "ENOENT" => libc::ENOENT,
        "EPERM" => libc::EPERM,
        "EBUSY" => libc::EBUSY,
        "ENOTEMPTY" => libc::ENOTEMPTY,
        "EACCES" => libc::EACCES,
        "ENAMETOOLONG" => libc::ENAMETOOLONG,
        "EEXIST" => libc::EEXIST,
        "EXDEV" => libc::EXDEV,
        "EISDIR" => libc::EISDIR,
        "ENOSPC" => libc::ENOSPC,
        "ELOOP" => libc::ELOOP,
        "ENOTDIR" => libc::ENOTDIR,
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
        "scandir" fn names_in(directory: &str) -> Vec<String>;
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
        if stat.kind == EntryKind::Link && self.0.lock().unwrap().lies_about_links {
            stat.kind = EntryKind::Directory;
        }
        Ok(stat)
    }

    fn is_executable(&self, path: &str) -> bool {
        SystemFiles.is_executable(path)
    }
}

impl Disk for FaultyDisk {
    on_the_real_disk! {
        "scandir" fn entries_in(folder: &str) -> Vec<(String, EntryKind)>;
        "append" fn append(path: &str, contents: &[u8]) -> ();
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn OpenFile>> {
        self.check("open", path)?;
        Ok(Box::new(FaultyFile {
            file: SystemFiles.open(path)?,
            disk: self.clone(),
            path: path.to_owned(),
        }))
    }
}

/// An open file. Each piece of it is a `pread`.
struct FaultyFile {
    file: Box<dyn OpenFile>,
    disk: FaultyDisk,
    path: String,
}

impl OpenFile for FaultyFile {
    fn size(&self) -> io::Result<u64> {
        self.file.size()
    }

    fn read_at(&self, position: u64, length: usize) -> io::Result<Vec<u8>> {
        self.disk.check("pread", &self.path)?;
        self.file.read_at(position, length)
    }
}

impl WorktreeDisk for FaultyDisk {
    on_the_real_disk! {
        "readlink" fn read_link(path: &str) -> String;
        "unlink" fn unlink(path: &str) -> ();
        "lstat" fn is_read_only(path: &str) -> bool;
        "utime" fn set_times(path: &str, modified_ns: i128, accessed_ns: Option<i128>) -> ();
        "stat" fn accessed_ns(path: &str) -> i128;
        "mkdir" fn make_directory(path: &str) -> ();
    }

    fn set_mode(&self, path: &str, mode: u32) -> io::Result<()> {
        self.check("chmod", path)?;
        if self.0.lock().unwrap().skipped.contains(&"chmod") {
            return Ok(());
        }
        SystemFiles.set_mode(path, mode)
    }

    /// Fails by the link's name.
    fn make_link(&self, target: &str, link: &str, kind: LinkKind) -> io::Result<()> {
        self.check("symlink", link)?;
        SystemFiles.make_link(target, link, kind)
    }
}

/// A clock a test sets.
#[derive(Default)]
pub(crate) struct FakeClock(Mutex<i64>);

impl FakeClock {
    pub fn advance(&self, milliseconds: i64) {
        *self.0.lock().unwrap() += milliseconds;
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        *self.0.lock().unwrap()
    }
}

/// A clock that goes with the time of tokio, which a test can wind on.
pub(crate) struct TokioClock(tokio::time::Instant);

impl TokioClock {
    pub fn new() -> Self {
        Self(tokio::time::Instant::now())
    }
}

impl Clock for TokioClock {
    fn now_ms(&self) -> i64 {
        i64::try_from(self.0.elapsed().as_millis()).unwrap()
    }
}

/// Notes each report as its tags and its level.
#[derive(Default)]
pub(crate) struct Reports {
    all: Mutex<Vec<String>>,
    is_shutting_down: AtomicBool,
}

impl Reports {
    pub fn all(&self) -> Vec<String> {
        self.all.lock().unwrap().clone()
    }

    pub fn set_shutting_down(&self, is_shutting_down: bool) {
        self.is_shutting_down
            .store(is_shutting_down, Ordering::SeqCst);
    }
}

impl ErrorReports for Reports {
    fn report_handled_error(&self, _error: &Caught, details: ReportDetails) -> bool {
        let tags = details
            .tags
            .iter()
            .map(|(tag, value)| format!("{tag}={value}"));
        let level = match details.level {
            ReportLevel::Error => "error",
            ReportLevel::Warning => "warning",
        };
        let report: Vec<String> = tags.chain([level.to_owned()]).collect();
        self.all.lock().unwrap().push(report.join(" "));
        true
    }

    fn is_shutting_down(&self) -> bool {
        self.is_shutting_down.load(Ordering::SeqCst)
    }
}

/// Notes the values of each event as one line.
#[derive(Default)]
pub(crate) struct Counted(Mutex<Vec<String>>);

impl Counted {
    pub fn all(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

impl Telemetry for Counted {
    fn track_event(&self, name: &str, properties: serde_json::Map<String, Value>) {
        let values = properties
            .iter()
            .map(|(name, value)| format!("{name}={}", value.as_str().unwrap()));
        let line: Vec<String> = std::iter::once(name.to_owned()).chain(values).collect();
        self.0.lock().unwrap().push(line.join(" "));
    }

    fn report_handled_error(&self, _report: HandledError) {}

    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

/// The programs in a worktree, as a test plays them. None is looked for and none is ended.
#[derive(Default)]
pub(crate) struct FakeProcesses {
    calls: Mutex<Vec<String>>,
    paths: Mutex<Vec<String>>,
    reaped: Mutex<Vec<ReapedProcess>>,
    holders: Mutex<Vec<WorktreeHolder>>,
    on_reap: Mutex<Option<Hook>>,
}

impl FakeProcesses {
    /// The next reap ends these, after `hook`.
    pub fn reaps(&self, reaped: Vec<ReapedProcess>, hook: impl FnOnce() + Send + 'static) {
        *self.reaped.lock().unwrap() = reaped;
        *self.on_reap.lock().unwrap() = Some(Box::new(hook));
    }

    pub fn hold(&self, holders: Vec<WorktreeHolder>) {
        *self.holders.lock().unwrap() = holders;
    }

    /// The worktree of each call.
    pub fn paths(&self) -> Vec<String> {
        self.paths.lock().unwrap().clone()
    }

    /// `reap` and `holders`, each with the milliseconds it had.
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl WorktreeProcesses for FakeProcesses {
    fn reap<'a>(&'a self, path: &'a str, timeout: Duration) -> BoxFuture<'a, Vec<ReapedProcess>> {
        self.paths.lock().unwrap().push(path.to_owned());
        let call = format!("reap {}", timeout.as_millis());
        self.calls.lock().unwrap().push(call);
        let hook = self.on_reap.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        let reaped = std::mem::take(&mut *self.reaped.lock().unwrap());
        Box::pin(async move { reaped })
    }

    fn holders<'a>(
        &'a self,
        path: &'a str,
        timeout: Duration,
    ) -> BoxFuture<'a, Vec<WorktreeHolder>> {
        self.paths.lock().unwrap().push(path.to_owned());
        let call = format!("holders {}", timeout.as_millis());
        self.calls.lock().unwrap().push(call);
        let holders = self.holders.lock().unwrap().clone();
        Box::pin(async move { holders })
    }
}

/// Usage analytics nobody reads.
pub(crate) struct NoTelemetry;

impl Telemetry for NoTelemetry {
    fn track_event(&self, _name: &str, _properties: serde_json::Map<String, serde_json::Value>) {}

    fn report_handled_error(&self, _report: HandledError) {}

    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

/// Pull requests by their number. One whose address has `foreign` in it is another repository's.
#[derive(Default)]
pub(crate) struct FakePullRequests {
    states: Mutex<Vec<(f64, PRState)>>,
    asked: Mutex<Vec<String>>,
    availability: Mutex<CreatePullRequestAvailability>,
    head_location: Mutex<Option<PullRequestHeadLocation>>,
    /// Set for a host that never answers.
    pub hangs: std::sync::atomic::AtomicBool,
}

impl FakePullRequests {
    pub fn set_availability(&self, availability: CreatePullRequestAvailability) {
        *self.availability.lock().unwrap() = availability;
    }

    pub fn set_head_location(&self, location: Option<PullRequestHeadLocation>) {
        *self.head_location.lock().unwrap() = location;
    }

    pub fn set(&self, number: f64, state: PRState) {
        self.states.lock().unwrap().push((number, state));
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl PullRequests for FakePullRequests {
    fn state_by_number<'a>(
        &'a self,
        _repo_cwd: &'a str,
        number: f64,
    ) -> BoxFuture<'a, Result<Option<PRState>, Cause>> {
        self.asked.lock().unwrap().push(format!("state {number}"));
        let states = self.states.lock().unwrap();
        let state = states
            .iter()
            .find(|(known, _)| known.total_cmp(&number).is_eq())
            .map(|(_, state)| *state);
        let missing = || -> Cause { Arc::new(PlainError::new("gh not found")) };
        let hangs = self.hangs.load(std::sync::atomic::Ordering::SeqCst);
        Box::pin(async move {
            if hangs {
                std::future::pending::<()>().await;
            }
            state.map(Some).ok_or_else(missing)
        })
    }

    fn is_foreign_to<'a>(&'a self, url: &'a str, _repo_cwd: &'a str) -> BoxFuture<'a, bool> {
        self.asked.lock().unwrap().push(format!("foreign {url}"));
        Box::pin(async move { url.contains("foreign") })
    }

    fn create_availability<'a>(
        &'a self,
        _repo_cwd: &'a str,
    ) -> BoxFuture<'a, CreatePullRequestAvailability> {
        let availability = self.availability.lock().unwrap().clone();
        Box::pin(async { availability })
    }

    fn head_location<'a>(
        &'a self,
        _repo_cwd: &'a str,
        _repository: &'a str,
    ) -> BoxFuture<'a, Option<PullRequestHeadLocation>> {
        let location = self.head_location.lock().unwrap().clone();
        Box::pin(async { location })
    }
}

/// Moves a folder without a second try.
struct OneMove(FaultyDisk);

impl DirectoryMoves for OneMove {
    fn rename_with_retry<'a>(
        &'a self,
        from: &'a str,
        to: &'a str,
    ) -> BoxFuture<'a, Result<(), DiskError>> {
        let disk: &dyn WorktreeDisk = &self.0;
        let moved = disk.rename_path(from, to);
        Box::pin(async { moved })
    }

    fn is_transient(&self, code: &str) -> bool {
        ["EBUSY", "EPERM", "EACCES", "ENOTEMPTY"].contains(&code)
    }
}

/// The small files of the app, which a test can keep from being written.
#[derive(Default)]
pub(crate) struct FakeAppFiles {
    refuses: AtomicBool,
}

impl FakeAppFiles {
    pub fn refuse_writes(&self, refuses: bool) {
        self.refuses.store(refuses, Ordering::SeqCst);
    }
}

impl AppFiles for FakeAppFiles {
    fn read_file_tracked<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<String, DiskError>> {
        let disk: &dyn WorktreeDisk = &SystemFiles;
        let text = disk.read_utf8(path);
        Box::pin(async { text })
    }

    fn open_read_blocking_rename<'a>(&'a self, _path: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn safe_write_json(&self, path: &str, value: &Value, _source: &'static str) -> bool {
        if self.refuses.load(Ordering::SeqCst) {
            return false;
        }
        std::fs::create_dir_all(Path::new(path).parent().unwrap()).unwrap();
        let text = kangentic_shared_domain::js::stringify_pretty(value);
        std::fs::write(path, format!("{text}\n")).is_ok()
    }
}

/// `worktreeFoldersOf`, without the folders only a path names.
fn worktree_folders_of(tasks: &[Task]) -> HashSet<String> {
    tasks
        .iter()
        .filter_map(|task| task.worktree_folder.clone())
        .collect()
}

/// [`Worktrees`] over the git of this computer, and what a test can look at.
pub(crate) struct FakeWorktrees {
    pub worktrees: Worktrees,
    pub clock: Arc<FakeClock>,
    pub pull_requests: Arc<FakePullRequests>,
    pub reports: Arc<Reports>,
    pub app_files: Arc<FakeAppFiles>,
    pub processes: Arc<FakeProcesses>,
    pub counted: Arc<Counted>,
    /// The folders here that stand for the ones of the other computer.
    host: TempFolder,
}

impl FakeWorktrees {
    /// A folder of the other computer.
    pub fn host_folder(&self, name: &str) -> String {
        self.host.make_folder(name);
        self.host.at(name)
    }
}

pub(crate) fn fake_worktrees(disk: FaultyDisk) -> FakeWorktrees {
    fake_worktrees_on(Platform::current(), disk)
}

pub(crate) fn fake_worktrees_on(platform: Platform, disk: FaultyDisk) -> FakeWorktrees {
    fake_worktrees_starting(Arc::new(SystemProcesses), platform, disk)
}

/// A child that never was a process.
pub(crate) struct WithoutProcess;

impl ChildHandle for WithoutProcess {
    fn pid(&self) -> Option<u32> {
        None
    }

    fn exit_status(&self) -> ExitStatus {
        ExitStatus::default()
    }

    fn write_stdin(&self, _chunk: &[u8]) {}

    fn end_stdin(&self) {}

    fn kill(&self, _signal: Signal) -> bool {
        false
    }
}

/// What a program does that a test plays.
pub(crate) enum Played {
    /// It is not there.
    Gone,
    /// It prints this and ends well.
    Prints(String),
    /// It ends with this code, and with these words.
    Refuses(i64, &'static str),
}

type PlaysCommand = dyn Fn(&str) -> Option<Played> + Send + Sync;

/// The real programs, but for the commands that a test plays. A command is one line.
pub(crate) struct Programs(Box<PlaysCommand>);

impl Programs {
    pub fn playing(plays: impl Fn(&str) -> Option<Played> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self(Box::new(plays)))
    }

    pub fn without(refuses: impl Fn(&str) -> bool + Send + Sync + 'static) -> Arc<Self> {
        Self::playing(move |command| refuses(command).then_some(Played::Gone))
    }
}

impl Processes for Programs {
    fn spawn(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        let Some(played) = (self.0)(&format!("{command} {}", args.join(" "))) else {
            return SystemProcesses.spawn(command, args, options);
        };
        let ended = |code| ExitStatus {
            code: Some(code),
            signal: None,
        };
        let (tells, events) = tokio::sync::mpsc::unbounded_channel();
        for event in match played {
            Played::Gone => vec![
                ChildEvent::Failed(NodeError {
                    message: "spawn git ENOENT".to_owned(),
                    code: Some("ENOENT".to_owned()),
                }),
                ChildEvent::Close(ExitStatus::default()),
            ],
            Played::Prints(text) => vec![
                ChildEvent::Spawned,
                ChildEvent::Stdout(text.into_bytes()),
                ChildEvent::Exit(ended(0)),
                ChildEvent::Close(ended(0)),
            ],
            Played::Refuses(code, words) => vec![
                ChildEvent::Spawned,
                ChildEvent::Stderr(words.as_bytes().to_vec()),
                ChildEvent::Exit(ended(code)),
                ChildEvent::Close(ended(code)),
            ],
        } {
            tells.send(event).unwrap();
        }
        Child {
            handle: Arc::new(WithoutProcess),
            events,
        }
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        SystemProcesses.signal(target, signal)
    }

    fn end_tree(&self, pid: u32) -> Child {
        SystemProcesses.end_tree(pid)
    }
}

/// The same, where a program is started by these.
pub(crate) fn fake_worktrees_starting(
    programs: Arc<dyn Processes>,
    platform: Platform,
    disk: FaultyDisk,
) -> FakeWorktrees {
    fake_worktrees_since(0, programs, platform, disk)
}

/// The same, in a run of the app that began at this time.
pub(crate) fn fake_worktrees_since(
    began_at: i64,
    programs: Arc<dyn Processes>,
    platform: Platform,
    disk: FaultyDisk,
) -> FakeWorktrees {
    let files = Arc::new(SystemFiles);
    let clock = Arc::new(FakeClock(Mutex::new(began_at)));
    let reports = Arc::new(Reports::default());
    let policy = UtilityRestartPolicy::new(
        line_count_policy_options(),
        Arc::new(NoTelemetry),
        Arc::default(),
    );
    let parts = GitParts {
        off_main: Arc::new(OffMain::new(programs, platform, None)),
        files: files.clone(),
        platform,
        environment: Arc::new(process_environment),
        current_directory: Arc::new(|| Some(std::env::current_dir().ok()?.to_str()?.to_owned())),
        look_up: look_up_on_path(files, Arc::new(process_environment), platform),
        clock: Arc::clone(&clock) as _,
        reports: Arc::clone(&reports) as _,
        start_line_count_worker: Arc::new(|| Err(PlainError::new("the test has no worker"))),
        line_count_policy: policy,
        resolve_shell_launch: Arc::new(|command: &str| ShellLaunch {
            file: command.to_owned(),
            args: Vec::new(),
            shell: true,
        }),
    };
    let git = Git::waiting_for_origin(parts, LONG_ENOUGH);
    let pull_requests = Arc::new(FakePullRequests::default());
    let app_files = Arc::new(FakeAppFiles::default());
    let processes = Arc::new(FakeProcesses::default());
    let counted = Arc::new(Counted::default());
    let policy = UtilityRestartPolicy::new(
        worktree_copy_policy_options(),
        Arc::new(NoTelemetry),
        Arc::default(),
    );
    let copy_disk: Arc<dyn WorktreeDisk> = Arc::new(disk.clone());
    let no_worker = Arc::new(|| Err(PlainError::new("the test has no worker")));
    let worktrees = Worktrees::new(WorktreesParts {
        git,
        processes: Arc::clone(&processes) as _,
        telemetry: Arc::clone(&counted) as _,
        copy_client: Arc::new(WorktreeCopyClient::new(
            no_worker, policy, copy_disk, platform,
        )),
        directory_moves: Arc::new(OneMove(disk.clone())),
        disk: Arc::new(disk),
        pull_requests: Arc::clone(&pull_requests) as _,
        app_files: Arc::clone(&app_files) as _,
        worktree_folders_of,
    });
    FakeWorktrees {
        worktrees,
        clock,
        pull_requests,
        reports,
        app_files,
        processes,
        counted,
        host: TempFolder::new(),
    }
}

/// [`fake_worktrees`] where nothing fails.
pub(crate) fn real_worktrees() -> Worktrees {
    fake_worktrees(FaultyDisk::default()).worktrees
}

/// [`fake_worktrees`] where this git answers for every [`FakeWorktrees::host_folder`].
pub(crate) fn fake_worktrees_at_host(host: &Arc<ScriptedRemote>) -> FakeWorktrees {
    fake_worktrees_at_host_on(host, FaultyDisk::default())
}

/// The same, where this disk has the folders.
pub(crate) fn fake_worktrees_at_host_on(
    host: &Arc<ScriptedRemote>,
    disk: FaultyDisk,
) -> FakeWorktrees {
    let fake = fake_worktrees(disk);
    let root = fake.host.path();
    let host = Arc::clone(host);
    fake.worktrees
        .git()
        .set_remote_git_resolver(Some(Arc::new(move |directory| {
            directory
                .starts_with(&root)
                .then(|| Arc::clone(&host) as Arc<dyn RemoteGitRunner>)
        })));
    fake
}

/// What the git of another computer does with a command.
#[derive(Debug, Clone)]
pub(crate) enum Said {
    Prints(String),
    /// It ends with code 1, and says so. Without a word that would count as an answer.
    Refuses,
    /// It ends with this code, and with these words.
    RefusesWith(i64, &'static str),
    /// The computer cannot be asked.
    Down(&'static str),
}

type Answer = dyn Fn(&[String]) -> Result<RemoteGitResult, &'static str> + Send + Sync;

/// Git on another computer, as a test plays it.
pub(crate) struct ScriptedRemote {
    answer: Box<Answer>,
    asked: Mutex<Vec<String>>,
    timeouts: Mutex<Vec<Option<Duration>>>,
}

impl ScriptedRemote {
    fn new(
        answer: impl Fn(&[String]) -> Result<RemoteGitResult, &'static str> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            answer: Box::new(answer),
            asked: Mutex::default(),
            timeouts: Mutex::default(),
        })
    }

    /// Answers each command, given as one line.
    pub fn playing(answer: impl Fn(&str) -> Said + Send + Sync + 'static) -> Arc<Self> {
        Self::new(move |args| {
            let (code, stdout, stderr) = match answer(&args.join(" ")) {
                Said::Prints(text) => (0, text.into_bytes(), ""),
                Said::Refuses => (1, Vec::new(), "fatal: no"),
                Said::RefusesWith(code, words) => (code, Vec::new(), words),
                Said::Down(reason) => return Err(reason),
            };
            Ok(RemoteGitResult {
                code,
                stdout,
                stderr: stderr.to_owned(),
            })
        })
    }

    /// One that prints, or cannot be asked.
    pub fn answering(
        answer: impl Fn(&str) -> Result<String, &'static str> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Self::playing(move |line| answer(line).map_or_else(Said::Down, Said::Prints))
    }

    /// The real git, in this folder.
    pub fn running_git_in(folder: &str) -> Arc<Self> {
        let folder = folder.to_owned();
        Self::new(move |args| {
            let output = run_git(&folder, args);
            Ok(RemoteGitResult {
                code: output.status.code().unwrap().into(),
                stdout: output.stdout,
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            })
        })
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    /// How long each command had.
    pub fn timeouts(&self) -> Vec<Option<Duration>> {
        self.timeouts.lock().unwrap().clone()
    }

    fn unanswered<T: Send + 'static>() -> RemoteAnswer<'static, T> {
        Box::pin(async { Err(PlainError::new("the test gave no answer").into()) })
    }
}

impl RemoteGitRunner for ScriptedRemote {
    fn run<'a>(
        &'a self,
        args: &'a [String],
        timeout: Option<Duration>,
    ) -> RemoteAnswer<'a, RemoteGitResult> {
        self.timeouts.lock().unwrap().push(timeout);
        self.asked.lock().unwrap().push(args.join(" "));
        let answer = (self.answer)(args);
        Box::pin(async move {
            answer.map_err(|reason| RemoteGitUnavailableError::new(reason, None).into())
        })
    }

    fn read_object<'a>(
        &'a self,
        _object_name: &'a str,
        _options: &'a GitObjectReadOptions,
    ) -> RemoteAnswer<'a, GitObjectRead> {
        Self::unanswered()
    }

    fn read_working_file<'a>(
        &'a self,
        _relative_path: &'a str,
        _max_bytes: u64,
    ) -> RemoteAnswer<'a, RemoteWorkingFile> {
        Self::unanswered()
    }

    fn count_untracked<'a>(
        &'a self,
        _relative_paths: &'a [String],
    ) -> RemoteAnswer<'a, Vec<RemoteLineCount>> {
        Self::unanswered()
    }

    fn fingerprint(&self) -> RemoteAnswer<'_, String> {
        Self::unanswered()
    }
}

/// A task with this number, whose id starts with `aaaa1111`.
pub(crate) fn task(number: u32) -> Task {
    let task = r#"{
        "id": "aaaa1111-0000-4000-8000-000000000000", "display_id": 0, "title": "Fix the login",
        "description": "", "issue_links": [], "artifacts": [], "swimlane_id": "lane", "position": 0,
        "agent": null, "session_id": null, "worktree_path": null, "worktree_folder": null,
        "worktree_skip_reason": null, "branch_name": null, "pr_number": null, "pr_url": null,
        "pr_state": null, "pr_merge_readiness": null, "pr_head_sha": null, "pr_head_branch": null,
        "pr_head_repository": null, "pr_maintainer_can_push": null, "pr_head_local_sha": null,
        "head_sha": null, "pushed_branch": null, "external_id": null, "external_source": null,
        "external_url": null, "base_branch": null, "resolved_base_branch": null, "use_worktree": null,
        "labels": [], "priority": 0, "model_override": null, "effort_override": null,
        "agent_override": null, "permission_mode": null, "auto_command": null, "profile_id": null,
        "run_mode": "agent", "automations_disabled": false, "workflow_id": null,
        "workflow_project_id": null, "route_start_swimlane_id": null, "route_last_swimlane_id": null,
        "skipped_swimlane_ids": [], "wait_swimlane_ids": [], "canvas_x": null, "canvas_y": null,
        "plan_approval": null, "attachment_count": 0, "auto_command_state": null,
        "auto_command_text": null, "auto_command_error": null, "auto_command_at": null,
        "detail_view_state": null, "archived_at": null, "created_at": "", "updated_at": ""
    }"#;
    let mut task: Task = serde_json::from_str(task).unwrap();
    task.display_id = number.into();
    task
}
