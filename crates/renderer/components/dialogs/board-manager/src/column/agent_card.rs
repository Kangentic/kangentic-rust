//! The Agent card of a column: whether one starts there, and which one with what.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::workflows::agent_cannot_approve_plans;
use kangentic_shared_types::{
    AgentDetectionInfo, OrUnknown, PermissionMode, PlanApproval, Project, Swimlane,
    agent_default_permission, default_permissions, permission_label, resolve_permission_for_agent,
};
use kangentic_ui_common::column_picker::ColumnPicker;
use kangentic_ui_common::controls::segmented_control::{SegmentedControl, SegmentedControlOption};
use kangentic_ui_common::toggle_card::ToggleCard;
use kangentic_ui_dialogs::combobox::{Combobox, ComboboxOption, PlaceholderVariant};
use kangentic_ui_dialogs::model_combobox::ModelCombobox;
use kangentic_ui_hooks::agents::use_agent_capability_resolution::use_agent_capability_resolution;
use kangentic_ui_hooks::agents::use_known_models::{
    use_model_aliases, use_model_context_windows, use_model_display_names,
};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores::Shared;
use kangentic_ui_utils_board::format::format_tokens::model_row_label;

use crate::column::column_drafts::plan_exit_choices;
use crate::dialog_parts::{ResetHint, SettingField};
use crate::form_layout::{SECTION_FULL_SPAN, SECTION_GRID_CLASS};
use crate::manager_rows::{agent_label, agent_named, default_agent_of, pickable_models};
use crate::manager_state::ManagerState;
use kangentic_ui_hooks::projects::sidebar_app::use_sidebar_app;

/// Whether Kangentic can approve this agent's plans. One that is not in the list counts as able, so a search for
/// agents that is slow or fails takes nothing away.
fn agent_approves_plans(agents: &[AgentDetectionInfo], name: &str) -> bool {
    agent_named(agents, name).is_none_or(|agent| agent.supports_plan_auto_approval == Some(true))
}

/// An agent that cannot approve plans leaves them to the user.
fn plan_approval_for_agent(
    agents: &[AgentDetectionInfo],
    name: &str,
    approval: &OrUnknown<PlanApproval>,
) -> OrUnknown<PlanApproval> {
    if agent_approves_plans(agents, name) {
        approval.clone()
    } else {
        PlanApproval::Manual.into()
    }
}

/// Automatic only for an agent that can, and neither under a profile, because every profile has the column's.
fn plan_approval_options(
    can_approve: bool,
    agent_label: &str,
    is_under_profile: bool,
) -> Vec<SegmentedControlOption<OrUnknown<PlanApproval>>> {
    let profile_reason = is_under_profile
        .then(|| t!("Plan approval is shared by every profile. Switch to Default to change it."));
    let agent_reason = (!can_approve).then(|| agent_cannot_approve_plans(agent_label).show());
    let option =
        |value: PlanApproval, label: String, tip: String, test_id: &str, reason: Option<String>| {
            SegmentedControlOption {
                value: value.into(),
                label,
                aria_label: None,
                icon: None,
                trailing: None,
                test_id: Some(test_id.to_owned()),
                tip: Some(tip),
                disabled: reason.is_some(),
                disabled_reason: reason,
            }
        };
    vec![
        option(
            PlanApproval::Automatic,
            t!("Automatic", context: "plan approval"),
            t!("Approve each plan for you. Questions the agent asks still wait."),
            "column-plan-approval-automatic",
            profile_reason.clone().or(agent_reason),
        ),
        option(
            PlanApproval::Manual,
            t!("Manual", context: "plan approval"),
            t!("You approve each plan in the agent's terminal."),
            "column-plan-approval-manual",
            profile_reason,
        ),
    ]
}

fn filled(value: Option<&String>) -> Option<&String> {
    value.filter(|value| !value.is_empty())
}

/// How a field without a value looks, by whether the project says what will run.
const fn placeholder_look(has_project_default: bool) -> PlaceholderVariant {
    if has_project_default {
        PlaceholderVariant::Resolved
    } else {
        PlaceholderVariant::Muted
    }
}

fn inherit_tip(has_project_default: bool) -> String {
    if has_project_default {
        t!("Reset to project default")
    } else {
        t!("Reset to agent default")
    }
}

/// The fields of the card, for a column where agents can run.
#[component]
pub fn AgentFields(
    mut manager: Signal<ManagerState>,
    /// The column that shows.
    draft: Swimlane,
    agents: Shared<Vec<AgentDetectionInfo>>,
    project: Option<Shared<Project>>,
) -> Element {
    rsx! {
        div { class: SECTION_GRID_CLASS,
            div { class: SECTION_FULL_SPAN,
                ToggleCard {
                    label: t!("Start an agent here"),
                    description: t!("Start an agent automatically when a task enters this column."),
                    checked: draft.auto_spawn,
                    onchange: move |is_on| {
                        manager.write().update_active(|column| column.auto_spawn = is_on);
                    },
                }
            }
            if draft.auto_spawn {
                AgentField {
                    manager,
                    agent_override: draft.agent_override.clone(),
                    default_agent: default_agent_of(project.as_deref()),
                    agents: agents.clone(),
                }
                AgentOptions {
                    manager,
                    draft,
                    agents,
                    project,
                }
            }
        }
    }
}

#[component]
fn AgentField(
    mut manager: Signal<ManagerState>,
    agent_override: Option<String>,
    default_agent: String,
    agents: Shared<Vec<AgentDetectionInfo>>,
) -> Element {
    let found = agents.iter().filter(|agent| agent.found);
    let options = found.map(|agent| ComboboxOption::new(&agent.name, &agent.display_name));
    let options: Vec<ComboboxOption> = options.collect();
    let placeholder = agent_label(&agents, &default_agent);
    let reset = use_callback({
        let (agents, default_agent) = (agents.clone(), default_agent.clone());
        move |()| {
            manager.write().update_active(|column| {
                if column.permission_mode.is_some() {
                    column.permission_mode =
                        Some(agent_default_permission(&agents, &default_agent));
                }
                column.agent_override = None;
                column.plan_approval =
                    plan_approval_for_agent(&agents, &default_agent, &column.plan_approval);
            });
        }
    });
    let pick = use_callback(move |name: String| {
        manager.write().update_active(|column| {
            let agent = if name.is_empty() {
                &default_agent
            } else {
                &name
            };
            if let Some(mode) = &column.permission_mode {
                column.permission_mode = Some(resolve_permission_for_agent(&agents, agent, mode));
            }
            // An agent that cannot approve plans leaves them to the user.
            column.plan_approval = plan_approval_for_agent(&agents, agent, &column.plan_approval);
            column.agent_override = (!name.is_empty()).then_some(name);
        });
    });
    let hint = filled(agent_override.as_ref()).map(|_| {
        rsx! {
            ResetHint { tip: t!("Reset to project setting"), onclick: reset }
        }
    });
    rsx! {
        SettingField { label: t!("Agent"), hint,
            Combobox {
                value: agent_override.unwrap_or_default(),
                onchange: pick,
                options,
                placeholder,
                test_id: "column-agent-override",
            }
        }
    }
}

/// What the agent of the column can be started with.
#[component]
fn AgentOptions(
    mut manager: Signal<ManagerState>,
    draft: Swimlane,
    agents: Shared<Vec<AgentDetectionInfo>>,
    project: Option<Shared<Project>>,
) -> Element {
    let app = use_sidebar_app();
    let default_agent = default_agent_of(project.as_deref());
    let agent = draft
        .agent_override
        .clone()
        .unwrap_or_else(|| default_agent.clone());
    let default_model = project
        .as_ref()
        .and_then(|project| project.default_model.clone());
    let default_effort = project
        .as_ref()
        .and_then(|project| project.default_effort.clone());

    let config = app.configs.store();
    let model = draft.model_override.as_ref().or(default_model.as_ref());
    let resolved = use_agent_capability_resolution(config, Some(&agent), model.map(String::as_str));
    let context_windows = use_model_context_windows(config, Some(&agent));
    let display_names = use_model_display_names(config, Some(&agent));
    let aliases = use_model_aliases(config, Some(&agent));
    let global_mode = use_store(config, |state| state.config.agent.permission_mode.clone());

    let permissions = agent_named(&agents, &agent)
        .map_or_else(default_permissions, |agent| agent.permissions.clone());
    let default_mode_label = permission_label(&permissions, global_mode.as_str()).to_owned();
    let default_model_label =
        filled(default_model.as_ref()).map(|model| model_row_label(model, &display_names));
    let has_default_model = default_model_label.is_some();
    let has_default_effort = filled(default_effort.as_ref()).is_some();

    let model_hint = filled(draft.model_override.as_ref()).map(|_| {
        rsx! {
            ResetHint {
                tip: inherit_tip(has_default_model),
                onclick: move |()| manager.write().update_active(|column| column.model_override = None),
            }
        }
    });
    let effort_hint = filled(draft.effort_override.as_ref()).map(|_| {
        rsx! {
            ResetHint {
                tip: inherit_tip(has_default_effort),
                onclick: move |()| manager.write().update_active(|column| column.effort_override = None),
            }
        }
    });
    let mode = draft.permission_mode.as_ref();
    let mode = mode.filter(|mode| !mode.as_str().is_empty());
    let mode_hint = mode.map(|_| {
        rsx! {
            ResetHint {
                tip: t!("Reset to project setting"),
                onclick: move |()| manager.write().update_active(|column| column.permission_mode = None),
            }
        }
    });
    let is_plan_column = mode.is_some_and(|mode| *mode == PermissionMode::Plan);
    let models = pickable_models(
        &resolved.models,
        &aliases,
        &display_names,
        &manager.read(),
        &agent,
        &default_agent,
    );
    let efforts = resolved.effort_levels.iter();
    let efforts: Vec<ComboboxOption> = efforts
        .map(|level| ComboboxOption::new(level, level))
        .collect();
    let modes = permissions.iter();
    let modes = modes.map(|entry| ComboboxOption::new(entry.mode.as_str(), &entry.label));
    rsx! {
        if resolved.supports_model_override {
            SettingField { label: t!("Model"), hint: model_hint,
                div {
                    ModelCombobox {
                        value: draft.model_override.clone().unwrap_or_default(),
                        onchange: move |model| {
                            manager.write().update_active(|column| column.model_override = Some(model));
                        },
                        available_models: models,
                        placeholder: default_model_label.unwrap_or_else(|| t!("Agent default")),
                        placeholder_variant: placeholder_look(has_default_model),
                        test_id: "column-model-override",
                        onopen: move |()| app.configs.rescan_models(),
                        context_windows,
                        model_display_names: display_names,
                        model_aliases: aliases,
                    }
                }
            }
        }
        if !efforts.is_empty() {
            SettingField { label: t!("Effort"), hint: effort_hint,
                Combobox {
                    value: draft.effort_override.clone().unwrap_or_default(),
                    onchange: move |effort: String| {
                        manager
                            .write()
                            .update_active(|column| {
                                column.effort_override = (!effort.is_empty()).then_some(effort);
                            });
                    },
                    options: efforts,
                    placeholder: default_effort.unwrap_or_else(|| t!("Agent default")),
                    placeholder_variant: placeholder_look(has_default_effort),
                    test_id: "column-effort-override",
                }
            }
        }
        SettingField { label: t!("Permissions"), hint: mode_hint,
            Combobox {
                value: mode.map(|mode| mode.as_str().to_owned()).unwrap_or_default(),
                onchange: move |mode: String| {
                    let mode = (!mode.is_empty()).then(|| OrUnknown::from_text(&mode));
                    manager.write().update_active(|column| column.permission_mode = mode);
                },
                options: modes.collect::<Vec<_>>(),
                placeholder: default_mode_label,
                test_id: "column-permission-mode",
            }
        }
        if is_plan_column {
            PlanFields { manager, draft, agents, agent }
        }
    }
}

/// What happens when the agent leaves plan mode, and where the task goes then.
#[component]
fn PlanFields(
    mut manager: Signal<ManagerState>,
    draft: Swimlane,
    agents: Shared<Vec<AgentDetectionInfo>>,
    /// The one the column runs.
    agent: String,
) -> Element {
    let (options, columns) = {
        let manager = manager.read();
        let options = plan_approval_options(
            agent_approves_plans(&agents, &agent),
            &agent_label(&agents, &agent),
            manager.active_profile_id.is_some(),
        );
        let columns = plan_exit_choices(
            &manager.lane_order,
            &manager.drafts,
            &draft,
            &manager.new_draft_ids,
        );
        (options, columns)
    };
    rsx! {
        SettingField {
            label: t!("Plan approval"),
            info: t!("Whether you approve each plan or Kangentic does. A workflow task can override it for itself."),
            SegmentedControl {
                options,
                value: plan_approval_for_agent(&agents, &agent, &draft.plan_approval),
                onchange: move |approval| {
                    manager.write().update_active(|column| column.plan_approval = approval);
                },
                full_width: true,
                aria_label: t!("Plan approval"),
                test_id: "column-plan-approval",
            }
        }
        SettingField {
            label: t!("After Plan Mode"),
            info: t!("Where the task goes when the agent exits Plan mode."),
            // The column itself is "stay", and is kept as no target.
            ColumnPicker {
                test_id: "plan-exit-target",
                aria_label: t!("After Plan Mode"),
                value: draft.plan_exit_target_id.clone().unwrap_or_else(|| draft.id.clone()),
                columns,
                onchange: move |next: String| {
                    manager
                        .write()
                        .update_active(|column| {
                            column.plan_exit_target_id = (next != column.id).then_some(next);
                        });
                },
            }
        }
    }
}
