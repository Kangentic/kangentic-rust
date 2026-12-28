use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{OrUnknown, TaskRunMode, TaskUpdateInput};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{BOOKMARK, CHEVRON_DOWN};
use kangentic_ui_stores_board::screen::{BOARD, use_shown};

use crate::context_bar_pill::PILL;
use crate::context_bar_popover::{ContextBarPopover, PopoverOption};
use crate::terminals_page::use_terminals_page;

const DEFAULT_PROFILE_VALUE: &str = "__default__";

/// The board profile a task follows, and the list that changes it. Nothing on a board with no profiles.
#[component]
pub fn ProfilePicker(task_id: String) -> Element {
    let page = use_terminals_page();
    let trigger = use_element_ref();
    let mut open = use_signal(|| false);
    let profiles = use_shown(&BOARD, (), |state, ()| state.board_profiles.clone());
    let task = use_shown(&BOARD, task_id, |state, task_id| {
        state.tasks.iter().find(|task| task.id == *task_id).cloned()
    });
    let Some(task) = task.filter(|_| !profiles.is_empty()) else {
        return VNode::empty();
    };

    let profile_id = task.profile_id.as_ref().filter(|id| !id.is_empty());
    let active_profile =
        profile_id.and_then(|id| profiles.iter().find(|profile| profile.id == *id));
    let default_label = t!("Default", context: "Default value");
    let is_override = task.run_mode == OrUnknown::Known(TaskRunMode::AgentOverride);
    let label = if let Some(profile) = active_profile {
        profile.name.clone()
    } else if profile_id.is_some() {
        t!("Profile unavailable")
    } else if is_override {
        t!("Custom")
    } else {
        default_label.clone()
    };
    let default_option = PopoverOption {
        value: DEFAULT_PROFILE_VALUE.to_owned(),
        label: default_label,
        ..PopoverOption::default()
    };
    let profile_options = profiles.iter().map(|profile| PopoverOption {
        value: profile.id.clone(),
        label: profile.name.clone(),
        ..PopoverOption::default()
    });
    let options: Vec<PopoverOption> = std::iter::once(default_option)
        .chain(profile_options)
        .collect();
    let current_value = task.profile_id.clone();
    let current_value = current_value.unwrap_or_else(|| DEFAULT_PROFILE_VALUE.to_owned());
    let onselect = move |value: Option<String>| {
        open.set(false);
        let next = value.filter(|value| value != DEFAULT_PROFILE_VALUE);
        if next != task.profile_id {
            drop(page.board.update_task(profile_edit(&task.id, next)));
        }
    };
    let is_open = open();
    let button = trigger.clone();
    rsx! {
        span { class: "relative inline-flex",
            Tooltip {
                label: t!("Board Profile - the per-column agent, model, and effort this task follows"),
                enabled: !is_open,
                draw: move |tip: Vec<Attribute>| {
                    let button = button.clone();
                    rsx! {
                        button {
                            onmounted: move |event| button.keep(&event),
                            r#type: "button",
                            onclick: move |_| open.toggle(),
                            class: "{PILL} text-fg-muted inline-flex items-center gap-1 cursor-pointer hover:bg-surface-hover focus-visible:outline focus-visible:outline-2 focus-visible:outline-fg-faint",
                            "data-testid": "context-bar-profile-trigger",
                            ..tip,
                            Icon { icon: BOOKMARK, size: 11.0, class: "text-fg-faint flex-shrink-0" }
                            "{label}"
                            Icon { icon: CHEVRON_DOWN, size: 11.0, class: "text-fg-faint flex-shrink-0" }
                        }
                    }
                },
            }
            if is_open {
                ContextBarPopover {
                    trigger,
                    title: t!("Profile - applies from the next column"),
                    options,
                    current_value: Some(current_value),
                    swimlane_default: None,
                    onselect,
                    onclose: move |()| open.set(false),
                    test_id: "context-bar-profile-popover",
                }
            }
        }
    }
}

/// Changes one thing: the profile a task follows.
fn profile_edit(task_id: &str, profile_id: Option<String>) -> TaskUpdateInput {
    TaskUpdateInput {
        id: task_id.to_owned(),
        profile_id: Some(profile_id),
        agent_override: None,
        model_override: None,
        effort_override: None,
        permission_mode: None,
        title: None,
        description: None,
        swimlane_id: None,
        position: None,
        agent: None,
        session_id: None,
        worktree_path: None,
        branch_name: None,
        pr_number: None,
        pr_url: None,
        pr_state: None,
        pr_merge_readiness: None,
        pr_head_sha: None,
        pr_head_branch: None,
        pr_head_repository: None,
        pr_maintainer_can_push: None,
        pr_head_local_sha: None,
        head_sha: None,
        pushed_branch: None,
        base_branch: None,
        resolved_base_branch: None,
        use_worktree: None,
        labels: None,
        priority: None,
        run_mode: None,
        automations_disabled: None,
        artifact_changes: None,
        issue_link_changes: None,
    }
}
