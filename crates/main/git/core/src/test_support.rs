//! What the tests here share: programs that only exist in a test, and repositories that a test throws away.

use std::collections::VecDeque;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::which::look_up_on_path;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files, SystemFiles};
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, CliStopMode, ExitStatus, Processes, Signal, SignalError,
    SignalTarget, SpawnOptions, SystemProcesses,
};
use kangentic_agent_common::shared::child_env::{Environment, process_environment};
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecCommand, ExecError, ExecOutput, HostExecRequest,
};
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails, ReportLevel};
use tokio::sync::mpsc::{self, UnboundedSender};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use crate::error::{GitError, PlainError};
use crate::git::{Git, GitParts};
use crate::git_object_reader::{GitObjectRead, GitObjectReadOptions};
use crate::line_count::line_count_client::{StartLineCountWorker, line_count_policy_options};
use crate::remote_git::{
    RemoteAnswer, RemoteGitResult, RemoteGitRunner, RemoteLineCount, RemoteWorkingFile,
};
use crate::spawn_with_abort::ShellLaunch;

/// The lines this thread writes to the log, each behind its level.
pub(crate) struct Log {
    lines: Arc<Mutex<Vec<String>>>,
    _listening: tracing::subscriber::DefaultGuard,
}

impl Log {
    /// Every other thread has a listener too, whose lines nobody reads. Without it, a test that reaches a log line first
    /// makes `tracing` remember for all threads that nobody listens.
    pub fn listen() -> Self {
        static EVERY_THREAD_LISTENS: Once = Once::new();
        EVERY_THREAD_LISTENS
            .call_once(|| tracing::subscriber::set_global_default(Lines(None)).unwrap());
        let lines = Arc::default();
        Self {
            _listening: tracing::subscriber::set_default(Lines(Some(Arc::clone(&lines)))),
            lines,
        }
    }

    /// The lines since the last call, with each time that was taken as `0ms`.
    pub fn take(&self) -> Vec<String> {
        let lines = std::mem::take(&mut *self.lines.lock().unwrap());
        lines.iter().map(|line| without_times(line)).collect()
    }

    /// Whether a line since the last [`Log::take`] begins so.
    pub fn assert_has(&self, start: &str) {
        let lines = self.take();
        assert!(
            lines.iter().any(|line| line.starts_with(start)),
            "{start}\nis not in\n{}",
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

/// Keeps every line, or none.
struct Lines(Option<Arc<Mutex<Vec<String>>>>);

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
        if let Some(lines) = &self.0 {
            let line = format!("{} {}", event.metadata().level(), message.0);
            lines.lock().unwrap().push(line);
        }
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// What was asked of a [`FakeChild`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Asked {
    Write(String),
    EndStdin,
    Kill(Signal),
    StopTree(CliStopMode),
}

/// A child a test plays.
pub(crate) struct FakeChild {
    line: String,
    pub options: SpawnOptions,
    pid: Option<u32>,
    hosted: bool,
    status: Mutex<ExitStatus>,
    asked: Mutex<Vec<Asked>>,
    events: Mutex<Option<UnboundedSender<ChildEvent>>>,
}

impl FakeChild {
    pub fn tell(&self, event: ChildEvent) {
        if let ChildEvent::Exit(status) = &event {
            *self.status.lock().unwrap() = status.clone();
        }
        if let Some(events) = &*self.events.lock().unwrap() {
            let _ = events.send(event);
        }
    }

    /// Nothing comes any more, not even that it ended.
    pub fn falls_silent(&self) {
        self.events.lock().unwrap().take();
    }

    pub fn prints(&self, text: &str) {
        self.tell(ChildEvent::Stdout(text.as_bytes().to_vec()));
    }

    pub fn complains(&self, text: &str) {
        self.tell(ChildEvent::Stderr(text.as_bytes().to_vec()));
    }

    /// `exit` and then `close`.
    pub fn exits(&self, code: i64) {
        let status = ExitStatus {
            code: Some(code),
            signal: None,
        };
        self.tell(ChildEvent::Exit(status.clone()));
        self.tell(ChildEvent::Close(status));
    }

    pub fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }
}

impl ChildHandle for FakeChild {
    fn pid(&self) -> Option<u32> {
        self.pid
    }

    fn exit_status(&self) -> ExitStatus {
        self.status.lock().unwrap().clone()
    }

    fn write_stdin(&self, chunk: &[u8]) {
        let text = String::from_utf8_lossy(chunk).into_owned();
        self.asked.lock().unwrap().push(Asked::Write(text));
    }

    fn end_stdin(&self) {
        self.asked.lock().unwrap().push(Asked::EndStdin);
    }

    fn kill(&self, signal: Signal) -> bool {
        self.asked.lock().unwrap().push(Asked::Kill(signal));
        true
    }

    fn is_hosted(&self) -> bool {
        self.hosted
    }

    fn stop_tree(&self, mode: CliStopMode) {
        self.asked.lock().unwrap().push(Asked::StopTree(mode));
    }
}

/// Hands out a [`FakeChild`] for each start, with the number 4321 unless told otherwise.
pub(crate) struct FakeProcesses {
    started: Mutex<Vec<Arc<FakeChild>>>,
    signals: Mutex<Vec<(SignalTarget, Option<Signal>)>>,
    pid: Mutex<Option<u32>>,
}

impl FakeProcesses {
    fn start(&self, command: &str, args: &[String], options: &SpawnOptions, hosted: bool) -> Child {
        let (events, receiver) = mpsc::unbounded_channel();
        let fake = Arc::new(FakeChild {
            line: [&[command.to_owned()], args].concat().join(" "),
            options: options.clone(),
            pid: *self.pid.lock().unwrap(),
            hosted,
            status: Mutex::default(),
            asked: Mutex::default(),
            events: Mutex::new(Some(events)),
        });
        self.started.lock().unwrap().push(Arc::clone(&fake));
        Child {
            handle: fake,
            events: receiver,
        }
    }

    pub fn give_pid(&self, pid: Option<u32>) {
        *self.pid.lock().unwrap() = pid;
    }

    pub fn started(&self) -> Vec<Arc<FakeChild>> {
        self.started.lock().unwrap().clone()
    }

    /// The newest child.
    pub fn last(&self) -> Arc<FakeChild> {
        self.started().pop().unwrap()
    }

    /// Every start as one line.
    pub fn lines(&self) -> Vec<String> {
        self.started()
            .iter()
            .map(|child| child.line.clone())
            .collect()
    }

    pub fn signals(&self) -> Vec<(SignalTarget, Option<Signal>)> {
        self.signals.lock().unwrap().clone()
    }
}

impl Processes for FakeProcesses {
    fn spawn(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        self.start(command, args, options, false)
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        self.signals.lock().unwrap().push((target, signal));
        Ok(())
    }
}

/// A clock a test sets.
#[derive(Default)]
pub(crate) struct FakeClock(Mutex<i64>);

impl FakeClock {
    pub fn advance(&self, milliseconds: i64) {
        *self.0.lock().unwrap() += milliseconds;
    }

    pub fn set(&self, now_ms: i64) {
        *self.0.lock().unwrap() = now_ms;
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        *self.0.lock().unwrap()
    }
}

/// Notes each report as its tags and its level: `stage=refs_read source=git_worktree warning`.
#[derive(Default)]
pub(crate) struct Reports(Mutex<Vec<String>>);

impl Reports {
    pub fn all(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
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
        self.0.lock().unwrap().push(report.join(" "));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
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

/// A clock that goes with tokio's, which a test holds.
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

fn line_count_policy() -> UtilityRestartPolicy {
    UtilityRestartPolicy::new(
        line_count_policy_options(),
        Arc::new(NoTelemetry),
        Arc::default(),
    )
}

/// A disk where every file has the same contents, except the ones that fail.
pub(crate) struct ScriptedFiles {
    size: u64,
    contents: Vec<u8>,
    failing: Vec<(&'static str, i32)>,
    is_slow: bool,
    /// After so many looks a path is there and cannot be looked at.
    shuts_after: usize,
    /// How many are open, and the most that were.
    open: Mutex<(usize, usize)>,
    looks: AtomicUsize,
}

impl ScriptedFiles {
    /// Files of this size, with these bytes in them.
    pub fn holding(size: u64, contents: &[u8]) -> Self {
        Self {
            size,
            contents: contents.to_vec(),
            failing: Vec::new(),
            is_slow: false,
            shuts_after: usize::MAX,
            open: Mutex::default(),
            looks: AtomicUsize::new(0),
        }
    }

    /// A file whose name ends with this cannot be read, for the system's reason.
    pub fn failing(mut self, name: &'static str, os_error: i32) -> Self {
        self.failing.push((name, os_error));
        self
    }

    /// Each read takes a while.
    pub fn slow(mut self) -> Self {
        self.is_slow = true;
        self
    }

    /// After so many looks no path can be looked at.
    pub fn shutting_after(mut self, looks: usize) -> Self {
        self.shuts_after = looks;
        self
    }

    /// `EBUSY`
    pub const fn busy() -> i32 {
        if cfg!(windows) { 32 } else { 16 }
    }

    /// `EPERM`
    pub const fn denied() -> i32 {
        if cfg!(windows) { 5 } else { 1 }
    }

    /// `ENOENT`
    pub const fn gone() -> i32 {
        2
    }

    pub fn most_open_at_once(&self) -> usize {
        self.open.lock().unwrap().1
    }

    /// How often a file was looked at.
    pub fn looks(&self) -> usize {
        self.looks.load(Ordering::SeqCst)
    }
}

macro_rules! on_the_real_disk {
    ($(fn $name:ident($($argument:ident: $type:ty),*) -> $answer:ty;)+) => {
        $(fn $name(&self, $($argument: $type),*) -> $answer {
            SystemFiles.$name($($argument),*)
        })+
    };
}

impl Files for ScriptedFiles {
    /// Every path is a file, but one that ends with a separator or has no dot is a folder.
    fn stat(&self, path: &str) -> std::io::Result<FileStat> {
        if self.looks.fetch_add(1, Ordering::SeqCst) >= self.shuts_after {
            return Err(std::io::Error::from_raw_os_error(Self::denied()));
        }
        let is_file = path.contains('.');
        Ok(FileStat {
            kind: if is_file {
                EntryKind::File
            } else {
                EntryKind::Directory
            },
            size: self.size,
            modified_ns: 0,
            inode: 0,
            owner: None,
            mode: None,
        })
    }

    fn read(&self, path: &str) -> std::io::Result<Vec<u8>> {
        self.read_start(path, self.contents.len())
    }

    fn read_start(&self, path: &str, length: usize) -> std::io::Result<Vec<u8>> {
        if let Some((_, error)) = self.failing.iter().find(|(name, _)| path.ends_with(name)) {
            return Err(std::io::Error::from_raw_os_error(*error));
        }
        {
            let mut open = self.open.lock().unwrap();
            open.0 += 1;
            open.1 = open.1.max(open.0);
        }
        if self.is_slow {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.open.lock().unwrap().0 -= 1;
        Ok(self.contents[..length.min(self.contents.len())].to_vec())
    }

    on_the_real_disk! {
        fn link_stat(path: &str) -> std::io::Result<FileStat>;
        fn real_path(path: &str) -> std::io::Result<String>;
        fn identity(path: &str) -> std::io::Result<FileIdentity>;
        fn is_executable(path: &str) -> bool;
        fn names_in(directory: &str) -> std::io::Result<Vec<String>>;
        fn write(path: &str, contents: &[u8]) -> std::io::Result<()>;
        fn copy(from: &str, to: &str) -> std::io::Result<()>;
        fn rename(from: &str, to: &str) -> std::io::Result<()>;
        fn remove_file(path: &str) -> std::io::Result<()>;
        fn remove_directory(path: &str) -> std::io::Result<()>;
        fn remove_tree(path: &str) -> std::io::Result<()>;
        fn create_directories(path: &str) -> std::io::Result<()>;
        fn create_private_directory(path: &str) -> std::io::Result<()>;
        fn make_private(directory: &str) -> std::io::Result<()>;
        fn create_temp_directory(prefix: &str) -> std::io::Result<String>;
    }
}

/// An answer to one run, in place of a program.
pub(crate) type RunAnswer = Result<ExecOutput, ExecError>;

pub(crate) fn printed(stdout: &str) -> RunAnswer {
    Ok(ExecOutput {
        stdout: stdout.to_owned(),
        stderr: String::new(),
    })
}

/// A [`Git`] that starts nothing. Each run to the end takes the next answer, and a run that streams is a
/// [`FakeChild`].
pub(crate) struct FakeGit {
    pub git: Git,
    pub processes: Arc<FakeProcesses>,
    pub clock: Arc<FakeClock>,
    pub reports: Arc<Reports>,
    answers: Arc<Mutex<VecDeque<RunAnswer>>>,
    requests: Arc<Mutex<Vec<HostExecRequest>>>,
    environment: Arc<Mutex<Environment>>,
    on_path: Arc<Mutex<Vec<String>>>,
    look_ups: Arc<AtomicUsize>,
    folder: Arc<Mutex<Option<String>>>,
}

impl FakeGit {
    /// The folder the app was started in is gone.
    pub fn lose_the_current_directory(&self) {
        self.folder.lock().unwrap().take();
    }

    pub fn answer(&self, answer: RunAnswer) {
        self.answers.lock().unwrap().push_back(answer);
    }

    pub fn requests(&self) -> Vec<HostExecRequest> {
        self.requests.lock().unwrap().clone()
    }

    /// Every run to the end as one line.
    pub fn lines(&self) -> Vec<String> {
        self.requests()
            .iter()
            .map(|request| match &request.command {
                ExecCommand::Line(line) => line.clone(),
                ExecCommand::File { file, args } => [std::slice::from_ref(file), args.as_slice()]
                    .concat()
                    .join(" "),
            })
            .collect()
    }

    pub fn set_environment(&self, entries: &[(&str, &str)]) {
        *self.environment.lock().unwrap() = entries
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
    }

    pub fn put_on_path(&self, programs: &[&str]) {
        *self.on_path.lock().unwrap() = programs
            .iter()
            .map(|program| (*program).to_owned())
            .collect();
    }

    /// How often the search path was read.
    pub fn look_ups(&self) -> usize {
        self.look_ups.load(Ordering::SeqCst)
    }

    /// Whether the programs that stream run in the host.
    pub fn host_children(&self, hosted: bool) {
        let processes = Arc::clone(&self.processes);
        self.git.parts().off_main.set_cli_spawner(hosted.then(|| {
            Arc::new(
                move |command: &str, args: &[String], options: &SpawnOptions| {
                    processes.start(command, args, options, true)
                },
            ) as _
        }));
    }
}

pub(crate) fn fake_git() -> FakeGit {
    fake_git_on(Platform::Linux)
}

pub(crate) fn fake_git_on(platform: Platform) -> FakeGit {
    let start = Arc::new(|| Err(PlainError::new("the test has no worker")));
    fake_git_over(platform, Arc::new(SystemFiles), start)
}

/// A [`fake_git`] with this disk, and this worker to count lines.
pub(crate) fn fake_git_over(
    platform: Platform,
    files: Arc<dyn Files>,
    start_line_count_worker: StartLineCountWorker,
) -> FakeGit {
    let processes = Arc::new(FakeProcesses {
        started: Mutex::default(),
        signals: Mutex::default(),
        pid: Mutex::new(Some(4321)),
    });
    let off_main = OffMain::new(Arc::clone(&processes) as _, platform, None);
    let answers = Arc::new(Mutex::new(VecDeque::<RunAnswer>::new()));
    let requests = Arc::new(Mutex::new(Vec::new()));
    {
        let (answers, requests) = (Arc::clone(&answers), Arc::clone(&requests));
        off_main.set_executor(Some(Arc::new(move |request, _budget| {
            requests.lock().unwrap().push(request);
            let answer = answers.lock().unwrap().pop_front();
            let answer = answer
                .unwrap_or_else(|| Err(ExecError::Other("the test gave no answer".to_owned())));
            Box::pin(async move { answer })
        })));
    }
    let clock = Arc::new(FakeClock::default());
    let reports = Arc::new(Reports::default());
    let environment = Arc::new(Mutex::new(Environment::default()));
    let on_path = Arc::new(Mutex::new(Vec::<String>::new()));
    let look_ups = Arc::new(AtomicUsize::new(0));
    let folder = Arc::new(Mutex::new(current_directory()));
    let git = Git::new(GitParts {
        off_main: Arc::new(off_main),
        files,
        platform,
        environment: {
            let environment = Arc::clone(&environment);
            Arc::new(move || environment.lock().unwrap().clone())
        },
        current_directory: {
            let folder = Arc::clone(&folder);
            Arc::new(move || folder.lock().unwrap().clone())
        },
        look_up: {
            let (on_path, look_ups) = (Arc::clone(&on_path), Arc::clone(&look_ups));
            Arc::new(move |_program| {
                look_ups.fetch_add(1, Ordering::SeqCst);
                let found = on_path.lock().unwrap().clone();
                Box::pin(async move { found })
            })
        },
        clock: Arc::clone(&clock) as _,
        reports: Arc::clone(&reports) as _,
        start_line_count_worker,
        line_count_policy: line_count_policy(),
        resolve_shell_launch: Arc::new(shell_line),
    });
    FakeGit {
        git,
        processes,
        clock,
        reports,
        answers,
        requests,
        environment,
        on_path,
        look_ups,
        folder,
    }
}

fn current_directory() -> Option<String> {
    Some(std::env::temp_dir().to_str().unwrap().to_owned())
}

/// The shell takes a command as it is. One that starts with `wsl ` gets a program and its arguments.
fn shell_line(command: &str) -> ShellLaunch {
    if let Some(line) = command.strip_prefix("wsl ") {
        return ShellLaunch {
            file: "wsl.exe".to_owned(),
            args: vec!["-e".to_owned(), line.to_owned()],
            shell: false,
        };
    }
    ShellLaunch {
        file: command.to_owned(),
        args: Vec::new(),
        shell: true,
    }
}

/// The git of this computer.
pub(crate) fn real_git() -> Git {
    real_git_with().0
}

/// [`real_git`], and what it reports.
pub(crate) fn real_git_with() -> (Git, Arc<Reports>) {
    real_git_over(Arc::default())
}

/// [`real_git`] at the time of this clock.
pub(crate) fn real_git_at(clock: Arc<FakeClock>) -> Git {
    real_git_over(clock).0
}

fn real_git_over(clock: Arc<FakeClock>) -> (Git, Arc<Reports>) {
    let platform = Platform::current();
    let files = Arc::new(SystemFiles);
    let reports = Arc::new(Reports::default());
    let git = Git::new(GitParts {
        off_main: Arc::new(OffMain::new(Arc::new(SystemProcesses), platform, None)),
        files: files.clone(),
        platform,
        environment: Arc::new(process_environment),
        current_directory: Arc::new(current_directory),
        look_up: look_up_on_path(files, Arc::new(process_environment), platform),
        clock,
        reports: Arc::clone(&reports) as _,
        start_line_count_worker: Arc::new(|| Err(PlainError::new("the test has no worker"))),
        line_count_policy: line_count_policy(),
        resolve_shell_launch: Arc::new(shell_line),
    });
    (git, reports)
}

/// Git on another computer, as a test plays it.
#[derive(Default)]
pub(crate) struct FakeRemote {
    answers: Mutex<VecDeque<Result<RemoteGitResult, GitError>>>,
    asked: Mutex<Vec<String>>,
}

impl FakeRemote {
    /// One that has every folder whose name starts with `prefix`.
    pub fn answering_for(git: &Git, prefix: &'static str) -> Arc<Self> {
        let remote = Arc::new(Self::default());
        let runner = Arc::clone(&remote);
        git.set_remote_git_resolver(Some(Arc::new(move |directory| {
            directory
                .starts_with(prefix)
                .then(|| Arc::clone(&runner) as Arc<dyn RemoteGitRunner>)
        })));
        remote
    }

    pub fn answer(&self, result: RemoteGitResult) {
        self.answers.lock().unwrap().push_back(Ok(result));
    }

    pub fn fail(&self, error: GitError) {
        self.answers.lock().unwrap().push_back(Err(error));
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    fn unanswered<T: Send + 'static>(&self, asked: String) -> RemoteAnswer<'_, T> {
        self.asked.lock().unwrap().push(asked);
        Box::pin(async { Err(GitError::from(PlainError::new("the test gave no answer"))) })
    }
}

impl RemoteGitRunner for FakeRemote {
    fn run<'a>(
        &'a self,
        args: &'a [String],
        timeout: Option<Duration>,
    ) -> RemoteAnswer<'a, RemoteGitResult> {
        let limit = timeout.map_or_else(String::new, |timeout| format!(" ({timeout:?})"));
        self.asked
            .lock()
            .unwrap()
            .push(format!("{}{limit}", args.join(" ")));
        let answer = self.answers.lock().unwrap().pop_front();
        Box::pin(async {
            answer.unwrap_or_else(|| Err(PlainError::new("the test gave no answer").into()))
        })
    }

    fn read_object<'a>(
        &'a self,
        object_name: &'a str,
        _options: &'a GitObjectReadOptions,
    ) -> RemoteAnswer<'a, GitObjectRead> {
        self.unanswered(format!("object {object_name}"))
    }

    fn read_working_file<'a>(
        &'a self,
        relative_path: &'a str,
        _max_bytes: u64,
    ) -> RemoteAnswer<'a, RemoteWorkingFile> {
        self.unanswered(format!("file {relative_path}"))
    }

    fn count_untracked<'a>(
        &'a self,
        relative_paths: &'a [String],
    ) -> RemoteAnswer<'a, Vec<RemoteLineCount>> {
        self.unanswered(format!("count {}", relative_paths.join(" ")))
    }

    fn fingerprint(&self) -> RemoteAnswer<'_, String> {
        self.unanswered("fingerprint".to_owned())
    }
}

/// A repository with the branch `main` in a temp folder, which goes with it.
pub(crate) struct Repository {
    /// The real path. Windows can name the temp folder in its short form, and git answers with the long one.
    path: String,
    _folder: tempfile::TempDir,
}

impl Repository {
    fn empty() -> Self {
        let folder = tempfile::Builder::new()
            .prefix("git-core-")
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

    pub fn new() -> Self {
        let repository = Self::empty();
        repository.git(&["init", "-q", "-b", "main"]);
        repository.configure();
        repository
    }

    /// Written to the file, because a start of git is slow on a busy computer.
    fn configure(&self) {
        let path = Path::new(&self.path).join(".git/config");
        let settings = "[user]\n\temail = dev@example.com\n\tname = Dev\n\
                        [core]\n\tautocrlf = false\n[commit]\n\tgpgsign = false\n";
        let before = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, format!("{before}{settings}")).unwrap();
    }

    pub fn path(&self) -> String {
        self.path.clone()
    }

    pub fn at(&self, relative_path: &str) -> String {
        Path::new(&self.path)
            .join(relative_path)
            .to_str()
            .unwrap()
            .to_owned()
    }

    pub fn write(&self, relative_path: &str, contents: &[u8]) {
        let path = Path::new(&self.path).join(relative_path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    /// Runs git here, and gives what it printed.
    pub fn git(&self, args: &[&str]) -> String {
        git_in(Path::new(&self.path), args)
    }

    /// Commits a new file, and gives the id of the commit.
    pub fn commit_file(&self, message: &str) -> String {
        self.write(
            &format!("{}.txt", message.replace(' ', "-")),
            message.as_bytes(),
        );
        self.commit(message);
        self.git(&["rev-parse", "HEAD"]).trim().to_owned()
    }

    /// A clone of it, in a temp folder of its own.
    pub fn clone_here(&self) -> Self {
        let clone = Self::empty();
        clone.git(&["clone", "-q", &self.path(), "."]);
        clone.configure();
        clone
    }

    /// Commits everything.
    pub fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }
}

pub(crate) fn git_in(folder: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(folder)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// The cases of several recordings, one after the other.
pub fn load_all(fixtures: &[&str]) -> Vec<kangentic_port_fixtures::Case> {
    let load = |fixture: &&str| kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture);
    fixtures.iter().flat_map(load).collect()
}
