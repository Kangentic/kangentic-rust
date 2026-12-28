//! Opens the conversation of a task in its own window: `open-task-conversation.ts`.

use kangentic_artifact_viewer::bridge::messages::transcripts;
use kangentic_i18n::{compare_text, t};
use kangentic_shared_domain::sessions::is_live_session_status;
use kangentic_shared_types::SerializedWorkspaceWindowKind;
use kangentic_ui_stores::Running;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::sessions::PendingTuiAnchor;

use crate::app::TaskDetailApp;

/// Raises the window that shows one of the task's sessions already, or else opens one: on the session that stands
/// for the task, or on its newest.
pub fn open_task_conversation(
    app: &TaskDetailApp,
    task_id: &str,
    project_id: Option<&str>,
) -> Running<()> {
    let (this, task_id, project_id) = (
        app.clone(),
        task_id.to_owned(),
        project_id.map(str::to_owned),
    );
    app.start(async move {
        let registered = this.replica.get().session_by_task_id.get(&task_id).cloned();
        let mut registered_id = registered.as_ref().map(|session| session.id.as_str());
        // Before the first wait, because the terminal may be gone after it.
        let capture = this.captures.capture(registered_id);

        // Without the list, the registered session is still a conversation to open.
        let listed = this
            .ask(transcripts::ListSessions {
                task_id,
                project_id,
            })
            .await;
        let was_listed = listed.is_ok();
        let listed = listed.unwrap_or_default();
        let is_listed = |id: &str| listed.iter().any(|session| session.session_id == id);
        // A paused task has a row with an id of its own after a restart, and no conversation carries it.
        if let Some(session) = &registered
            && was_listed
            && !is_listed(&session.id)
            && !is_live_session_status(session.status)
        {
            registered_id = None;
        }
        // Of two that started at once, the first in the list. `max_by` takes the last.
        let newest = listed
            .iter()
            .rev()
            .max_by(|first, second| compare_text(&first.started_at, &second.started_at));

        let mut windows = this.elsewhere.open_windows();
        windows.retain(|window| {
            window.kind == SerializedWorkspaceWindowKind::Conversation
                && (Some(window.anchor.as_str()) == registered_id || is_listed(&window.anchor))
        });
        let reused = windows
            .iter()
            .find(|window| Some(window.anchor.as_str()) == registered_id)
            .or_else(|| windows.iter().rev().max_by_key(|window| window.z_index));

        let session_id = reused
            .map(|window| window.anchor.as_str())
            .or(registered_id)
            .or_else(|| newest.map(|session| session.session_id.as_str()))
            .filter(|id| !id.is_empty());
        let Some(session_id) = session_id else {
            this.window.add_toast(NewToast::timed(
                ToastVariant::Info,
                t!("No conversation yet"),
                t!("This task has no conversation history."),
            ));
            return;
        };
        if let Some(capture) = capture {
            this.replica.set_pending_tui_anchor(Some(PendingTuiAnchor {
                session_id: session_id.to_owned(),
                visible_lines: capture.visible_lines,
                at_bottom: capture.at_bottom,
            }));
        }
        this.replica
            .set_conversation_session_id(Some(session_id), None);
    })
}
