//! The panel beside the canvas: the run order, or the route and the links of the picked task. A task's own window shows
//! the second one too.

use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::{
    normalize_task_plan_approval, refusals, workflow_shown_state,
};
use kangentic_shared_types::{
    Number, OrUnknown, PlanApproval, SwimlaneRole, Task, WorkflowBoardEnds, WorkflowDetail,
    WorkflowJoinCandidate, WorkflowJoinCandidatePlace, WorkflowRouteStep, WorkflowRouteStepState,
    WorkflowState, WorkflowStepWaitValue, WorkflowTaskPlace, WorkflowViewTask,
};
use kangentic_ui_board::activity::activity_reason_text::format_activity_reason_text;
use kangentic_ui_board::board_page::use_board_page;
use kangentic_ui_board::card::task_card_view::use_task_card_view_model;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::asking::use_life;
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::fields::field::FIELD_CONTROL_CLASS;
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_common::marks::swimlane_icons::{ColumnGlyph, ColumnIcon};
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{
    PopoverOptions, PopoverVertical, use_popover_position,
};
use kangentic_ui_common::page::{self, WebEvent, use_element_ref};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    CHECK, CIRCLE_CHECK_BIG, LAYERS, PLUS, SQUARE_KANBAN, SQUARE_TERMINAL, WORKFLOW, X,
};
use kangentic_ui_settings_panel::settings::settings_card::InfoTip;
use kangentic_ui_settings_panel::settings::shared::ToggleSwitch;
use kangentic_ui_stores::workflows::{BlockerCard, summary_of};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_utils_text::look::tooltip::tip_label;
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

use crate::app::use_workflows_app;
use crate::canvas::workflow_graph::{
    add_blocker_refusal, blocker_candidates, find_task, other_board_done_color, remove_refusal,
    run_order, step_refusal, toggled_route, unlink_refusal, workflow_color,
};
use crate::progress::plan_step_wait::{PlanStepWait, plan_step_wait, step_plan, wait_marker};
use crate::progress::workflow_state_chip::WorkflowStateChip;
use crate::progress::workflow_track::is_at_to_do;

pub const INSPECTOR_WIDTH: u32 = 380;

// A `background` with a `var()` is never written inside a `style` text: the screen library clears it when that text
// changes.
const DONE_COLOR: &str = "var(--color-active)";
const RAIL_DONE: &str = "color-mix(in srgb, var(--color-active) 55%, transparent)";
const RAIL_AHEAD: &str = "var(--color-edge)";
const NO_COLOR: &str = "var(--color-fg-faint)";
const ROUTE_CELL_CLASS: &str = "flex w-11 shrink-0 justify-center";

fn tint(color: &str, percent: u32) -> String {
    format!("color-mix(in srgb, {color} {percent}%, transparent)")
}

fn when_held(held: bool, refusal: impl FnOnce() -> Option<String>) -> Option<String> {
    if held {
        Some(refusals::agent_working().show())
    } else {
        refusal()
    }
}

#[component]
fn TaskActivityMark(
    task: Task,
    size: f64,
    /// So a new drawing of the panel says anew how long the agent waits, as in the original.
    drawn_at: f64,
) -> Element {
    let view = use_task_card_view_model(&task);
    let page = use_board_page();
    let mark = view.title_mark.mark;
    let (label, class) = if view.title_mark.is_thinking {
        (
            t!("Active", context: "task activity"),
            "inline-flex shrink-0 text-active",
        )
    } else if view.title_mark.is_idle {
        let waits = view
            .activity_reason
            .as_ref()
            .filter(|_| mark.as_str() != "agent-idle");
        let label = waits.map_or_else(
            || t!("Idle", context: "task activity"),
            |reason| {
                let mut time = page.others.local_time();
                time.now = time.now.max(drawn_at);
                format_activity_reason_text(reason, &time)
            },
        );
        (label, "inline-flex shrink-0 text-attention")
    } else {
        return VNode::empty();
    };
    rsx! {
        MarkWithTip { label, class, mark: rsx! {
            ActivityMark { mark, size }
        } }
    }
}

#[component]
fn MarkWithTip(label: String, class: &'static str, mark: Element) -> Element {
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class,
                    role: "img",
                    "aria-label": label.clone(),
                    ..tip,
                    {mark.clone()}
                }
            },
        }
    }
}

#[component]
fn SectionHeading(children: Element, count: usize) -> Element {
    rsx! {
        div { class: "flex items-center gap-2 mb-2.5 text-[11px] font-semibold uppercase tracking-[0.06em] text-fg-faint",
            {children}
            CountBadge {
                count,
                variant: CountBadgeVariant::Tinted,
                size: CountBadgeSize::Pill,
                class: "tracking-normal",
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NodeKind {
    Done,
    Current,
    Ahead,
    End,
}

#[component]
fn RailNode(kind: Option<NodeKind>, color: String) -> Element {
    match kind {
        Some(NodeKind::Done) => rsx! {
            span {
                class: "inline-flex items-center justify-center w-4 h-4 rounded-full text-surface",
                style: "background: {DONE_COLOR};",
                Icon { icon: CHECK, size: 10.0, stroke_width: 3.5 }
            }
        },
        Some(NodeKind::Current) => {
            let halo = tint(&color, 22);
            rsx! {
                span {
                    class: "inline-flex items-center justify-center w-4 h-4 rounded-full bg-surface-raised",
                    style: "box-shadow: inset 0 0 0 2px {color}, 0 0 0 3px {halo};",
                    span { class: "w-1.5 h-1.5 rounded-full", background: "{color}" }
                }
            }
        }
        Some(NodeKind::Ahead) => rsx! {
            span {
                class: "w-2.5 h-2.5 rounded-full bg-surface-raised",
                style: "box-shadow: inset 0 0 0 2px var(--color-edge-input);",
            }
        },
        Some(NodeKind::End) => rsx! {
            span {
                class: "w-3 h-3 rounded-full bg-surface-raised",
                style: "box-shadow: inset 0 0 0 2px {color};",
            }
        },
        None => VNode::empty(),
    }
}

/// One row's part of the line down the route. `above` and `below` are the colors of its halves, where it has them.
#[component]
fn Rail(
    above: Option<&'static str>,
    below: Option<&'static str>,
    kind: Option<NodeKind>,
    color: String,
) -> Element {
    rsx! {
        span { class: "relative self-stretch w-4 shrink-0 flex items-center justify-center",
            if let Some(above) = above {
                span {
                    class: "absolute left-[7px] top-0 h-1/2 w-0.5",
                    background: "{above}",
                }
            }
            if let Some(below) = below {
                span {
                    class: "absolute left-[7px] top-1/2 bottom-0 w-0.5",
                    background: "{below}",
                }
            }
            span { class: "relative inline-flex",
                RailNode { kind, color }
            }
        }
    }
}

/// The first or the last column of a board, which is on every route.
#[component]
fn EndRow(
    is_todo: bool,
    current: bool,
    color: String,
    icon: Option<String>,
    name: String,
) -> Element {
    let kind = match (current, is_todo) {
        (true, _) => NodeKind::Current,
        (false, true) => NodeKind::Done,
        (false, false) => NodeKind::End,
    };
    let passed = if current { RAIL_DONE } else { RAIL_AHEAD };
    let left = if current { RAIL_AHEAD } else { RAIL_DONE };
    let (above, below) = if is_todo {
        (None, Some(left))
    } else {
        (Some(passed), None)
    };
    let state = match (current, is_todo) {
        (true, _) => "current",
        (false, true) => "done",
        (false, false) => "ahead",
    };
    let role = if is_todo {
        SwimlaneRole::Todo
    } else {
        SwimlaneRole::Done
    };
    let background = current.then(|| tint(&color, 10));
    let disabled_reason = if is_todo {
        t!("Every route starts in {name}", name = name.as_str())
    } else {
        t!("Every route ends in {name}", name = name.as_str())
    };
    rsx! {
        div {
            class: "flex items-center gap-2.5 w-full h-[34px] px-2 rounded-md text-[13px]",
            background,
            "data-testid": if is_todo { "workflow-route-todo" } else { "workflow-route-done" },
            "data-step-state": state,
            Rail {
                above,
                below,
                kind,
                color: color.clone(),
            }
            ColumnGlyph {
                column: ColumnIcon {
                    icon,
                    role: Some(role.into()),
                },
                size: 14.0,
                color,
            }
            TruncatedName { name: name.clone(), class: "flex-1 min-w-0 truncate text-fg-secondary" }
            span { class: "flex items-center gap-6",
                span { class: ROUTE_CELL_CLASS,
                    ToggleSwitch {
                        checked: true,
                        onchange: |_| {},
                        disabled: true,
                        disabled_reason,
                        aria_label: name,
                    }
                }
                span { class: ROUTE_CELL_CLASS, "aria-hidden": "true" }
            }
        }
    }
}

/// A name that is cut where there is no room, with all of it in the tip.
#[component]
fn TruncatedName(name: String, class: &'static str) -> Element {
    rsx! {
        Tooltip {
            label: name.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                span { class, ..tip, {name.clone()} }
            },
        }
    }
}

#[component]
fn RouteColumnsHeader() -> Element {
    let run = t!("Run", context: "workflow route column");
    let wait = t!("Wait", context: "workflow route column");
    rsx! {
        div {
            class: "flex items-center justify-between gap-2 h-6 px-2 text-xs text-fg-muted",
            "data-testid": "workflow-route-columns",
            span {
                class: "text-[11px] font-semibold uppercase tracking-[0.06em] text-fg-faint",
                "data-testid": "workflow-route-heading",
                {t!("Route", context: "workflow section")}
            }
            span { class: "flex items-center gap-6",
                span { class: "flex w-11 shrink-0 justify-center items-center gap-1",
                    {run.clone()}
                    InfoTip { label: run, text: t!("Off skips this column.") }
                }
                span { class: "flex w-11 shrink-0 justify-center items-center gap-1",
                    {wait.clone()}
                    InfoTip {
                        label: wait,
                        text: t!("When its agent is done, the card waits for you."),
                    }
                }
            }
        }
    }
}

/// Whether the card waits for the user in this column.
#[component]
fn WaitCheckbox(
    step: WorkflowRouteStep,
    refusal: Option<String>,
    plan_wait: Option<PlanStepWait>,
    can_set_plan_approval: bool,
    ontoggle: Callback<WorkflowRouteStep>,
) -> Element {
    let reason = match &plan_wait {
        Some(plan_wait) => plan_wait.reason.clone(),
        None if step.wait == Some(WorkflowStepWaitValue::Board) => {
            Some(refusals::board_wait(&step.name).show())
        }
        None if step.state == WorkflowRouteStepState::Skipped => {
            Some(refusals::wait_skipped(&step.name).show())
        }
        None => refusal,
    };
    let disabled = reason.is_some() || (plan_wait.is_some() && !can_set_plan_approval);
    let checked = plan_wait
        .as_ref()
        .map_or(step.wait.is_some(), |plan_wait| plan_wait.checked);
    let tip = plan_wait
        .as_ref()
        .and_then(|plan_wait| plan_wait.tip.clone());
    let marker = wait_marker(&step, plan_wait.as_ref()).as_str();
    let is_plan_step = plan_wait.is_some();
    let label = t!("Wait in {columnName}", columnName = step.name.as_str());
    rsx! {
        Tooltip {
            label: reason.or(tip).unwrap_or_default(),
            draw: move |tip: Vec<Attribute>| {
                let toggled = step.clone();
                rsx! {
                    span {
                        class: "flex w-11 shrink-0 justify-center items-center h-5",
                        onclick: |event| event.stop_propagation(),
                        ..tip,
                        input {
                            r#type: "checkbox",
                            checked,
                            disabled,
                            onchange: move |event: FormEvent| {
                                // Until the step itself changes, the box shows what it did, as React has it.
                                let field = event.web().and_then(|event| event.target());
                                if let Some(field) = field.and_then(|field| field.dyn_into::<HtmlInputElement>().ok()) {
                                    field.set_checked(checked);
                                }
                                ontoggle.call(toggled.clone());
                            },
                            "aria-label": label.clone(),
                            class: if disabled { "accent-accent opacity-60 cursor-not-allowed pointer-events-none" } else { "accent-accent cursor-pointer" },
                            "data-testid": "workflow-route-wait-{step.swimlane_id}",
                            "data-wait": marker,
                            "data-plan-step": if is_plan_step { "true" },
                        }
                    }
                }
            },
        }
    }
}

/// The date a task finished a step, and how long ago that was.
fn finished_texts(step: &WorkflowRouteStep, time: &LocalTime) -> Option<(String, String)> {
    let finished_at = step.finished_at.as_ref().filter(|finished_at| {
        step.state == WorkflowRouteStepState::Done && !finished_at.is_empty()
    })?;
    Some((
        time.format_date_time(finished_at),
        time.format_relative_time(finished_at),
    ))
}

/// One column of the route between the ends.
#[component]
fn RouteRow(
    step: WorkflowRouteStep,
    /// From [`finished_texts`].
    finished: Option<(String, String)>,
    above: Option<&'static str>,
    below: Option<&'static str>,
    refusal: Option<String>,
    plan_wait: Option<PlanStepWait>,
    can_set_plan_approval: bool,
    ontoggle: Callback<WorkflowRouteStep>,
    ontogglewait: Callback<WorkflowRouteStep>,
) -> Element {
    let on = step.state != WorkflowRouteStepState::Skipped;
    let interactive = refusal.is_none();
    let toggle_label = if on {
        t!("Skip {stepName}", stepName = step.name.as_str())
    } else {
        t!("Include {stepName}", stepName = step.name.as_str())
    };
    let color = step.color.clone().unwrap_or_else(|| NO_COLOR.to_owned());
    let kind = match step.state {
        WorkflowRouteStepState::Skipped => None,
        WorkflowRouteStepState::Done => Some(NodeKind::Done),
        WorkflowRouteStepState::Current => Some(NodeKind::Current),
        WorkflowRouteStepState::Ahead => Some(NodeKind::Ahead),
    };
    let is_current = step.state == WorkflowRouteStepState::Current;
    let background = is_current.then(|| tint(&color, 10));
    let name_class = if on {
        "flex-1 min-w-0 truncate text-fg-secondary"
    } else {
        "flex-1 min-w-0 truncate text-fg-faint line-through decoration-fg-faint decoration-[1.5px]"
    };
    let glyph_color = if on {
        color.clone()
    } else {
        "var(--color-fg-disabled)".to_owned()
    };
    rsx! {
        div {
            onclick: {
                let step = step.clone();
                move |_| {
                    if interactive {
                        ontoggle.call(step.clone());
                    }
                }
            },
            class: if interactive { "flex items-center gap-2.5 w-full h-[34px] px-2 rounded-md text-[13px] text-left select-none cursor-pointer hover:bg-surface-hover/40" } else { "flex items-center gap-2.5 w-full h-[34px] px-2 rounded-md text-[13px] text-left select-none " },
            background,
            "data-testid": "workflow-route-row",
            "data-step-state": step.state.as_str(),
            Rail {
                above,
                below,
                kind,
                color,
            }
            ColumnGlyph {
                column: ColumnIcon {
                    icon: step.icon.clone(),
                    role: None,
                },
                size: 14.0,
                color: glyph_color,
            }
            TruncatedName {
                name: step.name.clone(),
                class: name_class,
            }
            if let Some((date, ago)) = finished {
                Tooltip {
                    label: date,
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span {
                            class: "shrink-0 text-xs text-fg-faint whitespace-nowrap",
                            ..tip,
                            {ago.clone()}
                        }
                    },
                }
            }
            span { class: "flex items-center gap-6",
                span {
                    class: ROUTE_CELL_CLASS,
                    onclick: |event| event.stop_propagation(),
                    ToggleSwitch {
                        checked: on,
                        onchange: {
                            let step = step.clone();
                            move |_| ontoggle.call(step.clone())
                        },
                        disabled: !interactive,
                        tip: toggle_label.clone(),
                        disabled_reason: refusal.clone(),
                        aria_label: toggle_label,
                        test_id: "workflow-route-switch-{step.swimlane_id}",
                    }
                }
                WaitCheckbox {
                    step: step.clone(),
                    refusal,
                    plan_wait,
                    can_set_plan_approval,
                    ontoggle: ontogglewait,
                }
            }
        }
    }
}

#[component]
fn RouteRows(
    task: WorkflowViewTask,
    held: bool,
    can_set_plan_approval: bool,
    ontoggle: Callback<WorkflowRouteStep>,
    ontogglewait: Callback<WorkflowRouteStep>,
    done_column_color: String,
    ends: Option<WorkflowBoardEnds>,
    drawn_at: f64,
) -> Element {
    let page = use_board_page();
    let time = LocalTime {
        now: drawn_at,
        ..page.others.local_time()
    };
    let steps = &task.steps;
    let first_on = steps
        .iter()
        .position(|step| step.state != WorkflowRouteStepState::Skipped);
    let reached = if task.place == WorkflowTaskPlace::Done {
        steps.len().checked_sub(1)
    } else {
        steps
            .iter()
            .position(|step| step.state == WorkflowRouteStepState::Current)
    };
    let (todo, done) = ends.map_or((None, None), |ends| (ends.todo, ends.done));
    let has_todo = todo.is_some();
    let rail_from = if has_todo { Some(0) } else { first_on };
    let keys = unique_keys(steps.iter().map(|step| step.swimlane_id.as_str()));
    let rows = steps
        .iter()
        .enumerate()
        .zip(keys)
        .map(|((index, step), key)| {
            let has_above = rail_from.is_some_and(|from| index > from || (has_todo && index == 0));
            let has_below = rail_from.is_some_and(|from| index >= from);
            let color_until = |passed: bool| if passed { RAIL_DONE } else { RAIL_AHEAD };
            let above =
                has_above.then(|| color_until(reached.is_some_and(|reached| index <= reached)));
            let below =
                has_below.then(|| color_until(reached.is_some_and(|reached| index < reached)));
            rsx! {
                RouteRow {
                    key: "{key}",
                    step: step.clone(),
                    finished: finished_texts(step, &time),
                    above,
                    below,
                    refusal: when_held(held, || step_refusal(&task, index)),
                    plan_wait: step_plan(step).map(|_| plan_step_wait(&task, step, held)),
                    can_set_plan_approval,
                    ontoggle,
                    ontogglewait,
                }
            }
        });
    let (done_icon, done_name) = done.map_or((None, None), |done| (done.icon, Some(done.name)));
    rsx! {
        div { class: "-mx-2",
            RouteColumnsHeader {}
            if let Some(todo) = todo {
                EndRow {
                    is_todo: true,
                    current: is_at_to_do(task.place),
                    color: todo.color.unwrap_or_else(|| NO_COLOR.to_owned()),
                    icon: todo.icon,
                    name: todo.name,
                }
            }
            {rows}
            EndRow {
                is_todo: false,
                current: task.place == WorkflowTaskPlace::Done,
                color: done_column_color,
                icon: done_icon,
                name: done_name.unwrap_or_else(|| t!("Done", context: "column role")),
            }
        }
    }
}

/// The column a task stands in.
#[derive(Debug, Clone, PartialEq)]
struct ColumnNow {
    name: String,
    color: Option<String>,
    icon: Option<String>,
}

#[component]
fn ColumnLabel(column: Option<ColumnNow>, project_name: Option<String>) -> Element {
    let project_name = project_name.filter(|name| !name.is_empty());
    let prefix = project_name.map_or_else(String::new, |name| format!("{name} / "));
    rsx! {
        span { class: "inline-flex items-center gap-1 text-xs text-fg-muted",
            if let Some(column) = column {
                ColumnGlyph {
                    column: ColumnIcon {
                        icon: column.icon,
                        role: None,
                    },
                    size: 11.0,
                    color: column.color,
                }
                {prefix}
                {column.name}
            } else {
                Icon {
                    icon: LAYERS,
                    size: 11.0,
                    stroke_width: 1.75,
                    class: "text-fg-faint",
                }
                {prefix}
                {t!("To Do", context: "column role")}
            }
        }
    }
}

fn column_of(task: &WorkflowViewTask) -> Option<ColumnNow> {
    if task.place != WorkflowTaskPlace::Working {
        return None;
    }
    let mut steps = task.steps.iter();
    let step = steps.find(|step| step.state == WorkflowRouteStepState::Current)?;
    Some(ColumnNow {
        name: step.name.clone(),
        color: step.color.clone(),
        icon: step.icon.clone(),
    })
}

/// The number of a task, for one that has any but 0.
fn shown_number(display_id: Option<Number>) -> Option<Number> {
    display_id.filter(|number| *number != Number::from(0))
}

#[component]
fn LinkRow(
    linked: WorkflowViewTask,
    project_name: Option<String>,
    remove_refusal: Option<String>,
    onselect: EventHandler<()>,
    onremove: EventHandler<()>,
) -> Element {
    let remove_label = t!("Remove link");
    let is_done = linked.place == WorkflowTaskPlace::Done;
    let number = shown_number(linked.display_id).map(|number| {
        rsx! {
            span {
                class: "shrink-0 font-mono text-xs text-fg-muted",
                "data-testid": "workflow-link-number",
                "#"
                "{number}"
            }
        }
    });
    let is_refused = remove_refusal.is_some();
    let tip = tip_label(is_refused, remove_refusal.as_deref(), Some(&remove_label)).to_owned();
    rsx! {
        div {
            class: "flex items-stretch min-h-9 border border-edge/60 rounded-md bg-surface/35 overflow-hidden",
            "data-testid": "workflow-link-row",
            "data-task-key": linked.key.clone(),
            button {
                r#type: "button",
                onclick: move |_| onselect.call(()),
                class: "flex-1 min-w-0 flex flex-col justify-center gap-0.5 px-2.5 py-1.5 text-left hover:bg-surface-hover/30 transition-colors",
                if is_done {
                    span { class: "flex items-center gap-2 min-w-0",
                        Icon {
                            icon: CIRCLE_CHECK_BIG,
                            size: 14.0,
                            stroke_width: 1.75,
                            class: "shrink-0",
                            style: "color: {DONE_COLOR};",
                        }
                        span {
                            class: "flex-1 min-w-0 truncate text-[13px] font-medium text-fg",
                            "data-testid": "workflow-link-title",
                            {linked.title.clone()}
                        }
                        {number}
                    }
                } else {
                    span { class: "flex items-baseline gap-2 min-w-0",
                        span {
                            class: "flex-1 min-w-0 truncate text-[13px] font-medium text-fg",
                            "data-testid": "workflow-link-title",
                            {linked.title.clone()}
                        }
                        {number}
                    }
                    ColumnLabel { column: column_of(&linked), project_name }
                }
            }
            Tooltip {
                label: tip,
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| onremove.call(()),
                        disabled: is_refused,
                        "aria-label": remove_label.clone(),
                        class: "w-9 shrink-0 flex items-center justify-center border-l border-edge/60 text-fg-muted enabled:hover:text-fg enabled:hover:bg-surface-hover/40 disabled:opacity-40 disabled:cursor-not-allowed transition-colors",
                        "data-testid": "workflow-unlink",
                        ..tip,
                        Icon { icon: X, size: 14.0 }
                    }
                },
            }
        }
    }
}

/// Whether a task is one the user looks for, by a part of its title or by the start of its number.
#[must_use]
pub fn matches_find(query: &str, title: &str, display_id: Option<Number>) -> bool {
    let wanted = js::trim(query).to_lowercase();
    if wanted.is_empty() || title.to_lowercase().contains(&wanted) {
        return true;
    }
    let number = wanted.strip_prefix('#').unwrap_or(&wanted);
    display_id
        .is_some_and(|display_id| !number.is_empty() && display_id.to_string().starts_with(number))
}

const ADD_BLOCKER_ROW_CLASS: &str =
    "flex flex-col gap-0.5 w-full px-2.5 py-1.5 rounded text-left hover:bg-surface-hover/60";

#[component]
fn AddBlocker(
    detail: Shared<WorkflowDetail>,
    task: WorkflowViewTask,
    refusal: Option<String>,
    onadd: EventHandler<String>,
) -> Element {
    let app = use_workflows_app();
    let mut open = use_signal(|| false);
    let mut query = use_signal(String::new);
    let mut board_tasks = use_signal(|| None::<Rc<Vec<WorkflowJoinCandidate>>>);
    let is_open = open();
    let (trigger, menu, search) = (use_element_ref(), use_element_ref(), use_element_ref());
    let options = PopoverOptions {
        match_trigger_width: true,
        ..PopoverOptions::FIXED
    };
    let placement = use_popover_position(&trigger, &menu, is_open, options);
    page::use_outside_press(is_open, [&trigger, &menu], move || open.set(false));
    page::use_escape(is_open, move |event| {
        event.stop_propagation();
        open.set(false);
    });
    let workflows = app.board.workflows.clone();
    let life = use_life();
    let asked = (
        is_open,
        detail.home_project_id.clone(),
        detail.workflow.id.clone(),
        task.project_id.clone(),
    );
    // An answer counts only for the last question.
    let mut question = use_signal(|| 0_u32);
    use_effect_on(asked, {
        let workflows = workflows.clone();
        move |(is_open, home, workflow_id, board_project_id)| {
            let number = *question.peek() + 1;
            question.set(number);
            if !*is_open {
                return;
            }
            let found = workflows.list_join_candidates(home, workflow_id, board_project_id);
            let life = life.clone();
            Screens::here().spawn(async move {
                let found = found.await;
                if !life.is_over() && *question.peek() == number {
                    board_tasks.set(Some(Rc::new(found)));
                }
            });
        }
    });
    let wanted = query();
    let members = if is_open {
        blocker_candidates(&detail, &task.key)
    } else {
        Vec::new()
    };
    let members: Vec<WorkflowViewTask> = members
        .into_iter()
        .filter(|member| matches_find(&wanted, &member.title, member.display_id))
        .cloned()
        .collect();
    let has_board_tasks = board_tasks.read().is_some();
    let from_board: Vec<WorkflowJoinCandidate> =
        board_tasks.read().as_ref().map_or_else(Vec::new, |found| {
            let shown = found.iter();
            let shown =
                shown.filter(|card| matches_find(&wanted, &card.title, Some(card.display_id)));
            shown.cloned().collect()
        });
    let is_refused = refusal.is_some();
    let make_wait = t!("Make this task wait for another");
    let tip = tip_label(is_refused, refusal.as_deref(), Some(&make_wait)).to_owned();
    let has_both = !members.is_empty() && !from_board.is_empty();
    let has_none = has_board_tasks && members.is_empty() && from_board.is_empty();
    let member_keys = unique_keys(members.iter().map(|member| member.key.as_str()));
    let card_keys = unique_keys(from_board.iter().map(|card| card.task_id.as_str()));
    let board_name = project_name_of(&detail, &task.project_id);
    let find = t!("Find a task");
    let origin = match placement.vertical {
        PopoverVertical::Above => "bottom center",
        PopoverVertical::Below => "top center",
    };
    rsx! {
        Tooltip {
            label: tip,
            enabled: !is_open,
            draw: move |tip: Vec<Attribute>| {
                let trigger = trigger.clone();
                rsx! {
                    button {
                        onmounted: move |event| trigger.keep(&event),
                        r#type: "button",
                        onclick: move |_| {
                            if !open() {
                                query.set(String::new());
                                board_tasks.set(None);
                            }
                            open.toggle();
                        },
                        disabled: is_refused,
                        class: "flex items-center justify-center gap-1.5 w-full h-[30px] mt-2 rounded border border-dashed border-edge text-xs text-fg-faint enabled:hover:text-fg-muted enabled:hover:border-edge-input disabled:opacity-45 disabled:cursor-not-allowed transition-colors",
                        "data-testid": "workflow-add-blocker",
                        ..tip,
                        Icon { icon: PLUS, size: 13.0 }
                        {t!("Add blocker")}
                    }
                }
            },
        }
        OverlayPopover {
            open: is_open,
            popover: menu,
            portal: true,
            transform_origin: origin,
            class: "fixed z-[2147483646] max-h-[min(18rem,var(--popover-available-height,18rem))] overflow-y-auto bg-surface-raised border border-edge-input rounded-md shadow-xl p-1",
            "data-testid": "workflow-add-blocker-menu",
            div { class: "sticky top-0 z-10 bg-surface-raised p-1 pb-1.5",
                input {
                    onmounted: move |event| {
                        search.keep(&event);
                        if let Some(field) = search.get() {
                            page::focus(&field);
                        }
                    },
                    r#type: "text",
                    value: "{query}",
                    oninput: move |event| query.set(event.value()),
                    placeholder: find.clone(),
                    "aria-label": find,
                    class: FIELD_CONTROL_CLASS,
                    "data-testid": "workflow-add-blocker-find",
                }
            }
            for (member , key) in members.into_iter().zip(member_keys) {
                button {
                    key: "{key}",
                    r#type: "button",
                    onclick: {
                        let key = member.key.clone();
                        move |_| {
                            open.set(false);
                            onadd.call(key.clone());
                        }
                    },
                    class: ADD_BLOCKER_ROW_CLASS,
                    "data-testid": "workflow-add-blocker-option",
                    "data-task-key": member.key.clone(),
                    span { class: "flex items-baseline gap-2 min-w-0",
                        span { class: "flex-1 min-w-0 truncate text-[13px] text-fg",
                            {member.title.clone()}
                        }
                        if let Some(number) = shown_number(member.display_id) {
                            span { class: "shrink-0 text-xs text-fg-muted",
                                "#"
                                "{number}"
                            }
                        }
                    }
                    ColumnLabel {
                        column: column_of(&member),
                        project_name: project_name_of(&detail, &member.project_id),
                    }
                }
            }
            if has_both {
                div {
                    role: "separator",
                    class: "my-1 mx-1.5 border-t border-edge/60",
                    "data-testid": "workflow-add-blocker-divider",
                }
            }
            for (card , key) in from_board.into_iter().zip(card_keys) {
                button {
                    key: "{key}",
                    r#type: "button",
                    onclick: {
                        let (workflows, detail) = (workflows.clone(), detail.clone());
                        let blocked = task.key.clone();
                        let blocker = BlockerCard {
                            project_id: card.project_id.clone(),
                            task_id: card.task_id.clone(),
                        };
                        move |_| {
                            open.set(false);
                            let (home, workflow) = (&detail.home_project_id, &detail.workflow.id);
                            drop(workflows.add_card_blocker_in(home, workflow, &blocked, &blocker));
                        }
                    },
                    class: ADD_BLOCKER_ROW_CLASS,
                    "data-testid": "workflow-add-blocker-board-task",
                    "data-task-id": card.task_id.clone(),
                    span { class: "flex items-baseline gap-2 min-w-0",
                        span { class: "flex-1 min-w-0 truncate text-[13px] text-fg", {card.title.clone()} }
                        span { class: "shrink-0 text-xs text-fg-muted",
                            "#"
                            "{card.display_id}"
                        }
                    }
                    ColumnLabel {
                        column: (card.place == WorkflowJoinCandidatePlace::Working)
                            .then_some(ColumnNow {
                                name: card.column.name,
                                color: card.column.color,
                                icon: card.column.icon,
                            }),
                        project_name: board_name.clone(),
                    }
                }
            }
            if has_none {
                div {
                    class: "px-2.5 py-1.5 text-[13px] text-fg-muted",
                    "data-testid": "workflow-add-blocker-empty",
                    if js::trim(&wanted).is_empty() {
                        {refusals::no_blocker_candidates().show()}
                    } else {
                        {t!("No task matches.")}
                    }
                }
            }
        }
    }
}

/// Whether the workflow has tasks on more than one board.
fn is_across_boards(detail: &WorkflowDetail) -> bool {
    detail
        .tasks
        .iter()
        .any(|task| task.project_id != detail.home_project_id)
}

/// The project of a task, for a workflow over more than one board.
fn project_name_of(detail: &WorkflowDetail, project_id: &str) -> Option<String> {
    let name = detail.project_names.get(project_id).cloned();
    name.filter(|_| is_across_boards(detail))
}

/// Where the inspector stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InspectorPlace {
    #[default]
    Canvas,
    /// In a task's own window, where "Open task" is "Open workflow".
    TaskDetail,
}

/// A link that the user makes or takes away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkChange {
    pub blocker_key: String,
    pub blocked_key: String,
    pub linked: bool,
}

/// What a person can do in the inspector.
#[derive(Clone, PartialEq)]
pub struct InspectorActions {
    pub onselecttask: Callback<String>,
    pub onopentask: Callback<String>,
    pub onrequestremove: Callback<String>,
    /// Hears the key of the task and its columns.
    pub onsetroute: Callback<(String, Vec<String>)>,
    pub onsetwait: Callback<(String, Vec<String>)>,
    pub onsetlink: Callback<LinkChange>,
    pub onrefuse: Callback<String>,
    pub onopenworkflow: Option<Callback<()>>,
    /// Without it, the Wait box of a plan step cannot change.
    pub onsettaskplanapproval: Option<Callback<(String, Option<PlanApproval>)>>,
}

#[component]
pub fn WorkflowInspector(
    detail: Shared<WorkflowDetail>,
    selected_task_key: Option<String>,
    /// The workflow agent works, so nothing can change.
    plan_held: bool,
    done_column_color: String,
    /// The tasks the search found. `None` is all of them.
    visible_keys: Option<Rc<HashSet<String>>>,
    #[props(default)] variant: InspectorPlace,
    actions: InspectorActions,
    /// When the component around it was drawn. The original draws the panel with it, so "5m ago" moves on then.
    drawn_at: f64,
) -> Element {
    let is_canvas = variant == InspectorPlace::Canvas;
    let selected = selected_task_key.filter(|key| !key.is_empty());
    let task = selected.and_then(|key| find_task(&detail, &key).cloned());
    rsx! {
        aside {
            class: if is_canvas { "shrink-0 border-l border-edge bg-surface-raised flex flex-col overflow-hidden" } else { "flex-1 min-h-0 bg-surface-raised flex flex-col overflow-hidden" },
            style: if is_canvas { format!("width: {INSPECTOR_WIDTH}px;") },
            "data-testid": "workflow-inspector",
            if let Some(task) = task {
                TaskPanel {
                    detail,
                    task,
                    plan_held,
                    done_column_color,
                    variant,
                    actions,
                    drawn_at,
                }
            } else {
                RunOrderPanel { detail, visible_keys, onselecttask: actions.onselecttask }
            }
        }
    }
}

#[component]
fn RunOrderRowMark(task: Task) -> Element {
    let view = use_task_card_view_model(&task);
    if !view.title_mark.is_idle {
        return VNode::empty();
    }
    let mark = view.title_mark.mark;
    rsx! {
        MarkWithTip {
            label: t!("Waiting for you"),
            class: "inline-flex shrink-0 text-attention",
            mark: rsx! {
                ActivityMark { mark, size: 14.0 }
            },
        }
    }
}

#[component]
fn RunOrderPanel(
    detail: Shared<WorkflowDetail>,
    visible_keys: Option<Rc<HashSet<String>>>,
    onselecttask: Callback<String>,
) -> Element {
    let is_shown = |task: &&WorkflowViewTask| {
        visible_keys
            .as_ref()
            .is_none_or(|keys| keys.contains(&task.key))
    };
    let groups: Vec<Vec<&WorkflowViewTask>> = run_order(&detail)
        .into_iter()
        .map(|group| group.into_iter().filter(is_shown).collect::<Vec<_>>())
        .filter(|group| !group.is_empty())
        .collect();
    let last = groups.len().saturating_sub(1);
    let is_empty = groups.is_empty();
    let rows = groups.into_iter().enumerate().map(|(index, group)| {
        let is_first = index == 0;
        let key = group.first().map(|task| task.key.clone()).unwrap_or_default();
        let ring = if is_first { "var(--color-accent)" } else { "var(--color-edge-input)" };
        rsx! {
            div { key: "{key}", class: "relative flex gap-2 pb-3",
                if index < last {
                    span {
                        class: "absolute left-[9px] top-5 -bottom-3 w-0.5 bg-edge",
                        "aria-hidden": "true",
                    }
                }
                div { class: "shrink-0 pt-[5px]",
                    span {
                        class: if is_first { "relative z-[1] inline-flex items-center justify-center w-5 h-5 rounded-full bg-surface-raised text-[11px] font-semibold text-accent-fg" } else { "relative z-[1] inline-flex items-center justify-center w-5 h-5 rounded-full bg-surface-raised text-[11px] font-semibold text-fg-muted" },
                        style: "box-shadow: inset 0 0 0 1.5px {ring};",
                        "{index + 1}"
                    }
                }
                div { class: "flex-1 min-w-0",
                    for task in group {
                        button {
                            key: "{task.key}",
                            r#type: "button",
                            onclick: {
                                let key = task.key.clone();
                                move |_| onselecttask.call(key.clone())
                            },
                            class: "flex items-center gap-2.5 w-full h-[30px] px-2 rounded-md text-left hover:bg-surface-hover/50 transition-colors",
                            "data-testid": "workflow-run-order-row",
                            "data-task-key": task.key.clone(),
                            TruncatedName {
                                name: task.title.clone(),
                                class: "flex-1 min-w-0 truncate text-[13px] text-fg-secondary",
                            }
                            if let Some(task) = task.task.clone() {
                                RunOrderRowMark { task }
                            }
                        }
                    }
                }
            }
        }
    });
    rsx! {
        div { class: "shrink-0 px-4 pt-3.5 pb-2.5 text-[11px] font-semibold uppercase tracking-[0.06em] text-fg-faint",
            {t!("Run order")}
        }
        div {
            class: "flex-1 min-h-0 overflow-y-auto px-4 pb-3",
            "data-testid": "workflow-run-order",
            if is_empty {
                div { class: "px-2 py-1.5 text-sm text-fg-faint",
                    if detail.tasks.is_empty() {
                        {t!("No tasks yet.")}
                    } else {
                        {t!("No task matches the search.")}
                    }
                }
            }
            {rows}
        }
    }
}

/// The name of the board that the route is on, over the title.
#[component]
fn BoardLine(board_name: String) -> Element {
    let label = if board_name.is_empty() {
        t!("Columns on its board")
    } else {
        t!(
            "Columns on the {boardName} board",
            boardName = board_name.as_str()
        )
    };
    rsx! {
        Tooltip {
            label,
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "flex items-center gap-1 min-w-0 text-xs text-fg-muted",
                    "data-testid": "workflow-route-board",
                    ..tip,
                    Icon { icon: SQUARE_KANBAN, size: 12.0, class: "shrink-0" }
                    span { class: "truncate", {board_name.clone()} }
                }
            },
        }
    }
}

/// The tasks at the other end of this task's links.
#[component]
fn LinkRows(
    detail: Shared<WorkflowDetail>,
    task_key: String,
    linked: Vec<WorkflowViewTask>,
    /// The linked tasks go before this one.
    are_blockers: bool,
    held: bool,
    onselecttask: Callback<String>,
    onsetlink: Callback<LinkChange>,
) -> Element {
    let keys = unique_keys(linked.iter().map(|linked| linked.key.as_str()));
    let rows = linked.into_iter().zip(keys).map(|(linked, key)| {
        let (blocker_key, blocked_key) = if are_blockers {
            (linked.key.clone(), task_key.clone())
        } else {
            (task_key.clone(), linked.key.clone())
        };
        let refusal = when_held(held, || unlink_refusal(&detail, &blocker_key, &blocked_key));
        let removed = LinkChange {
            blocker_key,
            blocked_key,
            linked: false,
        };
        let selected = linked.key.clone();
        rsx! {
            LinkRow {
                key: "{key}",
                project_name: project_name_of(&detail, &linked.project_id),
                linked,
                remove_refusal: refusal,
                onselect: move |()| onselecttask.call(selected.clone()),
                onremove: move |()| onsetlink.call(removed.clone()),
            }
        }
    });
    rsx! {
        div { class: "flex flex-col gap-1.5", {rows} }
    }
}

#[component]
fn TaskPanel(
    detail: Shared<WorkflowDetail>,
    task: WorkflowViewTask,
    plan_held: bool,
    done_column_color: String,
    variant: InspectorPlace,
    actions: InspectorActions,
    drawn_at: f64,
) -> Element {
    let app = use_workflows_app();
    let held = plan_held;
    let is_canvas = variant == InspectorPlace::Canvas;
    let linked = |key: &str| find_task(&detail, key).cloned();
    let blocked_by: Vec<_> = detail
        .links
        .iter()
        .filter(|link| link.blocked_key == task.key)
        .filter_map(|link| linked(&link.blocker_key))
        .collect();
    let blocking: Vec<_> = detail
        .links
        .iter()
        .filter(|link| link.blocker_key == task.key)
        .filter_map(|link| linked(&link.blocked_key))
        .collect();
    let add_refusal = when_held(held, || add_blocker_refusal(&task));
    let remove_reason = when_held(held, || remove_refusal(&task));
    let known_board_name = detail.project_names.get(&task.project_id).cloned();
    let board_name = known_board_name.clone().unwrap_or_default();
    let open_label = if !is_canvas {
        t!("Open workflow")
    } else if task.project_id != detail.home_project_id {
        let name = known_board_name
            .unwrap_or_else(|| t!("its board", context: "stand-in for a project name"));
        t!("Open on {otherBoardName}", otherBoardName = name)
    } else {
        t!("Open task")
    };
    let workflow = &detail.workflow;
    let open_refusal = if is_canvas {
        None
    } else if workflow.state == WorkflowState::Done {
        Some(t!(
            "{workflowTitle} is complete.",
            workflowTitle = workflow.title.as_str()
        ))
    } else if actions.onopenworkflow.is_some() {
        None
    } else {
        Some(t!("Open the main window to see the workflow."))
    };
    let workflow_id = workflow.id.clone();
    let listed_state = use_store(app.board.workflows.store(), move |state| {
        summary_of(&state.entries, Some(&workflow_id)).map(workflow_shown_state)
    });
    let shown_state = listed_state.unwrap_or_else(|| workflow.state.clone());

    let toggle_step = use_callback({
        let (steps, key, actions) = (task.steps.clone(), task.key.clone(), actions.clone());
        move |step: WorkflowRouteStep| match toggled_route(&steps, &step.swimlane_id) {
            Err(refusal) => actions.onrefuse.call(refusal),
            Ok(columns) => actions.onsetroute.call((key.clone(), columns)),
        }
    });
    let toggle_wait = use_callback({
        let (task, actions) = (task.clone(), actions.clone());
        move |step: WorkflowRouteStep| toggle_wait_of(&task, &step, &actions)
    });

    let has_board_line = is_across_boards(&detail);
    let board_line = has_board_line.then(|| {
        rsx! {
            BoardLine { board_name: board_name.clone() }
        }
    });
    let is_remove_refused = remove_reason.is_some();
    let take_out = t!("Take this task out of the workflow");
    let remove_tip =
        tip_label(is_remove_refused, remove_reason.as_deref(), Some(&take_out)).to_owned();
    let is_open_refused = open_refusal.is_some();
    let open_tip =
        tip_label(is_open_refused, open_refusal.as_deref(), Some(&open_label)).to_owned();
    let done_color = other_board_done_color(&detail, &task.project_id).unwrap_or(done_column_color);
    let ends = detail.board_ends.get(&task.project_id).cloned();
    let blocker_count = blocked_by.len();
    let blocking_count = blocking.len();
    let add_key = add_refusal.clone().unwrap_or_else(|| "live".to_owned());
    let (removed, opened, added) = (task.key.clone(), task.key.clone(), task.key.clone());
    let (onrequestremove, onsetlink) = (actions.onrequestremove, actions.onsetlink);
    let open = {
        let actions = actions.clone();
        use_callback(move |()| {
            if is_canvas {
                actions.onopentask.call(opened.clone());
            } else if let Some(onopenworkflow) = &actions.onopenworkflow {
                onopenworkflow.call(());
            }
        })
    };
    rsx! {
        if is_canvas {
            div {
                class: if has_board_line { "flex flex-col justify-center gap-0.5 shrink-0 px-4 border-b border-edge/60 py-2.5" } else { "flex flex-col justify-center gap-0.5 shrink-0 px-4 border-b border-edge/60 h-[54px]" },
                "data-testid": "workflow-inspector-title",
                {board_line}
                div { class: "flex items-center gap-2.5",
                    if let Some(task) = task.task.clone() {
                        TaskActivityMark { task, size: 16.0, drawn_at }
                    }
                    TruncatedName {
                        name: task.title.clone(),
                        class: "flex-1 min-w-0 truncate text-base font-semibold text-fg",
                    }
                    if let Some(number) = shown_number(task.display_id) {
                        span { class: "shrink-0 text-[13px] text-fg-muted tabular-nums",
                            "#"
                            "{number}"
                        }
                    }
                }
            }
        } else {
            div {
                class: if has_board_line { "flex flex-col justify-center gap-0.5 shrink-0 px-4 border-b border-edge/60 py-2" } else { "flex flex-col justify-center gap-0.5 shrink-0 px-4 border-b border-edge/60 h-11" },
                "data-testid": "workflow-panel-workflow",
                {board_line}
                div { class: "flex items-center gap-2",
                    Icon {
                        icon: WORKFLOW,
                        size: 16.0,
                        class: "shrink-0",
                        style: "color: {workflow_color(workflow.color_slot)};",
                    }
                    TruncatedName {
                        name: workflow.title.clone(),
                        class: "flex-1 min-w-0 truncate text-sm font-semibold text-fg",
                    }
                    if let Some(state) = shown_state.known() {
                        WorkflowStateChip { state }
                    }
                }
            }
        }
        div { class: "flex-1 min-h-0 overflow-y-auto",
            section {
                class: "px-4 pt-2 pb-3.5 border-b border-edge/60",
                "data-testid": "workflow-route-section",
                RouteRows {
                    task: task.clone(),
                    held,
                    can_set_plan_approval: actions.onsettaskplanapproval.is_some(),
                    ontoggle: toggle_step,
                    ontogglewait: toggle_wait,
                    done_column_color: done_color,
                    ends,
                    drawn_at,
                }
            }
            section { class: if blocking_count > 0 { "px-4 py-3.5 border-b border-edge/60" } else { "px-4 py-3.5 " },
                SectionHeading { count: blocker_count, {t!("Blocked by", context: "workflow section")} }
                LinkRows {
                    detail: detail.clone(),
                    task_key: task.key.clone(),
                    linked: blocked_by,
                    are_blockers: true,
                    held,
                    onselecttask: actions.onselecttask,
                    onsetlink,
                }
                // A new refusal starts it again, so its menu closes.
                for add_key in [add_key] {
                    AddBlocker {
                        key: "{add_key}",
                        detail: detail.clone(),
                        task: task.clone(),
                        refusal: add_refusal.clone(),
                        onadd: {
                            let blocked_key = added.clone();
                            move |blocker_key| {
                                onsetlink
                                    .call(LinkChange {
                                        blocker_key,
                                        blocked_key: blocked_key.clone(),
                                        linked: true,
                                    });
                            }
                        },
                    }
                }
            }
            if blocking_count > 0 {
                section { class: "px-4 py-3.5",
                    SectionHeading { count: blocking_count, {t!("Blocking", context: "workflow section")} }
                    LinkRows {
                        detail: detail.clone(),
                        task_key: task.key.clone(),
                        linked: blocking,
                        are_blockers: false,
                        held,
                        onselecttask: actions.onselecttask,
                        onsetlink,
                    }
                }
            }
        }
        div {
            class: "grid grid-cols-2 gap-2 shrink-0 px-4 py-3.5 whitespace-nowrap",
            "data-testid": "workflow-inspector-footer",
            Tooltip {
                label: remove_tip,
                draw: move |tip: Vec<Attribute>| {
                    let removed = removed.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| onrequestremove.call(removed.clone()),
                            disabled: is_remove_refused,
                            class: "inline-flex items-center justify-center gap-1.5 py-2 rounded border border-edge-input text-[13px] text-fg-secondary enabled:hover:bg-surface-hover/40 disabled:opacity-45 disabled:cursor-not-allowed transition-colors",
                            "data-testid": "workflow-remove-task",
                            ..tip,
                            Icon { icon: X, size: 14.0 }
                            {t!("Remove")}
                        }
                    }
                },
            }
            Tooltip {
                label: open_tip,
                describe: is_open_refused,
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| open.call(()),
                        disabled: is_open_refused,
                        class: "inline-flex items-center justify-center gap-1.5 min-w-0 py-2 rounded border border-accent/40 bg-accent/20 enabled:hover:bg-accent/30 text-accent-fg text-[13px] disabled:opacity-45 disabled:cursor-not-allowed transition-colors",
                        "data-testid": "workflow-open-task",
                        ..tip,
                        Icon {
                            icon: if is_canvas { SQUARE_TERMINAL } else { WORKFLOW },
                            size: 14.0,
                            class: "shrink-0",
                        }
                        span { class: "truncate", {open_label.clone()} }
                    }
                },
            }
        }
    }
}

/// A plan step's Wait box sets who approves the plan. Any other adds its column to those the card waits in.
fn toggle_wait_of(task: &WorkflowViewTask, step: &WorkflowRouteStep, actions: &InspectorActions) {
    if step_plan(step).is_some() {
        let Some(view) = &task.plan_approval else {
            return;
        };
        let next = if view.value == PlanApproval::Manual {
            PlanApproval::Automatic
        } else {
            PlanApproval::Manual
        };
        let stored = normalize_task_plan_approval(Some(next), &view.column_value);
        let is_same = view.set == stored.map(OrUnknown::from);
        if let Some(set) = &actions.onsettaskplanapproval
            && !is_same
        {
            set.call((task.key.clone(), stored));
        }
        return;
    }
    let asked = task.steps.iter().filter(|step| {
        step.wait == Some(WorkflowStepWaitValue::Asked) && step_plan(step).is_none()
    });
    let mut next: Vec<String> = asked.map(|step| step.swimlane_id.clone()).collect();
    if next.contains(&step.swimlane_id) {
        next.retain(|id| *id != step.swimlane_id);
    } else {
        next.push(step.swimlane_id.clone());
    }
    actions.onsetwait.call((task.key.clone(), next));
}
