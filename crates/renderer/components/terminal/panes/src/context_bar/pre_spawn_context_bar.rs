use dioxus::prelude::*;
use kangentic_shared_types::DEFAULT_AGENT;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::screen::{BOARD, use_shown};
use kangentic_ui_utils_board::format::agent_display_name::agent_display_name;

use crate::context_bar::context_bar_pill::{PILL, PLAIN_CONTEXT_BAR_CLASS};
use crate::context_bar::model_effort_picker::{ModelEffortPicker, ModelEffortTarget, PickerMode};
use crate::context_bar::profile_picker::ProfilePicker;
use crate::terminals_page::use_terminals_page;

/// The bar of a task whose agent has not started: what it will start with.
#[component]
pub fn PreSpawnContextBar(task_id: String) -> Element {
    let page = use_terminals_page();
    let task = use_shown(&BOARD, task_id, |state, task_id| {
        let task = state.tasks.iter().find(|task| task.id == *task_id);
        task.map(|task| (task.id.clone(), task.agent.clone()))
    });
    let default_agent = use_store(page.projects.store(), |state| {
        let project = state.current_project.as_ref();
        project.map(|project| project.default_agent.clone())
    });
    let Some((task_id, agent)) = task else {
        return VNode::empty();
    };
    let agent = agent.or(default_agent);
    let agent = agent.unwrap_or_else(|| DEFAULT_AGENT.to_owned());
    rsx! {
        div { class: PLAIN_CONTEXT_BAR_CLASS, "data-testid": "prespawn-context-bar",
            ProfilePicker { task_id: task_id.clone() }
            span { class: "{PILL} text-fg-muted", {agent_display_name(Some(&agent))} }
            ModelEffortPicker {
                target: ModelEffortTarget::Task { task_id },
                agent: Some(agent),
                mode: PickerMode::Prespawn,
            }
        }
    }
}
