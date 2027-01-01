//! What the windows show and other crates draw. Whoever starts the app gives one [`WindowViews`] with the rest of
//! [`WindowsParts`](crate::WindowsParts).

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{BoardConfigGetShortcutsResultItem, ConversationTabRequest, Task};
use kangentic_ui_artifacts::artifacts::view::agent::artifact_agent_drawer;
use kangentic_ui_artifacts::artifacts::view::artifacts_view::{ArtifactsView, ArtifactsViewMotion};
use kangentic_ui_common::overlays::portal::Draw;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::sessions::PendingTuiAnchor;

use crate::components::TaskDetailWindow;
/// What the window of a task is drawn with.
pub use crate::components::TaskDetailWindowProps as BoardTaskDetail;
use crate::store::types::ManagedWindow;

/// The views of other crates, and the window of a task. Each method is called while a window is drawn. One with a body
/// draws the real thing, and a test puts something plain in its place.
pub trait WindowViews {
    /// `useConversationState`, and `ConversationBody` for what it gives. It is a hook.
    fn use_conversation(&self, of: ConversationInput) -> ConversationView;
    /// `CommandTerminalWindow`. It is no hook, so it gives an element with a component of its own.
    fn command_terminal(&self, window: Shared<ManagedWindow>, is_maximized: bool) -> Element;
    /// `TaskDetailWindow`, for the windows of every layer. It is no hook either.
    fn task_detail(&self, of: BoardTaskDetail) -> Element {
        rsx! {
            TaskDetailWindow { ..of }
        }
    }
    /// `ArtifactsView`, over the body of a task window. It is no hook. It reads the `ArtifactsApp` of its window.
    fn artifacts_view(&self, of: ArtifactsViewInput) -> Element {
        rsx! {
            ArtifactsView {
                task: (*of.task).clone(),
                project_id: of.project_id,
                showing: of.showing,
                owns_keys: of.owns_keys,
                onshowagent: of.on_show_agent,
                onclosewindow: of.on_close_window,
                motion: of.motion,
                onmotionend: of.on_motion_end,
            }
        }
    }
    /// `useDrawerMayHoldTaskSession`: whether the agent drawer of the Artifacts view can show the terminal of the
    /// task. It is a hook, called on each draw, with no project while the view is away.
    fn use_drawer_may_hold_task_session(&self, project_id: Option<&str>, task_id: &str) -> bool {
        artifact_agent_drawer::use_drawer_may_hold_task_session(project_id, task_id)
    }
    /// `TaskWorkflowPanel`, at the right of a task window. It is no hook.
    fn task_workflow_panel(&self, of: TaskWorkflowPanelInput) -> Element;
    /// `runnableShortcuts`: the shortcuts with something to run.
    fn runnable_shortcuts(
        &self,
        shortcuts: &[BoardConfigGetShortcutsResultItem],
    ) -> Vec<BoardConfigGetShortcutsResultItem>;
}

/// What a conversation is read with: `ConversationStateOptions`.
#[derive(Clone)]
pub struct ConversationInput {
    pub project_id: Option<String>,
    /// Any session of the task.
    pub anchor_session_id: String,
    /// A newer read under the same key takes the place of an older one.
    pub request_key: String,
    /// A tab to show. The window takes it away once it was drawn with it, so each one counts once.
    pub tab_request: Option<ConversationTabRequest>,
    /// A turn to scroll to, once.
    pub scroll_target: Option<String>,
    pub on_scroll_consumed: Callback<()>,
    /// What the terminal showed when the conversation was opened. It may be of another session.
    pub tui_anchor: Option<Shared<PendingTuiAnchor>>,
    pub on_tui_anchor_consumed: Callback<()>,
    /// Whether a session of the task runs or waits for its turn.
    pub is_task_live: Rc<dyn Fn(&str) -> bool>,
}

/// The parts of `ConversationState` that the window's title bar has, and its body.
#[derive(Clone)]
pub struct ConversationView {
    /// Whether the conversation has been read.
    pub has_response: bool,
    pub task_id: Option<String>,
    pub task_title: String,
    /// A copy has just worked.
    pub copied: bool,
    pub copy_markdown: Callback<()>,
    /// `paging.jumpToStart`, when the conversation is read page by page.
    pub jump_to_start: Option<Callback<()>>,
    pub body: Draw<ConversationBodyLook>,
}

/// What `ConversationBody` takes besides the state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConversationBodyLook {
    pub is_focused: bool,
    pub auto_follow_new_messages: bool,
}

/// `ArtifactsViewProps`
#[derive(Clone, PartialEq)]
pub struct ArtifactsViewInput {
    pub task: Shared<Task>,
    pub project_id: String,
    /// False in a window that is kept but not shown.
    pub showing: bool,
    pub owns_keys: bool,
    /// The person puts the view away.
    pub on_show_agent: Callback<()>,
    /// Closes the window, and asks about unsaved edits first. Only a window of its own has it: over the board Escape
    /// never closes the window of an open view.
    pub on_close_window: Option<Callback<()>>,
    /// The slide it makes now, up or away.
    pub motion: Option<ArtifactsViewMotion>,
    pub on_motion_end: Callback<()>,
}

/// The properties of `TaskWorkflowPanel`.
#[derive(Clone, PartialEq)]
pub struct TaskWorkflowPanelInput {
    pub task: Shared<Task>,
    pub task_project_id: Option<String>,
    pub onclose: Callback<()>,
}
