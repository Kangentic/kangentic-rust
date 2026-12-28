//! The app around the program: [`RunningApp`] is the real [`ProgramApp`], over the parts of the other crates.
//!
//! It decides nothing that the program or a part can decide. What it knows is who does a step, and which part hears of
//! which other one. The window library, the messages, the tool
//! server and the developer tools stay behind the traits of [`outside`]. All but the first have their real type here.

pub mod boot;
pub mod developer;
pub mod hops;
pub mod messages;
pub mod outside;
pub mod sessions;
pub mod tasks_of_app;
pub mod tool_server;
pub mod updates;

use std::cell::{OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_accounts::folder::accounts_root_of;
use kangentic_accounts::inherited_home::{
    HomeVariables, InheritedHomes, folder_home_variable_names,
};
use kangentic_activity_tracking::Timers;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::process::Processes;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::shared::process_liveness::is_process_alive;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::client::{Analytics, AppFacts};
use kangentic_analytics::analytics::client_id::{MACHINE_ID_TIMEOUT, resolve_client_id};
use kangentic_analytics::analytics::crash_notice::CrashNoticeHolder;
use kangentic_analytics::analytics::error_reporting::ErrorReporting;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_analytics::analytics::machine_id::read_hashed_machine_id;
use kangentic_analytics::analytics::os_props::{ThisSystem, read_operating_system_props};
use kangentic_analytics::analytics::run_state::RunState;
use kangentic_analytics::analytics::run_uptime::{PreviousRun, RecordedExit, RunUptime};
use kangentic_analytics::analytics::settings_snapshot::track_settings_snapshot;
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::UsageAnalytics;
use kangentic_analytics::outside::{self as analytics_outside, SystemFiles};
use kangentic_artifacts::server::ArtifactServers;
use kangentic_automations::stop_script::StopScripts;
use kangentic_boards_bitbucket::BitbucketAccounts;
use kangentic_boards_gitlab::GitLabAccounts;
use kangentic_boards_registry::sign_in_keep_alive::SignInKeepAlive;
use kangentic_browser_sessions::idle_sweep::IdleBrowserSweep;
use kangentic_browser_sessions::jar_sweep::{SavedJars, sweep_orphaned_jars};
use kangentic_browser_sessions::lanes::LaneManager;
use kangentic_browser_sessions::machine_state::{CpuSpeedLimits, WakeClock};
use kangentic_config::config::{
    AppPaths, ConfigManager, Values, WriteFailureNotices, app_config, window_notifier,
};
use kangentic_config::databases::{GlobalDatabaseDialog, SoftDatabase, SoftlyOptions};
use kangentic_config::outside::{SessionEvents, caught_error};
use kangentic_config::platform::{
    AppNapActivity, AppNapCheckResult, AppNapHolder, AppNapReporter, AppNapSelfChecks,
    MirroredAppNap, StayAwake, StayAwakeHolder, StayAwakeReporter, TAIL, attach_app_nap,
    system_stay_awake_blocker,
};
use kangentic_devtools::app_data::AppData;
use kangentic_devtools::preview::clones::PreviewClones;
use kangentic_devtools::preview::preview_task_label;
use kangentic_devtools::server::app::NativeMenuKind;
use kangentic_diagnostics::descriptor_table::{DescriptorTable, DescriptorTableProbe};
use kangentic_diagnostics::event_loop_lag::LagMonitor;
use kangentic_diagnostics::gpu_health::{
    FeatureStatus, GpuEscalationRecord, clear_gpu_escalation, read_pending_gpu_escalation,
};
use kangentic_diagnostics::host_memory::{HostMemory, HostMemoryOptions, HostMemorySampler};
use kangentic_diagnostics::host_memory_census::HostMemoryCensusTaker;
use kangentic_diagnostics::install::{Diagnostics, DiagnosticsOptions};
use kangentic_diagnostics::process_metrics::AppProcesses;
use kangentic_git_core::diff_watcher::DiffWatcher;
use kangentic_git_core::line_count::line_count_client::LineCountClient;
use kangentic_git_core::zombie_reaper::ZombieReaper;
use kangentic_git_worktrees::git_fetch_scheduler::GitFetchScheduler;
use kangentic_git_worktrees::worktree_copy::worktree_copy_client::WorktreeCopyClient;
use kangentic_git_worktrees::worktrees::Worktrees;
use kangentic_ipc_handlers::i18n::{init_language, locale_argument};
use kangentic_ipc_handlers::notifications::app_badge::AppBadge;
use kangentic_ipc_handlers::notifications::desktop_notifier::DesktopNotifier;
use kangentic_ipc_helpers::task_cleanup::removed_worktrees::{ProjectCliPaths, RemovedWorktrees};
use kangentic_pop_out::{OpenContext, PopOutWindowManager, SavedBounds};
use kangentic_pr::refresh_scheduler::PrRefreshScheduler;
use kangentic_pty_host::client::transport::HostTransport;
use kangentic_pty_host::report::{PTY_HOST_STALL_AT_QUIT_FILE_NAME, PtyHostReports};
use kangentic_pty_host::request_errors::HostRequestError;
use kangentic_pty_lifecycle::main_thread::Tasks;
use kangentic_pty_lifecycle::spawn::shell_launch::find_executable_spawn_helper;
use kangentic_pty_sessions::events::Subscription;
use kangentic_pty_sessions::manager::{PtyKillReport, SessionManager};
use kangentic_pty_sessions::reports::abandoned::report_abandoned_launches;
use kangentic_pty_sessions::reports::launch::LaunchReporter;
use kangentic_retrieval_index::checkpoint_driver::CheckpointDriver;
use kangentic_retrieval_index::retrieval_client::RetrievalClient;
use kangentic_retrieval_index::retrieval_service::RetrievalService;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{CrashNotice, HostMemorySample, Number, Project, ipc};
use kangentic_transcription::service::TranscriptionService;
use kangentic_workflows::Workflows;
use serde_json::{Value, json};
use tokio::runtime::Handle;
use uuid::Uuid;

use crate::announcements::Announcements;
use crate::lock;
use crate::program::{
    DatabaseFailures, Later, MainWindow, NewMainWindow, PopOutHooks, Program, ProgramApp,
    ProgramFacts, SessionTotals, Step, ToolServerAddress, WindowEvents, WindowStep, Work,
};
use crate::quit::ShutdownFlag;
use crate::quit::app_parts::ProgramSlot;
use crate::quit::clean_up::{CleanUpOptions, CleanUpParts, StepError, clean_up};
use crate::quit::exit_drain::drain_pty_exits;
use crate::quit::failsafe::{OwnProcess, start_hard_failsafe};
use crate::relaunch::{RelaunchContext, Restart};
use crate::shell_env::{ShellEnv, restore_shell_env};
use crate::start::{BackgroundPreview, DeveloperFlagKey};
use crate::updater::{AutoUpdateSetting, CheckReason, Updater};
use crate::windows::{
    DEV_PROCESS_APP_ID, ImageMenuEntry, MessageBox, NativeMenus, TextMenuEntry, TextMenuPage,
    application_menu, image_menu, is_first_party_permission_allowed, needs_dev_taskbar_identity,
    saved_window_bounds, text_menu, window_background_color,
};
use crate::worktree_task::find_task_by_worktree_path;
use hops::{Hops, Landing, hops};
use outside::{
    AppMessages, DatabaseDialogWindows, DatabaseJarOwners, Desktop, DeveloperTools,
    GlobalOpenFailure, MenuItem, SettingsReports, ThisApp, ThisMachine, ToolServer, WindowSlot,
    WindowState, caught,
};
use sessions::SessionMirror;

/// The identity of an installed port. It is never the one of the app it is measured against.
pub const APP_ID: &str = "com.kangentic.port";

/// `GPU_HEALTH_FILE_PATH`
const GPU_HEALTH_FILE: &str = "gpu-health.json";
/// `RUN_UPTIME_FILE_PATH`
const RUN_UPTIME_FILE: &str = "analytics-run.json";
/// `ABANDONED_LAUNCHES_FILE_PATH`
pub const ABANDONED_LAUNCHES_FILE: &str = "abandoned-launches.json";
const USAGE_FILE: &str = "analytics-usage.json";
const CLIENT_ID_FILE: &str = "analytics-client-id.json";

/// How long the search for old processes may take.
const ZOMBIE_SCAN_TIMEOUT: Duration = Duration::from_millis(1500);

/// Adds what the diagnostics listen with to the log.
pub type Subscribe = Box<dyn FnOnce(&Arc<Diagnostics>)>;

/// The computer, and what the app was started with.
pub struct Machine {
    pub files: Arc<dyn Files>,
    pub processes: Arc<dyn Processes>,
    pub own_process: Rc<dyn OwnProcess>,
    pub off_main: Arc<OffMain>,
    /// Shared with every part that starts a process.
    pub environment: Arc<Mutex<Environment>>,
    /// What became of the home folders that the environment names. The accounts ask it too. Who needs both locks takes
    /// this one first, and the environment second.
    pub inherited_homes: Arc<Mutex<InheritedHomes>>,
    /// `os.homedir()`
    pub home_folder: String,
    /// `process.cwd()`
    pub working_folder: String,
    /// Where node-pty's helper of macOS may be.
    pub spawn_helpers: Vec<String>,
    pub paths: AppPaths,
    /// The folder this app has on this computer when nothing names another. A preview has one of its own, and its
    /// task is in the board of this one. The original reads the folder of the installed app, which the port never
    /// opens: `AppPaths` of a [`LaunchEnvironment`](kangentic_config::config::LaunchEnvironment) with neither
    /// argument nor variable for the data folder.
    pub standing_paths: AppPaths,
}

/// What is measured and reported. The port sends none of it.
pub struct Reporting {
    pub reports: Arc<dyn ErrorReports>,
    pub settings_reports: Arc<SettingsReports>,
    pub analytics: Arc<Analytics>,
    pub usage: Arc<UsageAnalytics>,
    pub errors: ErrorReporting,
    pub run_state: Arc<RunState>,
    pub run_uptime: Arc<RunUptime>,
    pub crash_notices: Arc<CrashNoticeHolder>,
    pub launches: Rc<LaunchReporter>,
    pub pty_host: Rc<PtyHostReports>,
    /// Taken by the step that installs them, with what adds them to the log.
    pub diagnostics: RefCell<Option<(DiagnosticsOptions, Subscribe)>>,
    pub processes: Arc<dyn AppProcesses>,
    pub host_memory: Arc<HostMemory>,
    pub census: Arc<HostMemoryCensusTaker>,
    pub descriptors: Arc<DescriptorTable>,
}

/// The settings and the databases.
pub struct Saved {
    pub settings: ConfigManager,
    pub write_failures: Arc<WriteFailureNotices>,
    pub soft: Arc<SoftDatabase>,
    pub data: AppData,
    /// `KANGENTIC_SUPPRESS_DB_DIALOG`, for tests.
    pub database_dialog_suppressed: bool,
}

/// What stays awake, and what is told of it.
pub struct Awake {
    pub app_nap: Arc<AppNapActivity>,
    pub app_nap_reporter: AppNapReporter,
    pub stay_awake: Arc<StayAwake>,
    pub stay_awake_reporter: StayAwakeReporter,
    pub wake_clock: Arc<WakeClock>,
    pub cpu_speed_limits: Arc<CpuSpeedLimits>,
}

/// Where a second window finds its page.
pub struct PopOutPages {
    pub dev_server_url: Option<String>,
    pub vite_name: String,
    pub preload_path: String,
}

/// The agents, the browser and the background work.
pub struct Services {
    pub sessions: Rc<SessionManager>,
    /// Where the terminals run. The session manager has the same one.
    pub pty_host: Arc<dyn HostTransport>,
    /// `homeVariableSources`
    pub agent_homes: Vec<HomeVariables>,
    pub retrieval: RetrievalClient,
    pub retrieval_service: RetrievalService,
    pub worktrees: Worktrees,
    /// Its paths come from [`cli_paths_of_open_app`].
    pub removed_worktrees: Rc<RemovedWorktrees>,
    pub worktree_copies: Arc<WorktreeCopyClient>,
    pub git_fetches: GitFetchScheduler,
    pub line_counts: Arc<LineCountClient>,
    pub zombies: Arc<ZombieReaper>,
    pub diff_watcher: Arc<DiffWatcher>,
    pub pull_requests: Rc<PrRefreshScheduler>,
    pub stop_scripts: Rc<StopScripts>,
    pub workflows: Rc<Workflows>,
    pub artifact_servers: Arc<ArtifactServers>,
    pub transcription: TranscriptionService,
    pub sign_ins: Arc<SignInKeepAlive>,
    pub gitlab: Arc<GitLabAccounts>,
    pub bitbucket: Arc<BitbucketAccounts>,
    pub lanes: Arc<LaneManager>,
    pub idle_browsers: Arc<IdleBrowserSweep>,
    pub saved_jars: Arc<dyn SavedJars>,
    pub desktop_notifier: Rc<DesktopNotifier>,
    pub app_badge: Rc<AppBadge>,
    pub preview_clones: Rc<PreviewClones>,
}

/// The windows, and what is shown in them.
pub struct Shown {
    pub pop_outs: Rc<PopOutWindowManager>,
    pub pop_out_pages: PopOutPages,
    pub menus: Arc<NativeMenus>,
    pub updater: Rc<Updater>,
    pub auto_update: Rc<AutoUpdateSetting>,
    pub announcements: Rc<Announcements>,
    pub background_preview: Arc<BackgroundPreview>,
}

/// What [`RunningApp`] works with.
pub struct RunningParts {
    pub facts: ProgramFacts,
    pub timers: Rc<Timers>,
    pub tasks: Rc<dyn Tasks>,
    /// Where work goes that any thread may do.
    pub runtime: Handle,
    /// Shared with [`AppParts`](crate::quit::app_parts::AppParts).
    pub program: ProgramSlot,
    pub shutdown: Arc<ShutdownFlag>,
    pub restart: Arc<Restart>,
    pub clean_up: CleanUpParts,
    pub desktop: Rc<dyn Desktop>,
    pub messages: Rc<dyn AppMessages>,
    pub tool_server: Rc<dyn ToolServer>,
    /// Only in a build for developers.
    pub developer_tools: Option<Rc<dyn DeveloperTools>>,
    pub machine: Machine,
    pub reporting: Reporting,
    pub saved: Saved,
    pub awake: Awake,
    pub services: Services,
    pub shown: Shown,
}

/// What other threads ask of the main one.
struct OnMain {
    program: Weak<Program>,
    removed_worktrees: Rc<RemovedWorktrees>,
}

/// What runs until it is dropped.
#[derive(Default)]
struct Running {
    memory_sampler: Option<HostMemorySampler>,
    descriptor_probe: Option<DescriptorTableProbe>,
    checkpoints: Option<CheckpointDriver>,
    app_nap: Option<Box<dyn Send + Sync>>,
    mirrored: Vec<Subscription>,
}

/// The app, around the [`Program`].
pub struct RunningApp {
    parts: RunningParts,
    windows: WindowSlot,
    database_failures: Arc<DatabaseFailures>,
    global_open_failure: Arc<GlobalOpenFailure>,
    database_dialog: Arc<GlobalDatabaseDialog<DatabaseDialogWindows>>,
    tool_server_reports: ChokepointReporter,
    mirror: SessionMirror,
    diagnostics: OnceCell<Arc<Diagnostics>>,
    running: RefCell<Running>,
    hops: Hops<OnMain>,
    landing: RefCell<Option<Landing<OnMain>>>,
    /// The target of the hops, which holds it weakly.
    on_main: OnceCell<Rc<OnMain>>,
}

/// `safeReadDeveloperFlag(key)`, for the diagnostics, which ask from any thread.
pub fn developer_flag(
    facts: &ProgramFacts,
    settings: &ConfigManager,
    key: DeveloperFlagKey,
) -> Box<dyn Fn() -> bool + Send + Sync> {
    let (facts, settings) = (facts.clone(), settings.clone());
    Box::new(move || facts.developer_flag(&settings.load(), key))
}

/// The CLIs a project chose, for [`RemovedWorktrees`]. None before the parts of an open project are there.
#[must_use]
pub fn cli_paths_of_open_app(
    settings: ConfigManager,
    messages: Rc<dyn AppMessages>,
) -> ProjectCliPaths {
    Rc::new(move |project_path| {
        if !messages.is_registered() {
            return None;
        }
        let settings = settings.effective_config(Some(project_path.as_ref()));
        Some(app_config(&settings).agent.cli_paths)
    })
}

/// A setting that is on unless the user turned it off.
fn is_on(settings: &Values, key: &str) -> bool {
    settings.get(key) != Some(&Value::Bool(false))
}

/// The user picked the entry at `index` of the menu over a picture.
fn pick_of_image(
    entries: &[ImageMenuEntry],
    index: usize,
    click: &Value,
    page: &dyn TextMenuPage,
    copy_image: &dyn Fn(&str),
) {
    let Some(ImageMenuEntry::Item { action, .. }) = entries.get(index) else {
        return;
    };
    match action.script() {
        Some(script) => page.run_script(script),
        None => copy_image(click["srcURL"].as_str().unwrap_or_default()),
    }
}

/// The user picked the entry at `index` of the menu over text.
fn pick_of_text(entries: &[TextMenuEntry], index: usize, click: &Value, page: &dyn TextMenuPage) {
    if let Some(TextMenuEntry::Item { action, .. }) = entries.get(index) {
        let at = |axis: &str| Number::from(click[axis].as_f64().unwrap_or_default());
        action.run(page, at("x"), at("y"));
    }
}

/// `process.env.PATH = path`, and the homes the shell names.
pub fn take_shell(
    environment: &mut Environment,
    shell: ShellEnv,
    adopt_homes: impl FnOnce(&mut Environment, &Environment),
) {
    if let Some(path) = shell.path {
        environment.insert("PATH".to_owned(), path);
    }
    adopt_homes(environment, &shell.variables);
}

impl RunningApp {
    #[must_use]
    pub fn new(parts: RunningParts) -> Rc<Self> {
        let (hops, landing) = hops();
        let reports = &parts.reporting.reports;
        Rc::new(Self {
            windows: WindowSlot::default(),
            database_failures: Arc::new(DatabaseFailures::new(reports.clone())),
            global_open_failure: Arc::default(),
            database_dialog: GlobalDatabaseDialog::new(
                parts.saved.data.databases.clone(),
                parts.saved.soft.clone(),
                DatabaseDialogWindows(parts.desktop.shared()),
                parts.saved.database_dialog_suppressed,
            ),
            tool_server_reports: ChokepointReporter::new("mcp_server_start", reports.clone()),
            mirror: SessionMirror::default(),
            diagnostics: OnceCell::new(),
            running: RefCell::default(),
            hops,
            landing: RefCell::new(Some(landing)),
            on_main: OnceCell::new(),
            parts,
        })
    }

    /// Makes the program known to the parts that were made before it. Call it once, before
    /// [`Program::prepare`].
    ///
    /// It also gives the reports their sources, which the original does between the steps of its start. No step waits
    /// for one, and a report before then would find no window either way.
    pub fn connect(&self, program: &Rc<Program>) {
        // Only the first program counts, and there is one.
        let _ = self.parts.program.set(Rc::downgrade(program));
        if let Some(landing) = self.landing.take() {
            let on_main = self.on_main.get_or_init(|| {
                Rc::new(OnMain {
                    program: Rc::downgrade(program),
                    removed_worktrees: self.parts.services.removed_worktrees.clone(),
                })
            });
            landing.serve(self.parts.tasks.clone(), Rc::downgrade(on_main));
        }
        let reporting = &self.parts.reporting;
        let desktop = self.parts.desktop.shared();
        reporting.run_state.set_source(Some(Arc::new(WindowState {
            window: self.windows.clone(),
            desktop: desktop.clone(),
        })));
        let app_nap = self.parts.awake.app_nap.clone();
        reporting
            .run_state
            .set_app_nap_source(Some(Arc::new(move || Ok(app_nap.state()))));
        reporting.run_state.register_thermal_source(
            Arc::new(move || desktop.thermal_state()),
            analytics_outside::Platform::current(),
        );
        let hops = self.hops.clone();
        reporting.crash_notices.set_on_waiting(Arc::new(move || {
            hops.tell(|main| main.with_program(Program::crash_notice_waits));
        }));
    }

    /// The sessions as any thread may read them.
    #[must_use]
    pub fn session_events(&self) -> Arc<dyn SessionEvents> {
        self.mirror.events()
    }

    /// What the diagnostics are made of, once their step ran. The window library tells its `crashes` of a page or a
    /// graphics process that ended.
    #[must_use]
    pub fn diagnostics(&self) -> Option<&Arc<Diagnostics>> {
        self.diagnostics.get()
    }

    fn file(&self, name: &str) -> PathBuf {
        self.parts.machine.paths.config_dir().join(name)
    }

    fn file_text(&self, name: &str) -> String {
        self.file(name).to_string_lossy().into_owned()
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a time in milliseconds is far below the limit"
    )]
    fn now(&self) -> i64 {
        self.parts.timers.now_ms() as i64
    }

    fn accounts_root(&self) -> String {
        let config_dir = self.parts.machine.paths.config_dir().to_string_lossy();
        accounts_root_of(self.parts.facts.platform, &config_dir)
    }

    fn settings_file(&self) -> Option<String> {
        let file = self.parts.machine.paths.config_file();
        self.parts
            .machine
            .files
            .read_text(&file.to_string_lossy())
            .ok()
    }

    fn install_diagnostics(&self) {
        if let Some((options, subscribe)) = self.parts.reporting.diagnostics.take() {
            let diagnostics = self
                .diagnostics
                .get_or_init(|| Arc::new(Diagnostics::new(options)));
            subscribe(diagnostics);
            diagnostics.crashes.install_panic_hook();
        }
    }

    fn listen_to_worktrees(&self, step: Step) {
        let hops = self.hops.clone();
        let worktrees = &self.parts.services.worktrees;
        if step == Step::SetWorktreeRemovedListener {
            worktrees.set_worktree_removed_listener(Some(Arc::new(move |path| {
                let told = hops.wait_for(move |main: &OnMain| {
                    let removed = main.removed_worktrees.clone();
                    Box::pin(async move { removed.notify_removed(&path).await })
                });
                Box::pin(async move {
                    told.await;
                    Ok(())
                })
            })));
        } else {
            worktrees.set_worktree_removing_listener(Some(Arc::new(move |path| {
                let told = hops.wait_for(move |main: &OnMain| {
                    main.with_program(|program| program.worktree_removing(&path));
                    Box::pin(async {})
                });
                Box::pin(async move {
                    told.await;
                    Ok(())
                })
            })));
        }
    }

    fn listen_to_databases(&self) {
        let (failures, seen) = (
            self.database_failures.clone(),
            self.global_open_failure.clone(),
        );
        let databases = &self.parts.saved.data.databases;
        databases.set_open_failure_notifier(Some(Arc::new(move |error| {
            // Without a step no file was tried, and nobody is told of that.
            if let Some((kind, step)) = error.step() {
                failures.open_failed(&seen.first(error), kind, step);
            }
        })));
    }

    fn listen_to_global_database(&self) {
        let (failures, dialog) = (self.database_failures.clone(), self.database_dialog.clone());
        let (windows, runtime) = (self.windows.clone(), self.parts.runtime.clone());
        let seen = self.global_open_failure.clone();
        let notifier = move |error: &(dyn std::error::Error + 'static), operation: &str| {
            failures.global_read_failed(&seen.again(error), operation);
            if let Some(shown) = dialog.notify_unavailable(error, operation, windows.get()) {
                runtime.spawn(shown);
            }
        };
        self.parts
            .saved
            .soft
            .set_failure_notifier(Arc::new(notifier));
    }

    fn listen_to_write_failures(&self) {
        let (windows, shutdown) = (self.windows.clone(), self.parts.shutdown.clone());
        self.parts
            .saved
            .write_failures
            .set_notifier(window_notifier(
                move || windows.get(),
                move || shutdown.is_set(),
                |window, source| window.0.send(ipc::CONFIG_WRITE_FAILED, &[json!(source)]),
            ));
    }

    fn sample_memory(&self) {
        let (mirror, on_low, on_sample) =
            (self.mirror.clone(), self.hops.clone(), self.hops.clone());
        let options = HostMemoryOptions {
            processes: self.parts.reporting.processes.clone(),
            live_session_count: Box::new(move || {
                mirror.counts().map(|counts| count(counts.active))
            }),
            on_spell_start: Box::new(move |_| {
                on_low.tell(|main| main.with_program(Program::memory_is_low))
            }),
            on_sample: Box::new(move |sample| {
                let sample = sample.clone();
                on_sample
                    .tell(move |main| main.with_program(|program| program.memory_sampled(&sample)));
            }),
        };
        self.running.borrow_mut().memory_sampler =
            Some(self.parts.reporting.host_memory.start(options));
    }

    fn attach_checkpoints(&self) {
        let retrieval = &self.parts.services.retrieval;
        let driver = CheckpointDriver::attach(
            Arc::new(retrieval.clone()),
            retrieval,
            self.parts.saved.data.databases.clone(),
            self.parts.runtime.clone(),
        );
        self.running.borrow_mut().checkpoints = Some(driver);
    }

    fn attach_app_nap(&self) {
        let awake = &self.parts.awake;
        let retrieval = self.parts.services.retrieval.clone();
        let mirrored = MirroredAppNap {
            activity: awake.app_nap.clone(),
            follower: move |held| {
                retrieval.set_app_nap_held(held);
                Ok(())
            },
            reporter: awake.app_nap_reporter.clone(),
        };
        let holder = AppNapHolder::new(Box::new(mirrored), TAIL, self.parts.runtime.clone());
        self.running.borrow_mut().app_nap =
            Some(attach_app_nap(Arc::new(holder), &*self.session_events()));
    }

    fn start_stay_awake(&self) {
        let is_enabled = is_on(&self.settings(), "stayAwake");
        self.parts
            .awake
            .stay_awake
            .start_once(&self.session_events(), || {
                let reporter = self.parts.awake.stay_awake_reporter.clone();
                let blocker = system_stay_awake_blocker(self.parts.runtime.clone(), reporter);
                StayAwakeHolder::new(
                    blocker,
                    is_enabled,
                    Box::new(|line| tracing::info!("{line}")),
                )
            });
    }

    async fn check_app_nap(
        activity: Arc<AppNapActivity>,
        reporter: AppNapReporter,
        pty_host: Arc<dyn HostTransport>,
        retrieval: RetrievalClient,
        run_state: Arc<RunState>,
    ) {
        let ask_pty_host = move |timeout| -> Asked {
            let answer = pty_host.check_app_nap(timeout);
            Box::pin(async move { answer.await.map(Some).map_err(|error| host_error(&error)) })
        };
        AppNapSelfChecks {
            activity: &activity,
            pty_host: Some(&ask_pty_host),
            retrieval_worker: Some(&move |timeout| retrieval.check_app_nap(timeout)),
            reporter: &reporter,
            note_process_failure: &|| run_state.note_app_nap_process_failure(),
            log: &|line| tracing::info!("{line}"),
        }
        .run()
        .await;
    }

    fn register_messages(
        &self,
        program: &Rc<Program>,
        window: &Rc<dyn MainWindow>,
    ) -> Result<(), StepError> {
        self.parts.messages.register(program, window)?;
        let mut running = self.running.borrow_mut();
        if running.mirrored.is_empty() {
            running.mirrored = self.mirror.attach(&self.parts.services.sessions);
        }
        Ok(())
    }

    fn show_menu(
        &self,
        window: &Rc<dyn MainWindow>,
        kind: NativeMenuKind,
        items: Vec<MenuItem>,
        on_pick: Box<dyn Fn(usize)>,
    ) {
        let labels = items
            .iter()
            .filter_map(MenuItem::label)
            .map(str::to_owned)
            .collect();
        let menu = self.parts.desktop.build_menu(window, items, on_pick);
        self.parts.shown.menus.show(menu, kind, labels, self.now());
    }
}

impl OnMain {
    fn with_program(&self, work: impl FnOnce(&Program)) {
        if let Some(program) = self.program.upgrade() {
            work(&program);
        }
    }
}

fn count(sessions: usize) -> Number {
    u32::try_from(sessions).unwrap_or(u32::MAX).into()
}

/// What another process answers when it is asked to check its App Nap.
type Asked = BoxFuture<'static, Result<Option<AppNapCheckResult>, CaughtError>>;

fn host_error(error: &HostRequestError) -> CaughtError {
    CaughtError {
        name: Some(error.name().to_owned()),
        message: error.to_string(),
        ..CaughtError::default()
    }
}

impl ProgramApp for RunningApp {
    #[expect(clippy::too_many_lines, reason = "one arm for each step")]
    fn run(&self, program: &Rc<Program>, step: Step) -> Result<(), StepError> {
        let RunningParts {
            facts,
            desktop,
            messages,
            machine,
            reporting,
            saved,
            awake,
            services,
            shown,
            ..
        } = &self.parts;
        match step {
            Step::StartEventLoopLagMonitor => LagMonitor::global().start(),
            Step::DropInheritedAccountHomes => {
                lock(&machine.inherited_homes).drop_account_homes(
                    &*machine.files,
                    facts.platform,
                    &mut lock(&machine.environment),
                    &self.accounts_root(),
                    &services.agent_homes,
                );
            }
            Step::InstallDiagnostics => self.install_diagnostics(),
            Step::InstallDevtools => {
                if let Some(tools) = &self.parts.developer_tools {
                    tools.install(program)?;
                }
            }
            Step::InitAnalytics => reporting.analytics.init(),
            Step::DisableGraphicsCard => desktop.disable_graphics_card(),
            Step::SetApplicationMenu => desktop.set_application_menu(application_menu(facts.platform)),
            Step::SetAppId => desktop.set_app_id(if facts.is_packaged { APP_ID } else { DEV_PROCESS_APP_ID }),
            Step::InitLanguage => {
                init_language(&app_config(&self.settings()));
            }
            Step::AttachCheckpointDriver => self.attach_checkpoints(),
            Step::SetWorktreeRemovedListener | Step::SetWorktreeRemovingListener => {
                self.listen_to_worktrees(step);
            }
            Step::SetDatabaseOpenFailureNotifier => self.listen_to_databases(),
            Step::SetGlobalDatabaseFailureNotifier => self.listen_to_global_database(),
            Step::SetWriteFailureNotifier => self.listen_to_write_failures(),
            Step::RememberRegisteredRoots => {
                saved.data.with_projects(|projects| projects.remember_registered_roots());
            }
            // The addon of node-pty that Windows lists a console's processes with. The port has none.
            Step::SkipConsoleListHelper
            // The crate of the messages wraps each handler when it registers it.
            | Step::InstallMessageReporting
            // npm drops the execute bit of a helper of node-pty, and the port installs nothing with npm.
            | Step::EnsureSpawnHelperPermissions
            // Both get what they need when they are made.
            | Step::ConfigureArtifactServer
            | Step::SetToolRelay => {}
            Step::SetPermissionRequestHandler => {
                desktop.set_permission_request_handler(is_first_party_permission_allowed);
            }
            Step::SetPermissionCheckHandler => {
                desktop.set_permission_check_handler(is_first_party_permission_allowed);
            }
            Step::InitUsageAnalytics => reporting.usage.init(&self.file(USAGE_FILE)),
            Step::InitRunUptime => {
                let started_at = facts.started_at.as_millisecond();
                reporting.run_uptime.init(&self.file(RUN_UPTIME_FILE), started_at);
            }
            Step::StartHostMemorySampler => self.sample_memory(),
            Step::StartDescriptorTableProbe => {
                let errors = reporting.errors.clone();
                let probe = reporting
                    .descriptors
                    .start(move |tags| errors.report_descriptor_table_high(tags.clone()));
                self.running.borrow_mut().descriptor_probe = Some(probe);
            }
            Step::ReportAbandonedLaunches => {
                let file = self.file_text(ABANDONED_LAUNCHES_FILE);
                report_abandoned_launches(&*machine.files, &file, &reporting.launches)?;
            }
            Step::ReportPtyHostStall => {
                let file = self.file_text(PTY_HOST_STALL_AT_QUIT_FILE_NAME);
                reporting.pty_host.stall_from_last_run(&file)?;
            }
            Step::TrackSettingsSnapshot => {
                let settings = Value::Object((*self.settings()).clone());
                track_settings_snapshot(&reporting.analytics, Ok(&settings), facts.is_dev);
            }
            Step::StartSignInKeepAlive => services.sign_ins.start(),
            Step::SetDockIcon => desktop.set_dock_icon(),
            Step::InstallBackgroundPreviewCheck => {
                let windows = self.windows.clone();
                shown.background_preview.install(move || {
                    let window = windows.get();
                    window.is_some_and(|window| !window.0.is_destroyed() && window.0.is_minimized())
                });
            }
            Step::SetWriteLockProbe => {
                let databases = saved.data.databases.clone();
                services.retrieval.set_write_lock_probe(Some(Arc::new(move || {
                    databases
                        .another_connection_holds_write_lock()
                        .map_err(|error| Box::new(caught_error(&error)))
                })));
            }
            Step::AttachAppNap => self.attach_app_nap(),
            Step::StartStayAwake => self.start_stay_awake(),
            Step::StartIdleBrowserSweep => {
                let settings = saved.settings.clone();
                services
                    .idle_browsers
                    .start_once(move || is_on(&settings.load(), "closeIdleBrowsers"));
            }
            Step::CheckpointRunUptime => reporting.run_uptime.checkpoint(self.now()),
            Step::NoteAppBlur => reporting.run_state.focus.note_blur(self.now()),
            Step::NoteAppFocus => reporting.run_state.focus.note_focus(self.now()),
            Step::NoteWake => awake.wake_clock.note_wake(self.now()),
            Step::CheckForUpdatesAfterWake => {
                self.parts.tasks.spawn(shown.updater.request_check(CheckReason::Wake));
            }
            Step::TickHeldOffStops => {
                if messages.is_registered() {
                    services.stop_scripts.tick_held_off();
                }
            }
            Step::ArmWindowReload => reporting.crash_notices.arm_window_reload(),
            Step::DestroyLanes => services.lanes.destroy_all(),
            Step::DestroyPopOuts => shown.pop_outs.destroy_all(),
            Step::QuitDevtools => {
                if let Some(tools) = &self.parts.developer_tools {
                    tools.quit();
                }
            }
            Step::StopHostMemorySampler => drop(self.running.borrow_mut().memory_sampler.take()),
            Step::StopDescriptorTableProbe => drop(self.running.borrow_mut().descriptor_probe.take()),
            Step::StopPullRequestRefresh => services.pull_requests.stop(None),
            Step::StopGitFetch => services.git_fetches.stop(None),
            Step::StopSignInKeepAlive => services.sign_ins.stop(),
            Step::DisposeRetrieval => services.retrieval_service.dispose(),
            Step::DisposeRetrievalWorker => services.retrieval.dispose(),
            Step::DisposeLineCounts => services.line_counts.dispose(),
            Step::DisposeWorktreeCopies => services.worktree_copies.dispose(),
            Step::DisposeTranscription => services.transcription.dispose(),
            Step::CloseToolServer => self.parts.tool_server.close(),
            Step::CloseArtifactServer => services.artifact_servers.close(),
            Step::DisposeMobileBridge => messages.dispose_phone_link(),
            Step::DisposeDesktopNotifier => services.desktop_notifier.dispose(),
            Step::DisposeAppBadge => services.app_badge.dispose(),
            Step::DrainQueuedLogs => {
                if let Some(diagnostics) = self.diagnostics.get() {
                    diagnostics.queue.drain();
                }
            }
        }
        Ok(())
    }

    fn run_with_window(
        &self,
        program: &Rc<Program>,
        step: WindowStep,
        window: &Rc<dyn MainWindow>,
    ) -> Result<(), StepError> {
        let Shown {
            updater,
            auto_update,
            announcements,
            ..
        } = &self.parts.shown;
        match step {
            WindowStep::MirrorConsole => {
                if let Some(diagnostics) = self.diagnostics.get().cloned() {
                    let listener = move |level: &str, message: &str| {
                        diagnostics.mirror.write_renderer(level, message);
                    };
                    self.parts
                        .desktop
                        .on_console_message(window, Box::new(listener));
                }
            }
            WindowStep::ApplyDevTaskbarIdentity => {
                if needs_dev_taskbar_identity(
                    self.parts.facts.platform,
                    self.parts.facts.is_packaged,
                ) {
                    self.parts.desktop.apply_dev_taskbar_identity(window);
                }
            }
            WindowStep::RegisterMessages => self.register_messages(program, window)?,
            WindowStep::InitUpdater => updater.init(window.clone(), auto_update),
            WindowStep::InitAnnouncements => announcements.init(window.clone()),
            WindowStep::UpdateUpdaterWindow => updater.update_window(window.clone()),
            WindowStep::UpdateAnnouncementsWindow => announcements.update_window(window.clone()),
        }
        Ok(())
    }

    fn begin(
        &self,
        _program: &Rc<Program>,
        work: Work,
    ) -> LocalBoxFuture<'static, Result<(), Caught>> {
        let RunningParts {
            messages,
            machine,
            reporting,
            saved,
            awake,
            services,
            ..
        } = &self.parts;
        match work {
            Work::SweepRemovedFolderTrust => {
                let removed = services.removed_worktrees.clone();
                Box::pin(async move {
                    removed.sweep_removed_folder_trust().await;
                    Ok(())
                })
            }
            Work::CheckAppNap => {
                let (activity, reporter) = (awake.app_nap.clone(), awake.app_nap_reporter.clone());
                let (retrieval, run_state) =
                    (services.retrieval.clone(), reporting.run_state.clone());
                let pty_host = services.pty_host.clone();
                Box::pin(async move {
                    Self::check_app_nap(activity, reporter, pty_host, retrieval, run_state).await;
                    Ok(())
                })
            }
            Work::ActivateAllProjects => messages.activate_all_projects(),
            Work::TakeMemoryCensus => {
                let census = reporting.census.clone();
                Box::pin(async move {
                    census.on_spell_start().await;
                    Ok(())
                })
            }
            Work::WarmGitLabCredentials => {
                let accounts = services.gitlab.clone();
                Box::pin(async move {
                    accounts.warm().await;
                    Ok(())
                })
            }
            Work::WarmBitbucketCredentials => {
                let accounts = services.bitbucket.clone();
                Box::pin(async move {
                    accounts.warm().await;
                    Ok(())
                })
            }
            Work::PruneStaleWorktreeProjects => messages.prune_stale_worktree_projects(),
            Work::SweepBrowserData => {
                let owners = Arc::new(DatabaseJarOwners(saved.data.clone()));
                let (jars, now) = (services.saved_jars.clone(), self.now());
                Box::pin(async move {
                    sweep_orphaned_jars(jars, owners, now).await;
                    Ok(())
                })
            }
            Work::ReapZombies => {
                let (reaper, folder) = (services.zombies.clone(), machine.working_folder.clone());
                Box::pin(async move {
                    let killed = reaper
                        .reap_worktree_electron_zombies(&folder, Some(ZOMBIE_SCAN_TIMEOUT))
                        .await;
                    if !killed.is_empty() {
                        tracing::info!("[REAPER] killed {} zombie(s)", killed.len());
                    }
                    Ok(())
                })
            }
        }
    }

    fn settings(&self) -> Arc<Values> {
        self.parts.saved.settings.load()
    }

    fn save_settings(&self, changes: &Values) -> bool {
        self.parts.saved.settings.save(changes)
    }

    fn peek_previous_run(&self) -> Option<PreviousRun> {
        let run_uptime = &self.parts.reporting.run_uptime;
        run_uptime.peek_previous_run(&self.file(RUN_UPTIME_FILE))
    }

    fn init_error_reporting(&self, previous_run: Option<&PreviousRun>) {
        let [telemetry, reporting] = {
            let environment = lock(&self.parts.machine.environment);
            ["KANGENTIC_TELEMETRY", "KANGENTIC_ERROR_REPORTING"]
                .map(|name| environment.get(name).cloned())
        };
        let errors = &self.parts.reporting.errors;
        errors.init(
            previous_run.cloned(),
            telemetry.as_deref(),
            reporting.as_deref(),
        );
    }

    fn append_switch(&self, name: &str) {
        self.parts.desktop.append_switch(name);
    }

    fn set_browser_data_folder(&self, folder: &str) {
        self.parts.desktop.set_browser_data_folder(folder);
    }

    fn request_single_instance_lock(&self) -> bool {
        self.parts.desktop.request_single_instance_lock()
    }

    fn restore_shell_env(&self) -> Later<ShellEnv> {
        let Machine {
            files,
            off_main,
            environment,
            spawn_helpers,
            ..
        } = &self.parts.machine;
        let platform = self.parts.facts.platform;
        let names = folder_home_variable_names(&self.parts.services.agent_homes);
        let (files, off_main) = (files.clone(), off_main.clone());
        let (environment, helpers) = (lock(environment).clone(), spawn_helpers.clone());
        Box::pin(async move {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let find_helper = || find_executable_spawn_helper(&*files, &helpers);
            let run = |program: String, arguments: Vec<String>, options| async move {
                off_main
                    .exec_file_async(&program, &arguments, options)
                    .await
            };
            Ok(restore_shell_env(&names, &environment, platform, find_helper, run).await)
        })
    }

    fn adopt_shell_env(&self, shell: ShellEnv) -> Result<(), StepError> {
        let machine = &self.parts.machine;
        let mut homes = lock(&machine.inherited_homes);
        take_shell(
            &mut lock(&machine.environment),
            shell,
            |environment, values| {
                homes.adopt_shell_homes(
                    &*machine.files,
                    self.parts.facts.platform,
                    environment,
                    values,
                    &self.accounts_root(),
                    &self.parts.services.agent_homes,
                );
            },
        );
        Ok(())
    }

    fn ensure_global_database_readable(&self) -> Later<()> {
        let dialog = self.database_dialog.clone();
        Box::pin(async move {
            dialog
                .ensure_readable()
                .await
                .map_err(|error| error as StepError)
        })
    }

    fn start_tool_server(&self, program: &Rc<Program>, address: ToolServerAddress) -> Later<()> {
        self.parts.tool_server.start(program, address)
    }

    fn tool_server_failed(&self, error: &StepError) {
        self.parts.tool_server.note_start_failure(error);
        self.tool_server_reports
            .report(&caught(&**error), ChokepointDetails::default());
    }

    fn track_update_outcome(&self, version: &str, global_database_existed: bool) {
        let usage = &self.parts.reporting.usage;
        usage.track_update_outcome(version, global_database_existed);
    }

    fn resolve_client_id(&self) -> Later<String> {
        let machine = &self.parts.machine;
        let (home, facts) = (
            machine.home_folder.clone(),
            ThisMachine(machine.off_main.clone()),
        );
        let cache = self.file(CLIENT_ID_FILE);
        Box::pin(async move {
            let platform = analytics_outside::Platform::current();
            let machine_id =
                read_hashed_machine_id(platform, &facts, &SystemFiles, MACHINE_ID_TIMEOUT);
            Ok(resolve_client_id(&home, &cache, &SystemFiles, machine_id, Uuid::new_v4).await)
        })
    }

    fn keep_client_id(&self, client_id: &str) {
        let Reporting {
            analytics, errors, ..
        } = &self.parts.reporting;
        analytics.set_client_id(client_id);
        errors.set_user(client_id);
        let facts = &self.parts.facts;
        analytics.app_ready(AppFacts {
            platform: analytics_outside::Platform::current(),
            arch: facts.arch.clone(),
            chrome_version: self.parts.desktop.engine_version(),
            version: facts.version.clone(),
            locale: self.parts.desktop.locale(),
        });
    }

    fn operating_system_props(&self) -> LocalBoxFuture<'static, UmamiProps> {
        Box::pin(async {
            let platform = analytics_outside::Platform::current();
            let system = read_operating_system_props(platform, &ThisSystem, &SystemFiles);
            UmamiProps::from([
                ("osName".to_owned(), system.os_name.into()),
                ("osVersion".to_owned(), system.os_version.into()),
            ])
        })
    }

    fn previous_run_props(&self) -> UmamiProps {
        self.parts.reporting.run_uptime.previous_run_launch_props()
    }

    fn previous_run_last_alive_at(&self) -> Option<String> {
        self.parts.reporting.run_uptime.previous_run_last_alive_at()
    }

    fn previous_run_log_line(&self) -> String {
        self.parts.reporting.run_uptime.previous_run_log_line()
    }

    fn record_exit(&self, exit: RecordedExit) {
        self.parts
            .reporting
            .run_uptime
            .record_exit(exit, self.now());
    }

    fn pending_gpu_escalation(&self) -> Option<GpuEscalationRecord> {
        read_pending_gpu_escalation(&*self.parts.machine.files, &self.file_text(GPU_HEALTH_FILE))
    }

    fn clear_gpu_escalation(&self, last_at: &str) {
        let file = self.file_text(GPU_HEALTH_FILE);
        clear_gpu_escalation(&*self.parts.machine.files, &file, Some(last_at));
    }

    fn gpu_feature_status(&self) -> FeatureStatus {
        self.parts.desktop.gpu_feature_status()
    }

    fn gpu_info(&self) -> LocalBoxFuture<'static, Option<Value>> {
        self.parts.desktop.gpu_info()
    }

    fn locale_argument(&self) -> String {
        locale_argument()
    }

    fn is_error_reporting_active(&self) -> bool {
        self.parts.reporting.errors.is_active()
    }

    fn saved_window_bounds(&self) -> Option<SavedBounds> {
        saved_window_bounds(
            self.settings_file().as_deref(),
            &self.parts.desktop.displays(),
        )
    }

    fn window_background_color(&self) -> String {
        let prefers_dark = self.parts.desktop.prefers_dark();
        window_background_color(self.settings_file().as_deref(), prefers_dark).to_owned()
    }

    fn create_window(
        &self,
        window: NewMainWindow,
        events: WindowEvents,
    ) -> Result<Rc<dyn MainWindow>, StepError> {
        let (window, shared) = self.parts.desktop.create_window(window, events)?;
        self.windows.set(shared);
        Ok(window)
    }

    fn open_window_count(&self) -> usize {
        self.parts.desktop.open_window_count()
    }

    fn hide_all_windows(&self) {
        self.parts.desktop.hide_all_windows();
    }

    fn configure_pop_outs(&self, hooks: PopOutHooks) -> Result<(), StepError> {
        let pages = &self.parts.shown.pop_out_pages;
        self.parts.shown.pop_outs.configure(OpenContext {
            dev_server_url: pages.dev_server_url.clone(),
            vite_name: pages.vite_name.clone(),
            preload_path: pages.preload_path.clone(),
            on_open_set_changed: hooks.on_open_set_changed,
            can_prewarm: hooks.can_prewarm,
            stay_in_background: hooks.stay_in_background,
        });
        Ok(())
    }

    fn show_context_menu(&self, window: &Rc<dyn MainWindow>, kind: NativeMenuKind, click: &Value) {
        let page = self.parts.desktop.page_of(window);
        let click = click.clone();
        match kind {
            NativeMenuKind::Image => {
                let entries = image_menu();
                let items = entries.iter().map(MenuItem::from).collect();
                let desktop = self.parts.desktop.clone();
                let copy_image = move |source: &str| desktop.copy_image(source);
                let on_pick =
                    move |index| pick_of_image(&entries, index, &click, &*page, &copy_image);
                self.show_menu(window, kind, items, Box::new(on_pick));
            }
            NativeMenuKind::Edit => {
                let entries = text_menu(click["editFlags"]["canPaste"] == Value::Bool(true));
                let items = entries.iter().map(MenuItem::from).collect();
                let on_pick = move |index| pick_of_text(&entries, index, &click, &*page);
                self.show_menu(window, kind, items, Box::new(on_pick));
            }
        }
    }

    fn show_message(&self, over: Option<&Rc<dyn MainWindow>>, message: MessageBox) -> Later<usize> {
        self.parts.desktop.show_message_box(over, message)
    }

    fn is_registered(&self) -> bool {
        self.parts.messages.is_registered()
    }

    fn last_opened_project(&self) -> Option<Project> {
        self.parts.saved.soft.softly(
            "lastOpenedProject",
            None,
            || self.parts.messages.last_opened_project(),
            SoftlyOptions::default(),
        )
    }

    fn open_project(&self, path: &str) -> Later<Option<Project>> {
        self.parts.messages.open_project(path)
    }

    fn start_retrieval(&self, project: &Project) -> Result<(), StepError> {
        self.parts
            .services
            .retrieval_service
            .start_for_project(project);
        Ok(())
    }

    fn worktree_task_number(&self, folder: &str) -> Option<i64> {
        find_task_by_worktree_path(self.parts.machine.paths.config_dir(), folder)?.display_id
    }

    fn own_folders(&self) -> [String; 2] {
        [
            self.parts.machine.working_folder.clone(),
            self.parts.desktop.app_folder(),
        ]
    }

    fn preview_task_label(&self, folder: &str) -> Option<String> {
        let config_dir = self.parts.machine.standing_paths.config_dir();
        preview_task_label(folder, |path| find_task_by_worktree_path(config_dir, path))
    }

    fn register_preview_tools(&self, folder: &str) -> Result<(), StepError> {
        match &self.parts.developer_tools {
            Some(tools) => tools.register_preview_tools(folder),
            None => Ok(()),
        }
    }

    fn create_preview_clone(&self, folder: &str) -> Later<String> {
        let (clones, folder) = (
            self.parts.services.preview_clones.clone(),
            folder.to_owned(),
        );
        Box::pin(async move { Ok(clones.create(&folder).await?.path) })
    }

    fn fill_preview_clone(&self, path: &str) -> Later<()> {
        let (clones, path) = (self.parts.services.preview_clones.clone(), path.to_owned());
        Box::pin(async move {
            clones.fill(&path).await;
            Ok(())
        })
    }

    fn session_totals(&self) -> SessionTotals {
        if !self.is_registered() {
            return SessionTotals::default();
        }
        let sessions = &self.parts.services.sessions;
        let counts = sessions.session_counts();
        SessionTotals {
            active: counts.active,
            suspended: counts.suspended,
            queued: sessions.queued_count(),
            total: counts.total,
        }
    }

    fn note_cpu_speed_limit(&self, limit: f64) {
        self.parts.awake.cpu_speed_limits.note(Some(limit));
    }

    fn resume_phone_sessions(&self, reason: &str) {
        if self.is_registered() {
            self.parts.messages.resume_phone_sessions(reason);
        }
    }

    fn probe_phones(&self, reason: &str) {
        if self.is_registered() {
            self.parts.messages.probe_phones(reason);
        }
    }

    fn release_worktree(&self, path: &str) {
        if self.is_registered() {
            self.parts.services.diff_watcher.release_under(path);
            self.parts.messages.release_phone_diffs(path);
        }
    }

    fn last_memory_sample(&self) -> Option<HostMemorySample> {
        self.parts.reporting.host_memory.last_sample()
    }

    fn keep_memory_context(&self, sample: &HostMemorySample) {
        self.parts.reporting.errors.set_host_memory(sample);
    }

    fn tell_workflow_memory_gate(&self, sample: &HostMemorySample) -> Result<(), StepError> {
        let sample = self.parts.reporting.host_memory.as_read(sample);
        self.parts.services.workflows.note_memory_sample(&sample);
        Ok(())
    }

    fn take_crash_notice(&self) -> Option<CrashNotice> {
        self.parts.reporting.crash_notices.take()
    }

    fn system_languages(&self) -> Vec<String> {
        self.parts.desktop.system_languages()
    }

    fn relaunch(&self, context: RelaunchContext<'_>) -> Result<(), StepError> {
        let app = ThisApp {
            updater: self.parts.shown.updater.clone(),
            desktop: self.parts.desktop.clone(),
        };
        self.parts.restart.relaunch(&app, context)?;
        Ok(())
    }

    fn quit(&self) {
        self.parts.desktop.shared().quit();
    }

    fn exit_app(&self) {
        self.parts.desktop.exit();
    }

    fn exit_process(&self) {
        self.parts.machine.own_process.exit(0);
    }

    fn start_failsafe(&self, on_fired: Box<dyn FnOnce()>) {
        let own_process = self.parts.machine.own_process.clone();
        start_hard_failsafe(
            &self.parts.timers,
            own_process,
            self.parts.facts.platform,
            on_fired,
        );
    }

    fn clean_up(&self, _program: &Rc<Program>, allow_grace: bool) -> PtyKillReport {
        let options = CleanUpOptions {
            allow_grace,
            is_restart: self.parts.restart.is_requested(),
        };
        clean_up(&self.parts.clean_up, options)
    }

    fn drain_pty_exits(&self, report: PtyKillReport) -> LocalBoxFuture<'static, ()> {
        let (timers, processes) = (
            self.parts.timers.clone(),
            self.parts.machine.processes.clone(),
        );
        Box::pin(async move {
            let is_alive = move |pid| is_process_alive(&*processes, pid);
            drain_pty_exits(timers, report, is_alive, |line| tracing::info!("{line}")).await;
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::files::SystemFiles as NodeFiles;

    #[derive(Default)]
    struct Page(RefCell<Vec<String>>);

    impl TextMenuPage for Page {
        fn run_script(&self, script: &str) {
            self.0.borrow_mut().push(script.to_owned());
        }

        fn paste(&self) {
            self.0.borrow_mut().push("paste".to_owned());
        }
    }

    #[test]
    fn a_pick_acts_where_the_menu_was_opened() {
        let page = Page::default();
        let entries = text_menu(true);
        let click = json!({ "x": 12, "y": 34.5, "editFlags": { "canPaste": true } });
        pick_of_text(&entries, 1, &click, &page);
        let done = page.0.take();
        assert!(
            done[0].contains("terminal-paste") && done[0].contains("elementFromPoint(12, 34.5)")
        );
        assert_eq!(done[1], "paste");
        // The line between two entries, and a place that is no entry.
        pick_of_text(&entries, 2, &click, &page);
        pick_of_text(&entries, 9, &click, &page);
        assert!(page.0.take().is_empty());
    }

    #[test]
    fn a_picture_is_copied_by_the_app_and_the_rest_by_the_page() {
        let page = Page::default();
        let entries = image_menu();
        let click = json!({ "srcURL": "https://example.test/a.png" });
        let copied = RefCell::new(Vec::new());
        let copy_image = |source: &str| copied.borrow_mut().push(source.to_owned());
        for index in 0..entries.len() {
            pick_of_image(&entries, index, &click, &page, &copy_image);
        }
        assert_eq!(*copied.borrow(), ["https://example.test/a.png"]);
        assert_eq!(
            page.0.take(),
            [
                "document.execCommand('copy')",
                "document.execCommand('selectAll')"
            ]
        );
    }

    #[test]
    fn the_menu_keeps_its_order_its_lines_and_what_is_off() {
        let items: Vec<MenuItem> = text_menu(false).iter().map(MenuItem::from).collect();
        let labels: Vec<_> = items.iter().filter_map(MenuItem::label).collect();
        assert_eq!(labels, ["Copy", "Paste", "Select All"]);
        assert_eq!(items[2], MenuItem::Separator);
        let is_off = |item: &MenuItem| {
            matches!(
                item,
                MenuItem::Entry {
                    is_enabled: false,
                    ..
                }
            )
        };
        assert_eq!(
            items.iter().map(is_off).collect::<Vec<_>>(),
            [false, true, false, false]
        );
    }

    #[test]
    fn the_shell_gives_its_path_and_the_homes_only_it_names() {
        let mut environment = Environment::from([("PATH".to_owned(), "/usr/bin".to_owned())]);
        let sources = [HomeVariables {
            agent: "claude".to_owned(),
            variables: vec!["CLAUDE_CONFIG_DIR".to_owned()],
        }];
        let shell = ShellEnv {
            path: Some("/opt/bin:/usr/bin".to_owned()),
            variables: [(
                "CLAUDE_CONFIG_DIR".to_owned(),
                "/home/dev/claude".to_owned(),
            )]
            .into_iter()
            .collect(),
        };
        let mut homes = InheritedHomes::default();
        take_shell(&mut environment, shell, |environment, values| {
            homes.adopt_shell_homes(
                &NodeFiles,
                Platform::Linux,
                environment,
                values,
                "/home/dev/app/accounts",
                &sources,
            );
        });
        assert_eq!(environment["PATH"], "/opt/bin:/usr/bin");
        assert_eq!(environment["CLAUDE_CONFIG_DIR"], "/home/dev/claude");

        // A shell that answered nothing changes nothing.
        let before = environment.clone();
        let silent = ShellEnv {
            path: None,
            variables: [].into_iter().collect(),
        };
        take_shell(&mut environment, silent, |_, _| {});
        assert_eq!(environment, before);
    }

    #[test]
    fn a_setting_is_on_until_the_user_turns_it_off() {
        let settings = |value: Value| value.as_object().unwrap().clone();
        assert!(is_on(&settings(json!({})), "stayAwake"));
        assert!(is_on(&settings(json!({ "stayAwake": null })), "stayAwake"));
        assert!(!is_on(
            &settings(json!({ "stayAwake": false })),
            "stayAwake"
        ));
    }
}
