//! The panel with the agent that plans the workflow: its terminal, or why there is none.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::activity_engine::{is_active, requires_user_interaction};
use kangentic_shared_domain::workflows::{
    awaits_first_agent, workflow_agent_choice, workflow_agent_setup_gap,
};
use kangentic_shared_types::{ConfigPatch, Number, SessionStatus};
use kangentic_ui_board::activity::agent_wait::agent_activity_mark;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::asking::use_life;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_common::page::{ElementRef, use_element_ref};
use kangentic_ui_hooks::input::panel_drag::{
    PanelCursor, PanelDrag, press_point, start_panel_drag,
};
use kangentic_ui_hooks::reactive::{use_followed, use_store};
use kangentic_ui_hooks::terminal::use_deferred_terminal_init::{
    TerminalInitCallbacks, use_deferred_terminal_init,
};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    BOT, INFO, LOADER_CIRCLE, MESSAGE_SQUARE, PANEL_LEFT_CLOSE, PANEL_LEFT_OPEN, PLAY, SEARCH,
    SETTINGS, X,
};
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::workflows::summary_of;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::{
    Life, SESSIONS, Screens, use_effect_after_children, use_effect_on, use_shown,
};
use kangentic_ui_task_detail::task_detail_header::PauseButtonIcon;
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::ArrivalFocusSite;
use kangentic_ui_utils_text::look::tooltip::tip_label;
use serde_json::{Map, json};
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::app::use_workflows_app;
use crate::detail::open_workflow_agent_settings::open_workflow_agent_settings;
use crate::detail::workflow_inspector::INSPECTOR_WIDTH;
use crate::open::{MayFocus, TerminalFileDrop, TerminalOptions, TerminalRefit};

pub const WORKFLOW_AGENT_PANE_DEFAULT_WIDTH: f64 = 560.0;
const MIN_PANE_WIDTH: f64 = 360.0;
const MAX_PANE_WIDTH: f64 = 960.0;
/// The canvas never gets narrower. The pane lies over it before that.
pub const WORKFLOW_CANVAS_MIN_WIDTH: f64 = 400.0;
const COLLAPSED_WIDTH: f64 = 36.0;

const HEADER_BUTTON: &str = "flex-shrink-0 rounded p-1 text-fg-faint transition-colors hover:bg-surface-hover hover:text-fg-tertiary";
const BIG_BUTTON: &str = "flex items-center gap-2.5 rounded-lg border border-accent/40 bg-accent/20 px-6 py-3 text-base text-accent-fg transition-colors hover:bg-accent/30";

/// The sessions whose note about a new conversation was closed.
static DISMISSED_START_OVERS: GlobalSignal<HashSet<String>> = Signal::global(HashSet::new);

/// The width the pane is drawn with, for the one the settings hold.
#[must_use]
pub fn workflow_agent_pane_width(stored: Option<f64>) -> f64 {
    let stored = stored.filter(|stored| stored.is_finite());
    stored.map_or(WORKFLOW_AGENT_PANE_DEFAULT_WIDTH, |stored| {
        stored.clamp(MIN_PANE_WIDTH, MAX_PANE_WIDTH).round()
    })
}

/// How wide the view has to be for the pane to stand beside the canvas.
#[must_use]
pub fn workflow_agent_pane_docked_min(pane_width: f64) -> f64 {
    pane_width + f64::from(INSPECTOR_WIDTH) + WORKFLOW_CANVAS_MIN_WIDTH
}

/// The width the settings hold.
pub(crate) fn use_stored_width() -> Option<f64> {
    let app = use_workflows_app();
    use_store(app.board.configs.store(), |state| {
        let workflows = state.config.workflows.as_ref();
        workflows
            .and_then(|workflows| workflows.agent_pane_width.flatten())
            .map(Number::get)
    })
}

/// A drag of the pane's edge. It writes the width to the page itself, and the settings hear of it at the end.
#[derive(Clone)]
struct PaneResize {
    outer: ElementRef,
    pane: ElementRef,
    handle: ElementRef,
    floating: bool,
    start_width: f64,
    configs: Configs,
    drag_width: Signal<Option<f64>>,
    save_serial: Rc<Cell<u32>>,
    life: Life,
}

impl PaneResize {
    fn start(&self, press: &MouseEvent) {
        let (Some(outer), Some(pane)) = (self.outer.get(), self.pane.get()) else {
            return;
        };
        let handle = self.handle.get();
        let start_x = press_point(press).x;
        let row_width = outer
            .parent_element()
            .map_or(f64::INFINITY, |row| row.get_bounding_client_rect().width());
        let (floating, start_width) = (self.floating, self.start_width);
        let widest = if floating {
            MAX_PANE_WIDTH
        } else {
            row_width - f64::from(INSPECTOR_WIDTH) - WORKFLOW_CANVAS_MIN_WIDTH
        };
        let latest = Rc::new(Cell::new(start_width));
        let moved = latest.clone();
        let (this, screens) = (self.clone(), Screens::here());
        start_panel_drag(
            press,
            PanelDrag {
                cursor: Some(PanelCursor::Column),
                on_move: Box::new(move |at| {
                    let next = workflow_agent_pane_width(Some(start_width + at.x - start_x));
                    let width = widest.min(next).max(MIN_PANE_WIDTH);
                    moved.set(width);
                    // The names and the values are ones every page takes.
                    let style = format!("width: {width}px;");
                    let _ = pane.set_attribute("style", &style);
                    if !floating {
                        let _ = outer.set_attribute("style", &style);
                    }
                    if let Some(handle) = &handle {
                        let _ = handle.set_attribute("aria-valuenow", &width.to_string());
                    }
                }),
                on_release: Box::new(move || {
                    if latest.get() != start_width {
                        this.save(latest.get(), &screens);
                    }
                }),
            },
        );
    }

    fn save(self, width: f64, screens: &Screens) {
        let Self {
            configs,
            mut drag_width,
            save_serial,
            life,
            ..
        } = self;
        let serial = save_serial.get() + 1;
        save_serial.set(serial);
        if !life.is_over() {
            let _screens = screens.enter();
            drag_width.set(Some(width));
        }
        let workflows = json!({ "agentPaneWidth": Number::new(width) });
        let patch = Map::from_iter([("workflows".to_owned(), workflows)]);
        let saved = configs.update_config(ConfigPatch(patch));
        screens.spawn(async move {
            if let Err(error) = saved.await {
                tracing::warn!(error = error.message, "the pane width was not saved");
            }
            if save_serial.get() == serial && !life.is_over() {
                drag_width.set(None);
            }
        });
    }
}

/// Which sizes and colors the button that pauses or resumes has.
fn toggle_class(toggling: bool, live: bool) -> &'static str {
    match (toggling, live) {
        (true, _) => {
            "inline-flex flex-shrink-0 items-center justify-center rounded-full p-1 transition-colors disabled:cursor-not-allowed text-fg-muted"
        }
        (false, true) => {
            "inline-flex flex-shrink-0 items-center justify-center rounded-full p-1 transition-colors disabled:cursor-not-allowed text-active hover:bg-surface-hover"
        }
        (false, false) => {
            "inline-flex flex-shrink-0 items-center justify-center rounded-full p-1 transition-colors disabled:cursor-not-allowed text-fg-faint hover:bg-surface-hover hover:text-fg-tertiary"
        }
    }
}

/// What the pane shows of its workflow in the list.
#[derive(Debug, Clone, Default, PartialEq)]
struct Listed {
    conversation_id: Option<String>,
    started_over_session_id: Option<String>,
    /// It has a plan, and no agent ever ran for it.
    awaits_agent: bool,
    recorded_agent: Option<String>,
}

#[component]
pub fn WorkflowAgentPane(
    workflow_id: String,
    /// It lies over the canvas, because the view is too narrow for both.
    #[props(default)]
    floating: bool,
) -> Element {
    let app = use_workflows_app();
    let workflows = app.board.workflows.clone();
    let configs = app.board.configs.clone();

    let stored_width = use_stored_width();
    let drag_width = use_signal(|| None::<f64>);
    let save_serial = use_hook(|| Rc::new(Cell::new(0_u32)));
    let life = use_life();
    let width = workflow_agent_pane_width(drag_width().or(stored_width));
    let (outer, pane, handle) = (use_element_ref(), use_element_ref(), use_element_ref());
    let resize = PaneResize {
        outer: outer.clone(),
        pane: pane.clone(),
        handle: handle.clone(),
        floating,
        start_width: width,
        configs: configs.clone(),
        drag_width,
        save_serial,
        life: life.clone(),
    };

    let seen = use_shown(&SESSIONS, workflow_id.clone(), {
        let others = app.others.clone();
        move |state, workflow_id| {
            let session = others.agent_session(&state.sessions, workflow_id)?;
            let activity = state.session_activity.get(&session.id).copied();
            let reason = state.session_activity_reason.get(&session.id).cloned();
            Some((session, activity, reason))
        }
    });
    let (session, activity, activity_reason) = match seen {
        Some((session, activity, reason)) => (Some(session), activity, reason),
        None => (None, None, None),
    };
    let session_id = session.as_ref().map(|session| session.id.clone());
    let terminal_find = {
        let (finds, read, session_id) = (app.finds.clone(), app.finds.clone(), session_id.clone());
        use_followed(
            move |changed| {
                let place = finds.subscribe(move || changed());
                vec![Subscription::new(move || drop(place))]
            },
            move || read.state(session_id.as_deref()),
        )
    };

    let id = workflow_id.clone();
    let unavailable = use_store(workflows.store(), move |state| {
        state.agent_unavailable.get(&id).cloned()
    });
    let id = workflow_id.clone();
    let listed = use_store(workflows.store(), move |state| {
        let Some(summary) = summary_of(&state.entries, Some(&id)) else {
            return Listed::default();
        };
        let workflow = &summary.workflow;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a number of tasks"
        )]
        let task_count = summary.task_count.get() as usize;
        Listed {
            conversation_id: workflow.agent_session_id.clone(),
            started_over_session_id: summary
                .agent
                .as_ref()
                .and_then(|agent| agent.started_over_session_id.clone()),
            awaits_agent: awaits_first_agent(workflow, task_count),
            recorded_agent: workflow
                .agent_name
                .clone()
                .filter(|_| workflow.agent_session_id.is_some()),
        }
    });
    let collapsed = use_store(workflows.store(), |state| state.agent_pane_collapsed);
    let id = workflow_id.clone();
    let main_setup_needed = use_store(workflows.store(), move |state| {
        state
            .agent_setup_needed
            .get(&id)
            .copied()
            .unwrap_or_default()
    });
    let id = workflow_id.clone();
    let starts_on_request = use_store(workflows.store(), move |state| {
        state
            .agent_starts_on_request
            .get(&id)
            .copied()
            .unwrap_or_default()
    });
    let choice = use_store(configs.store(), |state| {
        workflow_agent_choice(state.config.workflows.as_ref())
    });
    let has_setup_gap = use_store(configs.store(), |state| {
        let choice = workflow_agent_choice(state.config.workflows.as_ref());
        state.agent_list_loaded
            && workflow_agent_setup_gap(state.agent_list.iter(), &choice).is_some()
    });
    let agent_list_loaded = use_store(configs.store(), |state| state.agent_list_loaded);
    let settings_open = use_store(configs.store(), |state| state.settings_open);
    let mut toggling = use_signal(|| false);
    let mut unfolded_workflow_id = use_signal(|| None::<String>);

    let refused = main_setup_needed || unavailable.is_some();
    let terminal_agent = listed.recorded_agent.clone().or(choice.agent);
    // The workflow whose agent was asked for. Not again until something changes that refused it.
    let opened_workflow = use_hook(|| Rc::new(Cell::new(None::<String>)));
    // The terminal inside asks for its size first.
    use_effect_after_children(
        (workflow_id.clone(), has_setup_gap, settings_open, refused),
        {
            let (opened, workflows) = (opened_workflow.clone(), workflows.clone());
            move |(workflow_id, has_setup_gap, settings_open, refused)| {
                let before = opened.take();
                if before.as_ref() == Some(workflow_id)
                    || *has_setup_gap
                    || *settings_open
                    || *refused
                {
                    opened.set(before);
                    return;
                }
                opened.set(Some(workflow_id.clone()));
                drop(workflows.open_agent(None));
            }
        },
    );
    use_effect_after_children((refused, settings_open, workflow_id.clone()), {
        let workflows = workflows.clone();
        move |(refused, settings_open, workflow_id)| {
            if !refused {
                return;
            }
            opened_workflow.set(None);
            if *settings_open {
                workflows.set(|state| state.clear_agent_refusal(workflow_id));
            }
        }
    });

    let status = session.as_ref().map(|session| session.status);
    let running = status == Some(SessionStatus::Running);
    let queued = status == Some(SessionStatus::Queued);
    let live = running || queued;
    let setting_incomplete = has_setup_gap || main_setup_needed;
    let awaits_request = (listed.awaits_agent || starts_on_request) && session.is_none();
    let held_for_settings =
        agent_list_loaded && settings_open && session.is_none() && !awaits_request;
    let show_setup = !live && (setting_incomplete || held_for_settings);
    let folded = awaits_request && unfolded_workflow_id.read().as_ref() != Some(&workflow_id);
    let working = running && is_active(activity);
    let waiting = running && requires_user_interaction(activity);
    let started_over = listed.started_over_session_id.clone();
    let started_over = started_over
        .filter(|started_over| session_id.as_ref() == Some(started_over))
        .filter(|started_over| !DISMISSED_START_OVERS.read().contains(started_over));

    let toggle = use_callback({
        let workflows = workflows.clone();
        move |()| {
            if toggling() {
                return;
            }
            toggling.set(true);
            let done = if live {
                workflows.pause_agent()
            } else {
                workflows.resume_agent(None)
            };
            let life = life.clone();
            Screens::here().spawn(async move {
                done.await;
                if !life.is_over() {
                    toggling.set(false);
                }
            });
        }
    });

    let set_collapsed = {
        let workflows = workflows.clone();
        use_callback(move |collapsed: bool| {
            workflows.set(|state| state.set_agent_pane_collapsed(collapsed));
        })
    };

    if collapsed || folded {
        let strip_mark_label = if working {
            t!("Workflow agent is working")
        } else {
            t!("Workflow agent is waiting for you")
        };
        let show_agent_label = t!("Show the workflow agent");
        let mark = agent_activity_mark(activity, activity_reason.as_deref());
        return rsx! {
            div {
                class: "flex flex-shrink-0 flex-col items-center gap-2 border-r border-edge bg-surface py-2",
                style: "width: {COLLAPSED_WIDTH}px;",
                "data-testid": "workflow-agent-pane",
                "data-collapsed": "true",
                "data-folded": "{folded}",
                Tooltip {
                    label: show_agent_label.clone(),
                    draw: move |tip: Vec<Attribute>| {
                        let workflow_id = workflow_id.clone();
                        rsx! {
                            button {
                                r#type: "button",
                                onclick: move |_| {
                                    unfolded_workflow_id.set(Some(workflow_id.clone()));
                                    if collapsed {
                                        set_collapsed.call(false);
                                    }
                                },
                                class: "rounded p-1 text-fg-faint transition-colors hover:bg-surface-hover hover:text-fg-tertiary",
                                "aria-label": show_agent_label.clone(),
                                "data-testid": "workflow-agent-pane-expand",
                                ..tip,
                                Icon { icon: PANEL_LEFT_OPEN, size: 16.0 }
                            }
                        }
                    },
                }
                if running {
                    Tooltip {
                        label: strip_mark_label.clone(),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span {
                                role: "img",
                                "aria-label": strip_mark_label.clone(),
                                ..tip,
                                ActivityMark {
                                    mark,
                                    size: 16.0,
                                    class: if working { "text-active" } else { "text-attention" },
                                }
                            }
                        },
                    }
                }
            }
        };
    }

    let unavailable_text = unavailable.clone().filter(|reason| !reason.is_empty());
    let can_toggle = unavailable.is_none() && session.is_some() && !show_setup;
    let agent_state = if unavailable_text.is_some() {
        "unavailable"
    } else if show_setup {
        "setup"
    } else if awaits_request {
        "starts-on-request"
    } else if working {
        "working"
    } else if waiting {
        "waiting"
    } else {
        status.map_or("starting", SessionStatus::as_str)
    };
    let body = if let Some(reason) = unavailable_text {
        rsx! {
            div {
                class: "flex h-full items-start gap-2 px-4 py-4 text-sm text-fg-muted",
                "data-testid": "workflow-agent-unavailable",
                Icon {
                    icon: INFO,
                    size: 16.0,
                    class: "mt-0.5 flex-shrink-0 text-fg-faint",
                    "aria-hidden": "true",
                }
                span { "{reason}" }
            }
        }
    } else if let Some(session) = session.clone().filter(|_| running) {
        rsx! {
            // Another session gets another terminal.
            for session in [session] {
                WorkflowAgentTerminal {
                    key: "{session.id}",
                    session_id: session.id.clone(),
                    shell: session.shell.clone(),
                    agent_name: terminal_agent.clone(),
                }
            }
        }
    } else if queued {
        rsx! {
            PaneNotice { test_id: "workflow-agent-queued",
                Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                {t!("Waiting for a free agent slot...")}
            }
        }
    } else if show_setup {
        rsx! {
            WorkflowAgentSetup { chosen: !setting_incomplete, starts_on_close: !awaits_request }
        }
    } else if awaits_request {
        rsx! {
            WorkflowAgentPlanSaved { starting: toggling(), onask: toggle }
        }
    } else if session.is_some() {
        let is_toggling = toggling();
        rsx! {
            div { class: "flex h-full flex-col items-center justify-center gap-3 bg-surface/50",
                button {
                    r#type: "button",
                    onclick: move |_| toggle.call(()),
                    disabled: is_toggling,
                    "data-testid": "workflow-agent-resume",
                    class: "{BIG_BUTTON} disabled:opacity-50",
                    if is_toggling {
                        Icon { icon: LOADER_CIRCLE, size: 16.0, class: "animate-spin" }
                        {t!("Resuming agent...")}
                    } else {
                        Icon { icon: PLAY, size: 16.0 }
                        {t!("Resume session")}
                    }
                }
            }
        }
    } else {
        rsx! {
            PaneNotice { test_id: "workflow-agent-starting",
                Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                {t!("Starting the workflow agent...")}
            }
        }
    };
    let is_toggling = toggling();
    let toggle_label = if is_toggling {
        t!("Working", context: "agent pane state")
    } else if live {
        t!("Pause session")
    } else {
        t!("Resume session")
    };
    let collapse_label = t!("Collapse agent");
    let outer_width = if floating { COLLAPSED_WIDTH } else { width };
    let keep_handle = handle.clone();
    rsx! {
        div {
            onmounted: move |event| outer.keep(&event),
            class: "relative flex-shrink-0",
            style: "width: {outer_width}px;",
            div { class: if floating { "absolute inset-y-0 left-0 z-20 shadow-xl" } else { "h-full" },
                div {
                    onmounted: move |event| pane.keep(&event),
                    class: "relative flex h-full min-h-0 flex-shrink-0 flex-col border-r border-edge bg-surface",
                    style: "width: {width}px;",
                    "data-testid": "workflow-agent-pane",
                    "data-collapsed": "false",
                    "data-floating": "{floating}",
                    "data-agent-state": agent_state,
                    div {
                        class: "flex h-10 flex-shrink-0 items-center gap-2 border-b border-edge bg-surface-raised px-3",
                        "data-testid": "workflow-agent-pane-header",
                        if can_toggle {
                            Tooltip {
                                label: toggle_label.clone(),
                                draw: move |tip: Vec<Attribute>| rsx! {
                                    button {
                                        r#type: "button",
                                        onclick: move |_| toggle.call(()),
                                        disabled: is_toggling,
                                        "data-testid": "workflow-agent-toggle",
                                        class: toggle_class(is_toggling, live),
                                        "aria-label": toggle_label.clone(),
                                        ..tip,
                                        PauseButtonIcon {
                                            toggling: is_toggling,
                                            is_queued: queued,
                                            is_thinking: working,
                                            is_idle: waiting,
                                            is_session_active: live,
                                        }
                                    }
                                },
                            }
                        }
                        span { class: "min-w-0 flex-1 truncate text-sm font-medium text-fg",
                            {t!("Workflow agent")}
                        }
                        if terminal_find.available {
                            FindButton { session_id: session_id.clone(), open: terminal_find.open }
                        }
                        ConversationButton { conversation_id: listed.conversation_id.clone() }
                        Tooltip {
                            label: collapse_label.clone(),
                            draw: move |tip: Vec<Attribute>| rsx! {
                                button {
                                    r#type: "button",
                                    onclick: move |_| set_collapsed.call(true),
                                    class: HEADER_BUTTON,
                                    "aria-label": collapse_label.clone(),
                                    "data-testid": "workflow-agent-pane-collapse",
                                    ..tip,
                                    Icon { icon: PANEL_LEFT_CLOSE, size: 16.0 }
                                }
                            },
                        }
                    }
                    if let Some(session_id) = started_over {
                        StartedOver { session_id }
                    }
                    div { class: "relative min-h-0 flex-1", {body} }
                    Tooltip {
                        label: t!("Drag to resize"),
                        draw: move |tip: Vec<Attribute>| {
                            let (resize, handle) = (resize.clone(), keep_handle.clone());
                            rsx! {
                                div {
                                    onmounted: move |event| handle.keep(&event),
                                    role: "separator",
                                    "aria-orientation": "vertical",
                                    "aria-label": t!("Resize the workflow agent"),
                                    "aria-valuenow": "{width}",
                                    onmousedown: move |event| resize.start(&event),
                                    "data-no-dismiss": "true",
                                    "data-testid": "workflow-agent-pane-resize",
                                    class: "absolute inset-y-0 -right-1 z-10 w-2 cursor-col-resize select-none transition-colors hover:bg-accent/30",
                                    ..tip,
                                }
                            }
                        },
                    }
                }
            }
        }
    }
}

#[component]
fn FindButton(session_id: Option<String>, open: bool) -> Element {
    let app = use_workflows_app();
    let label = t!("Find in terminal");
    let tone = if open {
        "bg-accent/15 text-accent-fg"
    } else {
        "text-fg-faint hover:text-fg-tertiary"
    };
    rsx! {
        Tooltip {
            label: label.clone(),
            keys: "terminal.find",
            draw: move |tip: Vec<Attribute>| {
                let (finds, session_id) = (app.finds.clone(), session_id.clone());
                rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| finds.toggle(session_id.as_deref()),
                        class: "flex-shrink-0 rounded p-1 transition-colors hover:bg-surface-hover {tone}",
                        "aria-label": label.clone(),
                        "aria-pressed": "{open}",
                        "data-testid": "workflow-agent-find",
                        ..tip,
                        Icon { icon: SEARCH, size: 16.0 }
                    }
                }
            },
        }
    }
}

#[component]
fn ConversationButton(conversation_id: Option<String>) -> Element {
    let app = use_workflows_app();
    let conversation_id = conversation_id.filter(|id| !id.is_empty());
    let is_off = conversation_id.is_none();
    let label = t!("View conversation");
    let reason = t!("No conversation yet");
    rsx! {
        Tooltip {
            label: tip_label(is_off, Some(&reason), Some(&label)).to_owned(),
            draw: move |tip: Vec<Attribute>| {
                let (sessions, id) = (app.board.session_replica.clone(), conversation_id.clone());
                rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| {
                            if id.is_some() {
                                sessions.set_conversation_session_id(id.as_deref(), None);
                            }
                        },
                        disabled: is_off,
                        class: "{HEADER_BUTTON} disabled:cursor-not-allowed disabled:opacity-40 disabled:hover:bg-transparent",
                        "aria-label": label.clone(),
                        "data-testid": "workflow-agent-conversation",
                        ..tip,
                        Icon { icon: MESSAGE_SQUARE, size: 16.0 }
                    }
                }
            },
        }
    }
}

/// Says that the agent began a new conversation, until somebody closes it.
#[component]
fn StartedOver(session_id: String) -> Element {
    let label = t!("Dismiss");
    rsx! {
        div {
            class: "flex flex-shrink-0 items-center gap-2.5 border-b border-edge bg-accent-fg/10 px-3 py-2",
            role: "status",
            "data-testid": "workflow-agent-started-over",
            Icon {
                icon: INFO,
                size: 16.0,
                class: "flex-shrink-0 text-accent-fg",
                "aria-hidden": "true",
            }
            span { class: "min-w-0 flex-1 text-[13px] text-fg-secondary",
                {t!("The earlier conversation could not be resumed, so the agent started a new one.")}
            }
            Tooltip {
                label: label.clone(),
                draw: move |tip: Vec<Attribute>| {
                    let session_id = session_id.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| {
                                DISMISSED_START_OVERS.write().insert(session_id.clone());
                            },
                            class: "flex-shrink-0 rounded p-0.5 text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg-secondary",
                            "aria-label": label.clone(),
                            "data-testid": "workflow-agent-started-over-dismiss",
                            ..tip,
                            Icon { icon: X, size: 14.0 }
                        }
                    }
                },
            }
        }
    }
}

#[component]
fn WorkflowAgentSetup(chosen: bool, starts_on_close: bool) -> Element {
    let app = use_workflows_app();
    let title = if chosen {
        t!("Workflow agent chosen")
    } else {
        t!("Choose a workflow agent")
    };
    let what_happens = if chosen {
        t!("It starts when you close Settings.")
    } else if starts_on_close {
        t!("It plans your workflows, and starts when you close Settings.")
    } else {
        t!("It plans your workflows, and starts when you ask for changes.")
    };
    rsx! {
        div {
            class: "flex h-full flex-col items-center justify-center gap-3 bg-surface/50 px-12 text-center",
            "data-testid": "workflow-agent-setup",
            "data-setting": if chosen { "chosen" } else { "needed" },
            Icon {
                icon: BOT,
                size: 28.0,
                class: "text-fg-faint",
                "aria-hidden": "true",
            }
            h2 { class: "text-base font-semibold text-fg", {title} }
            p { class: "text-balance text-sm text-fg-muted", {what_happens} }
            if !chosen {
                button {
                    r#type: "button",
                    onclick: move |_| open_workflow_agent_settings(&app),
                    "data-testid": "workflow-agent-setup-open-settings",
                    class: "mt-1.5 {BIG_BUTTON}",
                    Icon { icon: SETTINGS, size: 16.0 }
                    {t!("Open Settings")}
                }
            }
        }
    }
}

#[component]
fn WorkflowAgentPlanSaved(starting: bool, onask: EventHandler<()>) -> Element {
    rsx! {
        div {
            class: "flex h-full flex-col items-center justify-center gap-3 bg-surface/50 px-12 text-center",
            "data-testid": "workflow-agent-plan-saved",
            Icon {
                icon: BOT,
                size: 28.0,
                class: "text-fg-faint",
                "aria-hidden": "true",
            }
            h2 { class: "text-base font-semibold text-fg",
                {t!("The workflow agent has not seen this plan")}
            }
            button {
                r#type: "button",
                onclick: move |_| onask.call(()),
                disabled: starting,
                "data-testid": "workflow-agent-ask-for-changes",
                class: "mt-1.5 {BIG_BUTTON} disabled:opacity-50",
                if starting {
                    Icon { icon: LOADER_CIRCLE, size: 16.0, class: "animate-spin" }
                    {t!("Starting agent...")}
                } else {
                    Icon { icon: MESSAGE_SQUARE, size: 16.0 }
                    {t!("Ask for changes")}
                }
            }
        }
    }
}

#[component]
fn PaneNotice(test_id: &'static str, children: Element) -> Element {
    rsx! {
        div {
            class: "flex h-full items-center justify-center gap-2 text-sm text-fg-muted",
            "data-testid": test_id,
            {children}
        }
    }
}

/// What a terminal was built with. Another function builds another terminal.
struct MadeWith(Rc<dyn Fn()>);

impl PartialEq for MadeWith {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

fn html_of(pane: &ElementRef) -> Option<HtmlElement> {
    pane.get().and_then(|pane| pane.dyn_into().ok())
}

#[component]
fn WorkflowAgentTerminal(session_id: String, shell: String, agent_name: Option<String>) -> Element {
    let app = use_workflows_app();
    let workflows = app.board.workflows.clone();
    let settings = use_store(app.board.configs.store(), |state| {
        state.config.terminal.clone()
    });
    let paste_image = use_store(app.board.configs.store(), {
        let agent_name = agent_name.clone();
        move |state| {
            let mut agents = state.agent_list.iter();
            agents
                .find(|agent| Some(&agent.name) == agent_name.as_ref())
                .cloned()
        }
    });
    let shell_name = Some(shell).filter(|shell| !shell.is_empty());
    let pane = use_element_ref();
    // The element once more, so the component is drawn again when it is there.
    let mut mounted = use_signal(|| None::<HtmlElement>);
    let may_focus = use_hook(|| -> MayFocus {
        let (others, session_id) = (app.others.clone(), session_id.clone());
        Rc::new(move |site, pane| others.may_take_arrival_focus(&session_id, site, pane))
    });
    let terminal = app.others.use_terminal(TerminalOptions {
        session_id: session_id.clone(),
        pane: pane.clone(),
        font_family: settings.font_family,
        font_size: settings.font_size,
        line_height: settings.line_height,
        cursor_style: settings.cursor_style,
        colors: settings.colors,
        shell_name: shell_name.clone(),
        paste_image: paste_image.clone(),
        may_take_arrival_focus: may_focus.clone(),
    });
    use_effect_on(session_id.clone(), move |session_id| {
        workflows.set(|state| state.set_agent_pane_session_id(Some(session_id)));
        Subscription::new(move || {
            workflows.set(|state| state.set_agent_pane_session_id(None));
        })
    });
    let init = terminal.init.clone();
    let on_init = {
        let (fit, focus, pane) = (terminal.fit.clone(), terminal.focus.clone(), pane.clone());
        move || {
            fit();
            if may_focus(ArrivalFocusSite::DeferredInit, html_of(&pane).as_ref()) {
                focus();
            }
        }
    };
    let is_initialized = use_deferred_terminal_init(
        mounted(),
        MadeWith(init.clone()),
        move || init(),
        TerminalInitCallbacks {
            on_init: Some(Rc::new(on_init)),
            on_cleanup: None,
            steps_back: false,
        },
    );
    app.others.use_terminal_refit(TerminalRefit {
        pane: pane.clone(),
        is_initialized,
        fit: terminal.fit.clone(),
        flush_resize: terminal.flush_resize.clone(),
        immediate_panel_resize: true,
    });
    let file_drop = app.others.file_drop_overlay(TerminalFileDrop {
        session_id: session_id.clone(),
        focus: terminal.focus.clone(),
        paste: terminal.paste.clone(),
        shell_name,
        paste_image,
    });
    let find_bar = app
        .others
        .terminal_find_bar(terminal.find.clone(), &session_id, &pane);
    rsx! {
        div {
            class: "absolute inset-0 px-1 pt-1",
            "data-testid": "workflow-agent-terminal-pane",
            "data-terminal-host": "true",
            "data-session-id": session_id,
            "data-agent-name": agent_name,
            {file_drop}
            div {
                onmounted: move |event| {
                    pane.keep(&event);
                    mounted.set(html_of(&pane));
                },
                class: "h-full",
                "data-testid": "workflow-agent-terminal",
            }
            {find_bar}
        }
    }
}
