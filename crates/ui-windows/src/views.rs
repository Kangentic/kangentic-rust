//! What the windows show and other crates draw. Whoever starts the app gives one [`WindowViews`] with the rest of
//! [`WindowsParts`](crate::WindowsParts).

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{ConversationTabRequest, Task};
use kangentic_ui_common::portal::Draw;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::sessions::PendingTuiAnchor;

use crate::store::types::ManagedWindow;

/// The views of other crates. Each method is called while a window is drawn.
pub trait WindowViews {
    /// `useConversationState`, and `ConversationBody` for what it gives. It is a hook.
    fn use_conversation(&self, of: ConversationInput) -> ConversationView;
    /// `CommandTerminalWindow`. It is no hook, so it gives an element with a component of its own.
    fn command_terminal(&self, window: Shared<ManagedWindow>, is_maximized: bool) -> Element;
    /// `TaskDetailWindow`. It is no hook either.
    fn task_detail(&self, of: BoardTaskDetail) -> Element;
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

/// A task of the open project in its window: `TaskDetailWindowProps`.
#[derive(Clone, PartialEq)]
pub struct BoardTaskDetail {
    pub task: Shared<Task>,
    pub window_id: String,
    pub is_focused: bool,
    pub is_maximized: bool,
    pub initial_edit: bool,
    pub title_bar_pointer_down: EventHandler<PointerEvent>,
    pub request_close: EventHandler<()>,
    pub retained_project_id: Option<String>,
    pub parked: bool,
}
