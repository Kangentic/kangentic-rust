//! What [`RunningApp`](super::RunningApp) asks of the window library and of the app's messages, and the thin types that
//! ask this computer.

use std::env;
use std::error::Error;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{fs, io};

use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::ExecOptions;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportDetails, ReportLevel,
};
use kangentic_analytics::analytics::machine_id::{MachineFacts, ProgramOutput};
use kangentic_analytics::analytics::run_state::{RunStateSource, Unreadable, WindowReading};
use kangentic_browser_sessions::jar_sweep::{JarOwners, read_task_ids};
use kangentic_config::config::NoticeWindow;
use kangentic_config::databases::{self, DialogWindows, OpenError};
use kangentic_config::outside::{self as app_config, HandledReport, ReportTags, caught_error};
use kangentic_database::{DatabaseKind, OpenFailure};
use kangentic_db_repositories::RepositoryError;
use kangentic_devtools::app_data::AppData;
use kangentic_diagnostics::gpu_health::FeatureStatus;
use kangentic_ipc_session_handlers::system::windows::AppWindow;
use kangentic_pop_out::Display;
use kangentic_remote_hosts::remote_hosting::system_host_name;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{Project, ipc};
use serde_json::Value;

use crate::lock;
use crate::program::{Later, MainWindow, NewMainWindow, Program, ToolServerAddress, WindowEvents};
use crate::quit::app_parts::OpenProject;
use crate::quit::clean_up::StepError;
use crate::relaunch::RelaunchApp;
use crate::updater::Updater;
use crate::windows::{
    ApplicationSubmenu, ImageMenuEntry, MessageBox, OpenMenu, TextMenuEntry, TextMenuPage,
};

type BoxError = Box<dyn Error + Send + Sync>;

/// A window, asked from any thread.
pub trait SharedWindow: Send + Sync {
    fn is_destroyed(&self) -> bool;
    /// Whether its page still loads.
    fn is_loading(&self) -> bool;
    fn is_minimized(&self) -> bool;
    fn is_visible(&self) -> bool;
    /// Sends a message to its page. Nothing happens when the window is gone.
    fn send(&self, channel: &str, args: &[Value]);
}

/// What the window library answers from any thread.
pub trait SharedDesktop: Send + Sync {
    /// `BrowserWindow.getAllWindows()`
    fn windows(&self) -> Vec<Arc<dyn SharedWindow>>;

    fn show_message_box(
        &self,
        over: Option<&Arc<dyn SharedWindow>>,
        message: databases::MessageBox,
    ) -> BoxFuture<'static, Result<usize, BoxError>>;

    /// `app.quit()`
    fn quit(&self);

    /// `BrowserWindow.getFocusedWindow() !== null`
    ///
    /// # Errors
    /// When the window library cannot say.
    fn has_focus(&self) -> Result<bool, Unreadable>;

    /// `powerMonitor.getCurrentThermalState()`
    ///
    /// # Errors
    /// When the system cannot say.
    fn thermal_state(&self) -> Result<String, Unreadable>;
}

/// One entry of a menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuItem {
    Entry {
        label: String,
        accelerator: Option<&'static str>,
        is_enabled: bool,
    },
    Separator,
}

impl MenuItem {
    /// None for a line between two entries.
    #[must_use]
    pub fn label(&self) -> Option<&str> {
        match self {
            Self::Entry { label, .. } => Some(label),
            Self::Separator => None,
        }
    }
}

impl From<&TextMenuEntry> for MenuItem {
    fn from(entry: &TextMenuEntry) -> Self {
        match entry {
            TextMenuEntry::Item {
                label,
                accelerator,
                is_enabled,
                ..
            } => Self::Entry {
                label: label.clone(),
                accelerator: Some(accelerator),
                is_enabled: *is_enabled,
            },
            TextMenuEntry::Separator => Self::Separator,
        }
    }
}

impl From<&ImageMenuEntry> for MenuItem {
    fn from(entry: &ImageMenuEntry) -> Self {
        match entry {
            ImageMenuEntry::Item {
                label, accelerator, ..
            } => Self::Entry {
                label: label.clone(),
                accelerator: *accelerator,
                is_enabled: true,
            },
            ImageMenuEntry::Separator => Self::Separator,
        }
    }
}

/// The main window, and the handle to the same one for other threads.
pub type MadeWindow = (Rc<dyn MainWindow>, Arc<dyn SharedWindow>);

/// Hears the level and the text of a line in a page's console.
pub type ConsoleListener = Box<dyn Fn(&str, &str)>;

/// The window library, on the main thread.
pub trait Desktop {
    /// The part of it that any thread may ask.
    fn shared(&self) -> Arc<dyn SharedDesktop>;

    /// `app.disableHardwareAcceleration()`
    fn disable_graphics_card(&self);
    fn append_switch(&self, name: &str);
    fn set_browser_data_folder(&self, folder: &str);
    fn request_single_instance_lock(&self) -> bool;
    fn set_app_id(&self, id: &str);

    /// `Menu.setApplicationMenu(menu)`. None takes the menu of the window library away.
    fn set_application_menu(&self, menu: Option<[ApplicationSubmenu; 3]>);

    /// Both `setPermissionRequestHandler` and `setPermissionCheckHandler` take a rule like this one.
    fn set_permission_request_handler(&self, is_allowed: fn(&str) -> bool);
    fn set_permission_check_handler(&self, is_allowed: fn(&str) -> bool);

    /// The app's icon in the dock of macOS.
    fn set_dock_icon(&self);

    /// Makes the main window.
    ///
    /// # Errors
    /// When the window library refuses.
    fn create_window(
        &self,
        window: NewMainWindow,
        events: WindowEvents,
    ) -> Result<MadeWindow, StepError>;

    /// Tells `listener` the level and the text of each line the page writes to its console.
    fn on_console_message(&self, window: &Rc<dyn MainWindow>, listener: ConsoleListener);

    /// `applyDevTaskbarIdentity(window)`, with [`DEV_WINDOW_APP_ID`](crate::windows::DEV_WINDOW_APP_ID)
    fn apply_dev_taskbar_identity(&self, window: &Rc<dyn MainWindow>);

    /// `BrowserWindow.getAllWindows().length`
    fn open_window_count(&self) -> usize;
    fn hide_all_windows(&self);

    /// Builds a menu. `on_pick` gets the place of the entry in `items`.
    fn build_menu(
        &self,
        window: &Rc<dyn MainWindow>,
        items: Vec<MenuItem>,
        on_pick: Box<dyn Fn(usize)>,
    ) -> Arc<dyn OpenMenu>;

    /// The page of a window, for a menu over it.
    fn page_of(&self, window: &Rc<dyn MainWindow>) -> Rc<dyn TextMenuPage>;

    /// The main window, for the messages of its page.
    fn window_of_app(&self, window: &Rc<dyn MainWindow>) -> Rc<dyn AppWindow>;

    /// Puts the picture at `source` on the clipboard. One that cannot be read is not copied, and nobody hears of it.
    fn copy_image(&self, source: &str);

    fn show_message_box(
        &self,
        over: Option<&Rc<dyn MainWindow>>,
        message: MessageBox,
    ) -> Later<usize>;

    fn displays(&self) -> Vec<Display>;
    /// `nativeTheme.shouldUseDarkColors`
    fn prefers_dark(&self) -> bool;
    /// `app.getPreferredSystemLanguages()`
    fn system_languages(&self) -> Vec<String>;

    fn gpu_feature_status(&self) -> FeatureStatus;
    fn gpu_info(&self) -> LocalBoxFuture<'static, Option<Value>>;

    /// `app.getLocale()`
    fn locale(&self) -> String;
    /// `process.versions.chrome`, where the engine has such a version.
    fn engine_version(&self) -> Option<String>;

    /// `app.getAppPath()`
    fn app_folder(&self) -> String;

    /// Has the system start the app once this process is gone.
    fn relaunch(&self);
    /// `app.exit(0)`
    fn exit(&self);
}

/// The app's messages: the parts that `registerAllIpc` makes for an open project (`src/main/ipc/`), and the phone link
/// that hangs on them. [`MessagesOfApp`](super::messages::MessagesOfApp) is the real one.
pub trait AppMessages: OpenProject {
    /// `registerAllIpc`. A second window only takes the place of the first.
    ///
    /// # Errors
    /// When a part cannot be made.
    fn register(&self, program: &Rc<Program>, window: &Rc<dyn MainWindow>)
    -> Result<(), StepError>;

    /// `getOptionalIpcContext() !== null`
    fn is_registered(&self) -> bool;

    /// # Errors
    /// When the global database cannot be read.
    fn last_opened_project(&self) -> Result<Option<Project>, RepositoryError>;

    /// `openProjectByPath`. It begins within the call.
    fn open_project(&self, path: &str) -> Later<Option<Project>>;

    fn activate_all_projects(&self) -> LocalBoxFuture<'static, Result<(), Caught>>;
    fn prune_stale_worktree_projects(&self) -> LocalBoxFuture<'static, Result<(), Caught>>;

    /// `mobileBridgeService.resumeAllSessions`
    fn resume_phone_sessions(&self, reason: &str);
    /// `mobileBridgeService.probeAllPresence`
    fn probe_phones(&self, reason: &str);
    /// `mobileBridgeService.releaseDiffHandlesUnder`
    fn release_phone_diffs(&self, folder: &str);
    /// `mobileBridgeService.dispose`
    fn dispose_phone_link(&self);
}

/// The server that gives agents their tools (`mcp-http-server.ts`).
/// [`AgentToolServer`](super::tool_server::AgentToolServer) is the real one.
pub trait ToolServer {
    /// `startMcpHttpServer`. It answers for a project as long as
    /// [`serves_tools`](crate::program::serves_tools) says so.
    fn start(&self, program: &Rc<Program>, address: ToolServerAddress) -> Later<()>;

    /// `recordMcpServerStartFailure`
    fn note_start_failure(&self, error: &StepError);

    fn close(&self);
}

/// What only a build for developers has (`src/devtools/main/`).
/// [`ToolsForDevelopers`](super::developer::ToolsForDevelopers) is the real one.
pub trait DeveloperTools {
    /// `installDevtools`
    ///
    /// # Errors
    /// When the inspection server cannot be made.
    fn install(&self, program: &Rc<Program>) -> Result<(), StepError>;

    /// The messages that fill a preview with made-up data.
    ///
    /// # Errors
    /// When one cannot be registered.
    fn register_preview_tools(&self, folder: &str) -> Result<(), StepError>;

    /// What `installDevtools` does at each `before-quit`.
    fn quit(&self);
}

/// The main window for other threads. It is empty until there is one, and keeps the last one after that.
#[derive(Clone, Default)]
pub struct WindowSlot(Arc<Mutex<Option<NoticedWindow>>>);

impl WindowSlot {
    pub fn set(&self, window: Arc<dyn SharedWindow>) {
        *lock(&self.0) = Some(NoticedWindow(window));
    }

    /// Also when it is destroyed.
    #[must_use]
    pub fn get(&self) -> Option<NoticedWindow> {
        lock(&self.0).clone()
    }
}

#[derive(Clone)]
pub struct NoticedWindow(pub Arc<dyn SharedWindow>);

impl NoticeWindow for NoticedWindow {
    fn is_destroyed(&self) -> bool {
        self.0.is_destroyed()
    }

    fn is_loading(&self) -> bool {
        self.0.is_loading()
    }
}

/// The windows the dialog of the global database stands over.
pub struct DatabaseDialogWindows(pub Arc<dyn SharedDesktop>);

impl DialogWindows for DatabaseDialogWindows {
    type Window = NoticedWindow;

    fn all(&self) -> Vec<NoticedWindow> {
        self.0.windows().into_iter().map(NoticedWindow).collect()
    }

    fn is_destroyed(&self, window: &NoticedWindow) -> bool {
        window.0.is_destroyed()
    }

    fn is_visible(&self, window: &NoticedWindow) -> bool {
        window.0.is_visible()
    }

    fn show_message_box(
        &self,
        parent: Option<&NoticedWindow>,
        message: databases::MessageBox,
    ) -> impl Future<Output = Result<usize, BoxError>> + Send {
        self.0
            .show_message_box(parent.map(|parent| &parent.0), message)
    }

    fn send_project_list_changed(&self, window: &NoticedWindow) {
        window.0.send(ipc::PROJECT_LIST_CHANGED, &[]);
    }

    fn quit(&self) {
        self.0.quit();
    }
}

/// What a report says of the app's window.
pub struct WindowState {
    pub window: WindowSlot,
    pub desktop: Arc<dyn SharedDesktop>,
}

impl RunStateSource for WindowState {
    fn main_window(&self) -> Result<Option<WindowReading>, Unreadable> {
        Ok(self
            .window
            .get()
            .map(|NoticedWindow(window)| WindowReading {
                is_destroyed: window.is_destroyed(),
                is_minimized: window.is_minimized(),
                is_visible: window.is_visible(),
            }))
    }

    fn app_focused(&self) -> Result<bool, Unreadable> {
        self.desktop.has_focus()
    }
}

/// An error as a report takes it.
#[must_use]
pub fn caught(error: &(dyn Error + 'static)) -> Caught {
    if let Some(caught) = error.downcast_ref::<Caught>() {
        return caught.clone();
    }
    caught_from(caught_error(error))
}

/// The global database's last failure to open, as it was reported. Who asked for the database gets the failure too,
/// often inside an error of its own, and the original knows it again by the mark on the error object.
#[derive(Default)]
pub struct GlobalOpenFailure(Mutex<Option<Caught>>);

impl GlobalOpenFailure {
    /// The error for the first report of it.
    #[must_use]
    pub fn first(&self, error: &OpenError) -> Caught {
        let caught = caught(error);
        if is_global_open_failure(error) {
            *lock(&self.0) = Some(caught.clone());
        }
        caught
    }

    /// The error for a later report, which is the first one again when the database did not open.
    #[must_use]
    pub fn again(&self, error: &(dyn Error + 'static)) -> Caught {
        let first = lock(&self.0).clone();
        first
            .filter(|_| is_global_open_failure(error))
            .unwrap_or_else(|| caught(error))
    }
}

fn is_global_open_failure(error: &(dyn Error + 'static)) -> bool {
    std::iter::successors(Some(error), |&error| error.source()).any(|error| {
        let failure = match (error.downcast_ref(), error.downcast_ref()) {
            (Some(OpenError::Open(failure)), _) | (_, Some(RepositoryError::Open(failure))) => {
                Some(failure)
            }
            _ => error.downcast_ref::<OpenFailure>(),
        };
        failure.is_some_and(|failure| failure.database == DatabaseKind::Global)
    })
}

fn caught_from(error: CaughtError) -> Caught {
    let facts = Facts {
        error,
        ..Facts::default()
    };
    Caught::new(facts, None)
}

fn owned(tags: ReportTags) -> impl Iterator<Item = (String, String)> {
    tags.into_iter()
        .map(|(name, value)| (name.to_owned(), value))
}

/// The reports of `kangentic-config`, sent through the app's own. Each source has one reporter for the whole run,
/// which drops what it said before.
pub struct SettingsReports {
    reports: Arc<dyn ErrorReports>,
    reporters: Mutex<Vec<(&'static str, Arc<ChokepointReporter>)>>,
}

impl SettingsReports {
    #[must_use]
    pub fn new(reports: Arc<dyn ErrorReports>) -> Self {
        Self {
            reports,
            reporters: Mutex::default(),
        }
    }

    fn reporter(&self, source: &'static str) -> Arc<ChokepointReporter> {
        let mut reporters = lock(&self.reporters);
        if let Some((_, reporter)) = reporters.iter().find(|(name, _)| *name == source) {
            return reporter.clone();
        }
        let reporter = Arc::new(ChokepointReporter::new(source, self.reports.clone()));
        reporters.push((source, reporter.clone()));
        reporter
    }
}

impl app_config::ErrorReports for SettingsReports {
    fn report(
        &self,
        source: &'static str,
        error: &CaughtError,
        tags: ReportTags,
        level: ReportLevel,
    ) {
        let details = ChokepointDetails {
            tags: owned(tags).collect(),
            level,
            ..ChokepointDetails::default()
        };
        self.reporter(source)
            .report(&caught_from(error.clone()), details);
    }

    fn send(&self, report: HandledReport) {
        let details = ReportDetails {
            tags: owned(report.tags).collect(),
            fingerprint: Some(report.fingerprint),
            ..ReportDetails::default()
        };
        self.reports
            .report_handled_error(&Caught::named("Error", &report.message), details);
    }
}

/// Which projects and tasks still have browser data, from the app's databases.
pub struct DatabaseJarOwners(pub AppData);

impl JarOwners for DatabaseJarOwners {
    fn projects(&self) -> Result<Vec<String>, String> {
        let projects = self
            .0
            .with_projects(|projects| projects.list_including_hidden());
        let projects = projects.map_err(|error| error.to_string())?;
        Ok(projects.into_iter().map(|project| project.id).collect())
    }

    fn task_ids(&self, project: &str) -> Option<Vec<String>> {
        read_task_ids(&self.0.databases.paths().project_database(project))
    }
}

/// This computer, for its id.
pub struct ThisMachine(pub Arc<OffMain>);

impl MachineFacts for ThisMachine {
    fn run<'a>(
        &'a self,
        program: &'a str,
        arguments: &'a [&'a str],
        timeout: Duration,
    ) -> ProgramOutput<'a> {
        let arguments: Vec<String> = arguments
            .iter()
            .map(|&argument| argument.to_owned())
            .collect();
        let options = ExecOptions {
            timeout: Some(timeout),
            windows_hide: true,
            ..ExecOptions::default()
        };
        Box::pin(async move {
            Ok(self
                .0
                .exec_file_async(program, &arguments, options)
                .await?
                .stdout)
        })
    }

    fn system_root(&self) -> Option<String> {
        env::var("SystemRoot").or_else(|_| env::var("windir")).ok()
    }

    fn host_name(&self) -> String {
        system_host_name().unwrap_or_default()
    }
}

/// What a restart asks of the app.
pub struct ThisApp {
    pub updater: Rc<Updater>,
    pub desktop: Rc<dyn Desktop>,
}

impl RelaunchApp for ThisApp {
    fn install_pending_update_and_relaunch(&self) -> bool {
        self.updater.quit_and_install_if_pending()
    }

    fn relaunch(&self) {
        self.desktop.relaunch();
    }

    fn quit(&self) {
        self.desktop.shared().quit();
    }

    fn write_file(&self, path: &str, contents: &str) -> io::Result<()> {
        fs::write(path, contents)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::DatabaseFailures;
    use app_config::ErrorReports as _;
    use kangentic_config::databases::OpenStep;
    use kangentic_database::OpenStage;

    #[derive(Default)]
    struct Sent(Mutex<Vec<(String, ReportDetails)>>);

    impl ErrorReports for Sent {
        fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
            lock(&self.0).push((error.error().message.clone(), details));
            true
        }

        fn is_shutting_down(&self) -> bool {
            false
        }
    }

    #[test]
    fn each_source_drops_only_what_it_said_itself() {
        let sent = Arc::new(Sent::default());
        let reports = SettingsReports::new(sent.clone());
        let stage = |stage: &str| ReportTags::from([("stage", stage.to_owned())]);
        let error = || caught_error(&io::Error::other("the disk is gone"));
        reports.report("app_nap", &error(), stage("begin"), ReportLevel::Error);
        reports.report("app_nap", &error(), stage("begin"), ReportLevel::Error);
        reports.report("app_nap", &error(), stage("end"), ReportLevel::Error);
        reports.report("stay_awake", &error(), stage("begin"), ReportLevel::Warning);
        let told: Vec<_> = lock(&sent.0)
            .iter()
            .map(|(_, details)| {
                (
                    details.tags["source"].clone(),
                    details.tags["stage"].clone(),
                )
            })
            .collect();
        let expected = [
            ("app_nap", "begin"),
            ("app_nap", "end"),
            ("stay_awake", "begin"),
        ];
        assert_eq!(
            told,
            expected.map(|(source, stage)| (source.to_owned(), stage.to_owned()))
        );
    }

    #[test]
    fn a_finished_report_goes_out_as_it_is() {
        let sent = Arc::new(Sent::default());
        SettingsReports::new(sent.clone()).send(HandledReport {
            message: "Handled db failure".to_owned(),
            tags: ReportTags::from([("operation", "projects.list".to_owned())]),
            fingerprint: vec!["db".to_owned()],
        });
        let sent = lock(&sent.0);
        let (message, details) = &sent[0];
        assert_eq!(message, "Handled db failure");
        assert_eq!(details.tags["operation"], "projects.list");
        assert_eq!(
            details.fingerprint.as_deref(),
            Some(["db".to_owned()].as_slice())
        );
    }

    #[test]
    fn a_database_that_did_not_open_is_reported_once() {
        let failure = |database| OpenFailure {
            database,
            stage: OpenStage::Pragma,
            error: rusqlite::Error::InvalidQuery.into(),
        };
        let sent = Arc::new(Sent::default());
        let failures = DatabaseFailures::new(sent.clone());
        let seen = GlobalOpenFailure::default();
        let open = OpenError::Open(failure(DatabaseKind::Global));
        failures.open_failed(&seen.first(&open), DatabaseKind::Global, OpenStep::Pragma);
        assert_eq!(lock(&sent.0).len(), 1);
        // The one who asked for the database gets the same failure in an error of its own.
        failures.global_read_failed(&seen.again(&RepositoryError::from(open)), "projects.list");
        assert_eq!(lock(&sent.0).len(), 1);

        // A read that fails in an open database is another failure, and so is a project's database.
        let read = RepositoryError::Sqlite(rusqlite::Error::InvalidQuery);
        assert!(!seen.again(&read).is_reported());
        let project = RepositoryError::Open(failure(DatabaseKind::Project));
        assert!(!seen.again(&project).is_reported());
        failures.global_read_failed(&seen.again(&read), "projects.list");
        assert_eq!(lock(&sent.0)[1].1.tags["source"], "global_db_read");
    }

    struct Window;

    impl SharedWindow for Window {
        fn is_destroyed(&self) -> bool {
            false
        }

        fn is_loading(&self) -> bool {
            true
        }

        fn is_minimized(&self) -> bool {
            true
        }

        fn is_visible(&self) -> bool {
            false
        }

        fn send(&self, _channel: &str, _args: &[Value]) {}
    }

    struct NoWindows;

    impl SharedDesktop for NoWindows {
        fn windows(&self) -> Vec<Arc<dyn SharedWindow>> {
            Vec::new()
        }

        fn show_message_box(
            &self,
            _over: Option<&Arc<dyn SharedWindow>>,
            _message: databases::MessageBox,
        ) -> BoxFuture<'static, Result<usize, BoxError>> {
            Box::pin(async { Ok(0) })
        }

        fn quit(&self) {}

        fn has_focus(&self) -> Result<bool, Unreadable> {
            Err(Unreadable)
        }

        fn thermal_state(&self) -> Result<String, Unreadable> {
            Err(Unreadable)
        }
    }

    #[test]
    fn a_report_reads_the_window_once_there_is_one() {
        let window = WindowSlot::default();
        let state = WindowState {
            window: window.clone(),
            desktop: Arc::new(NoWindows),
        };
        assert_eq!(state.main_window(), Ok(None));
        window.set(Arc::new(Window));
        let reading = WindowReading {
            is_destroyed: false,
            is_minimized: true,
            is_visible: false,
        };
        assert_eq!(state.main_window(), Ok(Some(reading)));
        assert_eq!(state.app_focused(), Err(Unreadable));
    }
}
