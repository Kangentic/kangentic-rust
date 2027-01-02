//! The program of `kangentic-startup` in this process: what the app does after its start, while it runs, and as it ends.
//!
//! The original is one process with a window in it. Here the window's program is another one, which opens before the core
//! and can go while the core stays. So the program takes the window that is there for the one it would make, and the next
//! one when somebody opens the app again. What the core has done by then is a step that does nothing here.

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use futures_util::future::LocalBoxFuture;
use jiff::Timestamp;
use kangentic_activity_tracking::Timers;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::client_id::{MACHINE_ID_TIMEOUT, resolve_client_id};
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_analytics::analytics::machine_id::read_hashed_machine_id;
use kangentic_analytics::analytics::run_uptime::{PreviousRun, RecordedExit, RunUptime};
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::outside as analytics;
use kangentic_automations::stop_script::StopScripts;
use kangentic_config::config::{ConfigManager, Values, app_config};
#[cfg(target_os = "linux")]
use kangentic_config::platform::{LoginManager, LoginNews};
use kangentic_devtools::server::app::NativeMenuKind;
use kangentic_diagnostics::crashes::crash_capture::CrashCapture;
use kangentic_diagnostics::gpu::gpu_health::{
    FeatureStatus, GpuEscalationRecord, clear_gpu_escalation, read_pending_gpu_escalation,
};
use kangentic_diagnostics::gpu::webgl_availability::WebglAvailabilityGate;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_diagnostics::memory::descriptor_table::DescriptorTableProbe;
use kangentic_diagnostics::memory::host_memory::{
    HostMemory, HostMemoryOptions, HostMemorySampler,
};
use kangentic_diagnostics::memory::host_memory_census::HostMemoryCensusTaker;
use kangentic_diagnostics::memory::process_list::ProcessesOfTheApp;
use kangentic_diagnostics::memory::process_metrics::node_arch;
use kangentic_ipc_handlers::i18n::locale_argument;
use kangentic_ipc_handlers::register_all::messages::caught;
use kangentic_ipc_session_handlers::system::windows::AppWindow as _;
use kangentic_ipc_task_handlers::projects::ProjectMessages;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::removed_worktrees::RemovedWorktrees;
use kangentic_pop_out::{MessageTarget, Rect, SavedBounds};
use kangentic_pty_host::report::{PTY_HOST_STALL_AT_QUIT_FILE_NAME, PtyHostReports};
use kangentic_pty_lifecycle::main_thread::Tasks;
use kangentic_pty_sessions::events::{EventKind, Subscription};
use kangentic_pty_sessions::manager::{PtyKillReport, SessionManager};
use kangentic_pty_sessions::reports::abandoned::report_abandoned_launches;
use kangentic_pty_sessions::reports::launch::LaunchReporter;
use kangentic_shared_types::{CrashNotice, HostMemorySample, Number, Project, SessionStatus};
use kangentic_startup::program::{
    LaunchArguments, MainWindow, NewMainWindow, PopOutHooks, PowerEvent, Prepared, Program,
    ProgramApp, ProgramFacts, ProgramParts, SessionTotals, Step, ToolServerAddress, WindowEvent,
    WindowEvents, WindowStep, Work,
};
use kangentic_startup::quit::QuitCause;
use kangentic_startup::quit::clean_up::{CleanUpOptions, StepError};
use kangentic_startup::quit::failsafe::{OwnProcess, ThisProcess, start_hard_failsafe};
use kangentic_startup::quit::routes::QuitAnswer;
use kangentic_startup::relaunch::{RelaunchApp, RelaunchContext, Restart};
use kangentic_startup::running::outside::ThisMachine;
use kangentic_startup::shell_env::ShellEnv;
use kangentic_startup::start::{StartupGate, StartupTimer};
use kangentic_startup::system_languages::system_languages;
use kangentic_startup::updater::{AutoUpdateSetting, CheckReason};
use kangentic_startup::windows::{MessageBox, MessageKind};
use kangentic_updates::News;
use kangentic_updates::install::After;
use kangentic_workflows::Workflows;
use kangentic_workflows::agent::agent_app::Background as _;
use kangentic_workflows::app::Projects as _;
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinHandle;
use uuid::Uuid;

use super::awake::Awake;
use super::own_homes::OwnHomes;
use super::quit::Quit;
#[cfg(windows)]
use super::system_events::SystemEvents;
use crate::browser::browsers::BrowserUpkeep;
use crate::db::database_dialog::DatabaseDialog;
use crate::desk::Desk;
use crate::dev::IS_DEV;
use crate::developer::Developer;
use crate::git::NoUsage;
use crate::log::Records;
use crate::outside::Log;
use crate::remote::phones::PhonesLater;
use crate::reports::{self, Reports, home_of_the_user};
use crate::shared::{AppProjects, OnTheDesk, Shared};
use kangentic_window::desktop::Desktop;
use kangentic_window::link::WindowError;
use kangentic_window_link::{
    BrowserProcess, Happened, ProcessGone, ShownMessage, SystemEvent, WindowAct, WindowCall,
};

/// `WEBGL_AVAILABILITY_WAIT_MS`
const WEBGL_WAIT: Duration = Duration::from_millis(3_000);

pub const RUN_UPTIME_FILE: &str = "analytics-run.json";
pub const GPU_HEALTH_FILE: &str = "gpu-health.json";
pub const CLIENT_ID_FILE: &str = "analytics-client-id.json";

/// How long Windows is kept waiting for the core to end. Its own patience with a program that shows no window is as long.
#[cfg(windows)]
const SESSION_END_WAIT: Duration = Duration::from_secs(5);

/// Before the computer sleeps, or goes on. Windows itself waits two seconds for a program.
#[cfg(windows)]
const POWER_WAIT: Duration = Duration::from_secs(1);

/// How long the core waits until the window's program knows that the session ends.
const WINDOW_WAIT: Duration = Duration::from_secs(1);

/// Whether a page can draw with WebGL, which only a page can say. The browser gives no list of its features here.
const LOOK_AT_WEBGL: &str = "(() => { const canvas = document.createElement('canvas'); \
    const context = canvas.getContext('webgl2'); if (!context) return 'disabled_off'; \
    context.getExtension('WEBGL_lose_context')?.loseContext(); return 'enabled'; })()";

/// `NODE_ENV` is `test`, as the original's end to end tests start the app.
pub fn is_test() -> bool {
    cfg!(test) || is_played()
}

/// Nobody is there to answer a dialog. A test of this crate answers it itself.
pub fn is_played() -> bool {
    std::env::var("NODE_ENV").is_ok_and(|mode| mode == "test")
}

fn lossy(argument: OsString) -> String {
    argument.to_string_lossy().into_owned()
}

/// Said to a core that takes the place of another one while the window of a preview stays open.
pub const CARRIES_ON: &str = "--carries-on";

fn arguments() -> Vec<String> {
    std::env::args_os().skip(1).map(lossy).collect()
}

/// A core is told only what a preview was started with. One that carries on opens no folder: the projects are made, and
/// the page shows the one that was open last.
fn launch(arguments: &[String]) -> LaunchArguments {
    let mut launch = LaunchArguments::parse(arguments);
    if is_said_to_carry_on(arguments) {
        launch.folder = None;
    }
    launch
}

fn is_said_to_carry_on(arguments: &[String]) -> bool {
    arguments.iter().any(|argument| argument == CARRIES_ON)
}

pub fn carries_on() -> bool {
    is_said_to_carry_on(&arguments())
}

/// The folder that the app was started for, which a core that carries on has too.
pub fn started_for() -> Option<String> {
    LaunchArguments::parse(&arguments()).folder
}

/// The worktree whose copies are the projects of this preview.
pub fn previewed_worktree() -> Option<String> {
    started_for().filter(|folder| !folder.is_empty() && facts().is_preview())
}

/// What does not change while the core runs.
pub fn facts() -> ProgramFacts {
    ProgramFacts {
        platform: Platform::current(),
        arch: node_arch().to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        is_packaged: !cfg!(debug_assertions),
        is_dev: IS_DEV,
        is_test: is_test(),
        launch: launch(&arguments()),
        // `keep_the_first_version` has seen to what a first start writes.
        settings_file_existed: true,
        global_database_existed: true,
        started_at: Timestamp::now(),
    }
}

/// Whether a program holds the window and starts it again, as for a preview and for the app that somebody works in while it is
/// updated. That program goes by the end of the window. A core that went first would only get another one.
fn ends_with_its_window(facts: &ProgramFacts) -> bool {
    facts.is_preview() || (facts.is_dev && facts.launch.dev_restart_file.is_some())
}

/// What the program is made of. The parts of the core are made before it.
pub struct ProgramFrom<'a> {
    pub desk: &'a Desk,
    pub shared: &'a Shared,
    pub projects: ProjectMessages,
    pub workflows: Rc<Workflows>,
    /// Only with agents, so only where `may_start.rs` lets them start.
    pub agents: Option<AgentsOfProgram>,
    pub homes: OwnHomes,
    pub awake: Awake,
    pub browsers: BrowserUpkeep,
    pub news: Rc<News>,
    pub quit: Quit,
    pub quit_cause: Arc<QuitCause>,
    /// Asks the core to end.
    pub stop: Arc<Notify>,
    /// Whether a newer version takes the place of this one right away.
    pub is_replaced: Arc<AtomicBool>,
    pub records: Records,
    pub off_main: Arc<OffMain>,
}

pub struct AgentsOfProgram {
    /// Says who holds the memory of the computer when it runs low.
    pub census: Arc<HostMemoryCensusTaker>,
    /// What is said of the program with the terminals.
    pub host_reports: Arc<PtyHostReports>,
    /// Forgets the worktrees that are gone.
    pub removed_worktrees: Rc<RemovedWorktrees>,
    pub sessions: Rc<SessionManager>,
    pub stop_scripts: Rc<StopScripts>,
    pub launches: Rc<LaunchReporter>,
}

/// The program, and what its messages ask beside it.
pub struct AppProgram {
    pub program: Rc<Program>,
    app: Rc<CoreApp>,
    /// Whether the start is over, for a page that asks earlier.
    started: watch::Sender<bool>,
    #[cfg(windows)]
    system_events: RefCell<Option<SystemEvents>>,
}

/// The app around the program.
struct CoreApp {
    folder: PathBuf,
    configs: ConfigManager,
    timers: Rc<Timers>,
    desktop: Desktop,
    projects: AppProjects,
    messages: ProjectMessages,
    workflows: Rc<Workflows>,
    agents: Option<AgentsOfProgram>,
    homes: OwnHomes,
    awake: Awake,
    browsers: BrowserUpkeep,
    /// It closes its window to end, and the window asks it to stop then.
    ends_with_its_window: bool,
    phones: PhonesLater,
    news: Rc<News>,
    auto_update: Rc<AutoUpdateSetting>,
    developer: Developer,
    /// The two timers that look for news have begun, with the first window.
    follows_updates: Cell<bool>,
    follows_announcements: Cell<bool>,
    reports: Arc<Reports>,
    uptime: Arc<RunUptime>,
    started_at: Timestamp,
    off_main: Arc<OffMain>,
    crashes: Arc<CrashCapture>,
    host_memory: Arc<HostMemory>,
    memory_sampler: RefCell<Option<HostMemorySampler>>,
    /// What keeps the number of running agents for it.
    counts_sessions: RefCell<Vec<Subscription>>,
    /// The threads of the core. The desk has one of its own, which nothing may hold up.
    runtime: Handle,
    database_dialog: DatabaseDialog,
    descriptor_probe: RefCell<Option<DescriptorTableProbe>>,
    webgl: Webgl,
    /// Asked of the system once somebody wants to know.
    languages: RefCell<Option<Vec<String>>>,
    /// Of the main window that is there.
    window: RefCell<Option<WindowEvents>>,
    restart: Restart,
    /// What the window's program says of a restart.
    starts_again: RefCell<Option<StartsAgain>>,
    quit: Quit,
    stop: Arc<Notify>,
    /// [`AppProgram::end`] runs.
    is_ending: Cell<bool>,
    /// A newer version takes the place of this one right away.
    is_replaced: Arc<AtomicBool>,
    /// The terminals have ended, and the program asks for the quit again.
    ends_now: Arc<Notify>,
    /// Writes down until when this run was there.
    checkpoint: RefCell<Option<JoinHandle<()>>>,
}

type StartsAgain = LocalBoxFuture<'static, Result<(), WindowError>>;

/// What the page said of WebGL.
#[derive(Clone)]
struct Webgl {
    gate: Rc<WebglAvailabilityGate>,
    word: Arc<Mutex<Option<String>>>,
}

impl Webgl {
    fn new() -> Self {
        let word = Arc::<Mutex<Option<String>>>::default();
        let told = Arc::clone(&word);
        let read = move || told.lock().unwrap_or_else(PoisonError::into_inner).clone();
        Self {
            gate: Rc::new(WebglAvailabilityGate::new(read, WEBGL_WAIT)),
            word,
        }
    }

    /// Without an answer of the page the gate ends its wait by itself.
    async fn look(&self, desktop: &Desktop) {
        let is_known = self.word.lock().is_ok_and(|word| word.is_some());
        if is_known {
            return;
        }
        let script = LOOK_AT_WEBGL.to_owned();
        let asked = desktop
            .link
            .ask::<String>(WindowCall::RunScript { page: None, script });
        if let Ok(said) = asked.await {
            *self.word.lock().unwrap_or_else(PoisonError::into_inner) = Some(said);
            self.gate.note_gpu_report();
        }
    }
}

/// Ends the core alone, on a computer where nothing else may be ended. Its deadline has passed then.
struct OnlyItself;

impl OwnProcess for OnlyItself {
    fn kill_tree(&self) -> bool {
        false
    }

    fn kill_group(&self) -> bool {
        false
    }

    fn kill_self(&self) -> bool {
        false
    }

    fn exit(&self, code: i32) {
        std::process::exit(code);
    }
}

#[cfg(test)]
thread_local! {
    /// The app of the desk that has this thread.
    static HERE: RefCell<std::rc::Weak<CoreApp>> = const { RefCell::new(std::rc::Weak::new()) };
}

/// The app of the desk whose thread asks, for a test that does what only the program does.
#[cfg(test)]
pub fn app_here() -> Option<Rc<dyn ProgramApp>> {
    let app = HERE.with_borrow(std::rc::Weak::upgrade)?;
    Some(app)
}

/// What an update does to the app of the desk whose thread asks.
#[cfg(test)]
pub fn end_here_for_the_update(after: After) {
    if let Some(app) = HERE.with_borrow(std::rc::Weak::upgrade) {
        app.news.engine.end_the_app(after);
    }
}

/// Whether the core ends with its window: an update waits for that, and the end cuts no session off and keeps none from
/// its start.
fn may_end_now(update_waits: bool, mut sessions: impl Iterator<Item = SessionStatus>) -> bool {
    let runs = |status| matches!(status, SessionStatus::Running | SessionStatus::Queued);
    update_waits && !sessions.any(runs)
}

/// Work of the desk's thread, as the crates of the program ask for it.
pub struct DeskTasks;

impl Tasks for DeskTasks {
    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        OnTheDesk.spawn(task);
    }

    fn off_main(&self, work: Box<dyn FnOnce() + Send>) {
        tokio::task::spawn_blocking(work);
    }
}

/// The main window that is open. A window's program that comes later has the next one.
struct OpenWindow {
    desktop: Desktop,
    events: WindowEvents,
    /// Its page was there when the core took the window.
    has_page: Cell<bool>,
}

impl MessageTarget for OpenWindow {
    fn is_destroyed(&self) -> bool {
        MessageTarget::is_destroyed(&self.desktop.main_window())
    }

    fn send(&self, channel: &str, values: &[Value]) {
        MessageTarget::send(&self.desktop.main_window(), channel, values);
    }
}

impl MainWindow for OpenWindow {
    fn web_contents_id(&self) -> u32 {
        self.desktop.main_page_id()
    }

    fn is_minimized(&self) -> bool {
        self.desktop.main_window().is_minimized()
    }

    fn is_maximized(&self) -> bool {
        self.desktop.main_window().is_maximized()
    }

    fn is_visible(&self) -> bool {
        !self.is_destroyed()
    }

    fn bounds(&self) -> Rect {
        let now = self.desktop.link.standing(None).unwrap_or_default();
        Rect {
            x: now.bounds.x,
            y: now.bounds.y,
            width: now.bounds.width,
            height: now.bounds.height,
        }
    }

    /// The window's program gave it the icon.
    fn set_icon(&self) {}

    /// The port keeps a name of its own there.
    fn set_title(&self, _title: &str) {}

    fn show(&self) {
        self.desktop.main_window().show();
    }

    /// Only a build for developers starts behind the other windows, by an argument that the port does not have.
    fn show_minimized_inactive(&self) {}

    fn focus(&self) {
        self.desktop.main_window().focus();
    }

    fn restore(&self) {
        self.desktop.main_window().restore();
    }

    fn maximize(&self) {
        self.desktop.main_window().maximize();
    }

    /// The browser of a debug build opens them by itself with the same keys.
    fn toggle_dev_tools(&self) {}

    /// The page is there the first time, and a later call loads it again after a crash. What follows a page that has
    /// loaded comes after the call, as an event does.
    fn load_page(&self) -> Result<(), StepError> {
        if self.has_page.replace(true) {
            let (page, act) = (None, WindowAct::Reload);
            self.desktop.link.tell(WindowCall::OnWindow { page, act });
        }
        let events = self.events.clone();
        OnTheDesk.spawn(Box::pin(async move {
            events.send(WindowEvent::FinishedLoading)
        }));
        Ok(())
    }
}

/// What a restart asks. The window's program starts the app again, because it is the one that starts a core.
struct ByTheWindow<'a>(&'a CoreApp);

impl RelaunchApp for ByTheWindow<'_> {
    fn install_pending_update_and_relaunch(&self) -> bool {
        self.0.news.updater.quit_and_install_if_pending()
    }

    fn relaunch(&self) {
        let asked = self.0.desktop.link.ask(WindowCall::StartAgain);
        self.0.starts_again.replace(Some(Box::pin(asked)));
    }

    /// The core ends once the window's program knows that it is to start the next one.
    fn quit(&self) {
        let Some(asked) = self.0.starts_again.take() else {
            return self.0.quit();
        };
        let stop = Arc::clone(&self.0.stop);
        OnTheDesk.spawn(Box::pin(async move {
            if let Err(error) = asked.await {
                tracing::error!("[APP] The app ends and does not start again: {error}");
            }
            stop.notify_one();
        }));
    }

    fn write_file(&self, path: &str, contents: &str) -> io::Result<()> {
        std::fs::write(path, contents)
    }
}

impl CoreApp {
    /// `render-process-gone` and `child-process-gone`: a file for the crash, and the main window's page loads again.
    fn process_gone(&self, gone: &ProcessGone) {
        let exit_code = gone.exit_code.map(Number::from);
        let report =
            |process| reports::page_gone(process, &gone.reason, gone.exit_code.map(i64::from));
        match gone.what {
            BrowserProcess::Page => report("renderer"),
            BrowserProcess::Graphics => {
                report("GPU");
                // The browser gives no list of its features here.
                return self.crashes.gpu_process_gone(&gone.reason, exit_code, None);
            }
            // It leaves no crash record. The window has written the report down.
            BrowserProcess::Browser => {
                return tracing::error!("[APP] The browser of the window ended: {}", gone.reason);
            }
        }
        let exit_code = exit_code.unwrap_or(Number::ZERO);
        self.crashes
            .render_process_gone(&gone.reason, exit_code, Some(gone.url.clone()));
        let events = self.window.borrow().clone().filter(|_| gone.page.is_none());
        if let Some(events) = events {
            events.send(WindowEvent::RendererGone {
                reason: gone.reason.clone(),
                exit_code,
            });
        }
    }

    /// Only the terminals can say who holds the memory.
    fn take_census(&self) -> LocalBoxFuture<'static, Result<(), Caught>> {
        let census = self
            .agents
            .as_ref()
            .map(|agents| Arc::clone(&agents.census));
        Box::pin(async move {
            if let Some(census) = census {
                census.on_spell_start().await;
            }
            Ok(())
        })
    }

    fn file(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    fn file_text(&self, name: &str) -> String {
        self.file(name).to_string_lossy().into_owned()
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a time in milliseconds is far below the limit"
    )]
    fn now(&self) -> i64 {
        self.timers.now_ms() as i64
    }

    /// Whether the port may work in the folder of every project. It writes there before the guard sees the project.
    fn may_open_all(&self) -> Result<(), Caught> {
        let projects = self.projects.list_including_hidden();
        projects
            .and_then(|projects| {
                let mut folders = projects.iter().filter(|project| project.remote.is_none());
                folders.try_for_each(|project| self.projects.check_folder(&project.path))
            })
            .map_err(|error| caught(&error))
    }

    fn on_projects<Work>(
        &self,
        work: impl FnOnce(ProjectMessages) -> Work + 'static,
    ) -> LocalBoxFuture<'static, Result<(), Caught>>
    where
        Work: Future<Output = Result<(), kangentic_ipc_task_lifecycle::app::Failure>> + 'static,
    {
        if let Err(refused) = self.may_open_all() {
            return Box::pin(std::future::ready(Err(refused)));
        }
        let messages = self.messages.clone();
        Box::pin(async move { work(messages).await.map_err(|error| caught(&*error)) })
    }

    /// The memory is read on a thread of the runtime, and the program hears of it here.
    fn sample_memory(&self, program: &Rc<Program>) {
        let (tell, mut told) = mpsc::unbounded_channel::<Option<HostMemorySample>>();
        let low = tell.clone();
        let count = self.count_sessions();
        let options = HostMemoryOptions {
            processes: Arc::new(ProcessesOfTheApp::default()),
            live_session_count: Box::new(move || Some(count.load(Ordering::Relaxed).into())),
            // Both fail only while the core ends.
            on_spell_start: Box::new(move |_| drop(low.send(None))),
            on_sample: Box::new(move |sample| drop(tell.send(Some(sample.clone())))),
        };
        let sampler = {
            let _runtime = self.runtime.enter();
            self.host_memory.start(options)
        };
        self.memory_sampler.replace(Some(sampler));
        let program = Rc::downgrade(program);
        OnTheDesk.spawn(Box::pin(async move {
            while let Some(news) = told.recv().await {
                let Some(program) = program.upgrade() else {
                    return;
                };
                match news {
                    Some(sample) => program.memory_sampled(&sample),
                    None => program.memory_is_low(),
                }
            }
        }));
    }

    /// How many agents run, for a thread that cannot ask the sessions.
    fn count_sessions(&self) -> Arc<AtomicU32> {
        let count = Arc::<AtomicU32>::default();
        let Some(agents) = &self.agents else {
            return count;
        };
        let (sessions, kept) = (Rc::downgrade(&agents.sessions), Arc::clone(&count));
        let read = Rc::new(move || {
            if let Some(sessions) = sessions.upgrade() {
                let active = u32::try_from(sessions.session_counts().active).unwrap_or(u32::MAX);
                kept.store(active, Ordering::Relaxed);
            }
        });
        read();
        let changes = [EventKind::SessionChanged, EventKind::SessionRemoved];
        let changes = changes.map(|kind| {
            let read = Rc::clone(&read);
            agents.sessions.events().on(kind, move |_| read())
        });
        self.counts_sessions.replace(changes.into());
        count
    }
}

/// Nothing to wait for.
fn done<T: 'static>(value: T) -> LocalBoxFuture<'static, T> {
    Box::pin(std::future::ready(value))
}

impl ProgramApp for CoreApp {
    fn run(&self, program: &Rc<Program>, step: Step) -> Result<(), StepError> {
        match step {
            // The desk did it, before its first answer. This runs after the board.
            Step::InitLanguage => {}
            Step::RememberRegisteredRoots => {
                self.projects.rows(|projects| {
                    projects.remember_registered_roots();
                    Ok(())
                })?;
            }
            Step::InitRunUptime => {
                self.uptime
                    .init(&self.file(RUN_UPTIME_FILE), self.started_at.as_millisecond());
            }
            Step::StartHostMemorySampler => self.sample_memory(program),
            Step::StartDescriptorTableProbe => {
                let on_high = self.reports.on_table_high();
                let probe = self.reports.descriptors.start(on_high);
                self.descriptor_probe.replace(Some(probe));
            }
            Step::ReportAbandonedLaunches => {
                if let Some(agents) = &self.agents {
                    let file = self.file_text(kangentic_startup::running::ABANDONED_LAUNCHES_FILE);
                    report_abandoned_launches(&SystemFiles, &file, &agents.launches)?;
                }
            }
            Step::CheckpointRunUptime => {
                // The end waits for it, so the last word is the one that says how the run ended.
                let (uptime, now) = (Arc::clone(&self.uptime), self.now());
                let writes = tokio::task::spawn_blocking(move || uptime.checkpoint(now));
                self.checkpoint.replace(Some(writes));
            }
            Step::NoteWake => self.browsers.note_wake(self.now()),
            Step::NoteAppBlur => self.reports.run_state.focus.note_blur(self.now()),
            Step::NoteAppFocus => self.reports.run_state.focus.note_focus(self.now()),
            Step::ReportPtyHostStall => {
                if let Some(agents) = &self.agents {
                    let file = self.file_text(PTY_HOST_STALL_AT_QUIT_FILE_NAME);
                    agents.host_reports.stall_from_last_run(&file)?;
                }
            }
            Step::CheckForUpdatesAfterWake => {
                OnTheDesk.spawn(self.news.updater.request_check(CheckReason::Wake));
            }
            Step::TickHeldOffStops => {
                if let Some(agents) = &self.agents {
                    agents.stop_scripts.tick_held_off();
                }
            }
            Step::AttachAppNap => self.awake.attach_app_nap(),
            Step::StartStayAwake => {
                let is_enabled = app_config(&self.configs.load()).stay_awake;
                self.awake.start_stay_awake(is_enabled);
            }
            Step::StartIdleBrowserSweep => {
                let configs = self.configs.clone();
                self.browsers
                    .start_idle_sweep(move || app_config(&configs.load()).close_idle_browsers);
            }
            Step::DestroyLanes => self.browsers.destroy_lanes(),
            Step::SetGlobalDatabaseFailureNotifier => self.database_dialog.tell_of_failures(),
            Step::ArmWindowReload => self.reports.crash_notices.arm_window_reload(),
            Step::StopHostMemorySampler => drop(self.memory_sampler.take()),
            Step::InstallDevtools => self.developer.install(program)?,
            Step::QuitDevtools => self.developer.quit(),
            Step::StopDescriptorTableProbe => drop(self.descriptor_probe.take()),
            // Here and not in `at_the_end`, or a phone still steers agents while the quit waits for their terminals.
            Step::DisposeMobileBridge => self.phones.dispose(),
            // Only a build for developers asks for it. It watches this thread.
            Step::StartEventLoopLagMonitor => LagMonitor::global().start(),
            // The core did it as it started, or the window's program did it.
            Step::DropInheritedAccountHomes
            | Step::InstallMessageReporting
            | Step::InstallDiagnostics
            | Step::DisableGraphicsCard
            | Step::SetAppId
            | Step::SetApplicationMenu
            | Step::AttachCheckpointDriver
            | Step::SetWorktreeRemovedListener
            | Step::SetWorktreeRemovingListener
            | Step::SetDatabaseOpenFailureNotifier
            | Step::SetWriteFailureNotifier
            | Step::ConfigureArtifactServer
            | Step::SetToolRelay
            | Step::SetPermissionRequestHandler
            | Step::SetPermissionCheckHandler
            | Step::SetDockIcon
            | Step::InstallBackgroundPreviewCheck
            | Step::SetWriteLockProbe
            // Nothing of `node-pty` is here.
            | Step::SkipConsoleListHelper
            | Step::EnsureSpawnHelperPermissions
            // The port sends no usage counts.
            | Step::InitAnalytics
            | Step::InitUsageAnalytics
            | Step::TrackSettingsSnapshot
            // `SERVICES` has it.
            | Step::StartSignInKeepAlive
            // The window's program closes them with the main window.
            | Step::DestroyPopOuts
            // `at_the_end` of `thread.rs` ends these.
            | Step::StopPullRequestRefresh
            | Step::StopGitFetch
            | Step::StopSignInKeepAlive
            | Step::DisposeRetrieval
            | Step::DisposeRetrievalWorker
            | Step::DisposeLineCounts
            | Step::DisposeWorktreeCopies
            | Step::DisposeTranscription
            | Step::CloseToolServer
            | Step::CloseArtifactServer
            | Step::DisposeDesktopNotifier
            | Step::DisposeAppBadge
            // `CoreLog::end` writes them after everything else.
            | Step::DrainQueuedLogs => {}
        }
        Ok(())
    }

    fn run_with_window(
        &self,
        _program: &Rc<Program>,
        step: WindowStep,
        window: &Rc<dyn MainWindow>,
    ) -> Result<(), StepError> {
        let window: Rc<dyn MessageTarget> = window.clone();
        match step {
            // The first window can come after the start, and then it is these two that begin to look.
            WindowStep::InitUpdater | WindowStep::UpdateUpdaterWindow => {
                if self.follows_updates.replace(true) {
                    self.news.updater.update_window(window);
                } else {
                    self.news.updater.init(window, &self.auto_update);
                }
            }
            WindowStep::InitAnnouncements | WindowStep::UpdateAnnouncementsWindow => {
                if self.follows_announcements.replace(true) {
                    self.news.announcements.update_window(window);
                } else {
                    self.news.announcements.init(window);
                }
            }
            // The core answers since it started, and the window's program has its place in the taskbar.
            WindowStep::MirrorConsole
            | WindowStep::ApplyDevTaskbarIdentity
            | WindowStep::RegisterMessages => {}
        }
        Ok(())
    }

    fn begin(
        &self,
        _program: &Rc<Program>,
        work: Work,
    ) -> LocalBoxFuture<'static, Result<(), Caught>> {
        match work {
            Work::ActivateAllProjects => {
                self.on_projects(|projects| async move { projects.activate_all().await })
            }
            Work::PruneStaleWorktreeProjects => {
                self.on_projects(|projects| async move { projects.prune_stale_worktrees().await })
            }
            Work::CheckAppNap => {
                let checked = self.awake.check_app_nap();
                Box::pin(async move {
                    checked.await;
                    Ok(())
                })
            }
            Work::SweepBrowserData => {
                let swept = self.browsers.sweep_jars();
                Box::pin(async move {
                    swept.await;
                    Ok(())
                })
            }
            Work::SweepRemovedFolderTrust => {
                let agents = self.agents.as_ref();
                let removed = agents.map(|agents| Rc::clone(&agents.removed_worktrees));
                Box::pin(async move {
                    if let Some(removed) = removed {
                        removed.sweep_removed_folder_trust().await;
                    }
                    Ok(())
                })
            }
            Work::TakeMemoryCensus => self.take_census(),
            // `SERVICES` has the two of the credentials.
            Work::WarmGitLabCredentials
            | Work::WarmBitbucketCredentials
            // Only an Electron that a build for developers left behind.
            | Work::ReapZombies => done(Ok(())),
        }
    }

    fn settings(&self) -> Arc<Values> {
        self.configs.load()
    }

    fn save_settings(&self, changes: &Values) -> bool {
        self.configs.save(changes)
    }

    fn peek_previous_run(&self) -> Option<PreviousRun> {
        self.uptime.peek_previous_run(&self.file(RUN_UPTIME_FILE))
    }

    /// On a thread of its own, because it makes ready for a connection.
    fn init_error_reporting(&self, previous_run: Option<&PreviousRun>) {
        self.reports.begin(previous_run.cloned());
    }

    /// The window's program starts the browser, before there is a core (`pages.rs`).
    fn append_switch(&self, _name: &str) {}

    fn set_browser_data_folder(&self, _folder: &str) {}

    /// The core holds its claim on the data folder since it started.
    fn request_single_instance_lock(&self) -> bool {
        true
    }

    /// Whoever asked first has taken what the shell says (`own_homes.rs`), so nothing is left for the program.
    fn restore_shell_env(&self) -> kangentic_startup::program::Later<ShellEnv> {
        let homes = self.homes.clone();
        Box::pin(async move {
            homes.settled().await;
            Ok(ShellEnv::default())
        })
    }

    fn adopt_shell_env(&self, _: ShellEnv) -> Result<(), StepError> {
        Ok(())
    }

    fn ensure_global_database_readable(&self) -> kangentic_startup::program::Later<()> {
        let (projects, messages) = (self.projects.clone(), self.messages.clone());
        Box::pin(self.database_dialog.ensure_readable(projects, messages))
    }

    /// `SERVICES` has it.
    fn start_tool_server(
        &self,
        _program: &Rc<Program>,
        _address: ToolServerAddress,
    ) -> kangentic_startup::program::Later<()> {
        done(Ok(()))
    }

    fn tool_server_failed(&self, _error: &StepError) {}

    /// This build sends no use counts, so nothing reads what began the install (`InstallRecordFile::trigger_for`).
    fn track_update_outcome(&self, _version: &str, _global_database_existed: bool) {}

    /// Only for what is sent. A build that sends nothing reads no number of this computer.
    fn resolve_client_id(&self) -> kangentic_startup::program::Later<String> {
        if !self.reports.may_send() {
            return done(Ok(String::new()));
        }
        let (cache, facts) = (
            self.file(CLIENT_ID_FILE),
            ThisMachine(Arc::clone(&self.off_main)),
        );
        Box::pin(async move {
            let home = home_of_the_user();
            let files = analytics::SystemFiles;
            let platform = analytics::Platform::current();
            let machine_id = read_hashed_machine_id(platform, &facts, &files, MACHINE_ID_TIMEOUT);
            Ok(resolve_client_id(&home, &cache, &files, machine_id, Uuid::new_v4).await)
        })
    }

    fn keep_client_id(&self, client_id: &str) {
        if !client_id.is_empty() {
            self.reports.set_user(client_id);
        }
    }

    fn operating_system_props(&self) -> LocalBoxFuture<'static, UmamiProps> {
        done(UmamiProps::default())
    }

    fn previous_run_props(&self) -> UmamiProps {
        self.uptime.previous_run_launch_props()
    }

    fn previous_run_last_alive_at(&self) -> Option<String> {
        self.uptime.previous_run_last_alive_at()
    }

    fn previous_run_log_line(&self) -> String {
        self.uptime.previous_run_log_line()
    }

    fn record_exit(&self, exit: RecordedExit) {
        self.uptime.record_exit(exit, self.now());
    }

    fn pending_gpu_escalation(&self) -> Option<GpuEscalationRecord> {
        read_pending_gpu_escalation(&SystemFiles, &self.file_text(GPU_HEALTH_FILE))
    }

    fn clear_gpu_escalation(&self, last_at: &str) {
        clear_gpu_escalation(
            &SystemFiles,
            &self.file_text(GPU_HEALTH_FILE),
            Some(last_at),
        );
    }

    /// Only for a report, as the next one.
    fn gpu_feature_status(&self) -> FeatureStatus {
        FeatureStatus::default()
    }

    fn gpu_info(&self) -> LocalBoxFuture<'static, Option<Value>> {
        done(None)
    }

    fn locale_argument(&self) -> String {
        locale_argument()
    }

    /// They start beside the program, so this says whether they will be.
    fn is_error_reporting_active(&self) -> bool {
        self.reports.may_send()
    }

    /// The window's program put its window there, and gave it its color.
    fn saved_window_bounds(&self) -> Option<SavedBounds> {
        None
    }

    fn window_background_color(&self) -> String {
        String::new()
    }

    fn create_window(
        &self,
        _window: NewMainWindow,
        events: WindowEvents,
    ) -> Result<Rc<dyn MainWindow>, StepError> {
        self.window.replace(Some(events.clone()));
        Ok(Rc::new(OpenWindow {
            desktop: self.desktop.clone(),
            events,
            has_page: Cell::default(),
        }))
    }

    /// Asked when a window has come and the program has none.
    fn open_window_count(&self) -> usize {
        0
    }

    /// They close with the main window, and the core ends without them.
    fn hide_all_windows(&self) {}

    /// `pop_outs.rs` did it.
    fn configure_pop_outs(&self, _hooks: PopOutHooks) -> Result<(), StepError> {
        Ok(())
    }

    /// The browser shows a menu of its own.
    /// The window's program shows it by itself (`window/menu.rs` of the app), so no click comes here.
    fn show_context_menu(
        &self,
        _window: &Rc<dyn MainWindow>,
        _kind: NativeMenuKind,
        _click: &Value,
    ) {
    }

    fn show_message(
        &self,
        _over: Option<&Rc<dyn MainWindow>>,
        message: MessageBox,
    ) -> kangentic_startup::program::Later<usize> {
        let shown = self
            .desktop
            .link
            .ask::<usize>(WindowCall::ShowMessage(ShownMessage {
                page: None,
                is_error: message.kind == MessageKind::Error,
                title: message.title,
                message: message.message,
                detail: message.detail,
                buttons: message.buttons,
                plain_buttons: false,
                default_button: message.default_button,
                cancel_button: message.cancel_button,
            }));
        Box::pin(async move { Ok(shown.await?) })
    }

    fn is_registered(&self) -> bool {
        true
    }

    /// The core has shown it, and a service brings it in order.
    fn last_opened_project(&self) -> Option<Project> {
        None
    }

    /// Only a preview opens one here, which is a copy that it made.
    fn open_project(&self, path: &str) -> kangentic_startup::program::Later<Option<Project>> {
        if let Err(refused) = self.projects.check_folder(path) {
            return done(Err(refused.to_string().into()));
        }
        let (messages, path) = (self.messages.clone(), path.to_owned());
        Box::pin(async move {
            let opened = messages.open_by_path(&path, None).await;
            opened.map(Some).map_err(|error| error.to_string().into())
        })
    }

    fn start_retrieval(&self, _project: &Project) -> Result<(), StepError> {
        Ok(())
    }

    fn worktree_task_number(&self, _folder: &str) -> Option<i64> {
        None
    }

    fn own_folders(&self) -> [String; 2] {
        [String::new(), String::new()]
    }

    fn preview_task_label(&self, folder: &str) -> Option<String> {
        self.developer.preview_task_label(folder)
    }

    fn register_preview_tools(&self, folder: &str) -> Result<(), StepError> {
        self.developer.register_preview_tools(folder)
    }

    fn create_preview_clone(&self, folder: &str) -> kangentic_startup::program::Later<String> {
        self.developer.create_preview_clone(folder)
    }

    fn fill_preview_clone(&self, path: &str) -> kangentic_startup::program::Later<()> {
        self.developer.fill_preview_clone(path)
    }

    fn session_totals(&self) -> SessionTotals {
        let Some(agents) = &self.agents else {
            return SessionTotals::default();
        };
        let counts = agents.sessions.session_counts();
        SessionTotals {
            active: counts.active,
            suspended: counts.suspended,
            queued: agents.sessions.queued_count(),
            total: counts.total,
        }
    }

    fn note_cpu_speed_limit(&self, _limit: f64) {}

    fn resume_phone_sessions(&self, reason: &str) {
        self.phones.resume(reason);
    }

    fn probe_phones(&self, reason: &str) {
        self.phones.probe(reason);
    }

    /// `git.rs` tells both watchers itself.
    fn release_worktree(&self, _path: &str) {}

    fn last_memory_sample(&self) -> Option<HostMemorySample> {
        self.host_memory.last_sample()
    }

    fn keep_memory_context(&self, sample: &HostMemorySample) {
        self.reports.reporting.set_host_memory(sample);
    }

    fn tell_workflow_memory_gate(&self, sample: &HostMemorySample) -> Result<(), StepError> {
        self.workflows
            .note_memory_sample(&self.host_memory.as_read(sample));
        Ok(())
    }

    fn take_crash_notice(&self) -> Option<CrashNotice> {
        self.reports.crash_notices.take()
    }

    fn system_languages(&self) -> Vec<String> {
        self.languages.borrow().clone().unwrap_or_default()
    }

    fn relaunch(&self, context: RelaunchContext<'_>) -> Result<(), StepError> {
        self.restart.relaunch(&ByTheWindow(self), context)?;
        Ok(())
    }

    fn quit(&self) {
        if self.is_ending.get() {
            self.ends_now.notify_one();
        } else if self.quit.has_begun() {
            // The system shuts down. The clean-up is done, and the core still serves.
            let told = self.tell_window_that_the_session_ends();
            let stop = Arc::clone(&self.stop);
            OnTheDesk.spawn(Box::pin(async move {
                told.await;
                stop.notify_one();
            }));
        } else if self.ends_with_its_window {
            // Its window asks this core to stop once it is closed. A core that went first would be started again.
            let (page, act) = (None, WindowAct::Close);
            self.desktop.link.tell(WindowCall::OnWindow { page, act });
        } else {
            self.stop.notify_one();
        }
    }

    fn exit_app(&self) {
        self.stop.notify_one();
    }

    fn exit_process(&self) {
        self.stop.notify_one();
    }

    fn start_failsafe(&self, on_fired: Box<dyn FnOnce()>) {
        let process: Rc<dyn OwnProcess> = match self.quit.processes() {
            Some(processes) => Rc::new(ThisProcess::new(processes)),
            None => Rc::new(OnlyItself),
        };
        start_hard_failsafe(&self.timers, process, Platform::current(), on_fired);
    }

    fn clean_up(&self, program: &Rc<Program>, allow_grace: bool) -> PtyKillReport {
        let options = CleanUpOptions {
            allow_grace,
            is_restart: self.restart.is_requested(),
        };
        self.quit.clean_up(program, options)
    }

    fn drain_pty_exits(&self, report: PtyKillReport) -> LocalBoxFuture<'static, ()> {
        self.quit.drain(report)
    }
}

impl CoreApp {
    /// Asks at once, and is over when the window knows it, or after a while. A window that finds its core gone starts
    /// another, whose run would then end without a reason.
    fn tell_window_that_the_session_ends(&self) -> impl Future<Output = ()> + use<> {
        let told = self.desktop.link.ask::<()>(WindowCall::SessionEnds);
        async move {
            match tokio::time::timeout(WINDOW_WAIT, told).await {
                Ok(Ok(()) | Err(WindowError::NoWindow)) => {}
                Ok(Err(error)) => tracing::warn!("[window] {error}"),
                Err(_) => tracing::warn!("[window] nobody heard that the session ends"),
            }
        }
    }

    /// Ends the app for an update. The window goes first, because one that finds its core gone starts another, and an
    /// installer waits for both.
    fn end_for_the_update(&self, after: After) {
        match after {
            After::StartsAgain => {
                let window = ByTheWindow(self);
                window.relaunch();
                window.quit();
            }
            After::Ends => {
                let (page, act) = (None, WindowAct::Destroy);
                let gone = self
                    .desktop
                    .link
                    .ask::<()>(WindowCall::OnWindow { page, act });
                let stop = Arc::clone(&self.stop);
                OnTheDesk.spawn(Box::pin(async move {
                    // A window that is gone at once gives no answer, and that is as good as one.
                    let _ = tokio::time::timeout(WINDOW_WAIT, gone).await;
                    stop.notify_one();
                }));
            }
        }
    }

    /// The core goes on without its window, so an update that is installed at the end would wait for days. With no window
    /// and nothing that runs, this is the end.
    fn may_end_for_an_update(&self) -> bool {
        let agents = self.agents.as_ref();
        let sessions = agents.map(|agents| agents.sessions.list_sessions());
        let states = sessions.into_iter().flatten().map(|session| session.status);
        // An agent that is being started has no session yet, and is a working one for the updater.
        self.news.updater.count_working() == 0
            && may_end_now(self.news.engine.waits_for_the_end(), states)
    }

    /// The computer sleeps only once the time is on the disk.
    #[cfg(any(windows, target_os = "linux"))]
    async fn checkpoint_is_written(&self) {
        let writes = self.checkpoint.take();
        if let Some(writes) = writes {
            // Fails only when the write panicked, which has been told.
            let _ = writes.await;
        }
    }
}

impl AppProgram {
    /// Makes it. Nothing begins before [`start`](Self::start).
    pub fn new(from: ProgramFrom<'_>) -> Rc<Self> {
        let desk = from.desk;
        let folder = desk.databases.paths().config_dir().to_owned();
        let reports = from.records.reports;
        let webgl = Webgl::new();
        let facts = facts();
        let app = Rc::new(CoreApp {
            folder,
            configs: desk.configs.clone(),
            timers: Rc::clone(&desk.timers),
            desktop: from.shared.desktop.clone(),
            projects: from.shared.projects.clone(),
            messages: from.projects,
            workflows: from.workflows,
            agents: from.agents,
            homes: from.homes,
            awake: from.awake,
            browsers: from.browsers,
            ends_with_its_window: ends_with_its_window(&facts),
            phones: from.shared.phones.clone(),
            news: from.news,
            auto_update: Rc::clone(&desk.auto_update),
            developer: desk.developer.clone(),
            follows_updates: Cell::default(),
            follows_announcements: Cell::default(),
            uptime: Arc::clone(&reports.uptime),
            reports,
            started_at: facts.started_at,
            off_main: from.off_main,
            host_memory: from.records.host_memory,
            crashes: Arc::clone(&from.records.diagnostics.crashes),
            memory_sampler: RefCell::default(),
            counts_sessions: RefCell::default(),
            runtime: desk.runtime.clone(),
            database_dialog: DatabaseDialog::new(desk, &from.stop),
            descriptor_probe: RefCell::default(),
            webgl: webgl.clone(),
            languages: RefCell::default(),
            window: RefCell::default(),
            restart: Restart::default(),
            starts_again: RefCell::default(),
            quit: from.quit,
            stop: from.stop,
            is_ending: Cell::default(),
            is_replaced: from.is_replaced,
            ends_now: Arc::default(),
            checkpoint: RefCell::default(),
        });
        let ending = Rc::downgrade(&app);
        app.news.engine.ends_with(Rc::new(move |after| {
            if let Some(app) = ending.upgrade() {
                app.is_replaced.store(true, Ordering::Relaxed);
                app.end_for_the_update(after);
            }
        }));
        #[cfg(test)]
        HERE.set(Rc::downgrade(&app));
        let is_dev = facts.is_dev;
        let began = Instant::now();
        let since = move || began.elapsed().as_secs_f64() * 1000.0;
        let startup_timer = Arc::new(StartupTimer::new(!is_dev, 0.0, Box::new(since)));
        desk.developer.times_the_start(&startup_timer);
        let program = Program::new(ProgramParts {
            app: Rc::clone(&app) as Rc<dyn ProgramApp>,
            facts,
            timers: Rc::clone(&desk.timers),
            tasks: Rc::new(DeskTasks),
            usage: Arc::new(NoUsage),
            reports: Arc::new(Log),
            shutdown: Arc::clone(&desk.quitting),
            crashes: {
                let pushes = desk.pushes.clone();
                Arc::new(move |failure, message| pushes.core_failed(failure, message))
            },
            quit_cause: from.quit_cause,
            gate: Arc::<StartupGate>::default(),
            startup_timer,
            boot_settle: Rc::clone(&desk.boot),
            webgl: webgl.gate,
            pull_request_reports: Rc::new(ChokepointReporter::new("pr", Arc::new(Log))),
        });
        let this = Rc::new(Self {
            program,
            app,
            started: watch::Sender::new(false),
            #[cfg(windows)]
            system_events: RefCell::default(),
        });
        this.hear_the_window();
        this
    }

    /// Tells the program what happens to the main window.
    fn hear_the_window(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        self.app.desktop.on_happened(Rc::new(move |page, what| {
            // `window_place.rs` keeps where it is, and the desktop says when it lost the keyboard.
            if page.is_some() || what != Happened::Closed {
                return;
            }
            let Some(this) = this.upgrade() else {
                return;
            };
            if let Some(events) = this.app.window.take() {
                events.send(WindowEvent::Closed);
            }
            if this.app.may_end_for_an_update() {
                // On macOS the window's program is still there, and would start another core.
                this.app.end_for_the_update(After::Ends);
                return;
            }
            // It may still be on its way, or macOS unpacks it. Nobody asks again, and it would wait for days.
            let waits = Rc::downgrade(&this);
            this.app.news.engine.once_ready(move || {
                if let Some(this) = waits.upgrade()
                    && this.app.window.borrow().is_none()
                    && this.app.may_end_for_an_update()
                {
                    this.app.end_for_the_update(After::Ends);
                }
            });
        }));
        let this = Rc::downgrade(self);
        self.app.desktop.on_crashed(Rc::new(move |gone| {
            if let Some(this) = this.upgrade() {
                this.app.process_gone(gone);
                // A run of the end to end tests always draws with the card.
                if gone.what == BrowserProcess::Browser && !is_played() {
                    this.program.browser_ended();
                }
            }
        }));
        let this = Rc::downgrade(self);
        self.app.desktop.on_focus(Rc::new(move |has_focus| {
            if let Some(this) = this.upgrade() {
                this.program.focus_changed(has_focus);
            }
        }));
        let this = Rc::downgrade(self);
        self.app.desktop.on_system(Rc::new(move |event| {
            if let Some(this) = this.upgrade() {
                this.told_by_the_system(event);
            }
        }));
        let this = Rc::downgrade(self);
        self.app.desktop.on_opened(Rc::new(move || {
            let Some(this) = this.upgrade() else {
                return;
            };
            // The start makes its own window, also when none is there yet.
            if this.app.window.borrow().is_none() {
                if *this.started.borrow() {
                    this.program.activate();
                }
                return;
            }
            // The window of the start came after it, and the two that need one have not begun.
            if let Some(window) = this.program.main_window()
                && !this.app.follows_announcements.get()
            {
                for step in [WindowStep::InitUpdater, WindowStep::InitAnnouncements] {
                    if let Err(error) = this.app.run_with_window(&this.program, step, &window) {
                        tracing::error!("[APP] A late window got no news: {error}");
                    }
                }
            }
        }));
    }

    /// What the original does from its first line on, as far as the core has not done it. A service starts it.
    pub fn start(self: &Rc<Self>) {
        #[cfg(unix)]
        end_on_a_signal(&self.program);
        #[cfg(any(windows, target_os = "linux"))]
        self.hear_the_system();
        self.hear_of_a_crash_notice();
        let this = Rc::clone(self);
        OnTheDesk.spawn(Box::pin(async move {
            match this.program.prepare() {
                Ok(Prepared::GoOn) => this.program.start().await,
                Ok(Prepared::RunsAlready) => {}
                Err(error) => tracing::error!("[start] the program did not start: {error}"),
            }
            this.started.send_replace(true);
        }));
    }

    /// A report can arrive while a window is open, and its page has asked for the notice by then. A notice from before this
    /// waits for the page, which gets its answer once the start is over.
    fn hear_of_a_crash_notice(self: &Rc<Self>) {
        let (say, mut told) = mpsc::unbounded_channel();
        let notices = &self.app.reports.crash_notices;
        notices.set_on_waiting(Arc::new(move || {
            // It fails only once the desk has ended.
            let _ = say.send(());
        }));
        let this = Rc::downgrade(self);
        OnTheDesk.spawn(Box::pin(async move {
            while told.recv().await.is_some() {
                let Some(this) = this.upgrade() else {
                    return;
                };
                this.program.crash_notice_waits();
            }
        }));
    }

    /// Opens the folder that the start names, now or once the database can be read.
    pub fn open_named(
        &self,
        path: String,
    ) -> impl Future<Output = Result<(), kangentic_ipc_task_lifecycle::app::Failure>> + use<> {
        let messages = self.app.messages.clone();
        self.app.database_dialog.open_named(path, messages)
    }

    /// Shows the window that is open. False without one, and then whoever asks opens it: a window of the port is a
    /// program of its own, so the core never makes the main one.
    pub fn second_start(&self) -> bool {
        let is_open =
            self.app.window.borrow().is_some() && self.app.desktop.link.standing(None).is_some();
        if is_open {
            self.program.second_instance();
        }
        is_open
    }

    /// Whether the system may go on at once. A shutdown waits until the core has ended.
    fn told_by_the_system(&self, event: SystemEvent) -> QuitAnswer {
        match event {
            SystemEvent::SessionEnds => self.program.session_ends(),
            SystemEvent::ShutsDown => return self.program.system_shuts_down(),
            SystemEvent::Sleeps => self.program.power_event(PowerEvent::Suspend),
            SystemEvent::Wakes => self.program.power_event(PowerEvent::Resume),
            SystemEvent::Unlocked => self.program.power_event(PowerEvent::UnlockScreen),
        }
        QuitAnswer::GoOn
    }

    /// Sleep, a wake and a shutdown. Electron hears no unlocked screen there either.
    #[cfg(target_os = "linux")]
    fn hear_the_system(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        OnTheDesk.spawn(Box::pin(async move {
            let mut manager = match LoginManager::hear().await {
                Ok(manager) => manager,
                Err(error) => {
                    tracing::warn!(
                        "[power] nobody says that the computer sleeps or shuts down: {error}"
                    );
                    return;
                }
            };
            while let Some(news) = manager.next().await {
                let Some(this) = this.upgrade() else {
                    return;
                };
                let event = match news {
                    LoginNews::Sleeps => SystemEvent::Sleeps,
                    LoginNews::Wakes => SystemEvent::Wakes,
                    LoginNews::ShutsDown => SystemEvent::ShutsDown,
                };
                if this.told_by_the_system(event) == QuitAnswer::GoOn {
                    this.app.checkpoint_is_written().await;
                    manager.go_on(news);
                }
            }
        }));
    }

    /// The end of the session, sleep, a wake and an unlocked screen. Each is dealt with before Windows goes on.
    #[cfg(windows)]
    fn hear_the_system(self: &Rc<Self>) {
        let (say, mut told) = mpsc::unbounded_channel();
        let heard = SystemEvents::hear(move |event| {
            let (done, is_done) = std::sync::mpsc::channel();
            if say.send((event, done)).is_err() {
                return;
            }
            if event == SystemEvent::SessionEnds {
                // Windows may end this process once this returns. The core ends by itself before that.
                std::thread::sleep(SESSION_END_WAIT);
            } else {
                // A core that is busy for longer deals with it later.
                let _ = is_done.recv_timeout(POWER_WAIT);
            }
        });
        match heard {
            Ok(heard) => drop(self.system_events.replace(Some(heard))),
            Err(error) => {
                tracing::error!("[start] the core does not hear the end of the session: {error}");
                return;
            }
        }
        let this = Rc::downgrade(self);
        OnTheDesk.spawn(Box::pin(async move {
            while let Some((event, done)) = told.recv().await {
                let Some(this) = this.upgrade() else {
                    return;
                };
                match event {
                    SystemEvent::SessionEnds => {
                        let told = this.app.tell_window_that_the_session_ends();
                        this.told_by_the_system(event);
                        told.await;
                        this.app.stop.notify_one();
                    }
                    _ => {
                        this.told_by_the_system(event);
                        this.app.checkpoint_is_written().await;
                    }
                }
                // Nobody waits any more when it took too long.
                let _ = done.send(());
            }
        }));
    }

    /// A message that needs the start to be over waits for it.
    pub async fn started(&self) {
        // Fails only when the program is gone, and it is asked here.
        let _ = self.started.subscribe().wait_for(|is_over| *is_over).await;
    }

    /// Asks the main page what it can draw, for the answer that follows.
    pub async fn look_at_graphics(&self) {
        self.app.webgl.look(&self.app.desktop).await;
    }

    /// Asks the system which languages the person reads, for the answer that follows.
    pub async fn look_at_languages(&self) {
        match tokio::task::spawn_blocking(system_languages).await {
            Ok(languages) => drop(self.app.languages.replace(Some(languages))),
            Err(error) => tracing::warn!("[I18N] The system did not say its languages: {error}"),
        }
    }

    /// Ends what runs: the clean-up, and then the wait for the terminals.
    pub async fn end(&self) {
        self.app.is_ending.set(true);
        // The system waits for nobody then, and would end the installer halfway.
        let mut system_ends = self.app.quit.has_begun();
        if self.app.is_replaced.load(Ordering::Relaxed) && !system_ends {
            self.app.quit.begin_leaving().await;
            system_ends = self.app.quit.has_begun();
        }
        if self.program.before_quit() == QuitAnswer::Hold {
            self.app.ends_now.notified().await;
        }
        self.app.quit.leave(!system_ends).await;
        let news = &self.app.news;
        if !system_ends && news.engine.waits_for_the_end() {
            news.updater.note_install_on_quit(0);
            news.engine.install_at_the_end();
        }
    }
}

/// A first start notes its version, so that it shows no news of it. The first board reads it.
pub fn keep_the_first_version(desk: &Desk, settings_existed: bool) {
    if !settings_existed {
        let version = Value::from(env!("CARGO_PKG_VERSION"));
        desk.configs.save(&Values::from_iter([(
            "lastWhatsNewShownVersion".to_owned(),
            version,
        )]));
    }
}

/// `process.on('SIGINT')` and the two others.
#[cfg(unix)]
fn end_on_a_signal(program: &Rc<Program>) {
    use tokio::signal::unix::{SignalKind, signal};
    for kind in [
        SignalKind::interrupt(),
        SignalKind::terminate(),
        SignalKind::hangup(),
    ] {
        let program = Rc::downgrade(program);
        let mut asked = match signal(kind) {
            Ok(asked) => asked,
            Err(error) => {
                tracing::error!("[start] the core does not hear a signal: {error}");
                continue;
            }
        };
        OnTheDesk.spawn(Box::pin(async move {
            asked.recv().await;
            if let Some(program) = program.upgrade() {
                program.signal();
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Else a click on Restart gives the open window another core, and the program that holds the window never hears of it.
    #[test]
    fn a_core_whose_window_is_held_ends_with_that_window() {
        let ends_so = |arguments: &[&str], is_dev| {
            let arguments: Vec<String> = arguments.iter().map(|one| (*one).to_owned()).collect();
            ends_with_its_window(&ProgramFacts {
                is_dev,
                launch: launch(&arguments),
                ..facts()
            })
        };
        assert!(ends_so(&["--ephemeral", "--dev-restart-file=/a"], true));
        assert!(ends_so(&["--dev-restart-file=/a"], true));
        assert!(!ends_so(&[], true));
        assert!(!ends_so(&["--dev-restart-file=/a"], false));
    }

    #[test]
    fn an_app_without_a_window_goes_on_only_for_what_runs() {
        use SessionStatus::{Exited, Queued, Running, Suspended};
        assert!(may_end_now(true, [].into_iter()));
        assert!(may_end_now(true, [Suspended, Exited].into_iter()));
        assert!(!may_end_now(true, [Exited, Running].into_iter()));
        assert!(!may_end_now(true, [Queued].into_iter()));
        assert!(!may_end_now(false, [].into_iter()));
    }

    #[test]
    fn a_core_that_carries_on_makes_no_projects_again() {
        let started = ["core", "1f-2e", "--ephemeral", "--cwd=/a"]
            .map(str::to_owned)
            .to_vec();
        assert_eq!(launch(&started).named_folder(), Some("/a"));
        let mut later = started;
        later.push(CARRIES_ON.to_owned());
        let later = launch(&later);
        assert!(later.is_ephemeral);
        assert_eq!(later.folder, None);
    }
}
