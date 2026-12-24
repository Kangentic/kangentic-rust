use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{
    BoardProfile, DEFAULT_AGENT, OrUnknown, PermissionMode, Project, Swimlane, TaskRunMode,
    default_permissions, permission_label,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::field::{FIELD_SELECT_CLASS, Field};
use kangentic_ui_helpers_board::format_tokens::model_row_label;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::use_agent_capability_resolution::use_agent_capability_resolution;
use kangentic_ui_hooks::use_known_models::{
    use_model_aliases, use_model_context_windows, use_model_display_names,
};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::PENCIL;
use kangentic_ui_stores::Shared;

use crate::app::{SelectField, use_dialog_pieces, use_dialogs_app};
use crate::combobox::{Combobox, ComboboxOption, PlaceholderVariant};
use crate::model_combobox::ModelCombobox;

/// The board a task goes on, when that is not simply the open one.
#[derive(Debug, Clone, PartialEq)]
pub struct AdvancedOverridesBoard {
    pub project: Option<Shared<Project>>,
    /// The column the task takes its settings from: To Do.
    pub lane: Option<Shared<Swimlane>>,
    pub board_profiles: Shared<Vec<BoardProfile>>,
    /// The project's own, under the column's.
    pub permission_mode: OrUnknown<PermissionMode>,
    /// Whether it is the open board, the only one whose profiles can be edited.
    pub is_open_board: bool,
    /// Whether its profiles are still on their way.
    pub is_loading: bool,
}

/// The pencil beside a field, which leads to where the field's defaults are set.
#[component]
fn EditPencilButton(
    onclick: EventHandler<()>,
    label: String,
    test_id: &'static str,
    #[props(default)] disabled: bool,
) -> Element {
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| onclick.call(()),
                    disabled,
                    "aria-label": label.clone(),
                    class: "inline-flex h-[34px] w-[34px] shrink-0 items-center justify-center rounded border border-edge-input text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg disabled:cursor-not-allowed disabled:opacity-60 disabled:hover:bg-transparent disabled:hover:text-fg-muted",
                    "data-testid": test_id,
                    ..tip,
                    Icon { icon: PENCIL, size: 14.0 }
                }
            },
        }
    }
}

/// One of the two ways a task can run. Its fields show only while it is the chosen one.
#[component]
fn ModeCard(
    selected: bool,
    label: String,
    description: String,
    test_id: &'static str,
    onselect: EventHandler<()>,
    children: Element,
) -> Element {
    rsx! {
        div { class: if selected { "rounded border transition-colors border-edge-input bg-surface-hover/25" } else { "rounded border transition-colors border-edge hover:border-edge-input hover:bg-surface-hover/15" },
            button {
                r#type: "button",
                role: "radio",
                "aria-checked": "{selected}",
                onclick: move |_| onselect.call(()),
                "data-testid": test_id,
                class: "w-full flex items-center gap-2.5 px-4 py-2 text-left cursor-pointer",
                span { class: if selected { "h-3.5 w-3.5 shrink-0 rounded-full border flex items-center justify-center transition-colors border-accent" } else { "h-3.5 w-3.5 shrink-0 rounded-full border flex items-center justify-center transition-colors border-edge-input" },
                    if selected {
                        span { class: "h-1.5 w-1.5 rounded-full bg-accent" }
                    }
                }
                span { class: if selected { "text-xs shrink-0 text-fg" } else { "text-xs shrink-0 text-fg-secondary" },
                    {label}
                }
                span { class: "text-xs min-w-0 text-fg-tertiary", {description} }
            }
            if selected {
                div { class: "pl-10 pr-4 pt-2 pb-4", {children} }
            }
        }
    }
}

/// How a task runs: with the settings of each column it goes through, or with an agent, a model, an effort and a
/// permission of its own. Only one of the two holds, so choosing one empties the other. An empty field shows what
/// the task would run with today.
#[component]
pub fn AdvancedOverridesSection(
    /// The column the task is in, or goes to.
    swimlane_id: String,
    run_mode: TaskRunMode,
    set_run_mode: EventHandler<TaskRunMode>,
    agent_override: String,
    set_agent_override: EventHandler<String>,
    model_override: String,
    set_model_override: EventHandler<String>,
    effort_override: String,
    set_effort_override: EventHandler<String>,
    permission_override: String,
    set_permission_override: EventHandler<String>,
    /// `None` for the columns' own settings.
    profile_id: Option<String>,
    set_profile_id: EventHandler<Option<String>>,
    /// `None` for the open one, with the column `swimlane_id` names.
    board: Option<AdvancedOverridesBoard>,
) -> Element {
    let app = use_dialogs_app();
    let elsewhere = use_dialog_pieces();
    let configs = app.configs.store();
    let open_project = use_store(app.projects.store(), |projects| projects.current_project.clone());
    let open_lane = use_store(app.board.store(), move |board| {
        board
            .swimlanes
            .iter()
            .find(|lane| lane.id == swimlane_id)
            .cloned()
    });
    let open_profiles = use_store(app.board.store(), |board| board.board_profiles.clone());
    let open_permission = use_store(configs, |configs| configs.config.agent.permission_mode.clone());
    let names_board = board.is_some();
    let AdvancedOverridesBoard {
        project,
        lane,
        board_profiles,
        permission_mode,
        is_open_board,
        is_loading,
    } = board.unwrap_or(AdvancedOverridesBoard {
        project: open_project,
        lane: open_lane,
        board_profiles: open_profiles,
        permission_mode: open_permission,
        is_open_board: true,
        is_loading: false,
    });

    let open_agent_settings = use_callback({
        let (app, project) = (app.clone(), project.clone());
        move |()| {
            if let Some(project) = &project {
                let configs = &app.configs;
                configs.open_project_settings(&project.path, &project.name, Some("agent"));
            }
        }
    });
    let pick_profile = use_callback(move |picked: String| {
        set_profile_id.call(Some(picked).filter(|id| !id.is_empty()));
    });

    // The task's own choice, the column's, the project's: in the order its start looks for them.
    let lane = lane.as_deref();
    let fallback_agent = lane
        .and_then(|lane| lane.agent_override.clone())
        .or_else(|| project.as_ref().map(|project| project.default_agent.clone()))
        .unwrap_or_else(|| DEFAULT_AGENT.to_owned());
    let agent = if agent_override.is_empty() {
        &fallback_agent
    } else {
        &agent_override
    };
    let fallback_model = lane
        .and_then(|lane| lane.model_override.clone())
        .or_else(|| project.as_ref()?.default_model.clone());
    let model = if model_override.is_empty() {
        fallback_model.as_deref()
    } else {
        Some(model_override.as_str())
    };
    let capabilities = use_agent_capability_resolution(configs, Some(agent), model);
    let context_windows = use_model_context_windows(configs, Some(agent));
    let model_display_names = use_model_display_names(configs, Some(agent));
    let model_aliases = use_model_aliases(configs, Some(agent));
    let shows_model = capabilities.supports_model_override;
    let shows_effort = !capabilities.effort_levels.is_empty();
    let permissions = capabilities
        .info
        .map_or_else(default_permissions, |agent| agent.permissions);
    let shows_permission = !permissions.is_empty();
    let can_pick_agent = capabilities.can_pick_agent;
    if !(can_pick_agent || shows_model || shows_effort || shows_permission) {
        return VNode::empty();
    }

    let agents = capabilities.available_agents;
    let agent_placeholder = agents
        .iter()
        .find(|entry| entry.name == fallback_agent)
        .map_or(fallback_agent.clone(), |entry| entry.display_name.clone());
    let model_placeholder = fallback_model.filter(|model| !model.is_empty()).map_or_else(
        || t!("Agent default"),
        |model| model_row_label(&model, &model_display_names),
    );
    let effort_placeholder = lane
        .and_then(|lane| lane.effort_override.clone())
        .or_else(|| project.as_ref()?.default_effort.clone())
        .unwrap_or_else(|| t!("Agent default"));
    let fallback_permission = lane
        .and_then(|lane| lane.permission_mode.clone())
        .unwrap_or(permission_mode);
    let permission_placeholder = permission_label(&permissions, fallback_permission.as_str()).to_owned();
    let agent_tip = if can_pick_agent {
        t!("The agent CLI this task runs on")
    } else if agents.len() == 1 {
        t!("Only one agent CLI detected - install another to choose")
    } else {
        t!("No agent CLI detected yet")
    };

    let clear_model_and_below = move || {
        set_model_override.call(String::new());
        set_effort_override.call(String::new());
        set_permission_override.call(String::new());
    };
    // Another agent has other models, efforts and permissions.
    let change_agent = move |agent: String| {
        set_agent_override.call(agent);
        clear_model_and_below();
    };
    let select_columns = move |()| {
        set_run_mode.call(TaskRunMode::ColumnSettings);
        set_agent_override.call(String::new());
        clear_model_and_below();
    };
    let select_override = move |()| {
        set_run_mode.call(TaskRunMode::AgentOverride);
        set_profile_id.call(None);
    };

    // A planned task can name a profile its board no longer has. It stays in the list, so the task can leave it.
    let removed_profile = profile_id
        .clone()
        .filter(|id| names_board && !is_loading && !board_profiles.iter().any(|profile| profile.id == *id));
    let has_profiles = !board_profiles.is_empty() || removed_profile.is_some();
    let profile_tip = if has_profiles {
        t!("An alternate set of per-column agent, model, and effort settings")
    } else {
        t!("No profiles yet - create one in Edit Columns")
    };
    let profile_edit_label = if is_open_board {
        t!("Edit profiles in Edit Columns")
    } else {
        t!("Open that board to edit its profiles")
    };
    let chosen = profile_id.unwrap_or_default();
    let draw_profile_select = move |tip: Vec<Attribute>| {
        let mut attributes = vec![
            Attribute::new("aria-label", t!("Profile"), None, false),
            Attribute::new("data-testid", "task-profile-select", None, false),
        ];
        attributes.extend(tip);
        elsewhere.select(SelectField {
            disabled: !has_profiles,
            onchange: pick_profile,
            class: FIELD_SELECT_CLASS,
            wrapper_class: "relative flex-1 min-w-0",
            attributes,
            options: rsx! {
                option { value: "", selected: chosen.is_empty(), {t!("Default", context: "profile option")} }
                for profile in board_profiles.iter() {
                    option {
                        key: "{profile.id}",
                        value: profile.id.clone(),
                        selected: profile.id == chosen,
                        {profile.name.clone()}
                    }
                }
                if let Some(id) = &removed_profile {
                    option { value: id.clone(), selected: true, {t!("Removed profile")} }
                }
            },
        })
    };
    let agent_options: Vec<_> = agents
        .iter()
        .map(|entry| ComboboxOption::new(entry.name.as_str(), entry.display_name.as_str()))
        .collect();
    let effort_options: Vec<_> = capabilities
        .effort_levels
        .into_iter()
        .map(|level| ComboboxOption::new(level.clone(), level))
        .collect();
    let permission_options: Vec<_> = permissions
        .iter()
        .map(|entry| ComboboxOption::new(entry.mode.as_str(), entry.label.as_str()))
        .collect();
    let has_project = project.is_some();
    let (board_app, models_app) = (app.clone(), app);

    rsx! {
        div {
            class: "space-y-2",
            role: "radiogroup",
            "aria-label": t!("How this task runs"),
            "data-testid": "task-run-mode",
            ModeCard {
                selected: run_mode == TaskRunMode::ColumnSettings,
                label: t!("Column Settings"),
                description: t!("Each column applies its own settings as the task moves."),
                test_id: "task-run-mode-profile",
                onselect: select_columns,
                div { class: "flex items-center gap-2", "data-testid": "task-profile-row",
                    Tooltip { label: profile_tip, draw: draw_profile_select }
                    EditPencilButton {
                        onclick: move |()| {
                            board_app.board.set(|board| board.open_board_manager(None));
                        },
                        label: profile_edit_label,
                        test_id: "task-profile-edit",
                        disabled: !is_open_board,
                    }
                }
            }
            ModeCard {
                selected: run_mode == TaskRunMode::AgentOverride,
                label: t!("Agent Override"),
                description: t!("Pinned for the whole task, ignoring column settings."),
                test_id: "task-advanced-toggle",
                onselect: select_override,
                div { class: "space-y-3", "data-testid": "task-advanced-section",
                    Tooltip {
                        label: agent_tip,
                        draw: move |tip: Vec<Attribute>| rsx! {
                            div { "data-testid": "task-agent-field", ..tip,
                                Field {
                                    label: rsx! {
                                        {t!("Agent")}
                                    },
                                    div { class: "flex items-center gap-2",
                                        Combobox {
                                            value: agent_override.clone(),
                                            onchange: change_agent,
                                            options: agent_options.clone(),
                                            placeholder: agent_placeholder.clone(),
                                            placeholder_variant: PlaceholderVariant::Muted,
                                            disabled: !can_pick_agent,
                                            class: "flex-1 min-w-0",
                                            test_id: "task-agent-override",
                                        }
                                        EditPencilButton {
                                            onclick: open_agent_settings,
                                            label: t!("Edit agent defaults in Settings"),
                                            test_id: "task-agent-edit",
                                            disabled: !has_project,
                                        }
                                    }
                                }
                            }
                        },
                    }
                    if shows_model || shows_effort {
                        div { class: "flex gap-3",
                            if shows_model {
                                Field {
                                    label: rsx! {
                                        {t!("Model")}
                                    },
                                    class: "flex-1 min-w-0",
                                    ModelCombobox {
                                        value: model_override,
                                        onchange: set_model_override,
                                        available_models: capabilities.models,
                                        placeholder: model_placeholder,
                                        placeholder_variant: PlaceholderVariant::Muted,
                                        test_id: "task-model-override",
                                        onopen: move |()| models_app.configs.rescan_models(),
                                        context_windows,
                                        model_display_names,
                                        model_aliases,
                                    }
                                }
                            }
                            if shows_effort {
                                Field {
                                    label: rsx! {
                                        {t!("Effort")}
                                    },
                                    class: "flex-1 min-w-0",
                                    Combobox {
                                        value: effort_override,
                                        onchange: set_effort_override,
                                        options: effort_options,
                                        placeholder: effort_placeholder,
                                        placeholder_variant: PlaceholderVariant::Muted,
                                        test_id: "task-effort-override",
                                    }
                                }
                            }
                        }
                    }
                    if shows_permission {
                        Field {
                            label: rsx! {
                                {t!("Permission")}
                            },
                            Combobox {
                                value: permission_override,
                                onchange: set_permission_override,
                                options: permission_options,
                                placeholder: permission_placeholder,
                                placeholder_variant: PlaceholderVariant::Muted,
                                test_id: "task-permission-override",
                            }
                        }
                    }
                }
            }
        }
    }
}
