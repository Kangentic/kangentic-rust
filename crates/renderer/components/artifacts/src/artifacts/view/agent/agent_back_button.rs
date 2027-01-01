use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::activity_engine::{is_active, requires_user_interaction};
use kangentic_shared_types::SessionStatus;
use kangentic_ui_board::activity::agent_wait::agent_activity_mark;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::sessions::find_session_for_task;

use crate::app::use_artifacts_app;

/// Goes back from the Artifacts view to the task's agent, and shows what that one does.
#[component]
pub fn AgentBackButton(task_id: String, onshowagent: EventHandler<()>) -> Element {
    let app = use_artifacts_app();
    let (running, activity, reason) = use_store(app.sessions.store(), move |state| {
        let session = find_session_for_task(&state.sessions, &task_id);
        let Some(session) = session.filter(|session| session.status == SessionStatus::Running)
        else {
            return (false, None, None);
        };
        (
            true,
            state.session_activity.get(&session.id).copied(),
            state.session_activity_reason.get(&session.id).cloned(),
        )
    });
    let (agent_state, label) = if !running {
        ("stopped", t!("Not running"))
    } else if is_active(activity) {
        ("working", t!("Working"))
    } else if requires_user_interaction(activity) {
        ("needs-you", t!("Needs you"))
    } else {
        ("idle", t!("Idle"))
    };
    let mark = agent_activity_mark(activity, reason.as_deref());
    rsx! {
        Tooltip {
            label,
            keys: "taskDetail.toggleArtifacts",
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| onshowagent.call(()),
                    class: "flex flex-shrink-0 items-center gap-1.5 whitespace-nowrap rounded px-2 py-1 text-xs text-fg-tertiary transition-colors hover:bg-surface-hover/50 hover:text-fg",
                    "data-testid": "artifacts-view-agent",
                    "data-agent-state": agent_state,
                    ..tip,
                    ActivityMark { mark, size: 16.0, class: "text-fg-muted", "data-testid": "artifacts-view-agent-mark" }
                    {t!("Agent", context: "the task agent button in the Artifacts view")}
                }
            },
        }
    }
}
