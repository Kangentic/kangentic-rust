//! The error reports of the core: who decides what goes out, what a report says of this run, and who sends it.
//!
//! There is one in a process. `Log` and its like in `outside.rs` pass on to it, so the parts of the core know nothing of
//! it. It starts with the service of the program, after the board. What the core caught before that waits here, and what a
//! program wrote down in an earlier run is sent at once, on a thread of its own (`failures.rs`).

#[cfg(test)]
mod own_process_tests;

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime};

use kangentic_agent_common::Platform as AgentPlatform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::shared::project_roots::ProjectRoots;
use kangentic_agent_common::utility_process::stderr_tail::path_pattern;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::client_id::cached_client_id;
use kangentic_analytics::analytics::crash_notice::CrashNoticeHolder;
use kangentic_analytics::analytics::error_reporting::{
    ErrorReporting, ErrorSink, ErrorSinkOff, ReportSurroundings, ReportedApp, is_ignored_error,
};
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics::analytics::os_props::{ThisSystem, read_operating_system_props};
use kangentic_analytics::analytics::redact::ReplaceFolder;
use kangentic_analytics::analytics::run_state::{
    MachineReadings, RunState, RunStateSource, Tags, Unreadable, WindowReading,
};
use kangentic_analytics::analytics::run_uptime::{PreviousRun, RunUptime};
use kangentic_analytics::analytics::usage::{BackgroundFlagWriter, UsageAnalytics};
use kangentic_analytics::outside::{self as analytics, Clock as _};
use kangentic_browser_pane::{ProcessFailure, ProcessKind};
use kangentic_browser_sessions::host::machine_state::{CpuSpeedLimits, WakeClock};
use kangentic_config::config::atomic_write_json;
use kangentic_config::databases::SoftDatabase;
use kangentic_config::disk::LocalDisk;
use kangentic_config::outside::ShutdownState;
use kangentic_crash_reports::{
    OWN_FOLDER, Place, ProgramName, Spool, is_crash, is_release, without_panic_words,
};
use kangentic_diagnostics::lag::sqlite_busy::{
    PtyHostHeld, RetrievalWriteHolds, SQLITE_BUSY_LOOKBACK_MS, SQLITE_BUSY_REPORT_DELAY_MS,
};
use kangentic_diagnostics::memory::descriptor_table::{DescriptorTable, SystemDescriptors};
use kangentic_error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts, error_name_of,
};
use kangentic_error_sender::{
    GonePage, Pace, PageError, PageFailure, Seen, Sender, SenderError, Setup, System, as_of,
};
use kangentic_pty_host::host_transport::UtilityHostTransport;
use kangentic_pty_host::protocol::PANIC;
use kangentic_pty_host::scheduling_gap::SchedulingGap;
use kangentic_run_guard::RunGuard;
use kangentic_shared_types::CrashRecord;
use kangentic_startup::quit::{HARD_SHUTDOWN_DEADLINE, QuitCause, ShutdownFlag};
use kangentic_startup::running::outside::SettingsReports;
use serde_json::Value;
use tokio::runtime::Handle;

use super::desk::Desk;
use super::git::NoUsage;
use super::startup::app_program::{CLIENT_ID_FILE, RUN_UPTIME_FILE, facts};
use super::startup::from_app::from_app;
use crate::failures;
use crate::messages::PageFailed;
use kangentic_window::link::WindowLink;
use kangentic_window_link::Standing;

/// The name of the app in a report, which the release starts with.
const APP_NAME: &str = "Kangentic";
/// So many failures wait for the start of the reports. A start that has more of them has one cause.
const MOST_WAITING: usize = 25;
/// Which sites of artifacts were told already. 0.74.0 also keeps there how the app was used, and that stays as it is.
const TOLD_SITES_FILE: &str = "analytics-usage.json";
/// How long the end of the core waits for what was reported last.
const LAST_ONES: Duration = Duration::from_secs(1);
/// How long a core that keeps failing as it starts waits for its earlier reports to go out.
const BEFORE_IT_FAILS_AGAIN: Duration = Duration::from_secs(3);

static OF_THIS_PROCESS: OnceLock<Arc<Reports>> = OnceLock::new();

/// The reports of this process. None in a test of a part, where a failure is only logged.
pub fn here() -> Option<&'static Arc<Reports>> {
    OF_THIS_PROCESS.get()
}

/// `runStateTags()`
pub fn run_state_tags() -> Tags {
    let now = analytics::SystemClock.now();
    here().map_or_else(Tags::new, |reports| reports.run_state.tags(now))
}

/// `redactEventText(text)`
pub fn redacted(text: &str) -> String {
    here().map_or_else(
        || text.to_owned(),
        |reports| {
            let text = without_panic_words(text);
            reports.reporting.redact_text(&text)
        },
    )
}

/// How this run stands, which one place keeps for all who ask.
pub fn run_state() -> Arc<RunState> {
    here().map_or_else(
        || run_state_of(&uptime_of(&Arc::default()), &Arc::default()),
        |reports| Arc::clone(&reports.run_state),
    )
}

/// The files that this process has open. They are counted in one place.
pub fn descriptors() -> Arc<DescriptorTable> {
    here().map_or_else(
        || Arc::new(DescriptorTable::new(Arc::new(SystemDescriptors::default()))),
        |reports| Arc::clone(&reports.descriptors),
    )
}

/// `os.homedir()`, which no report may name.
pub fn home_of_the_user() -> String {
    std::env::home_dir()
        .map(|home| home.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Another process could not hold off the App Nap of macOS.
pub fn note_app_nap_failure() {
    if let Some(reports) = here() {
        reports.run_state.note_app_nap_process_failure();
    }
}

/// A worker of the core ended by itself.
pub fn worker_ended(service: &str, code: i64) {
    let program = match service {
        "kangentic-pty-host" => ProgramName::Terminals,
        "kangentic-retrieval" => ProgramName::SearchWorker,
        "kangentic-embeddings" => ProgramName::EmbedWorker,
        "kangentic-dictation" => ProgramName::DictationWorker,
        // The other workers are threads of the core.
        _ => return,
    };
    if is_crash(code) {
        failures::program_ended(program, None, code);
    }
    // On most systems it has written down itself why, and nobody else says so.
    if code != 0 {
        look_at_records();
    }
}

fn look_at_records() {
    if let Some(sender) = here().and_then(|reports| reports.sender.as_ref()) {
        sender.look_at_records();
    }
}

/// The browser of the panes has ended by itself, and all of its pages with it. Each of them tells.
fn browser_of_panes_gone(code: Option<i32>) {
    // On Windows it is the browser of the windows too, and the window's program has written its end down.
    if !cfg!(windows) && !was_asked_to_end(code) {
        let code = code.map_or(-1, i64::from);
        failures::program_ended(ProgramName::Chromium, None, code);
        look_at_records();
    }
}

/// Whether a program of Linux or macOS ended in order, or because somebody ended it: the end of the session, Ctrl+C, a user, or
/// the system when there is no memory left.
fn was_asked_to_end(code: Option<i32>) -> bool {
    const HANGUP: i32 = 128 + 1;
    const INTERRUPT: i32 = 128 + 2;
    const KILL: i32 = 128 + 9;
    const TERMINATE: i32 = 128 + 15;

    matches!(code, Some(0 | HANGUP | INTERRUPT | KILL | TERMINATE))
}

/// A page of a pane or of a saved artifact is gone, by itself or with its browser.
pub fn page_of_others_gone(whose: &'static str, reason: &str, failure: &ProcessFailure) {
    if failure.kind == ProcessKind::Browser {
        browser_of_panes_gone(failure.exit_code);
    } else {
        page_gone(whose, reason, failure.exit_code.map(i64::from));
    }
}

/// A page, or a process of the browser, is gone. `reason` is Chromium's word, and one that says all was well is no failure.
pub fn page_gone(process: &'static str, reason: &str, code: Option<i64>) {
    const FAILURES: [&str; 5] = [
        "crashed",
        "oom",
        "abnormal-exit",
        "launch-failed",
        "integrity-failure",
    ];
    let reason = FAILURES.into_iter().find(|word| *word == reason);
    if let (Some(reports), Some(reason)) = (here(), reason) {
        reports.seen(Seen::GonePage(GonePage {
            process,
            reason,
            code,
        }));
    }
}

/// An error that a page of the app got over.
pub fn page_failed(failed: PageFailed) {
    if let Some(reports) = here() {
        reports.seen(Seen::PageError(Box::new(PageError {
            error: failed.error,
            how: PageFailure::Caught,
            tags: failed.tags,
            contexts: failed.contexts,
            fingerprint: failed.fingerprint,
        })));
    }
}

/// An error that nobody caught in a page of the app. `window_kind` is `main`, or what the window beside it is for.
/// `is_seen` is for the failure of a question: the core reported it with its answer, or found that nothing is wrong
/// with the app.
pub fn page_reported(record: &CrashRecord, window_kind: Option<String>, is_seen: bool) {
    if !is_seen
        && let Some(reports) = here()
        && !is_ignored(record)
    {
        let mut error = uncaught(record);
        error
            .tags
            .extend(window_kind.map(|kind| ("window_kind".to_owned(), kind)));
        reports.seen(Seen::PageError(Box::new(error)));
    }
}

/// `Uncaught TypeError: x is not a function`
fn words_of(record: &CrashRecord) -> &str {
    record.message.trim_start_matches("Uncaught ")
}

/// Whether the error is one that says nothing about the app. [`uncaught`] leaves its words out, so they are asked for here.
fn is_ignored(record: &CrashRecord) -> bool {
    let words = words_of(record);
    let without_class = words.split_once(": ").map(|(_, words)| words);
    is_ignored_error(words) || without_class.is_some_and(is_ignored_error)
}

fn uncaught(record: &CrashRecord) -> PageError {
    let number = |name: &str| {
        let value = record.context.as_ref()?.get(name)?.as_f64()?;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a number of a line, and any other becomes the nearest one"
        )]
        let number = value as u32;
        Some(number)
    };
    // Only a panic names a file of Rust. An address of the page ends in another way.
    let file = record.origin.as_deref().filter(|file| {
        let kind = Path::new(file).extension();
        kind.is_some_and(|kind| kind == "rs")
    });
    let how = file.map_or(PageFailure::Uncaught, |file| {
        let (line, column) = (number("line"), number("col"));
        PageFailure::Panicked(Place::at(
            file,
            line.unwrap_or_default(),
            column.unwrap_or_default(),
        ))
    });
    // It begins with the class and the message of the error, and the message can hold any text.
    let message = words_of(record);
    let stack = record.stack.as_deref().map(|stack| {
        let after = stack.split_once(message).filter(|_| !message.is_empty());
        after.map_or(stack, |(_, frames)| frames).to_owned()
    });
    let class = record.stack.as_deref().and_then(|stack| {
        let class = stack.split([':', '\n']).next()?;
        let named = CaughtError {
            name: Some(class.to_owned()),
            ..CaughtError::default()
        };
        // `Error` for what is no name of a class.
        Some(error_name_of(&named).to_owned())
    });
    PageError {
        error: CaughtError {
            name: class,
            stack,
            ..CaughtError::default()
        },
        how,
        tags: Tags::new(),
        contexts: HandledErrorContexts::new(),
        fingerprint: None,
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a report asks of the rest of the core. The desk is made after this.
struct Around {
    quitting: OnceLock<Arc<ShutdownFlag>>,
    window: OnceLock<WindowLink>,
    descriptors: Arc<DescriptorTable>,
    roots: ProjectRoots,
}

impl ReportSurroundings for Around {
    fn is_shutting_down(&self) -> bool {
        self.quitting
            .get()
            .is_some_and(|quitting| quitting.is_set())
    }

    fn descriptor_table(&self) -> Tags {
        self.descriptors.context()
    }

    fn descriptor_kinds(&self) -> Option<Tags> {
        self.descriptors.kinds_context()
    }

    fn project_roots(&self) -> Vec<String> {
        self.roots.known_project_roots()
    }
}

impl ShutdownState for Around {
    fn is_shutting_down(&self) -> bool {
        ReportSurroundings::is_shutting_down(self)
    }
}

impl RunStateSource for Around {
    fn main_window(&self) -> Result<Option<WindowReading>, Unreadable> {
        let standing = self.window.get().and_then(|window| window.standing(None));
        Ok(standing.map(reading_of))
    }

    fn app_focused(&self) -> Result<bool, Unreadable> {
        Ok(self.window.get().is_some_and(WindowLink::is_any_focused))
    }
}

fn reading_of(standing: Standing) -> WindowReading {
    WindowReading {
        is_destroyed: false,
        is_minimized: standing.minimized,
        // A window that waits for the next start does not say how it stands.
        is_visible: !standing.minimized,
    }
}

/// `sinceWakeBucket` and `cpuSpeedLimitBucket`. No system tells this program how far its processor is held down.
struct Machine {
    wake: Arc<WakeClock>,
    speed: CpuSpeedLimits,
}

impl MachineReadings for Machine {
    fn since_wake_bucket(&self, now: i64) -> String {
        self.wake.since_wake(now).as_str().to_owned()
    }

    fn cpu_speed_limit_bucket(&self) -> String {
        // Its name in a report is the one it has in a file.
        match serde_json::to_value(self.speed.bucket()) {
            Ok(Value::String(name)) => name,
            _ => "unknown".to_owned(),
        }
    }
}

/// The failures that the core caught.
struct Handled {
    reporting: ErrorReporting,
    /// Whether this build and its switches let anything out.
    may_send: bool,
    /// What happened before the start of the reports, and when. None from then on.
    early: Mutex<Option<Vec<(SystemTime, Early)>>>,
}

enum Early {
    Handled(Caught, ReportDetails),
    Seen(Seen),
}

impl Handled {
    /// Before the start of the reports it keeps what `make` gives, and says whether there was room. None from then on.
    fn keep_early(&self, make: impl FnOnce() -> Early) -> Option<bool> {
        let mut early = lock(&self.early);
        let early = early.as_mut()?;
        let has_room = early.len() < MOST_WAITING;
        if has_room {
            early.push((SystemTime::now(), make()));
        }
        Some(has_room)
    }
}

/// The terminals' program tells of the panic that ends it, and it has written the same down with its place and stack.
fn is_written_down(error: &Caught, details: &ReportDetails) -> bool {
    let has = |name: &str, value: &str| details.tags.get(name).is_some_and(|tag| tag == value);
    let is_panic = error.facts().error.name.as_deref() == Some(PANIC);
    is_panic && has("source", "pty_host") && has("code", "uncaught")
}

impl ErrorReports for Handled {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        if !self.may_send || error.facts().is_user_configuration {
            return false;
        }
        if is_written_down(error, &details) {
            return true;
        }
        let early = || Early::Handled(error.clone(), details.clone());
        if let Some(is_kept) = self.keep_early(early) {
            return is_kept;
        }
        self.reporting.report_handled_error(error, details)
    }

    fn is_shutting_down(&self) -> bool {
        self.reporting.is_shutting_down()
    }
}

/// See the module.
pub struct Reports {
    pub reporting: ErrorReporting,
    pub run_state: Arc<RunState>,
    pub uptime: Arc<RunUptime>,
    pub quit_cause: Arc<QuitCause>,
    pub crash_notices: Arc<CrashNoticeHolder>,
    pub descriptors: Arc<DescriptorTable>,
    pub wake: Arc<WakeClock>,
    /// How long the search held its database, for a report of a busy one.
    pub write_holds: RetrievalWriteHolds,
    /// What the settings, the board's files and the databases report, each source through one reporter.
    pub from_settings: Arc<SettingsReports>,
    pub from_databases: SoftDatabase,
    handled: Arc<Handled>,
    around: Arc<Around>,
    sender: Option<Sender>,
    /// Held while they start, because two can ask for it.
    starting: Mutex<()>,
    guard: RunGuard,
    /// Read when the first one is asked for. None when nobody could write it.
    told_sites: OnceLock<Option<UsageAnalytics>>,
}

/// Whether nobody has reported this site of an artifact yet. True once for each in the life of an install, and for no more than 100.
/// A core that sends nothing claims none, so that a later one still tells it.
pub fn claim_site(domain: &str) -> bool {
    here().is_some_and(|reports| reports.may_send() && reports.claim_site(domain))
}

/// Whether reports can go to this address. For whoever builds a release.
pub fn check_address(address: &str) -> Result<(), SenderError> {
    kangentic_error_sender::check_address(address)
}

fn system() -> System {
    let platform = analytics::Platform::current();
    let props = read_operating_system_props(platform, &ThisSystem, &analytics::SystemFiles);
    System {
        name: props.os_name,
        version: props.os_version,
        processor: std::env::consts::ARCH.to_owned(),
    }
}

/// The path of the app's own program, as the clean dump of a crash has it (`dump.rs` of `crash-reports`).
fn reported_program() -> String {
    let program = std::env::current_exe().ok();
    let name = program
        .as_deref()
        .and_then(|program| program.file_name())
        .unwrap_or_default()
        .to_string_lossy();
    let inside = if cfg!(target_os = "macos") {
        "MacOS/"
    } else {
        ""
    };
    format!("{OWN_FOLDER}{inside}{name}")
}

fn uptime_of(quit_cause: &Arc<QuitCause>) -> Arc<RunUptime> {
    let quit_by = Arc::clone(quit_cause);
    Arc::new(RunUptime::new(
        Arc::new(analytics::SystemFiles),
        Box::new(|path, value| {
            atomic_write_json(&LocalDisk, path, value).map_err(|error| error.source)
        }),
        Box::new(move || quit_by.noted()),
    ))
}

fn run_state_of(uptime: &Arc<RunUptime>, wake: &Arc<WakeClock>) -> Arc<RunState> {
    let machine = Machine {
        wake: Arc::clone(wake),
        speed: CpuSpeedLimits::default(),
    };
    Arc::new(RunState::new(
        Arc::default(),
        Arc::clone(uptime),
        Box::new(machine),
    ))
}

fn sender(guard: &RunGuard) -> Option<Sender> {
    let (address, spool) = failures::address().zip(failures::spool(guard))?;
    sender_to(address, spool)
}

fn sender_to(address: String, spool: Spool) -> Option<Sender> {
    let facts = facts();
    let sender = Sender::new(Setup {
        address,
        app_name: APP_NAME.to_owned(),
        build: failures::this_build(),
        is_release: is_release(),
        system: system(),
        started_at: facts.started_at.as_millisecond(),
        spool,
        page: from_app().page_number.map(str::to_owned),
        pace: Pace::default(),
    });
    sender
        .inspect_err(|error| tracing::error!("[reports] nothing will be sent: {error}"))
        .ok()
}

fn replaces(folder: &str, case_insensitive: bool) -> Option<ReplaceFolder> {
    let pattern = path_pattern(folder, case_insensitive)?;
    Some(Box::new(move |text, by| pattern.replace_all(text, by)))
}

impl Reports {
    /// Makes them. Nothing starts, and only a build that can send reads anything.
    pub fn new(guard: &RunGuard, runtime: Handle) -> Arc<Self> {
        Self::of(sender(guard), guard, runtime)
    }

    fn of(sender: Option<Sender>, guard: &RunGuard, runtime: Handle) -> Arc<Self> {
        let descriptors = Arc::new(DescriptorTable::new(Arc::new(SystemDescriptors::default())));
        let around = Arc::new(Around {
            quitting: OnceLock::new(),
            window: OnceLock::new(),
            descriptors: Arc::clone(&descriptors),
            roots: ProjectRoots::new(Arc::new(SystemFiles), AgentPlatform::current()),
        });
        let quit_cause = Arc::<QuitCause>::default();
        let uptime = uptime_of(&quit_cause);
        let wake = Arc::<WakeClock>::default();
        let run_state = run_state_of(&uptime, &wake);
        run_state.set_source(Some(around.clone()));
        let crash_notices = Arc::new(CrashNoticeHolder::new(Arc::new(analytics::SystemClock)));
        let facts = facts();
        let app = ReportedApp {
            platform: analytics::Platform::current(),
            executable_path: reported_program(),
            version: facts.version,
            is_packaged: facts.is_packaged,
            on_by_default: is_release(),
            home_directory: home_of_the_user(),
            hard_shutdown_deadline_ms: i64::try_from(HARD_SHUTDOWN_DEADLINE.as_millis())
                .unwrap_or(i64::MAX),
            sqlite_busy_report_delay: Duration::from_millis(SQLITE_BUSY_REPORT_DELAY_MS),
            folder_patterns: Box::new(replaces),
        };
        let sink: Arc<dyn ErrorSink> = match &sender {
            Some(sender) => Arc::new(sender.clone()),
            None => Arc::new(ErrorSinkOff),
        };
        let reporting = ErrorReporting::new(
            app,
            sink,
            around.clone(),
            Arc::clone(&run_state),
            Arc::clone(&crash_notices),
            Arc::new(analytics::SystemClock),
            runtime,
        );
        if let Some(sender) = &sender {
            sender.report_through(reporting.clone());
        }
        let handled = Arc::new(Handled {
            reporting: reporting.clone(),
            may_send: sender.is_some(),
            early: Mutex::new(Some(Vec::new())),
        });
        let from_settings = Arc::new(SettingsReports::new(handled.clone()));
        Arc::new(Self {
            reporting,
            run_state,
            uptime,
            quit_cause,
            crash_notices,
            descriptors,
            wake,
            write_holds: RetrievalWriteHolds::default(),
            from_databases: SoftDatabase::new(from_settings.clone(), around.clone()),
            from_settings,
            handled,
            around,
            sender,
            starting: Mutex::default(),
            guard: guard.clone(),
            told_sites: OnceLock::new(),
        })
    }

    fn claim_site(&self, domain: &str) -> bool {
        let told = self.told_sites.get_or_init(|| {
            let files = Arc::new(analytics::SystemFiles);
            let writer = BackgroundFlagWriter::start(files.clone());
            let writer = writer
                .inspect_err(|error| tracing::error!("[reports] no site will be told: {error}"))
                .ok()?;
            let clock = Arc::new(analytics::SystemClock);
            let told = UsageAnalytics::new(Arc::new(NoUsage), clock, files, Box::new(writer));
            told.init(&self.guard.data_dir().join(TOLD_SITES_FILE));
            Some(told)
        });
        told.as_ref()
            .is_some_and(|told| told.claim_artifact_domain_report(domain))
    }

    /// From now on the whole process reports here. Only the first is heard, and the core makes one.
    pub fn publish(self: &Arc<Self>) {
        let _ = OF_THIS_PROCESS.set(Arc::clone(self));
        if let Some(sender) = self.sender.clone() {
            failures::when_written(move || sender.look_at_records());
        }
    }

    /// What the desk knows from here on.
    pub fn follow(&self, desk: &Desk) {
        // There is one desk in a process.
        let _ = self.around.quitting.set(Arc::clone(&desk.quitting));
        let _ = self.around.window.set(desk.window.clone());
    }

    /// `setSqliteBusySource`: a report of a busy database says whether the terminals held it.
    pub fn follow_host(self: &Arc<Self>, host: &Arc<UtilityHostTransport>) {
        let host = Arc::clone(host);
        self.follow_terminals(move |look_back| host.host_held_within(look_back));
    }

    /// `held` says whether the terminals' program stood still within that time.
    fn follow_terminals(
        self: &Arc<Self>,
        held: impl Fn(Duration) -> SchedulingGap + Send + Sync + 'static,
    ) {
        let this = Arc::downgrade(self);
        let look_back = Duration::from_millis(SQLITE_BUSY_LOOKBACK_MS.unsigned_abs());
        self.reporting
            .set_sqlite_busy_source(Some(Arc::new(move || {
                let held = match held(look_back) {
                    SchedulingGap::Yes => PtyHostHeld::Yes,
                    SchedulingGap::No => PtyHostHeld::No,
                    SchedulingGap::Unknown => PtyHostHeld::Unknown,
                };
                let now = analytics::SystemClock.now();
                Ok(this
                    .upgrade()
                    .map(|this| this.write_holds.busy_context(held, now))
                    .unwrap_or_default())
            })));
    }

    /// For whoever watches how many files the core has open.
    pub fn on_table_high(&self) -> impl Fn(&Tags) + use<> {
        let reporting = self.reporting.clone();
        move |tags| {
            tracing::error!("[descriptors] the table is nearly full: {tags:?}");
            reporting.report_descriptor_table_high(tags.clone());
        }
    }

    /// Whether this build and its switches let reports out, also while they have not started.
    pub fn may_send(&self) -> bool {
        self.sender.is_some()
    }

    /// `rememberProjectRoots(paths)`. Only what is sent has the folders taken out.
    pub fn remember_roots(&self, paths: &[&str]) {
        if self.may_send() {
            self.around.roots.remember_project_roots(paths);
        }
    }

    pub fn handled(&self, error: &Caught, details: ReportDetails) -> bool {
        self.handled.report_handled_error(error, details)
    }

    /// Something ended or failed that nobody caught.
    pub fn seen(&self, seen: Seen) {
        let Some(sender) = &self.sender else {
            return;
        };
        let early = || Early::Seen(seen.clone());
        if self.handled.keep_early(early).is_none() {
            sender.report(seen);
        }
    }

    /// Who uses the app. It can be known before the start.
    pub fn set_user(&self, client_id: &str) {
        if let Some(sender) = &self.sender {
            sender.set_user(client_id);
        }
    }

    /// Starts them on a thread of their own. Later calls change nothing.
    pub fn begin(self: &Arc<Self>, previous_run: Option<PreviousRun>) {
        if !self.may_send() {
            // They may have been on in an earlier run.
            failures::forget(&self.guard);
            return;
        }
        let this = Arc::clone(self);
        let started = thread::Builder::new()
            .name("start-reports".to_owned())
            .spawn(move || this.start(previous_run));
        if let Err(error) = started {
            tracing::error!("[reports] they did not start: {error}");
        }
    }

    fn start(&self, previous_run: Option<PreviousRun>) {
        let _alone = lock(&self.starting);
        if !self.may_send() || self.reporting.is_active() {
            return;
        }
        // What an earlier run left goes out at once, and only this file knows by now who used the app.
        let file = self.guard.data_dir().join(CLIENT_ID_FILE);
        if let Some(client_id) = cached_client_id(&analytics::SystemFiles, &file) {
            self.set_user(&client_id);
        }
        let variable = |name| std::env::var(name).ok();
        self.reporting.init(
            previous_run,
            variable("KANGENTIC_TELEMETRY").as_deref(),
            variable("KANGENTIC_ERROR_REPORTING").as_deref(),
        );
        let early = lock(&self.handled.early).take();
        for (at, early) in early.into_iter().flatten() {
            as_of(at, || match early {
                Early::Handled(error, details) => {
                    self.reporting.report_handled_error(&error, details);
                }
                Early::Seen(seen) => self.seen(seen),
            });
        }
    }

    /// Sends what an earlier run wrote down, when there is anything. A core that failed twice within a minute may fail again
    /// before its service of the reports begins, so then this waits a little until they are out.
    pub async fn send_earlier_failures(self: &Arc<Self>) {
        let waiting = match self.sender.as_ref().map(Sender::spool) {
            Some(spool) if spool.has_any() => spool.records(),
            _ => return,
        };
        // Read here, because the start of the program writes that file anew.
        let file = self.guard.data_dir().join(RUN_UPTIME_FILE);
        let previous_run = self.uptime.peek_previous_run(&file);
        let now = analytics::SystemClock.now();
        if !keeps_failing(waiting.iter().map(|kept| &kept.record), now) {
            self.begin(previous_run);
            return;
        }
        let this = Arc::clone(self);
        let sent = tokio::task::spawn_blocking(move || {
            this.start(previous_run);
            this.flush(BEFORE_IT_FAILS_AGAIN);
        });
        // report-ok: a panic there is written down by the hook, and a server that is too slow gets them later.
        let _ = tokio::time::timeout(BEFORE_IT_FAILS_AGAIN, sent).await;
    }

    fn flush(&self, patience: Duration) {
        if let Some(sender) = &self.sender
            && !sender.flush(patience)
        {
            tracing::warn!("[reports] the last ones go out with the next start");
        }
    }

    /// For the end of the core. A core that ends before its services began still sends what it caught. What is not sent by then
    /// is on the disk, for the next start.
    pub fn end(&self) {
        let has_early = lock(&self.handled.early)
            .as_ref()
            .is_some_and(|early| !early.is_empty());
        if self.may_send() && has_early {
            self.start(None);
        }
        self.flush(LAST_ONES);
        if let Some(sender) = &self.sender {
            sender.end();
        }
    }
}

/// Whether two cores failed within the last minute.
fn keeps_failing<'a>(
    records: impl Iterator<Item = &'a kangentic_crash_reports::Record>,
    now: i64,
) -> bool {
    const MINUTE: i64 = 60_000;
    let failed =
        records.filter(|record| record.program == ProgramName::Core && now - record.at < MINUTE);
    let runs: std::collections::HashSet<u32> = failed.map(|record| record.process_id).collect();
    runs.len() > 1
}

#[cfg(test)]
mod tests {
    use kangentic_crash_reports::{Kind, Record};
    use kangentic_pty_host::protocol::HandledErrorCode;

    use super::*;

    fn record(program: ProgramName, process_id: u32, at: i64) -> Record {
        let mut record = Record::new(program, failures::this_build(), Kind::Exit { code: 1 });
        (record.process_id, record.at) = (process_id, at);
        record
    }

    #[test]
    fn a_release_is_not_built_with_an_address_that_takes_no_reports() {
        assert!(check_address("https://key@reports.example.com/1").is_ok());
        for wrong in [
            "",
            "https://reports.example.com/1",
            "https://key@reports.example.com",
        ] {
            assert!(check_address(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn two_cores_that_failed_just_now_are_a_start_that_fails() {
        let now = 1_000_000;
        let first = record(ProgramName::Core, 1, now - 5_000);
        for (second, expected) in [
            (record(ProgramName::Core, 2, now - 1_000), true),
            (record(ProgramName::Core, 1, now - 1_000), false),
            (record(ProgramName::Core, 2, now - 60_000), false),
            (record(ProgramName::SearchWorker, 2, now - 1_000), false),
        ] {
            assert_eq!(
                keeps_failing([&first, &second].into_iter(), now),
                expected,
                "{second:?}"
            );
        }
    }

    #[test]
    fn a_panic_that_ends_the_terminals_is_reported_once() {
        let tags = |source: &str, code: &str| ReportDetails {
            tags: [("source", source), ("code", code)]
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .into(),
            ..ReportDetails::default()
        };
        let uncaught = HandledErrorCode::Uncaught.as_str();
        let panic = Caught::named(PANIC, "");
        assert!(is_written_down(&panic, &tags("pty_host", uncaught)));
        assert!(!is_written_down(
            &panic,
            &tags("pty_host", "heartbeat_stall")
        ));
        assert!(!is_written_down(&panic, &tags("dictation", uncaught)));
        // Another error that ends them is one the hook never sees.
        let other = Caught::named("FrameTooLargeError", "");
        assert!(!is_written_down(&other, &tags("pty_host", uncaught)));
    }

    fn page_record(message: &str, stack: &str, origin: &str) -> CrashRecord {
        serde_json::from_value(serde_json::json!({
            "ts": "2026-01-01T00:00:00.000Z",
            "kind": "renderer-window-error",
            "source": "renderer",
            "message": message,
            "stack": stack,
            "origin": origin,
            "context": { "line": 7, "col": 5 },
            "versions": { "kangentic": "", "electron": "", "node": "", "chrome": "" },
        }))
        .unwrap()
    }

    #[test]
    fn an_error_of_the_page_keeps_its_class_and_frames_and_no_words() {
        let error = uncaught(&page_record(
            "Uncaught TypeError: no title\n    at the end",
            "TypeError: no title\n    at the end\n    at go (http://host/app.js:4:9)",
            "http://host/app.js",
        ));
        assert_eq!(error.how, PageFailure::Uncaught);
        assert_eq!(error.error.name.as_deref(), Some("TypeError"));
        assert_eq!(
            error.error.stack.as_deref(),
            Some("\n    at go (http://host/app.js:4:9)")
        );
        assert_eq!(error.error.message, "");
        // Something that was thrown and is no error.
        let thrown = uncaught(&page_record("a title", "a title of the user", ""));
        assert_eq!(thrown.error.name.as_deref(), Some("Error"));
    }

    #[test]
    fn a_panic_of_the_page_is_known_by_its_file() {
        let error = uncaught(&page_record(
            "Error: panicked at a title",
            "Error\n    at run (http://host/app.wasm:wasm-function[1]:0x1f)",
            "/build/of/somebody/crates/app/src/screen/app.rs",
        ));
        let place = Place {
            file: "crates/app/src/screen/app.rs".to_owned(),
            line: 7,
            column: 5,
        };
        assert_eq!(error.how, PageFailure::Panicked(place));
    }

    #[tokio::test]
    async fn a_build_without_an_address_reports_nothing_and_says_so() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let reports = Reports::new(&guard, Handle::current());
        assert!(!reports.may_send());
        let error = Caught::named("Error", "a title of the user");
        assert!(!reports.handled(&error, ReportDetails::default()));
        reports.remember_roots(&["/work/app"]);
        assert!(reports.around.roots.known_project_roots().is_empty());
        let spool = Spool::in_data_folder(guard.data_dir());
        spool.keep(&record(ProgramName::Core, 1, 1)).unwrap();
        reports.begin(None);
        reports.end();
        assert!(!reports.reporting.is_active());
        let left = std::fs::read_dir(guard.data_dir()).unwrap().count();
        assert_eq!(
            left, 0,
            "it writes nothing, and takes away what one that sent has left"
        );
    }

    #[tokio::test]
    async fn a_site_is_told_once_in_the_life_of_an_install() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let file = guard.data_dir().join(TOLD_SITES_FILE);
        let used = r#"{ "milestones": { "first_task": true }, "featureFirstUse": {} }"#;
        std::fs::write(&file, used).unwrap();
        let of_a_start = || Reports::of(None, &guard, Handle::current());
        let first = of_a_start();
        assert!(first.claim_site("example.com") && !first.claim_site("example.com"));
        assert!(first.claim_site("*.example.org"));
        let kept = || {
            let text = std::fs::read(&file).unwrap();
            serde_json::from_slice::<Value>(&text).unwrap_or_default()
        };
        let sites = serde_json::json!(["example.com", "*.example.org"]);
        // Another thread writes it.
        while kept()["reportedArtifactDomains"] != sites {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(kept()["milestones"]["first_task"], true);
        let next = of_a_start();
        assert!(!next.claim_site("example.com") && next.claim_site("example.net"));
    }

    #[test]
    fn a_browser_that_somebody_ended_did_not_fail() {
        for code in [0, 129, 130, 137, 143] {
            assert!(was_asked_to_end(Some(code)), "{code}");
        }
        // It ended by itself with 1, was aborted, and read what is not there.
        for code in [Some(1), Some(134), Some(139), Some(-1), None] {
            assert!(!was_asked_to_end(code), "{code:?}");
        }
    }

    #[test]
    fn an_error_of_the_page_that_says_nothing_is_known_by_its_words() {
        const ENDED: &str = "TextModel got disposed before DiffEditorWidget model got reset";
        for (message, expected) in [
            (format!("Uncaught Error: {ENDED}"), true),
            (ENDED.to_owned(), true),
            (
                "Uncaught Error: Error invoking remote method 'a': no title".to_owned(),
                true,
            ),
            ("Uncaught TypeError: no title".to_owned(), false),
        ] {
            assert_eq!(is_ignored(&page_record(&message, "", "")), expected);
        }
    }
}
