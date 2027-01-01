//! What the program asks of the app's parts and of its window library.

use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::run_uptime::{PreviousRun, RecordedExit};
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_config::config::Values;
use kangentic_devtools::server::app::NativeMenuKind;
use kangentic_diagnostics::gpu::gpu_health::{FeatureStatus, GpuEscalationRecord};
use kangentic_pop_out::{MessageTarget, Rect, SavedBounds};
use kangentic_pty_sessions::manager::PtyKillReport;
use kangentic_shared_types::{CrashNotice, HostMemorySample, Project};
use serde_json::Value;

use super::Program;
use super::window::WindowEvents;
use crate::quit::clean_up::StepError;
use crate::relaunch::RelaunchContext;
use crate::shell_env::ShellEnv;
use crate::windows::MessageBox;

steps! {
    /// A part of the app that is switched on, told of something, or ended, within the call. Those that hear of
    /// something later keep a weak handle to the [`Program`], and call what is named here.
    Step:
    // Before the app is ready.
    StartEventLoopLagMonitor = "startEventLoopLagMonitor",
    /// Takes the home folders of an agent's account out of the environment, so no account is inherited.
    DropInheritedAccountHomes = "dropInheritedAccountHomes",
    InstallMessageReporting = "installIpcHandlerReporting",
    /// Its switches are [`Program::developer_flag`].
    InstallDiagnostics = "installDiagnostics",
    /// The inspection server of a build for developers.
    InstallDevtools = "installDevtools",
    InitAnalytics = "initAnalytics",
    DisableGraphicsCard = "disableHardwareAcceleration",
    /// The identity in the taskbar. The port has its own: see [`DEV_PROCESS_APP_ID`](crate::windows::DEV_PROCESS_APP_ID).
    SetAppId = "setAppUserModelId",
    SkipConsoleListHelper = "skipConsoleListHelper",
    /// [`application_menu`](crate::windows::application_menu)
    SetApplicationMenu = "setApplicationMenu",
    // The start.
    InitLanguage = "initMainI18n",
    AttachCheckpointDriver = "attachCheckpointDriver",
    SetWorktreeRemovedListener = "setWorktreeRemovedListener",
    /// It calls [`Program::worktree_removing`].
    SetWorktreeRemovingListener = "setWorktreeRemovingListener",
    /// It calls [`DatabaseFailures::open_failed`](super::DatabaseFailures::open_failed).
    SetDatabaseOpenFailureNotifier = "setDbOpenFailureNotifier",
    /// It calls [`DatabaseFailures::global_read_failed`](super::DatabaseFailures::global_read_failed), and then shows
    /// the dialog of the global database over the main window.
    SetGlobalDatabaseFailureNotifier = "setGlobalDbFailureNotifier",
    /// It tells the page of the main window.
    SetWriteFailureNotifier = "setSyncWriteFailureNotifier",
    RememberRegisteredRoots = "rememberRegisteredRoots",
    EnsureSpawnHelperPermissions = "ensureSpawnHelperPermissions",
    ConfigureArtifactServer = "configureArtifactServer",
    /// Tells terminals in WSL how to reach the tool server, when it runs.
    SetToolRelay = "setMcpRelayServer",
    /// Both by [`is_first_party_permission_allowed`](crate::windows::is_first_party_permission_allowed).
    SetPermissionRequestHandler = "setPermissionRequestHandler",
    SetPermissionCheckHandler = "setPermissionCheckHandler",
    InitUsageAnalytics = "initUsageAnalytics",
    InitRunUptime = "initRunUptimeTracking",
    /// It calls [`Program::memory_sampled`] and [`Program::memory_is_low`].
    StartHostMemorySampler = "startHostMemorySampler",
    StartDescriptorTableProbe = "startDescriptorTableProbe",
    ReportAbandonedLaunches = "reportAbandonedLaunches",
    ReportPtyHostStall = "reportPtyHostStallFromLastRun",
    TrackSettingsSnapshot = "trackSettingsSnapshot",
    StartSignInKeepAlive = "signInKeepAlive.start",
    // The first window.
    SetDockIcon = "dock.setIcon",
    /// Installs [`Program::is_window_minimized`] in the [`BackgroundPreview`](crate::start::BackgroundPreview).
    InstallBackgroundPreviewCheck = "installBackgroundPreviewCheck",
    SetWriteLockProbe = "retrievalClient.setWriteLockProbe",
    AttachAppNap = "appNap.attach",
    StartStayAwake = "startStayAwakeOnce",
    StartIdleBrowserSweep = "startIdleBrowserSweepOnce",
    // While the app runs.
    CheckpointRunUptime = "checkpointRunUptime",
    NoteAppBlur = "noteAppBlur",
    NoteAppFocus = "noteAppFocus",
    NoteWake = "noteWake",
    /// `requestUpdateCheck('wake')`
    CheckForUpdatesAfterWake = "requestUpdateCheck",
    TickHeldOffStops = "tickHeldOffStops",
    ArmWindowReload = "crashNotice.armWindowReload",
    DestroyLanes = "destroyAllLanes",
    DestroyPopOuts = "popOut.destroyAll",
    // The quit.
    /// The developer tools end, in a build for developers.
    QuitDevtools = "quitDevtools",
    StopHostMemorySampler = "stopHostMemorySampler",
    StopDescriptorTableProbe = "stopDescriptorTableProbe",
    StopPullRequestRefresh = "prRefreshScheduler.stop",
    StopGitFetch = "gitFetchScheduler.stop",
    StopSignInKeepAlive = "signInKeepAlive.stop",
    DisposeRetrieval = "retrievalService.dispose",
    DisposeRetrievalWorker = "retrievalClient.dispose",
    DisposeLineCounts = "lineCountClient.dispose",
    DisposeWorktreeCopies = "worktreeCopyClient.dispose",
    DisposeTranscription = "transcription.dispose",
    CloseToolServer = "mcpServer.close",
    CloseArtifactServer = "closeArtifactServer",
    DisposeMobileBridge = "mobileBridge.dispose",
    DisposeDesktopNotifier = "desktopNotifier.dispose",
    DisposeAppBadge = "appBadge.dispose",
    /// Writes the log lines that still wait.
    DrainQueuedLogs = "drainQueuedAppendsSync",
}

steps! {
    /// A part of the app that gets the main window.
    WindowStep:
    MirrorConsole = "mirrorRendererConsole",
    /// Where [`needs_dev_taskbar_identity`](crate::windows::needs_dev_taskbar_identity) says so.
    ApplyDevTaskbarIdentity = "applyDevTaskbarIdentity",
    /// Every message of the pages has its handler after it: `registerAllIpc`.
    RegisterMessages = "registerAllIpc",
    InitUpdater = "initUpdater",
    InitAnnouncements = "initAnnouncements",
    UpdateUpdaterWindow = "updateUpdaterWindow",
    UpdateAnnouncementsWindow = "updateAnnouncementsWindow",
}

steps! {
    /// Work of the app that goes on after the call.
    Work:
    SweepRemovedFolderTrust = "sweepAdaptersRemovedFolderTrust",
    /// `runAppNapSelfChecks`. A failure is also reported, with the stage `check`.
    CheckAppNap = "runAppNapSelfChecks",
    ActivateAllProjects = "activateAllProjects",
    /// The memory of the computer has run low, and a report should say who holds it.
    TakeMemoryCensus = "census.onSpellStart",
    WarmGitLabCredentials = "warmGitLabCredentialCache",
    WarmBitbucketCredentials = "warmBitbucketCredentialCache",
    PruneStaleWorktreeProjects = "pruneStaleWorktreeProjects",
    /// `sweep_orphaned_jars` of `browser-sessions`
    SweepBrowserData = "sweepOrphanedBrowserPartitions",
    /// `reapWorktreeElectronZombies` for the folder the app was started in, with 1.5 seconds for its scan.
    ReapZombies = "reapWorktreeElectronZombies",
}

/// The main window to make. It stays hidden, has no title bar of the system, and shows the app's icon.
#[derive(Debug, Clone, PartialEq)]
pub struct NewMainWindow {
    /// The window library chooses when there is none.
    pub position: Option<(f64, f64)>,
    pub size: (f64, f64),
    pub min_size: (f64, f64),
    pub background_color: String,
    /// Where macOS draws its three buttons.
    pub traffic_light_position: Option<(f64, f64)>,
    /// Tell the page how the app was started.
    pub page_arguments: Vec<String>,
}

/// The main window. A call on a destroyed one does nothing.
pub trait MainWindow: MessageTarget {
    /// Names the window's page. No other window ever has the same.
    fn web_contents_id(&self) -> u32;
    fn is_minimized(&self) -> bool;
    fn is_maximized(&self) -> bool;
    fn is_visible(&self) -> bool;
    fn bounds(&self) -> Rect;
    /// The app's icon again: a window that is only made with it shows another one in the taskbar.
    fn set_icon(&self);
    fn set_title(&self, title: &str);
    fn show(&self);
    /// `show_minimized_inactive` of `kangentic-config`
    fn show_minimized_inactive(&self);
    fn focus(&self);
    fn restore(&self);
    fn maximize(&self);
    fn toggle_dev_tools(&self);

    /// Begins to load the app's page, from the development server where there is one.
    ///
    /// # Errors
    /// When the loading does not begin.
    fn load_page(&self) -> Result<(), StepError>;
}

/// What the windows beside the main one ask of it.
pub struct PopOutHooks {
    pub on_open_set_changed: Box<dyn Fn(Vec<String>)>,
    pub can_prewarm: Box<dyn Fn() -> bool>,
    pub stay_in_background: Option<Box<dyn Fn() -> bool>>,
}

/// Where the tool server of the agents listens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolServerAddress {
    pub bind_address: String,
    /// The name an agent on another computer calls it by.
    pub callback_host: Option<String>,
}

impl ToolServerAddress {
    /// From `mcpServer` of the settings. Without a word there, only this computer reaches it.
    #[must_use]
    pub fn from_settings(settings: &Values) -> Self {
        let text = |key: &str| Some(settings.get("mcpServer")?.get(key)?.as_str()?.to_owned());
        Self {
            bind_address: text("bindAddress").unwrap_or_else(|| "127.0.0.1".to_owned()),
            callback_host: text("callbackHost"),
        }
    }
}

/// Whether the tool server answers for a project. It is asked at each request, because the user can turn it off.
#[must_use]
pub fn serves_tools(settings: &Values) -> bool {
    settings
        .get("mcpServer")
        .and_then(|server| server.get("enabled"))
        != Some(&Value::Bool(false))
}

/// How many sessions there are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionTotals {
    pub active: usize,
    pub suspended: usize,
    pub queued: usize,
    pub total: usize,
}

/// An answer that comes later.
pub type Later<T> = LocalBoxFuture<'static, Result<T, StepError>>;

/// The app around the [`Program`]. Its parts are made before the program is, and each call that starts one that
/// listens gets the program, to keep a weak handle to it.
pub trait ProgramApp {
    /// # Errors
    /// When the part fails. The [`Program`] knows whether the app goes on.
    fn run(&self, program: &Rc<Program>, step: Step) -> Result<(), StepError>;

    /// # Errors
    /// When the part fails.
    fn run_with_window(
        &self,
        program: &Rc<Program>,
        step: WindowStep,
        window: &Rc<dyn MainWindow>,
    ) -> Result<(), StepError>;

    /// Begins the work, at the latest when the answer is first polled.
    fn begin(
        &self,
        program: &Rc<Program>,
        work: Work,
    ) -> LocalBoxFuture<'static, Result<(), Caught>>;

    // The settings.

    /// `configManager.load()`
    fn settings(&self) -> Arc<Values>;

    /// `configManager.save(changes)`: false when they did not reach the disk.
    fn save_settings(&self, changes: &Values) -> bool;

    // Before the app is ready.

    /// `peekPreviousRun`
    fn peek_previous_run(&self) -> Option<PreviousRun>;

    /// `initErrorReporting({ previousRun })`
    fn init_error_reporting(&self, previous_run: Option<&PreviousRun>);

    /// `app.commandLine.appendSwitch`: a switch of the browser engine.
    fn append_switch(&self, name: &str);

    /// Where the browser engine keeps its data, in place of the app's own folder.
    fn set_browser_data_folder(&self, folder: &str);

    /// Whether this is the only app with its data folder. The other one hears of this start.
    fn request_single_instance_lock(&self) -> bool;

    // The start.

    /// [`restore_shell_env`](crate::shell_env::restore_shell_env), with the variables that name an agent's home.
    fn restore_shell_env(&self) -> Later<ShellEnv>;

    /// Takes the new `PATH`, and `adoptShellHomeVariables`.
    ///
    /// # Errors
    /// When a variable cannot be set.
    fn adopt_shell_env(&self, shell: ShellEnv) -> Result<(), StepError>;

    /// `ensureGlobalDbReadable`: it asks the user until the database opens, or they give up.
    fn ensure_global_database_readable(&self) -> Later<()>;

    /// `startMcpHttpServer`
    fn start_tool_server(&self, program: &Rc<Program>, address: ToolServerAddress) -> Later<()>;

    /// `recordMcpServerStartFailure`, and a report. The app goes on without the server.
    fn tool_server_failed(&self, error: &StepError);

    /// `trackUpdateOutcome`. Who sends it asks `InstallRecordFile::trigger_for` what began the install.
    fn track_update_outcome(&self, version: &str, global_database_existed: bool);

    /// `resolveClientId`
    fn resolve_client_id(&self) -> Later<String>;

    /// `setAnalyticsClientId`, then `setErrorReportingUser`
    fn keep_client_id(&self, client_id: &str);

    /// `readOperatingSystemProps`
    fn operating_system_props(&self) -> LocalBoxFuture<'static, UmamiProps>;

    // The run before this one, and this one's own record.

    /// `previousRunLaunchProps`
    fn previous_run_props(&self) -> UmamiProps;

    /// `previousRunLastAliveAt`
    fn previous_run_last_alive_at(&self) -> Option<String>;

    /// `previousRunLogLine`
    fn previous_run_log_line(&self) -> String;

    /// `recordRunExit`
    fn record_exit(&self, exit: RecordedExit);

    // The graphics card.

    /// `readPendingGpuEscalation`
    fn pending_gpu_escalation(&self) -> Option<GpuEscalationRecord>;

    /// `clearGpuEscalation`, unless another one was written since.
    fn clear_gpu_escalation(&self, last_at: &str);

    /// `app.getGPUFeatureStatus()`
    fn gpu_feature_status(&self) -> FeatureStatus;

    /// `app.getGPUInfo('complete')`. Nothing when it fails.
    fn gpu_info(&self) -> LocalBoxFuture<'static, Option<Value>>;

    // Windows.

    /// `localeArgument`
    fn locale_argument(&self) -> String;

    /// `isErrorReportingActive`
    fn is_error_reporting_active(&self) -> bool;

    /// [`saved_window_bounds`](crate::windows::saved_window_bounds)
    fn saved_window_bounds(&self) -> Option<SavedBounds>;

    /// [`window_background_color`](crate::windows::window_background_color)
    fn window_background_color(&self) -> String;

    /// Makes the main window. None of its events comes before this returned.
    ///
    /// # Errors
    /// When the window library refuses.
    fn create_window(
        &self,
        window: NewMainWindow,
        events: WindowEvents,
    ) -> Result<Rc<dyn MainWindow>, StepError>;

    /// `BrowserWindow.getAllWindows().length`, the hidden ones included.
    fn open_window_count(&self) -> usize;

    /// Hides them all. One that cannot be hidden stops nothing.
    fn hide_all_windows(&self);

    /// `popOutWindowManager.configure`
    ///
    /// # Errors
    /// When it fails.
    fn configure_pop_outs(&self, hooks: PopOutHooks) -> Result<(), StepError>;

    /// [`NativeMenus::show`](crate::windows::NativeMenus::show), with [`image_menu`](crate::windows::image_menu) or
    /// [`text_menu`](crate::windows::text_menu). `click` is the browser engine's word on what is under the mouse.
    fn show_context_menu(&self, window: &Rc<dyn MainWindow>, kind: NativeMenuKind, click: &Value);

    /// `dialog.showMessageBox`. The answer is the button.
    fn show_message(&self, over: Option<&Rc<dyn MainWindow>>, message: MessageBox) -> Later<usize>;

    // Projects.

    /// Whether [`WindowStep::RegisterMessages`] has made the parts that belong to an open project:
    /// `getOptionalIpcContext()` answers.
    fn is_registered(&self) -> bool;

    /// `softly('lastOpenedProject', ...)`: a failure is reported there, and means none.
    fn last_opened_project(&self) -> Option<Project>;

    /// `openProjectByPath`. It begins within the call.
    fn open_project(&self, path: &str) -> Later<Option<Project>>;

    /// `retrievalService.startForProject`
    ///
    /// # Errors
    /// When it fails.
    fn start_retrieval(&self, project: &Project) -> Result<(), StepError>;

    /// The number of the task whose worktree this is, by
    /// [`find_task_by_worktree_path`](crate::worktree_task::find_task_by_worktree_path).
    fn worktree_task_number(&self, folder: &str) -> Option<i64>;

    // A preview, in a build for developers.

    /// `process.cwd()`, then `app.getAppPath()`
    fn own_folders(&self) -> [String; 2];

    /// `resolvePreviewTaskLabel`
    fn preview_task_label(&self, folder: &str) -> Option<String>;

    /// The messages that fill a preview with made-up data (`src/devtools/main/`).
    ///
    /// # Errors
    /// When one cannot be registered.
    fn register_preview_tools(&self, folder: &str) -> Result<(), StepError>;

    /// `createPreviewClone`. The answer is the path of the new project.
    fn create_preview_clone(&self, folder: &str) -> Later<String>;

    /// `fillPreviewClone`
    fn fill_preview_clone(&self, path: &str) -> Later<()>;

    // While the app runs.

    /// `getSessionCounts` and `queuedCount`
    fn session_totals(&self) -> SessionTotals;

    /// `noteCpuSpeedLimit`
    fn note_cpu_speed_limit(&self, limit: f64);

    /// `mobileBridgeService.resumeAllSessions`
    fn resume_phone_sessions(&self, reason: &str);

    /// `mobileBridgeService.probeAllPresence`
    fn probe_phones(&self, reason: &str);

    /// Lets go of a worktree that is about to be removed: `diffWatcher.releaseUnder`, and
    /// `mobileBridgeService.releaseDiffHandlesUnder`.
    fn release_worktree(&self, path: &str);

    /// `getLastHostMemorySample`
    fn last_memory_sample(&self) -> Option<HostMemorySample>;

    /// `setHostMemoryContext`
    fn keep_memory_context(&self, sample: &HostMemorySample);

    /// `workflowMemoryGate.onSample`
    ///
    /// # Errors
    /// When it fails.
    fn tell_workflow_memory_gate(&self, sample: &HostMemorySample) -> Result<(), StepError>;

    /// `crashNoticeHolder.take`
    fn take_crash_notice(&self) -> Option<CrashNotice>;

    /// `app.getPreferredSystemLanguages()`
    fn system_languages(&self) -> Vec<String>;

    // The end.

    /// [`Restart::relaunch`](crate::relaunch::Restart::relaunch)
    ///
    /// # Errors
    /// When the restart file cannot be written.
    fn relaunch(&self, context: RelaunchContext<'_>) -> Result<(), StepError>;

    /// `app.quit()`. The window library then asks [`Program::before_quit`].
    fn quit(&self);

    /// `app.exit(0)`: ends the app and asks nobody.
    fn exit_app(&self);

    /// `process.exit(0)`
    fn exit_process(&self);

    /// [`start_hard_failsafe`](crate::quit::failsafe::start_hard_failsafe)
    fn start_failsafe(&self, on_fired: Box<dyn FnOnce()>);

    /// [`clean_up`](crate::quit::clean_up::clean_up). Its step
    /// [`ClearPendingTimers`](crate::quit::clean_up::CleanUpStep::ClearPendingTimers) is
    /// [`Program::clear_pending_timers`].
    fn clean_up(&self, program: &Rc<Program>, allow_grace: bool) -> PtyKillReport;

    /// [`drain_pty_exits`](crate::quit::exit_drain::drain_pty_exits)
    fn drain_pty_exits(&self, report: PtyKillReport) -> LocalBoxFuture<'static, ()>;
}
