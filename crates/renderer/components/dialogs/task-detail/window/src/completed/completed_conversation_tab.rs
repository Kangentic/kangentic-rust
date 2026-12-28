//! The conversation of a finished task: `CompletedConversationTab.tsx`.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::transcripts;
use kangentic_i18n::{compare_text, t};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{LOADER_CIRCLE, MESSAGE_SQUARE};

use super::use_task_report::{Turn, use_answer};
use crate::app::use_task_detail_app;
use crate::elsewhere::{CompletedConversation, ConversationOpen};

#[component]
pub fn CompletedConversationTab(
    task_id: String,
    project_id: String,
    is_focused: bool,
    tab_request: Option<ConversationOpen>,
) -> Element {
    let app = use_task_detail_app();
    let key = (project_id.clone(), task_id.clone(), 0);
    let newest = use_answer(
        key,
        true,
        Turn::InTab,
        "conversation sessions",
        |app, (project_id, task_id, _)| {
            let asked = app.ask(transcripts::ListSessions {
                task_id: task_id.clone(),
                project_id: Some(project_id.clone()),
            });
            app.start(async move {
                let mut sessions = asked.await?;
                sessions
                    .sort_by(|first, second| compare_text(&second.started_at, &first.started_at));
                Ok(sessions
                    .into_iter()
                    .next()
                    .map(|session| session.session_id))
            })
        },
    );
    let Some(newest) = newest else {
        return rsx! {
            div { class: "flex flex-1 items-center justify-center",
                Icon { icon: LOADER_CIRCLE, size: 20.0, class: "animate-spin text-fg-muted" }
            }
        };
    };
    // A list that could not be read shows as an empty one.
    let anchor = newest
        .ok()
        .flatten()
        .filter(|session_id| !session_id.is_empty());
    let Some(anchor_session_id) = anchor else {
        return rsx! {
            div {
                class: "flex flex-1 flex-col items-center justify-center gap-2 px-6 text-center",
                "data-testid": "completed-conversation-empty",
                Icon { icon: MESSAGE_SQUARE, size: 24.0, class: "text-fg-disabled" }
                div { class: "text-sm text-fg-muted", {t!("This task has no conversation history")} }
            }
        };
    };
    app.elsewhere.completed_conversation(CompletedConversation {
        project_id,
        anchor_session_id,
        request_key: format!("completed-conversation:{task_id}"),
        tab_request,
        is_focused,
    })
}
