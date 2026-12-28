//! The messages of the pages, as the running app has them: the real [`AppMessages`] over the crates that answer them.

use std::cell::OnceCell;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_db_repositories::RepositoryError;
use kangentic_ipc_handlers::accounts::AccountMessages;
use kangentic_ipc_handlers::app::OpenProject as _;
use kangentic_ipc_handlers::ipc_context::{AppWindow, IpcContext, NotRegistered, Registration};
use kangentic_ipc_handlers::register_all::{self, start_all};
use kangentic_ipc_handlers::sessions_in_app::AppMainWindow;
use kangentic_ipc_helpers::app::ToolServer;
use kangentic_ipc_task_handlers::metrics_snapshot_timer::MetricsSnapshots;
use kangentic_ipc_task_handlers::projects::ProjectMessages;
use kangentic_shared_types::Project;
use kangentic_workflows::WorkflowError;

use super::outside::{AppMessages, Desktop, caught};
use super::tool_server::{AgentToolServer, Registered};
use crate::program::{Later, MainWindow, Program};
use crate::quit::app_parts::OpenProject;
use crate::quit::clean_up::StepError;

/// `mobileBridgeService`, as far as the program asks it (`src/main/mobile-bridge/mobile-bridge-service.ts`).
pub trait PhoneLink {
    /// `resumeAllSessions`
    fn resume_all_sessions(&self, reason: &str);
    /// `probeAllPresence`
    fn probe_all_presence(&self, reason: &str);
    /// `releaseDiffHandlesUnder`
    fn release_diff_handles_under(&self, folder: &str);
    fn dispose(&self);
}

/// What `registerAllIpc` makes. [`PartsOfApp`] has the real ones.
pub trait RegisteredApp {
    /// Starts everything in its order.
    fn start(&self);
    fn stop_accounts(&self);
    fn stop_metrics_snapshots(&self);

    /// # Errors
    /// When the global database cannot be read.
    fn last_opened(&self) -> Result<Option<Project>, StepError>;
    /// # Errors
    /// When the global database refuses.
    fn delete_from_index(&self, project_id: &str) -> Result<(), StepError>;
    fn open_by_path(&self, path: &str) -> Later<Project>;
    fn activate_all(&self) -> Later<()>;
    fn prune_stale_worktrees(&self) -> Later<()>;

    fn phone(&self) -> &dyn PhoneLink;
}

/// The parts that answer the pages, made and not started.
pub struct PartsOfApp {
    pub parts: Rc<dyn register_all::AppParts>,
    pub projects: ProjectMessages,
    pub accounts: Rc<AccountMessages>,
    pub snapshots: Rc<MetricsSnapshots>,
    pub phone: Rc<dyn PhoneLink>,
}

impl RegisteredApp for PartsOfApp {
    fn start(&self) {
        start_all(&*self.parts);
    }

    fn stop_accounts(&self) {
        self.accounts.stop();
    }

    fn stop_metrics_snapshots(&self) {
        self.snapshots.stop();
    }

    fn last_opened(&self) -> Result<Option<Project>, StepError> {
        self.projects.last_opened()
    }

    fn delete_from_index(&self, project_id: &str) -> Result<(), StepError> {
        self.projects.delete_from_index(project_id)
    }

    fn open_by_path(&self, path: &str) -> Later<Project> {
        let (projects, path) = (self.projects.clone(), path.to_owned());
        Box::pin(async move { projects.open_by_path(&path, None).await })
    }

    fn activate_all(&self) -> Later<()> {
        let projects = self.projects.clone();
        Box::pin(async move { projects.activate_all().await })
    }

    fn prune_stale_worktrees(&self) -> Later<()> {
        let projects = self.projects.clone();
        Box::pin(async move { projects.prune_stale_worktrees().await })
    }

    fn phone(&self) -> &dyn PhoneLink {
        &*self.phone
    }
}

/// Makes the parts over the window, the tool server and the open project of the app. It starts none of them.
pub type MakeParts =
    Box<dyn Fn(&Rc<IpcContext>, &Rc<Program>) -> Result<Rc<dyn RegisteredApp>, StepError>>;

/// The main window, as the messages ask it.
pub type WindowForMessages = Box<dyn Fn(&Rc<dyn MainWindow>) -> Rc<dyn AppWindow>>;

/// [`WindowForMessages`] over the window library.
#[must_use]
pub fn window_for_messages(desktop: Rc<dyn Desktop>) -> WindowForMessages {
    Box::new(move |window| Rc::new(AppMainWindow(desktop.window_of_app(window))))
}

/// `register-all.ts`, as `index.ts` and `shutdown.ts` ask it. The app has one.
pub struct MessagesOfApp {
    registration: Registration,
    registered: Registered,
    tool_server: Rc<AgentToolServer>,
    window: WindowForMessages,
    make: MakeParts,
    app: OnceCell<Rc<dyn RegisteredApp>>,
}

impl MessagesOfApp {
    /// `registered` is the one that `tool_server` was made with.
    #[must_use]
    pub fn new(
        registered: Registered,
        tool_server: Rc<AgentToolServer>,
        window: WindowForMessages,
        make: MakeParts,
    ) -> Rc<Self> {
        Rc::new(Self {
            registration: Registration::default(),
            registered,
            tool_server,
            window,
            make,
            app: OnceCell::new(),
        })
    }

    /// Only the first call makes the parts. The app is registered also when `make` fails. The threads that answer
    /// agents see it registered only once all is made and started: in the original nothing comes between.
    fn register_with(
        &self,
        window: Rc<dyn AppWindow>,
        make: impl FnOnce(&Rc<IpcContext>) -> Result<Rc<dyn RegisteredApp>, StepError>,
    ) -> Result<(), StepError> {
        let server = self.tool_server.clone();
        let server = server.is_running().then_some(server as Rc<dyn ToolServer>);
        let mut made = Ok(());
        self.registration.register(window, server, |context| {
            made = make(context).map(|app| self.app.get_or_init(|| app).start());
            self.registered.set();
        });
        made
    }

    /// `getOptionalIpcContext`
    #[must_use]
    pub fn context(&self) -> Option<Rc<IpcContext>> {
        self.registration.context()
    }

    fn app(&self) -> Result<&Rc<dyn RegisteredApp>, NotRegistered> {
        self.app.get().ok_or(NotRegistered)
    }

    fn with_phone(&self, ask: impl FnOnce(&dyn PhoneLink)) {
        if let Some(app) = self.app.get() {
            ask(app.phone());
        }
    }

    fn later(
        &self,
        begin: impl FnOnce(&dyn RegisteredApp) -> Later<()>,
    ) -> LocalBoxFuture<'static, Result<(), Caught>> {
        let begun = self.app().map(|app| begin(&**app));
        Box::pin(async move {
            let ended = match begun {
                Ok(work) => work.await,
                Err(error) => Err(error.into()),
            };
            ended.map_err(|error| caught(&*error))
        })
    }
}

impl OpenProject for MessagesOfApp {
    fn stop_accounts(&self) {
        if let Some(app) = self.app.get() {
            app.stop_accounts();
        }
    }

    fn stop_metrics_snapshots(&self) {
        if let Some(app) = self.app.get() {
            app.stop_metrics_snapshots();
        }
    }

    fn id(&self) -> Option<String> {
        self.context()?.id()
    }

    fn delete_from_index(&self, project_id: &str) -> Result<(), StepError> {
        self.app()?.delete_from_index(project_id)
    }
}

impl AppMessages for MessagesOfApp {
    fn register(
        &self,
        program: &Rc<Program>,
        window: &Rc<dyn MainWindow>,
    ) -> Result<(), StepError> {
        self.register_with((self.window)(window), |context| {
            (self.make)(context, program)
        })
    }

    fn is_registered(&self) -> bool {
        self.context().is_some()
    }

    fn last_opened_project(&self) -> Result<Option<Project>, RepositoryError> {
        let app = self.app().map_err(|error| read_failure(error.into()))?;
        app.last_opened().map_err(read_failure)
    }

    fn open_project(&self, path: &str) -> Later<Option<Project>> {
        let opening = self.app().map(|app| app.open_by_path(path));
        Box::pin(async move { Ok(Some(opening?.await?)) })
    }

    fn activate_all_projects(&self) -> LocalBoxFuture<'static, Result<(), Caught>> {
        self.later(|app| app.activate_all())
    }

    fn prune_stale_worktree_projects(&self) -> LocalBoxFuture<'static, Result<(), Caught>> {
        self.later(|app| app.prune_stale_worktrees())
    }

    fn resume_phone_sessions(&self, reason: &str) {
        self.with_phone(|phone| phone.resume_all_sessions(reason));
    }

    fn probe_phones(&self, reason: &str) {
        self.with_phone(|phone| phone.probe_all_presence(reason));
    }

    fn release_phone_diffs(&self, folder: &str) {
        self.with_phone(|phone| phone.release_diff_handles_under(folder));
    }

    fn dispose_phone_link(&self) {
        self.with_phone(|phone| phone.dispose());
    }
}

/// The database's own error out of the one of the messages, so that a report still has its code, and a database that
/// did not open is known again.
fn read_failure(error: StepError) -> RepositoryError {
    let error = match error.downcast::<WorkflowError>() {
        Ok(error) => match *error {
            WorkflowError::Repository(error) => return error,
            other => return RepositoryError::Failed(other.to_string()),
        },
        Err(error) => error,
    };
    match error.downcast::<RepositoryError>() {
        Ok(error) => *error,
        Err(error) => RepositoryError::Failed(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    use futures_util::FutureExt as _;
    use kangentic_ipc_handlers::app::Failure;
    use kangentic_ipc_handlers::send_to_renderer::Renderer;
    use kangentic_ipc_task_handlers::projects::ShownProject as _;
    use serde_json::Value;

    type Notes = Rc<RefCell<Vec<String>>>;

    struct Window {
        name: &'static str,
        notes: Notes,
    }

    impl Renderer for Window {
        fn is_destroyed(&self) -> bool {
            false
        }

        fn send(&self, _: &str, _: &[Value]) -> Result<(), Failure> {
            Ok(())
        }
    }

    impl AppWindow for Window {
        fn is_focused(&self) -> bool {
            true
        }

        fn flash_frame(&self) {
            self.notes.borrow_mut().push(format!("flash {}", self.name));
        }
    }

    #[derive(Default)]
    struct App {
        notes: Notes,
        fails: Cell<bool>,
        /// Whether other threads saw the app registered when it was started.
        seen_at_start: Cell<Option<bool>>,
        registered: Registered,
    }

    impl App {
        fn note(&self, note: &str) {
            self.notes.borrow_mut().push(note.to_owned());
        }

        fn ends(&self, note: &str) -> Result<(), StepError> {
            self.note(note);
            if self.fails.get() {
                Err(note.into())
            } else {
                Ok(())
            }
        }
    }

    impl RegisteredApp for App {
        fn start(&self) {
            self.note("start");
            self.seen_at_start.set(Some(self.registered.is_set()));
        }
        fn stop_accounts(&self) {
            self.note("stopAccounts");
        }
        fn stop_metrics_snapshots(&self) {
            self.note("stopMetricsSnapshotTimer");
        }
        fn last_opened(&self) -> Result<Option<Project>, StepError> {
            self.ends("lastOpened").map(|()| None)
        }
        fn delete_from_index(&self, project_id: &str) -> Result<(), StepError> {
            self.ends(&format!("delete {project_id}"))
        }
        fn open_by_path(&self, path: &str) -> Later<Project> {
            self.note(&format!("open {path}"));
            Box::pin(async { Err("no folder".into()) })
        }
        fn activate_all(&self) -> Later<()> {
            Box::pin(std::future::ready(self.ends("activateAll")))
        }
        fn prune_stale_worktrees(&self) -> Later<()> {
            Box::pin(std::future::ready(self.ends("prune")))
        }
        fn phone(&self) -> &dyn PhoneLink {
            self
        }
    }

    impl PhoneLink for App {
        fn resume_all_sessions(&self, reason: &str) {
            self.note(&format!("resume {reason}"));
        }
        fn probe_all_presence(&self, reason: &str) {
            self.note(&format!("probe {reason}"));
        }
        fn release_diff_handles_under(&self, folder: &str) {
            self.note(&format!("release {folder}"));
        }
        fn dispose(&self) {
            self.note("dispose");
        }
    }

    struct World {
        app: Rc<App>,
        registered: Registered,
        messages: Rc<MessagesOfApp>,
    }

    impl World {
        fn new() -> Self {
            let registered = Registered::default();
            let messages = MessagesOfApp::new(
                registered.clone(),
                AgentToolServer::that_never_starts(),
                Box::new(|_| panic!("the test brings its own window")),
                Box::new(|_, _| panic!("the test brings its own parts")),
            );
            Self {
                app: Rc::new(App {
                    registered: registered.clone(),
                    ..App::default()
                }),
                registered,
                messages,
            }
        }

        fn window(&self, name: &'static str) -> Rc<dyn AppWindow> {
            Rc::new(Window {
                name,
                notes: self.app.notes.clone(),
            })
        }

        fn register(&self, name: &'static str) -> Result<(), StepError> {
            let app = self.app.clone();
            self.messages.register_with(self.window(name), |_| {
                app.note("make");
                assert!(!app.registered.is_set());
                Ok(app.clone())
            })
        }

        fn done(&self) -> Vec<String> {
            self.app.notes.take()
        }
    }

    #[test]
    fn a_second_window_only_takes_the_place_of_the_first() {
        let world = World::new();
        assert!(!world.messages.is_registered() && !world.registered.is_set());
        world.register("first").unwrap();
        assert!(world.messages.is_registered() && world.registered.is_set());
        assert_eq!(world.done(), ["make", "start"]);
        assert_eq!(world.app.seen_at_start.get(), Some(false));
        world.register("second").unwrap();
        world.messages.context().unwrap().flash_frame();
        assert_eq!(world.done(), ["flash second"]);
    }

    #[test]
    fn parts_that_cannot_be_made_leave_the_app_registered_without_them() {
        let world = World::new();
        let made = world
            .messages
            .register_with(world.window("first"), |_| Err("no parts".into()));
        assert_eq!(made.unwrap_err().to_string(), "no parts");
        assert!(world.messages.is_registered() && world.registered.is_set());
        // The original makes them once too.
        world.register("second").unwrap();
        assert!(world.done().is_empty());
        assert!(world.messages.delete_from_index("p").is_err());
    }

    #[test]
    fn before_it_is_registered_there_is_nothing_to_stop_and_nothing_to_open() {
        let World { app, messages, .. } = World::new();
        messages.stop_accounts();
        messages.stop_metrics_snapshots();
        messages.dispose_phone_link();
        messages.resume_phone_sessions("wake");
        assert_eq!(messages.id(), None);
        let refused = "IPC not initialized -- call registerAllIpc first";
        assert_eq!(
            messages.delete_from_index("p").unwrap_err().to_string(),
            refused
        );
        assert_eq!(
            messages.last_opened_project().unwrap_err().to_string(),
            refused
        );
        let opened = messages.open_project("/a").now_or_never().unwrap();
        assert_eq!(opened.unwrap_err().to_string(), refused);
        let activated = messages.activate_all_projects().now_or_never().unwrap();
        assert_eq!(activated.unwrap_err().to_string(), refused);
        assert!(app.notes.borrow().is_empty());
    }

    #[test]
    fn each_question_reaches_its_part() {
        let world = World::new();
        world.register("first").unwrap();
        world.done();
        let messages = &world.messages;
        messages.stop_metrics_snapshots();
        messages.stop_accounts();
        messages.delete_from_index("p").unwrap();
        assert!(messages.last_opened_project().unwrap().is_none());
        assert!(messages.open_project("/a").now_or_never().unwrap().is_err());
        messages
            .activate_all_projects()
            .now_or_never()
            .unwrap()
            .unwrap();
        messages
            .prune_stale_worktree_projects()
            .now_or_never()
            .unwrap()
            .unwrap();
        messages.resume_phone_sessions("wake");
        messages.probe_phones("unlock");
        messages.release_phone_diffs("/w");
        messages.dispose_phone_link();
        let expected = [
            "stopMetricsSnapshotTimer",
            "stopAccounts",
            "delete p",
            "lastOpened",
            "open /a",
            "activateAll",
            "prune",
            "resume wake",
            "probe unlock",
            "release /w",
            "dispose",
        ];
        assert_eq!(world.done(), expected);
        assert_eq!(messages.id(), None);
        messages.context().unwrap().show("p", "/a");
        assert_eq!(messages.id().as_deref(), Some("p"));

        world.app.fails.set(true);
        let failed = messages
            .prune_stale_worktree_projects()
            .now_or_never()
            .unwrap();
        assert_eq!(failed.unwrap_err().to_string(), "prune");
        assert!(messages.last_opened_project().is_err());
    }

    #[test]
    fn a_failed_read_keeps_the_error_of_the_database() {
        let closed = || RepositoryError::from(rusqlite::Error::InvalidQuery);
        let as_the_messages_have_it: StepError = Box::new(WorkflowError::from(closed()));
        assert!(matches!(
            read_failure(as_the_messages_have_it),
            RepositoryError::Sqlite(_)
        ));
        assert!(matches!(
            read_failure(Box::new(closed())),
            RepositoryError::Sqlite(_)
        ));
        let other = read_failure("something else".into());
        assert!(matches!(&other, RepositoryError::Failed(text) if text == "something else"));
    }
}
