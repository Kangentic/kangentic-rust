use crate::context_bar::pill_provenance::{
    PillSources, resolve_effort_display, resolve_model_display,
};
use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{DEFAULT_AGENT, Task};
use kangentic_ui_common::Tooltip;
use kangentic_ui_hooks::agents::use_known_models::use_model_display_names;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{BOARD, use_shown};
use kangentic_ui_task_detail::use_task_detail_host;
use kangentic_ui_utils_board::format::agent_display_name::agent_display_name;
use kangentic_ui_utils_board::format::format_tokens::model_row_label;

use crate::context_bar::context_bar_pill::{PILL, PLAIN_CONTEXT_BAR_CLASS};
use crate::terminals_page::use_terminals_page;

/// The bar of a task that waits for its turn. It changes nothing, and stands in a `TaskDetailHostProvider`.
#[component]
pub fn QueuedContextBar(task: Shared<Task>) -> Element {
    let page = use_terminals_page();
    let host = use_task_detail_host();
    let agent = task.agent.clone().or(host.default_agent);
    let agent = agent.unwrap_or_else(|| DEFAULT_AGENT.to_owned());
    let lane = host
        .swimlanes
        .iter()
        .find(|lane| lane.id == task.swimlane_id);
    let project = use_store(page.projects.store(), |state| state.current_project.clone());
    let project = project.filter(|project| project.id == host.project_id);
    let project = project.as_ref();
    let profile_name = use_shown(&BOARD, task.profile_id.clone(), |state, profile_id| {
        let mut profiles = state.board_profiles.iter();
        let profile = profiles.find(|profile| Some(&profile.id) == profile_id.as_ref());
        profile.map(|profile| profile.name.clone())
    });
    let names = use_model_display_names(page.configs.store(), Some(&agent));
    let model = resolve_model_display(
        &PillSources {
            live: None,
            task_override: task.model_override.as_deref(),
            swimlane_override: lane.and_then(|lane| lane.model_override.as_deref()),
            project_default: project.and_then(|project| project.default_model.as_deref()),
        },
        false,
    );
    let effort = resolve_effort_display(&PillSources {
        live: None,
        task_override: task.effort_override.as_deref(),
        swimlane_override: lane.and_then(|lane| lane.effort_override.as_deref()),
        project_default: project.and_then(|project| project.default_effort.as_deref()),
    });
    let model = model.value.filter(|model| !model.is_empty());
    let model = model.map(|model| model_row_label(model, &names));
    let effort = effort.value.filter(|effort| !effort.is_empty());
    let effort = effort.map(str::to_owned);
    rsx! {
        div { class: PLAIN_CONTEXT_BAR_CLASS, "data-testid": "queued-context-bar",
            if let Some(name) = profile_name.filter(|name| !name.is_empty()) {
                span { class: "{PILL} text-fg-muted", "{name}" }
            }
            span { class: "{PILL} text-fg-muted", {agent_display_name(Some(&agent))} }
            if let Some(model) = model {
                Tooltip {
                    label: t!("Pause this task to change it"),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span { class: "{PILL} text-fg-muted", "data-testid": "queued-context-bar-model", ..tip, "{model}" }
                    },
                }
            }
            if let Some(effort) = effort {
                Tooltip {
                    label: t!("Pause this task to change it"),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span { class: "{PILL} text-fg-faint", "data-testid": "queued-context-bar-effort", ..tip, "{effort}" }
                    },
                }
            }
        }
    }
}
