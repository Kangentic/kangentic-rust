//! The bar above a workflow: the way back, its name and menu, what it does now, and the search for a task.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::workflows::refusals;
use kangentic_shared_domain::workflows::{
    ResumeTipSubject, resume_tip_subject, workflow_shown_state,
};
use kangentic_shared_types::{PopOutWorkflowsParams, WorkflowState, WorkflowSummary};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::marks::activity_mark::{ActivityMark, ActivityMarkName};
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{
    PopoverOptions, PopoverVertical, PreferRight, use_popover_position,
};
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, CIRCLE_PLAY, PENCIL, PLAY, SEARCH, TRASH_2, X};
use kangentic_ui_utils_text::look::tooltip::tip_label;

use crate::detail::workflow_breadcrumb::FirstCrumb;
use crate::detail::workflow_breadcrumb_view::WorkflowBreadcrumb;
use crate::list::workflows_page_header::WorkflowsPageHeader;
use crate::progress::use_workflow_live_state::use_workflow_live_state;
use crate::progress::workflow_progress_pill::WorkflowProgressPill;
use crate::progress::workflow_state_chip::WorkflowStateChip;
use crate::progress::workflow_strip::WorkflowGlyph;

const BUTTON: &str = "inline-flex items-center justify-center gap-1.5 h-8 shrink-0 rounded border px-3 text-[13px] whitespace-nowrap transition-colors disabled:opacity-45 disabled:cursor-not-allowed";
const PRIMARY: &str = "border-accent-emphasis bg-accent-emphasis text-accent-on enabled:hover:bg-accent enabled:hover:border-accent";
const MENU_ITEM: &str = "flex w-full items-center gap-2 px-3 py-1.5 text-left text-sm hover:bg-surface-hover focus:bg-surface-hover focus:outline-none";

#[component]
fn Rule(#[props(default)] spaced: bool) -> Element {
    rsx! {
        span {
            class: if spaced { "block h-5 w-px shrink-0 bg-edge mx-1.5" } else { "block h-5 w-px shrink-0 bg-edge" },
            "aria-hidden": "true",
            "data-testid": "workflow-header-divider",
        }
    }
}

#[component]
fn WorkflowNameMenu(
    summary: WorkflowSummary,
    onrename: EventHandler<()>,
    ondelete: EventHandler<()>,
) -> Element {
    let mut open = use_signal(|| false);
    let is_open = open();
    let (trigger, menu) = (use_element_ref(), use_element_ref());
    let options = PopoverOptions {
        prefer_right: PreferRight::No,
        ..PopoverOptions::FIXED
    };
    let placement = use_popover_position(&trigger, &menu, is_open, options);
    page::use_outside_press(is_open, [&trigger, &menu], move || open.set(false));
    page::use_escape(is_open, {
        let trigger = trigger.clone();
        move |event| {
            event.stop_propagation();
            open.set(false);
            if let Some(trigger) = trigger.get() {
                page::focus(&trigger);
            }
        }
    });
    let name = summary.workflow.title;
    let color_slot = summary.workflow.color_slot;
    let origin = match placement.vertical {
        PopoverVertical::Above => "bottom left",
        PopoverVertical::Below => "top left",
    };
    let edge = if is_open {
        "border-accent"
    } else {
        "border-edge-input hover:border-fg-faint/60"
    };
    rsx! {
        Tooltip {
            label: name.clone(),
            enabled: !is_open,
            draw: move |tip: Vec<Attribute>| {
                let trigger = trigger.clone();
                rsx! {
                    button {
                        onmounted: move |event| trigger.keep(&event),
                        r#type: "button",
                        onclick: move |_| open.toggle(),
                        "aria-haspopup": "menu",
                        "aria-expanded": "{is_open}",
                        "aria-current": "page",
                        "aria-label": t!("{name}, workflow actions", name = name.clone()),
                        class: "flex h-8 min-w-0 max-w-[320px] items-center gap-2 rounded border bg-surface-control px-2.5 text-sm text-fg transition-colors {edge}",
                        "data-testid": "workflow-name",
                        ..tip,
                        WorkflowGlyph { color_slot }
                        span {
                            class: "min-w-0 truncate font-medium",
                            "data-testid": "workflow-name-text",
                            "{name}"
                        }
                        Icon {
                            icon: CHEVRON_DOWN,
                            size: 14.0,
                            class: "shrink-0 text-fg-muted",
                            "aria-hidden": "true",
                        }
                    }
                }
            },
        }
        OverlayPopover {
            open: is_open,
            popover: menu,
            portal: true,
            transform_origin: origin,
            class: "fixed z-[2147483646] w-48 rounded-md border border-edge-input bg-surface-raised py-1 shadow-xl",
            "data-testid": "workflow-name-menu",
            div { role: "menu", "aria-label": t!("Workflow actions"),
                button {
                    r#type: "button",
                    role: "menuitem",
                    onclick: move |_| {
                        open.set(false);
                        onrename.call(());
                    },
                    class: "{MENU_ITEM} text-fg",
                    "data-testid": "workflow-rename",
                    Icon { icon: PENCIL, size: 13.0, class: "shrink-0 text-fg-muted" }
                    {t!("Rename")}
                }
                button {
                    r#type: "button",
                    role: "menuitem",
                    onclick: move |_| {
                        open.set(false);
                        ondelete.call(());
                    },
                    class: "{MENU_ITEM} text-danger",
                    "data-testid": "workflow-delete",
                    Icon { icon: TRASH_2, size: 13.0, class: "shrink-0" }
                    {t!("Delete workflow")}
                }
            }
        }
    }
}

/// A component of its own, so an agent that moves on draws the pill again and not the whole bar.
#[component]
fn HeaderProgressPill(summary: WorkflowSummary) -> Element {
    let live = use_workflow_live_state(&summary);
    rsx! {
        WorkflowProgressPill { counts: live.counts }
    }
}

/// Both words, one over the other, so the button keeps its width.
#[component]
fn PauseResumeLabel(is_running: bool) -> Element {
    let (running, resume) = if is_running {
        ("", "invisible")
    } else {
        ("invisible", "")
    };
    rsx! {
        span { class: "grid",
            span { class: "col-start-1 row-start-1 {running}",
                {t!("Running", context: "workflow state")}
            }
            span { class: "col-start-1 row-start-1 {resume}",
                {t!("Resume", context: "workflow action")}
            }
        }
    }
}

fn resume_tip(summary: &WorkflowSummary) -> String {
    match resume_tip_subject(summary) {
        Some(ResumeTipSubject::Idle {
            display_id,
            column_name,
        }) => t!(
            "#{displayId} paused while idle in {columnName}. Resume wakes it.",
            displayId = display_id.get(),
            columnName = column_name
        ),
        Some(ResumeTipSubject::User { display_id }) => {
            t!(
                "You paused #{displayId}. Resume starts it again.",
                displayId = display_id.get()
            )
        }
        // The original gives the number no name.
        Some(ResumeTipSubject::Several { count }) => t!(
            "{0, plural, one {# task is paused. Resume starts it again.} other {# tasks are paused. Resume starts them again.}}",
            0 = count
        ),
        None => String::new(),
    }
}

/// Start, Pause or Resume. It is one button whatever the state, so it keeps the keyboard when the state changes.
#[component]
fn LifecycleButton(
    state: WorkflowState,
    resume_tip: String,
    /// The agent of the workflow works on its plan.
    plan_held: bool,
    has_tasks: bool,
    onstart: EventHandler<()>,
    onpause: EventHandler<()>,
    onresume: EventHandler<()>,
) -> Element {
    let refusal = if state != WorkflowState::Draft {
        None
    } else if plan_held {
        Some(refusals::agent_working().show())
    } else if has_tasks {
        None
    } else {
        Some(t!("This workflow has no tasks yet."))
    };
    let is_off = refusal.is_some();
    let is_running = state == WorkflowState::Running;
    let label = match state {
        WorkflowState::Running => t!("Running. Pause workflow"),
        WorkflowState::Paused => resume_tip,
        _ => tip_label(is_off, refusal.as_deref(), None).to_owned(),
    };
    let name = is_running.then(|| label.clone());
    let (test_id, look) = match state {
        WorkflowState::Running => (
            "workflow-pause",
            "border-active/40 text-active hover:bg-active/10",
        ),
        WorkflowState::Paused => ("workflow-resume", PRIMARY),
        _ => ("workflow-start", PRIMARY),
    };
    rsx! {
        Tooltip {
            label,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| match state {
                        WorkflowState::Running => onpause.call(()),
                        WorkflowState::Paused => onresume.call(()),
                        _ => onstart.call(()),
                    },
                    disabled: is_off,
                    "aria-label": name.clone(),
                    class: "{BUTTON} {look}",
                    "data-testid": test_id,
                    ..tip,
                    if matches!(state, WorkflowState::Running | WorkflowState::Paused) {
                        span { class: "inline-flex w-4 shrink-0 justify-center",
                            if is_running {
                                ActivityMark { mark: ActivityMarkName::ControlPauseWorking, size: 16.0 }
                            } else {
                                Icon { icon: CIRCLE_PLAY, size: 14.0 }
                            }
                        }
                        PauseResumeLabel { is_running }
                    } else {
                        Icon { icon: PLAY, size: 12.0, class: "shrink-0" }
                        span { {t!("Start", context: "workflow action")} }
                    }
                }
            },
        }
    }
}

#[component]
pub fn WorkflowHeader(
    summary: Option<WorkflowSummary>,
    /// How many tasks the workflow has, or `None` while it is not read yet.
    task_count: Option<usize>,
    /// The agent of the workflow works on its plan.
    plan_held: bool,
    home_project_id: Option<String>,
    workflow_id: Option<String>,
    find_query: String,
    onfindchange: EventHandler<String>,
    first_crumb: Option<FirstCrumb>,
    onfirstcrumb: EventHandler<()>,
    onworkflows: EventHandler<()>,
    onrename: EventHandler<()>,
    onstart: EventHandler<()>,
    onpause: EventHandler<()>,
    onresume: EventHandler<()>,
    ondelete: EventHandler<()>,
) -> Element {
    let state = summary.as_ref().map(workflow_shown_state);
    let state = state.as_ref().and_then(|state| state.known());
    let resume_tip = summary.as_ref().map(resume_tip).unwrap_or_default();
    let find_label = t!("Find a task");
    let actions = rsx! {
        div { class: "relative w-52 shrink-0",
            Icon {
                icon: SEARCH,
                size: 13.0,
                class: "pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-fg-muted",
                "aria-hidden": "true",
            }
            input {
                value: "{find_query}",
                oninput: move |event| onfindchange.call(event.value()),
                placeholder: find_label.clone(),
                "aria-label": find_label,
                class: "h-8 w-full rounded border border-edge-input bg-surface-control pl-8 pr-7 text-sm text-fg placeholder:text-fg-muted outline-none focus:border-accent",
                "data-testid": "workflow-find",
            }
            if !find_query.is_empty() {
                button {
                    r#type: "button",
                    onclick: move |_| onfindchange.call(String::new()),
                    "aria-label": t!("Clear"),
                    class: "absolute right-1.5 top-1/2 -translate-y-1/2 rounded p-0.5 text-fg-muted hover:text-fg",
                    "data-testid": "workflow-find-clear",
                    Icon { icon: X, size: 12.0 }
                }
            }
        }
        Rule {}
    };
    let name = summary.clone().map(|summary| {
        rsx! {
            WorkflowNameMenu { summary, onrename, ondelete }
        }
    });
    rsx! {
        div { "data-testid": "workflow-header",
            WorkflowsPageHeader {
                params: PopOutWorkflowsParams {
                    home_project_id,
                    workflow_id,
                },
                actions,
                WorkflowBreadcrumb {
                    first_crumb,
                    on_first_crumb: onfirstcrumb,
                    on_workflows: onworkflows,
                    children: name,
                }
                if let Some(summary) = summary {
                    Rule { spaced: true }
                    if state == Some(WorkflowState::Done) {
                        WorkflowStateChip { state: WorkflowState::Done }
                    } else if let Some(state) = state {
                        LifecycleButton {
                            state,
                            resume_tip,
                            plan_held,
                            has_tasks: task_count.unwrap_or_default() > 0,
                            onstart,
                            onpause,
                            onresume,
                        }
                    }
                    HeaderProgressPill { summary }
                }
            }
        }
    }
}
