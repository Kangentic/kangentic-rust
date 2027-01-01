//! The pills with the model and the effort of a task or of a terminal, and the lists that change them.

use crate::context_bar::pill_provenance::{
    PillSources, resolve_effort_display, resolve_model_display,
};
use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_domain::agent::{
    ModelDisplayGroup, ModelVersionRow, plan_model_picker_rows, session_effort_levels,
};
use kangentic_shared_types::{ModelAliasOption, Number, TaskSetRuntimeOverrideInput};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_hooks::agents::use_known_models::{
    use_known_models, use_model_aliases, use_model_context_windows, use_model_display_names,
};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::CHEVRON_DOWN;
use kangentic_ui_stores_board::screen::{BOARD, use_shown};
use kangentic_ui_utils_board::format::format_tokens::{
    DisplayNames, alias_row_view, model_context_badge_label, model_row_label,
};

use crate::context_bar::context_bar_pill::pill_for_provenance;
use crate::context_bar::context_bar_popover::{
    AliasPopoverOption, ContextBarPopover, PopoverOption,
};
use crate::terminals_page::use_terminals_page;

/// What a pick changes. `Some(None)` goes back to the default, and `None` leaves it as it is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RuntimePatch {
    pub model: Option<Option<String>>,
    pub effort: Option<Option<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ModelEffortTarget {
    /// A pick is saved on the task.
    Task { task_id: String },
    /// A terminal with no task. A pick is typed into it.
    Session {
        oninject: EventHandler<RuntimePatch>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerMode {
    /// Beside a running agent, which may not have said yet what it runs on.
    Live,
    Prespawn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpenList {
    Model,
    Effort,
}

/// The rows of the list of models.
#[derive(Debug, Clone, PartialEq, Default)]
struct ModelRows {
    aliases: Vec<AliasPopoverOption>,
    options: Vec<PopoverOption>,
    pinned: Vec<PopoverOption>,
}

#[must_use]
fn model_rows(
    models: &[String],
    aliases: &[ModelAliasOption],
    names: &DisplayNames,
    context_windows: &IndexMap<String, Number>,
) -> ModelRows {
    let rows = plan_model_picker_rows(models, aliases);
    let to_option = |group: &ModelDisplayGroup| PopoverOption {
        value: group.primary_id.clone(),
        label: model_row_label(&group.primary_id, names),
        one_million_value: group.one_million_id.clone(),
        context_label: model_context_badge_label(group, context_windows),
    };
    let to_alias = |alias: &ModelAliasOption| {
        let view = alias_row_view(alias, aliases, names);
        AliasPopoverOption {
            value: alias.id.clone(),
            label: view.label,
            target: view.target,
            title: view.title,
        }
    };
    let to_pinned = |row: &ModelVersionRow| match row {
        ModelVersionRow::Group { group, .. } => to_option(group),
        ModelVersionRow::Pin { id, .. } => PopoverOption {
            value: id.clone(),
            label: model_row_label(id, names),
            ..PopoverOption::default()
        },
    };
    ModelRows {
        aliases: rows.alias_rows.iter().map(to_alias).collect(),
        options: rows.top_groups.iter().map(to_option).collect(),
        pinned: rows.version_rows.iter().map(to_pinned).collect(),
    }
}

const TRIGGER_BASE: &str = "text-fg-muted inline-flex items-center gap-1";
const INTERACTIVE_BASE: &str = "cursor-pointer hover:bg-surface-hover focus-visible:outline focus-visible:outline-2 focus-visible:outline-fg-faint";

/// Where the value of a pill comes from, by its name in the page.
fn source_name(mode: PickerMode, is_live: bool) -> Option<&'static str> {
    (mode == PickerMode::Live).then_some(if is_live { "live" } else { "configured" })
}

#[component]
pub fn ModelEffortPicker(
    target: ModelEffortTarget,
    #[props(!optional)] agent: Option<String>,
    /// What the running agent says it runs on.
    live_model_name: Option<String>,
    live_model_id: Option<String>,
    live_effort: Option<String>,
    /// Whether the agent itself has reported by now.
    #[props(default)]
    telemetry_landed: bool,
    mode: PickerMode,
) -> Element {
    let page = use_terminals_page();
    let task_id = match &target {
        ModelEffortTarget::Task { task_id } => Some(task_id.clone()),
        ModelEffortTarget::Session { .. } => None,
    };
    let task = use_shown(&BOARD, task_id.clone(), |state, task_id| {
        let task_id = task_id.as_ref().filter(|id| !id.is_empty())?;
        state.tasks.iter().find(|task| task.id == *task_id).cloned()
    });
    let lane_id = task.as_ref().map(|task| task.swimlane_id.clone());
    let (lane_model, lane_effort) = use_shown(&BOARD, lane_id, |state, lane_id| {
        let lane = lane_id
            .as_ref()
            .and_then(|lane_id| state.swimlanes.iter().find(|lane| lane.id == *lane_id));
        let overrides =
            lane.map(|lane| (lane.model_override.clone(), lane.effort_override.clone()));
        overrides.unwrap_or_default()
    });
    let (project_model, project_effort) = use_store(page.projects.store(), |state| {
        let project = state.current_project.as_ref();
        let defaults = project.map(|project| {
            (
                project.default_model.clone(),
                project.default_effort.clone(),
            )
        });
        defaults.unwrap_or_default()
    });
    let configs = page.configs.store();
    let agents = use_store(configs, |state| state.agent_list.clone());
    let info = agents
        .iter()
        .find(|info| agent.as_ref() == Some(&info.name));
    let capabilities = info.and_then(|info| info.capabilities.as_ref());
    let models = use_known_models(configs, agent.as_deref());
    let aliases = use_model_aliases(configs, agent.as_deref());
    let context_windows = use_model_context_windows(configs, agent.as_deref());
    let names = use_model_display_names(configs, agent.as_deref());
    let mut open_list = use_signal(|| None::<OpenList>);
    let model_trigger = use_element_ref();
    let effort_trigger = use_element_ref();
    let apply = use_callback({
        let (page, target) = (page.clone(), target.clone());
        move |patch: RuntimePatch| {
            open_list.set(None);
            match &target {
                ModelEffortTarget::Task { task_id } => {
                    drop(
                        page.board
                            .set_task_runtime_override(TaskSetRuntimeOverrideInput {
                                task_id: task_id.clone(),
                                model: patch.model,
                                effort: patch.effort,
                            }),
                    );
                }
                ModelEffortTarget::Session { oninject } => oninject.call(patch),
            }
        }
    });
    if task_id.is_some() && task.is_none() {
        return VNode::empty();
    }

    let task_model = task.as_ref().and_then(|task| task.model_override.clone());
    let task_effort = task.as_ref().and_then(|task| task.effort_override.clone());
    let default_model = lane_model.clone().or_else(|| project_model.clone());
    let default_effort = lane_effort.clone().or_else(|| project_effort.clone());
    let session_model = live_model_id
        .clone()
        .or_else(|| task_model.clone())
        .or_else(|| default_model.clone());
    let effort_levels = session_effort_levels(capabilities, session_model.as_deref());
    let takes_model = capabilities.and_then(|capabilities| capabilities.supports_model_override);
    let supports_model = takes_model == Some(true) && !(models.is_empty() && aliases.is_empty());

    let effort_display = resolve_effort_display(&PillSources {
        live: live_effort.as_deref(),
        task_override: task_effort.as_deref(),
        swimlane_override: lane_effort.as_deref(),
        project_default: project_effort.as_deref(),
    });
    let model_display = resolve_model_display(
        &PillSources {
            live: live_model_name.as_deref(),
            task_override: task_model.as_deref(),
            swimlane_override: lane_model.as_deref(),
            project_default: project_model.as_deref(),
        },
        telemetry_landed,
    );
    let model_label = match model_display.value {
        None => t!("Default", context: "Default value"),
        Some(name) if live_model_name.is_some() => name.to_owned(),
        Some(id) => model_row_label(id, &names),
    };
    let effective_effort = effort_display.value.map(str::to_owned);
    // An agent that has reported, and named no effort, has none.
    let has_no_effort = mode == PickerMode::Live && telemetry_landed && live_effort.is_none();
    let show_effort_trigger = !effort_levels.is_empty()
        && !has_no_effort
        && (mode == PickerMode::Prespawn || effective_effort.is_some());

    let model_confirmed = mode == PickerMode::Prespawn || model_display.is_live;
    let effort_confirmed = mode == PickerMode::Prespawn || effort_display.is_live;
    let model_source = source_name(mode, model_display.is_live);
    let effort_source = source_name(mode, effort_display.is_live);
    let model_pill = pill_for_provenance(model_confirmed);
    let effort_pill = pill_for_provenance(effort_confirmed);

    rsx! {
        if supports_model {
            span { class: "relative inline-flex",
                Tooltip {
                    label: if model_confirmed {
                        String::new()
                    } else {
                        t!("Waiting for the agent to report. Showing the model this session was started with. Click to change.")
                    },
                    enabled: open_list() != Some(OpenList::Model),
                    draw: {
                        let (page, trigger) = (page.clone(), model_trigger.clone());
                        move |tip: Vec<Attribute>| {
                            let (page, trigger) = (page.clone(), trigger.clone());
                            rsx! {
                                button {
                                    onmounted: move |event| trigger.keep(&event),
                                    r#type: "button",
                                    onclick: move |_| {
                                        let opening = open_list() != Some(OpenList::Model);
                                        open_list.set(opening.then_some(OpenList::Model));
                                        if opening {
                                            page.configs.rescan_models();
                                        }
                                    },
                                    class: "{model_pill} {TRIGGER_BASE} {INTERACTIVE_BASE}",
                                    "data-testid": "context-bar-model-trigger",
                                    "data-model-source": model_source,
                                    ..tip,
                                    "{model_label}"
                                    Icon { icon: CHEVRON_DOWN, size: 11.0, class: "text-fg-faint flex-shrink-0" }
                                }
                            }
                        }
                    },
                }
                if open_list() == Some(OpenList::Model) {
                    ModelList {
                        trigger: model_trigger,
                        rows: model_rows(&models, &aliases, &names, &context_windows),
                        current_value: {
                            let is_offered = live_model_id.as_ref().is_some_and(|id| {
                                models.contains(id) || aliases.iter().any(|alias| alias.id == *id)
                            });
                            let live = live_model_id.clone().filter(|_| is_offered);
                            let follows_default = task_id.is_some() && default_model.is_some();
                            task_model.clone().or(if follows_default { None } else { live })
                        },
                        expand_to_current: task_model.is_some(),
                        default_label: default_model
                            .as_deref()
                            .filter(|id| !id.is_empty())
                            .map(|id| model_row_label(id, &names)),
                        default_model,
                        onselect: move |model| apply.call(RuntimePatch { model: Some(model), effort: None }),
                        onclose: move |()| open_list.set(None),
                    }
                }
            }
        } else if let Some(name) = live_model_name.filter(|name| !name.is_empty()) {
            Tooltip {
                label: if model_confirmed {
                    t!("This agent does not support changing the model from Kangentic")
                } else {
                    t!("Waiting for the agent to report. Showing the model this session was started with. This agent does not support changing it from Kangentic.")
                },
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        class: "{model_pill} text-fg-muted",
                        "data-testid": "context-bar-model-static",
                        "data-model-source": model_source,
                        ..tip,
                        "{name}"
                    }
                },
            }
        }
        if show_effort_trigger {
            span { class: "relative inline-flex",
                Tooltip {
                    label: if effort_confirmed {
                        String::new()
                    } else {
                        t!("Waiting for the agent to report. Showing your configured default. Click to change.")
                    },
                    enabled: open_list() != Some(OpenList::Effort),
                    draw: {
                        let trigger = effort_trigger.clone();
                        let label = effective_effort.clone();
                        let label = label.unwrap_or_else(|| t!("Default", context: "Default value"));
                        move |tip: Vec<Attribute>| {
                            let trigger = trigger.clone();
                            rsx! {
                                button {
                                    onmounted: move |event| trigger.keep(&event),
                                    r#type: "button",
                                    onclick: move |_| {
                                        let opening = open_list() != Some(OpenList::Effort);
                                        open_list.set(opening.then_some(OpenList::Effort));
                                    },
                                    class: "{effort_pill} {TRIGGER_BASE} {INTERACTIVE_BASE} text-fg-faint",
                                    "data-testid": "context-bar-effort-trigger",
                                    "data-effort-source": effort_source,
                                    ..tip,
                                    "{label}"
                                    Icon { icon: CHEVRON_DOWN, size: 11.0, class: "flex-shrink-0" }
                                }
                            }
                        }
                    },
                }
                if open_list() == Some(OpenList::Effort) {
                    ContextBarPopover {
                        trigger: effort_trigger,
                        title: t!("Effort"),
                        options: effort_levels
                            .iter()
                            .map(|level| PopoverOption {
                                value: level.clone(),
                                label: level.clone(),
                                ..PopoverOption::default()
                            })
                            .collect::<Vec<_>>(),
                        current_value: effective_effort,
                        swimlane_default: default_effort,
                        onselect: move |effort| apply.call(RuntimePatch { model: None, effort: Some(effort) }),
                        onclose: move |()| open_list.set(None),
                        test_id: "context-bar-effort-popover",
                    }
                }
            }
        } else if let Some(effort) = effective_effort.filter(|effort| !has_no_effort && !effort.is_empty()) {
            Tooltip {
                label: if effort_confirmed {
                    t!("This agent does not support changing the effort level from Kangentic")
                } else {
                    t!("Waiting for the agent to report. Showing your configured default. This agent does not support changing it from Kangentic.")
                },
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        class: "{effort_pill} text-fg-faint",
                        "data-testid": "context-bar-effort-static",
                        "data-effort-source": effort_source,
                        ..tip,
                        "{effort}"
                    }
                },
            }
        }
    }
}

#[component]
fn ModelList(
    trigger: kangentic_ui_common::page::ElementRef,
    rows: ModelRows,
    #[props(!optional)] current_value: Option<String>,
    expand_to_current: bool,
    #[props(!optional)] default_model: Option<String>,
    #[props(!optional)] default_label: Option<String>,
    onselect: EventHandler<Option<String>>,
    onclose: EventHandler<()>,
) -> Element {
    rsx! {
        ContextBarPopover {
            trigger,
            title: t!("Model"),
            alias_options: rows.aliases,
            options: rows.options,
            pinned_options: rows.pinned,
            current_value,
            expand_to_current,
            swimlane_default: default_model,
            swimlane_default_label: default_label,
            onselect,
            onclose,
            test_id: "context-bar-model-popover",
        }
    }
}
