//! What the dialogs need of the rest of the app. Whoever starts a window of the system gives one [`DialogsApp`]
//! to its components.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_shared_types::{
    AgentProjectExecution, BoardProfile, GitResolveRefResultOkKind, OrUnknown, PermissionMode,
    Project, Swimlane,
};
use kangentic_ui_hooks::projects::use_add_project::AddProjectWindow;
use kangentic_ui_pop_out::app::ChangesPanel;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::leftover_processes::LeftoverProcesses;
use kangentic_ui_stores::projects::Projects;
use kangentic_ui_stores::ssh::SshHosts;
use kangentic_ui_stores::workflows::WorkflowsState;
use kangentic_ui_stores::{Board, Running, Shared, Store, start};
use kangentic_ui_stores_board::SessionState;

/// The parts of a [`DialogsApp`].
pub struct DialogsParts {
    pub window: Rc<dyn AddProjectWindow>,
    pub board: Board,
    pub configs: Configs,
    pub hosts: SshHosts,
    pub projects: Projects,
    pub leftovers: LeftoverProcesses,
    pub sessions: Store<SessionState>,
    pub workflows: Store<WorkflowsState>,
    pub elsewhere: Rc<dyn Elsewhere>,
}

/// The app, as the dialogs see it. A clone is the same one.
#[derive(Clone)]
pub struct DialogsApp(Rc<DialogsParts>);

impl PartialEq for DialogsApp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for DialogsApp {
    type Target = DialogsParts;

    fn deref(&self) -> &DialogsParts {
        &self.0
    }
}

/// Gives the app to every component below.
pub fn use_dialogs_app_provider(app: impl FnOnce() -> DialogsApp) -> DialogsApp {
    use_context_provider(app)
}

#[must_use]
pub fn use_dialogs_app() -> DialogsApp {
    use_context::<DialogsApp>()
}

impl DialogsApp {
    #[must_use]
    pub fn new(parts: DialogsParts) -> Self {
        Self(Rc::new(parts))
    }

    /// Runs work up to its first wait at once, and the rest whether or not anybody waits for it. It goes on when
    /// the dialog that started it is gone.
    pub fn start<T: 'static>(&self, work: impl Future<Output = T> + 'static) -> Running<T> {
        start(|rest| self.window.spawn(rest), work)
    }
}

/// A dropdown of the settings. For a value no option has, the browser shows the first.
pub struct SelectField {
    pub value: String,
    /// Each option's value and its text.
    pub options: Vec<(String, String)>,
    pub disabled: bool,
    pub onchange: EventHandler<String>,
    /// Of the `select` itself.
    pub class: &'static str,
    /// Of the element around it.
    pub wrapper_class: &'static str,
    /// Go on the `select`, a tip's among them.
    pub attributes: Vec<Attribute>,
}

/// The components other crates own that a field draws. The fields stand on screens that have no [`DialogsApp`].
/// `open` in `Cargo.toml` names each original.
pub trait Pieces {
    /// `<BaseKindIcon>`: what a base names. A branch has an icon only with `shows_branch`.
    fn base_kind_icon(
        &self,
        kind: GitResolveRefResultOkKind,
        size: f64,
        shows_branch: bool,
    ) -> Element;

    /// `<Select>`
    fn select(&self, field: SelectField) -> Element;

    /// `<ReportedError>`: a failure in the words of the program that failed.
    fn reported_error(&self, error: &str, test_id: &'static str) -> Element;
}

/// The root gives one as a context.
#[derive(Clone)]
pub struct DialogPieces(pub Rc<dyn Pieces>);

pub(crate) fn use_dialog_pieces() -> Rc<dyn Pieces> {
    use_context::<DialogPieces>().0
}

/// What the form of a new task reads of the board the task goes on: `TaskBoardFacts`.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskBoardFacts {
    /// `None` for one that is not registered.
    pub project: Option<Shared<Project>>,
    /// `None` until the columns of a board that is not open are here.
    pub todo_lane: Option<Shared<Swimlane>>,
    pub board_profiles: Shared<Vec<BoardProfile>>,
    /// Can be empty.
    pub default_base_branch: String,
    pub worktrees_enabled: bool,
    /// By the agent's name.
    pub agent_execution: IndexMap<String, AgentProjectExecution>,
    /// The project's own, under a column's.
    pub permission_mode: OrUnknown<PermissionMode>,
    pub is_open_board: bool,
    /// Whether the facts of a board that is not open are still on their way.
    pub is_loading: bool,
}

/// What crates that are not here yet own. `open` in `Cargo.toml` names each original.
pub trait Elsewhere {
    /// The time in milliseconds, which moves every `tick_ms`. A hook: `useNow`.
    fn use_now(&self, tick_ms: u32) -> f64;

    /// The facts of a project's board. `None` is the open one. A hook: `useTaskBoardFacts`.
    fn use_task_board_facts(
        &self,
        project_id: Option<&str>,
        board_id: Option<&str>,
    ) -> TaskBoardFacts;

    /// Whether the agent of a workflow is in the middle of a turn. A hook: `useWorkflowAgentWorking`.
    fn use_workflow_agent_working(&self, workflow_id: Option<&str>) -> bool;

    /// `<ChangesPanel>`, with the text it shows when nothing changed.
    fn changes_panel(&self, panel: ChangesPanel, empty_message: String) -> Element;
}
