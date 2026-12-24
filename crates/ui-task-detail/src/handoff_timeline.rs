//! The agents a task went through: `HandoffTimeline.tsx`.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::handoffs;
use kangentic_i18n::t;
use kangentic_shared_types::HandoffRecord;
use kangentic_ui_helpers_board::agent_display_name::agent_short_name;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::ARROW_RIGHT;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};

use crate::app::use_task_detail_app;

/// Nothing for a task that stayed with one agent.
#[component]
pub fn HandoffTimeline(task_id: String) -> Element {
    let app = use_task_detail_app();
    let mut handoffs = use_signal(Vec::<HandoffRecord>::new);
    use_effect_on(task_id, move |task_id| {
        let asked = app.ask(handoffs::List {
            task_id: task_id.clone(),
        });
        let life = Life::default();
        let ends = life.clone().end_on_drop();
        spawn(async move {
            // The original hears nothing of a failure either.
            if let Ok(records) = asked.await
                && !life.is_over()
            {
                handoffs.set(records);
            }
        });
        ends
    });
    if handoffs.read().is_empty() {
        return VNode::empty();
    }
    rsx! {
        div { class: "flex flex-col gap-1.5 mt-3", "data-testid": "handoff-timeline",
            span { class: "text-xs font-medium text-fg-faint", {t!("Handoff Chain")} }
            div { class: "flex items-center gap-1.5 flex-wrap",
                for (index, handoff) in handoffs().into_iter().enumerate() {
                    div { key: "{handoff.id}", class: "flex items-center gap-1.5",
                        if index == 0 {
                            HandoffBadge { agent: handoff.from_agent }
                        }
                        Icon { icon: ARROW_RIGHT, class: "w-3 h-3 text-fg-faint" }
                        HandoffBadge { agent: handoff.to_agent }
                    }
                }
            }
        }
    }
}

#[component]
fn HandoffBadge(agent: String) -> Element {
    rsx! {
        span {
            class: "text-[11px] font-medium px-1.5 py-0.5 rounded-full bg-surface-hover text-fg-muted",
            "data-testid": "handoff-badge",
            {agent_short_name(Some(&agent))}
        }
    }
}
