//! What the two screens of the developer tools do in the app. Whoever starts a window gives its components one
//! [`DevActions`]: [`StoreActions`], or a fake.

use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::{
    AnnouncementArchiveEntry, ConfigPatch, Project, Swimlane, Task, TaskCreateInput, UpdateStatus,
};
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores::announcements::AnnouncementsState;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::projects::{Projects, ProjectsState};
use kangentic_ui_stores::sessions::SessionReplica;
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores::updater::UpdaterState;
use kangentic_ui_stores::usage_dashboard::{LoadStats, UsageDashboard};
use kangentic_ui_stores::window::{Answer, ToastVariant};
use kangentic_ui_stores::{Board, Rows, Shared, Store};

/// The app's own stores, as the screens use them. Each call starts at once, whether or not somebody waits.
pub trait DevActions {
    /// Who answers `window.electronAPI.dev`. Only a preview has it.
    fn dev(&self) -> Option<Core>;
    fn projects(&self) -> &Store<ProjectsState>;

    fn swimlanes(&self) -> Rows<Swimlane>;
    fn tasks(&self) -> Rows<Task>;
    fn create_task(&self, input: TaskCreateInput) -> Answer<Shared<Task>>;
    fn load_board(&self) -> LocalBoxFuture<'static, ()>;

    fn current_project(&self) -> Option<Shared<Project>> {
        self.projects().get().current_project.clone()
    }
    fn load_projects(&self) -> LocalBoxFuture<'static, ()>;
    /// Says itself when the project does not open.
    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, ()>;

    fn add_toast(&self, variant: ToastVariant, title: &str, message: String);
    /// Opens a conversation in its viewer.
    fn show_conversation(&self, session_id: &str);
    /// Reads the usage dashboard's numbers again.
    fn reload_usage(&self);
    fn update_config(&self, patch: ConfigPatch) -> Answer<()>;
    /// `openArtifactsView(taskId, null)`: opens a task on its Artifacts view.
    fn open_artifacts_view(&self, task_id: &str);

    fn reset_onboarding(&self, project_id: &str) -> Answer<()>;
    fn open_onboarding_checklist(&self);
    /// Shows a status of the updater, and opens its page.
    fn show_update(&self, status: UpdateStatus);
    fn receive_announcements(&self, history: Vec<AnnouncementArchiveEntry>);
}

/// The stores of a window. No decisions in here.
pub struct StoreActions {
    pub dev: Option<Core>,
    pub board: Board,
    pub projects: Projects,
    pub configs: Configs,
    pub sessions: SessionReplica,
    pub toasts: Toasts,
    pub usage: UsageDashboard,
    pub updater: Store<UpdaterState>,
    pub announcements: Store<AnnouncementsState>,
    pub open_artifacts_view: Rc<dyn Fn(&str)>,
}

impl DevActions for StoreActions {
    fn dev(&self) -> Option<Core> {
        self.dev.clone()
    }

    fn projects(&self) -> &Store<ProjectsState> {
        self.projects.store()
    }

    fn swimlanes(&self) -> Rows<Swimlane> {
        self.board.get().swimlanes.clone()
    }

    fn tasks(&self) -> Rows<Task> {
        self.board.get().tasks.clone()
    }

    fn create_task(&self, input: TaskCreateInput) -> Answer<Shared<Task>> {
        Box::pin(self.board.create_task(input))
    }

    fn load_board(&self) -> LocalBoxFuture<'static, ()> {
        Box::pin(self.board.load_board())
    }

    fn load_projects(&self) -> LocalBoxFuture<'static, ()> {
        Box::pin(self.projects.load_projects())
    }

    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, ()> {
        let opened = self.projects.open_project(project_id);
        Box::pin(async move {
            opened.await;
        })
    }

    fn add_toast(&self, variant: ToastVariant, title: &str, message: String) {
        self.toasts
            .add_toast(NewToast::timed(variant, title.to_owned(), message));
    }

    fn show_conversation(&self, session_id: &str) {
        self.sessions
            .set_conversation_session_id(Some(session_id), None);
    }

    fn reload_usage(&self) {
        drop(self.usage.load_dashboard_stats(LoadStats {
            force: true,
            ..LoadStats::default()
        }));
    }

    fn update_config(&self, patch: ConfigPatch) -> Answer<()> {
        let saved = self.configs.update_config(patch);
        Box::pin(async move { saved.await.map(drop) })
    }

    fn open_artifacts_view(&self, task_id: &str) {
        (self.open_artifacts_view)(task_id);
    }

    fn reset_onboarding(&self, project_id: &str) -> Answer<()> {
        Box::pin(self.configs.reset_onboarding(project_id))
    }

    fn open_onboarding_checklist(&self) {
        self.configs
            .set(|state| state.set_onboarding_checklist_open(true));
    }

    fn show_update(&self, status: UpdateStatus) {
        self.updater.set(|state| state.receive_status(status));
        self.updater.set(UpdaterState::open_page);
    }

    fn receive_announcements(&self, history: Vec<AnnouncementArchiveEntry>) {
        self.announcements
            .set(|state| state.receive_history(history));
    }
}

/// The actions, for a component.
#[derive(Clone)]
struct Given(Rc<dyn DevActions>);

/// Gives the actions to every component below.
pub fn use_dev_actions_provider(actions: impl FnOnce() -> Rc<dyn DevActions>) {
    use_context_provider(|| Given(actions()));
}

#[must_use]
pub fn use_dev_actions() -> Rc<dyn DevActions> {
    use_context::<Given>().0
}
