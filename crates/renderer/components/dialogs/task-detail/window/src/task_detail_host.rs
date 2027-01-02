//! What a task's window knows of its project, and what it can do with its task: `task-detail-host.tsx`.
//!
//! The board's window reads it from the stores of the open project. A page that shows tasks of any project gives
//! what it asked the core for.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    BoardConfigGetShortcutsResultItem, BoardName, Swimlane, Task, TaskDetailBundleConfig,
    TaskMoveInput, TaskUnarchiveInput, TaskUpdateInput,
};
use kangentic_ui_stores::{Rows, Running, Shared};

/// `TaskDetailHostValue`
#[derive(Clone)]
pub struct TaskDetailHost {
    /// Empty while no project is open, as [`Self::project_path`] is.
    pub project_id: String,
    pub project_path: String,
    pub default_agent: Option<String>,
    /// Every column of the project, on whatever board.
    pub swimlanes: Rows<Swimlane>,
    /// The boards of the project.
    pub boards: Vec<BoardName>,
    pub shortcuts: Shared<Vec<BoardConfigGetShortcutsResultItem>>,
    pub config: Rc<TaskDetailBundleConfig>,
    /// Whether something over the window takes the keys.
    pub shortcuts_suppressed: bool,
    /// Whether a conversation can open here in a window of its own.
    pub can_open_conversation: bool,
    /// Whether [`TaskDetailActions::open_column_manager`] opens anything.
    pub has_column_manager: bool,
    /// Give the same one as long as it does the same, because another one draws the window again.
    pub actions: Rc<dyn TaskDetailActions>,
}

impl PartialEq for TaskDetailHost {
    fn eq(&self, other: &Self) -> bool {
        self.project_id == other.project_id
            && self.project_path == other.project_path
            && self.default_agent == other.default_agent
            && self.swimlanes == other.swimlanes
            && self.boards == other.boards
            && self.shortcuts == other.shortcuts
            && self.config == other.config
            && self.shortcuts_suppressed == other.shortcuts_suppressed
            && self.can_open_conversation == other.can_open_conversation
            && self.has_column_manager == other.has_column_manager
            && Rc::ptr_eq(&self.actions, &other.actions)
    }
}

/// The functions of `TaskDetailHostValue`. Each has started when it returns, and goes on when its answer is
/// dropped.
pub trait TaskDetailActions {
    fn update_task(&self, input: TaskUpdateInput) -> Running<Result<Shared<Task>, CaughtError>>;
    fn delete_task(&self, task_id: &str) -> Running<Result<(), CaughtError>>;
    /// Whether it moved. A refusal has told the person already.
    fn move_task(
        &self,
        input: TaskMoveInput,
        skip_confirmation: bool,
    ) -> Running<Result<bool, CaughtError>>;
    /// Whether it came back to the board.
    fn unarchive_task(&self, input: TaskUnarchiveInput) -> Running<Result<bool, CaughtError>>;
    fn send_to_backlog(&self, task_id: &str) -> Running<Result<(), CaughtError>>;
    /// Takes the card off the board on screen. The core hears of it by the move.
    fn archive_task(&self, task_id: &str);
    fn update_attachment_count(&self, task_id: &str, delta: i32);
    /// Reads the task again after a change that went around these functions.
    fn refresh(&self) -> Running<()>;
    /// Whether a move waits for the person's yes.
    fn is_move_confirm_pending(&self) -> bool;
    /// Opens the Board Manager on a column. Only where [`TaskDetailHost::has_column_manager`] says so.
    fn open_column_manager(&self, swimlane_id: &str);
    /// The title the task has now, where the host knows. A hook.
    fn use_live_task_title(&self, task_id: &str) -> Option<String>;
}

/// The host of the window around a component.
#[derive(Clone, Copy)]
struct HostContext(Memo<TaskDetailHost>);

#[component]
pub fn TaskDetailHostProvider(value: TaskDetailHost, children: Element) -> Element {
    let value = use_memo(use_reactive((&value,), |(value,)| value));
    use_context_provider(|| HostContext(value));
    children
}

/// Works only inside a [`TaskDetailHostProvider`], as in the original, which throws elsewhere.
#[must_use]
pub fn use_task_detail_host() -> TaskDetailHost {
    use_context::<HostContext>().0()
}
