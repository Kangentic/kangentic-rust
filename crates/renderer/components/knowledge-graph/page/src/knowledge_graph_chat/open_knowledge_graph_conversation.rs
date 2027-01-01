//! Opens a conversation in a window of the graph's own layer: `open-knowledge-graph-conversation.ts`.
//!
//! The board's layer is under the graph, and a graph in a window of its own has no board.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_window_manager::store::types::WindowContentKind;
use kangentic_ui_window_manager::store::window_store::{OpenWindow, WindowManager};

/// The project the open windows of the layer belong to. A window names a session, which names no project, so one
/// that outlives a change of the project would look for its session in the wrong one.
static WINDOWS_PROJECT_ID: GlobalSignal<Option<String>> = Signal::global(|| None);

/// A conversation to open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Conversation {
    pub session_id: String,
    /// The project the graph shows.
    pub project_id: Option<String>,
    /// Where to open it: at the passage an answer used.
    pub turn_uuid: Option<String>,
    /// The project it belongs to, when the map shows several.
    pub conversation_project_id: Option<String>,
}

/// Opens it, or brings the window forward that shows it already. `windows` is the graph's layer.
pub fn open_knowledge_graph_conversation(windows: &WindowManager, conversation: Conversation) {
    let is_some_text = |text: &String| !text.is_empty();
    WINDOWS_PROJECT_ID
        .write()
        .clone_from(&conversation.project_id);
    windows.open_window(OpenWindow {
        kind: Some(WindowContentKind::Conversation),
        anchor: conversation.session_id.clone(),
        session_id: Some(conversation.session_id),
        title: t!("Conversation"),
        scroll_to_turn_uuid: conversation.turn_uuid.filter(is_some_text),
        project_id: conversation
            .conversation_project_id
            .filter(is_some_text)
            .filter(|id| conversation.project_id.as_ref() != Some(id)),
        ..OpenWindow::default()
    });
}

/// Closes the windows of the layer when they belong to another project than this one. The graph calls it whenever
/// it shows another project.
pub fn close_knowledge_graph_conversations_for_other_project(
    windows: &WindowManager,
    project_id: Option<&str>,
) {
    let theirs = WINDOWS_PROJECT_ID.peek().clone();
    let (Some(project_id), Some(theirs)) = (project_id, theirs) else {
        return;
    };
    if project_id == theirs {
        return;
    }
    for id in windows.get().windows.keys() {
        windows.close_window(id);
    }
    *WINDOWS_PROJECT_ID.write() = Some(project_id.to_owned());
}
