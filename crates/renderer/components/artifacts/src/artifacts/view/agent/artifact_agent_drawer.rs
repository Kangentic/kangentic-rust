use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::design_agent_choice::design_agent_choice;
use kangentic_shared_domain::js;
use kangentic_shared_types::{ConfigPatch, Number, Session, default_permissions, permission_label};
use kangentic_ui_board::activity::use_activity_reason_tip::use_activity_reason_tip;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::icon_slot::IconSlot;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_common::overlays::portal::Portal;
use kangentic_ui_common::page::{self, Timeout, WebEvent, use_element_ref};
use kangentic_ui_hooks::agents::use_known_models::use_model_display_names;
use kangentic_ui_hooks::input::panel_drag::{
    PanelCursor, PanelDrag, press_point, start_panel_drag,
};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, CHEVRON_UP, TIMER};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_stores_board::sessions::find_session_for_task;
use kangentic_ui_utils_board::format::agent_display_name::agent_short_name;
use kangentic_ui_utils_board::format::format_session::format_duration;
use kangentic_ui_utils_board::format::format_tokens::model_row_label;
use serde_json::{Map, json};
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::app::{AgentTerminal, use_artifacts_app, use_life};
use crate::artifacts::artifact_agent_state::{
    DesignerState, designer_mark, designer_state_of, is_design_session,
    select_artifact_agent_session, use_artifact_agent_session,
};

/// Until the person drags its top edge.
pub const AGENT_DRAWER_DEFAULT_HEIGHT: f64 = 280.0;
pub const AGENT_DRAWER_MIN_HEIGHT: f64 = 120.0;
/// The canvas keeps at least this much.
const VIEW_KEEPS_PX: f64 = 200.0;
/// When the closing slide never ends, as with the animations off.
const CLOSE_FALLBACK_MS: i32 = 400;

/// The drawer's height, from what the settings hold.
#[must_use]
pub fn agent_drawer_height(stored: Option<f64>) -> f64 {
    stored
        .filter(|stored| stored.is_finite())
        .map_or(AGENT_DRAWER_DEFAULT_HEIGHT, |stored| {
            js::round(stored).max(AGENT_DRAWER_MIN_HEIGHT)
        })
}

/// Whether the drawer may be the one that shows the terminal of the task's own session.
#[must_use]
pub fn use_drawer_may_hold_task_session(project_id: Option<&str>, task_id: &str) -> bool {
    let app = use_artifacts_app();
    let design_agent = use_store(app.configs.store(), |state| {
        design_agent_choice(state.config.artifacts.as_ref()).agent
    });
    let (project_id, task_id) = (project_id.map(str::to_owned), task_id.to_owned());
    use_store(app.sessions.store(), move |state| {
        let own = find_session_for_task(&state.sessions, &task_id);
        let Some((project_id, own)) = project_id.as_ref().zip(own) else {
            return false;
        };
        let shown = select_artifact_agent_session(
            &state.sessions,
            project_id,
            &task_id,
            design_agent.as_deref(),
        );
        shown.is_some_and(|shown| shown.id == own.id)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Closed,
    Open,
    Closing,
}

impl Phase {
    const fn name(self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::Open => "open",
            Self::Closing => "closing",
        }
    }
}

/// A label without what stands in parentheses at its end.
fn without_aside(label: &str) -> &str {
    let whole = js::trim_end(label);
    match whole.find('(').filter(|_| whole.ends_with(')')) {
        Some(aside) => js::trim_end(&whole[..aside]),
        None => label,
    }
}

/// What the agent runs on: its name, its model, its effort and its permission mode, as far as they are known.
fn use_runs_on(session: Option<&Session>, agent_name: Option<&str>) -> Vec<String> {
    let app = use_artifacts_app();
    let session_id = session.map(|session| session.id.clone());
    let usage = use_store(app.sessions.store(), move |state| {
        let usage = state.session_usage.get(session_id.as_ref()?)?;
        Some(usage.model.clone())
    });
    let choice = use_store(app.configs.store(), |state| {
        design_agent_choice(state.config.artifacts.as_ref())
    });
    let model_names = use_model_display_names(app.configs.store(), agent_name);
    let agent = agent_name.map(str::to_owned);
    let permissions = use_store(app.configs.store(), move |state| {
        let mut agents = state.agent_list.iter();
        let agent = agents.find(|entry| Some(&entry.name) == agent.as_ref())?;
        Some(agent.permissions.clone())
    });
    let filled = |text: Option<String>| text.filter(|text| !text.is_empty());
    let chosen = session.is_some_and(is_design_session).then_some(choice);
    let model = filled(usage.as_ref().map(|usage| usage.display_name.clone())).or_else(|| {
        let model = filled(chosen.as_ref()?.model.clone())?;
        Some(model_row_label(&model, &model_names))
    });
    let effort = filled(usage.as_ref().and_then(|usage| usage.effort.clone())).or_else(|| {
        let says_none = usage.is_some_and(|usage| usage.reported_by_agent == Some(true));
        chosen.filter(|_| !says_none)?.effort
    });
    let mode = session.and_then(|session| session.permission_mode.clone().flatten());
    let permission = mode.map(|mode| {
        let permissions = permissions.unwrap_or_else(default_permissions);
        without_aside(permission_label(&permissions, mode.as_str())).to_owned()
    });
    [
        Some(agent_short_name(agent_name)),
        model,
        effort,
        permission,
    ]
    .into_iter()
    .filter_map(filled)
    .collect()
}

/// How long this turn has gone on. Another start is another clock.
#[component]
fn Elapsed(started_at: String) -> Element {
    use_artifacts_app().elsewhere.elapsed_time(started_at)
}

#[component]
fn TurnTime(started_at: Option<String>, last_turn_ms: Option<Number>) -> Element {
    let app = use_artifacts_app();
    let started_at = started_at.filter(|started_at| !started_at.is_empty());
    if started_at.is_none() && last_turn_ms.is_none() {
        return rsx! {};
    }
    let pill = app.elsewhere.pill_class();
    rsx! {
        Tooltip {
            label: if started_at.is_some() { t!("This turn") } else { t!("Last turn") },
            draw: move |tip: Vec<Attribute>| {
                let last_turn = last_turn_ms.filter(|_| started_at.is_none());
                rsx! {
                    span {
                        class: "{pill} -ml-0.5 flex flex-shrink-0 items-center gap-1 text-fg-muted tabular-nums",
                        "data-testid": "artifact-agent-drawer-turn-time",
                        ..tip,
                        Icon { icon: TIMER, size: 11.0, class: "text-fg-faint" }
                        for started_at in started_at.clone() {
                            Elapsed { key: "{started_at}", started_at: started_at.clone() }
                        }
                        if let Some(last_turn) = last_turn {
                            span { {format_duration(last_turn.get())} }
                        }
                    }
                }
            },
        }
    }
}

/// What the Designer does. No word stands beside the mark, so its name and its tip say it.
#[component]
fn DesignerBarMark(state: DesignerState, session_id: String) -> Element {
    let app = use_artifacts_app();
    let (activity, reason) = use_store(app.sessions.store(), move |sessions| {
        (
            sessions.session_activity.get(&session_id).copied(),
            sessions.session_activity_reason.get(&session_id).cloned(),
        )
    });
    let shown = designer_mark(state, activity, reason.as_deref());
    let is_working = state == DesignerState::Working;
    let tip = use_activity_reason_tip(shown.reason, !is_working, is_working);
    let (label, name) = if shown.reason.is_some() {
        (tip.tip_text, tip.accessible_name)
    } else {
        let state_name = match state {
            DesignerState::Working => t!("Working"),
            DesignerState::Asking => t!("Needs you"),
            DesignerState::Waiting => t!("Idle"),
        };
        (state_name.clone(), state_name)
    };
    let (mark, tone_class) = (shown.mark, shown.tone_class);
    rsx! {
        Tooltip {
            label,
            describe: false,
            draw: move |mut tip: Vec<Attribute>| {
                tip.push(Attribute::new("data-testid", "artifact-agent-drawer-mark", None, false));
                rsx! {
                    IconSlot { size: 14.0, class: "flex-shrink-0", attributes: tip,
                        ActivityMark { mark, size: 14.0, class: tone_class, "aria-label": name.clone() }
                    }
                }
            },
        }
    }
}

/// The terminal of the agent that takes the messages, under the canvas. It opens from a bar that says what the
/// agent runs on.
#[component]
pub fn ArtifactAgentDrawer(
    project_id: String,
    task_id: String,
    design_agent: Option<String>,
    task_agent: Option<String>,
) -> Element {
    let app = use_artifacts_app();
    let screens = use_hook(Screens::here);
    let life = use_life();
    let agent = use_artifact_agent_session(Some(&project_id), &task_id, design_agent.as_deref());
    let designer_state = designer_state_of(&agent);
    let session = agent.session.clone();
    let is_design = session.as_deref().is_some_and(is_design_session);
    let agent_name = if is_design {
        let own = session
            .as_ref()
            .and_then(|session| session.design_agent_name.clone());
        own.flatten().or(design_agent)
    } else {
        task_agent
    };
    let runs_on = use_runs_on(session.as_deref(), agent_name.as_deref());
    let stored_height = use_store(app.configs.store(), |state| {
        let artifacts = state.config.artifacts.as_ref()?;
        artifacts.drawer_height.flatten().map(Number::get)
    });
    let session_id = session.as_ref().map(|session| session.id.clone());
    let mut phase = use_signal(|| {
        let is_claimed = |id: &String| app.elsewhere.is_arrival_claimed(id);
        if session_id.as_ref().is_some_and(is_claimed) {
            Phase::Open
        } else {
            Phase::Closed
        }
    });
    // One that is open from the start does not slide in.
    let mut slides = use_signal(|| *phase.peek() == Phase::Closed);
    let mut previous_session_id = use_hook(|| CopyValue::new(session_id.clone()));
    if *previous_session_id.peek() != session_id {
        previous_session_id.set(session_id);
        if *phase.peek() != Phase::Closed {
            phase.set(Phase::Closed);
        }
    }
    let mut drag_height = use_signal(|| None::<f64>);
    let mut resizing = use_signal(|| false);
    let height_saves = use_hook(|| Rc::new(Cell::new(0_u32)));
    let (root, slide, body, edge) = (
        use_element_ref(),
        use_element_ref(),
        use_element_ref(),
        use_element_ref(),
    );
    let height = agent_drawer_height(drag_height().or(stored_height));
    use_effect_on(phase(), move |now| {
        (*now == Phase::Closing)
            .then(|| Timeout::new(CLOSE_FALLBACK_MS, move || phase.set(Phase::Closed)))
    });
    let Some(session) = session else {
        return rsx! {};
    };
    // A Design agent that waits for its first message has nothing to show.
    if is_design
        && session.has_user_input != Some(true)
        && !agent.message_on_its_way
        && !agent.waits_on_person
    {
        return rsx! {};
    }
    let start_resize = {
        let (root, body, edge, app) = (root.clone(), body.clone(), edge.clone(), app.clone());
        move |event: MouseEvent| {
            let Some(body) = body
                .get()
                .and_then(|body| body.dyn_into::<HtmlElement>().ok())
            else {
                return;
            };
            let start = press_point(&event).y;
            let view = root.get().and_then(|root| root.parent_element());
            let view_height = view.map_or(f64::INFINITY, |view| {
                view.get_bounding_client_rect().height()
            });
            let tallest = (view_height - VIEW_KEEPS_PX).max(AGENT_DRAWER_MIN_HEIGHT);
            let latest = Rc::new(Cell::new(height));
            resizing.set(true);
            let on_move = {
                let (latest, edge) = (Rc::clone(&latest), edge.clone());
                move |at: kangentic_ui_kit::drag::Point| {
                    let next = js::round(height + start - at.y)
                        .min(tallest)
                        .max(AGENT_DRAWER_MIN_HEIGHT);
                    latest.set(next);
                    // Neither can fail: the names are known, and the value is a number.
                    let _ = body.style().set_property("height", &format!("{next}px"));
                    if let Some(edge) = edge.get() {
                        let _ = edge.set_attribute("aria-valuenow", &next.to_string());
                    }
                }
            };
            let on_release = {
                let (app, screens, life) = (app.clone(), screens.clone(), life.clone());
                let height_saves = Rc::clone(&height_saves);
                move || {
                    let _screens = screens.enter();
                    let latest = latest.get();
                    if !life.is_over() {
                        resizing.set(false);
                    }
                    if latest == height {
                        return;
                    }
                    if !life.is_over() {
                        drag_height.set(Some(latest));
                    }
                    let save = height_saves.get() + 1;
                    height_saves.set(save);
                    let patch = json!({ "drawerHeight": Number::new(latest) });
                    let patch = ConfigPatch(Map::from_iter([("artifacts".to_owned(), patch)]));
                    let saved = app.configs.update_config(patch);
                    let ids = app.ids.clone();
                    drop(app.start(async move {
                        if let Err(error) = saved.await {
                            ids.report_failure("artifacts", "drawer_height", &error);
                        }
                        // Only the newest save gives the height back to the settings.
                        if height_saves.get() == save && !life.is_over() {
                            drag_height.set(None);
                        }
                    }));
                }
            };
            start_panel_drag(
                &event,
                PanelDrag {
                    cursor: Some(PanelCursor::Row),
                    on_move: Box::new(on_move),
                    on_release: Box::new(on_release),
                },
            );
        }
    };
    let now = phase();
    let open = now == Phase::Open;
    let slide_class = match now {
        Phase::Open if slides() => "agent-drawer-in",
        Phase::Closing if slides() => "agent-drawer-out",
        _ => "",
    };
    let pill = app.elsewhere.pill_class();
    let terminal = AgentTerminal {
        session_id: session.id.clone(),
        shell: session.shell.clone(),
        agent_name,
    };
    let (slide_mounted, body_mounted) = (slide.clone(), body);
    rsx! {
        div {
            onmounted: move |event| root.keep(&event),
            class: "relative flex-shrink-0 overflow-hidden border-t border-edge bg-surface",
            "data-testid": "artifact-agent-drawer",
            "data-phase": now.name(),
            if open {
                div {
                    onmounted: move |event| edge.keep(&event),
                    role: "separator",
                    "aria-orientation": "horizontal",
                    "aria-label": t!("Resize the agent drawer"),
                    "aria-valuenow": "{height}",
                    "aria-valuemin": "{AGENT_DRAWER_MIN_HEIGHT}",
                    onmousedown: start_resize,
                    class: "absolute inset-x-0 top-0 z-10 h-1.5 cursor-row-resize select-none hover:bg-accent/30",
                    "data-no-dismiss": "true",
                    "data-testid": "artifact-agent-drawer-resize",
                }
            }
            // Over the canvas, whose page would keep the mouse for itself.
            if resizing() {
                Portal {
                    draw: move |portal: Vec<Attribute>| rsx! {
                        div {
                            class: "fixed inset-0 z-50 cursor-row-resize",
                            "data-testid": "artifact-agent-drawer-resize-shield",
                            ..portal,
                        }
                    },
                }
            }
            div {
                onmounted: move |event| slide_mounted.keep(&event),
                class: "flex flex-col {slide_class}",
                style: "--agent-drawer-travel:{height}px",
                onanimationend: move |event| {
                    let target = event.web().and_then(|event| page::target_node(&event));
                    let is_own = target.is_some_and(|target| slide.get().is_some_and(|slide| *slide == target));
                    if is_own && now == Phase::Closing {
                        phase.set(Phase::Closed);
                    }
                },
                button {
                    r#type: "button",
                    onclick: move |_| {
                        slides.set(true);
                        let was_open = *phase.peek() == Phase::Open;
                        phase.set(if was_open { Phase::Closing } else { Phase::Open });
                    },
                    "aria-expanded": open.to_string(),
                    class: "flex h-8 flex-shrink-0 items-center gap-2 px-3 text-xs text-fg-secondary transition-colors hover:bg-surface-hover/50 hover:text-fg-tertiary",
                    "data-testid": "artifact-agent-drawer-handle",
                    if let Some(state) = designer_state {
                        DesignerBarMark { state, session_id: session.id.clone() }
                    }
                    span { class: "whitespace-nowrap text-fg-muted",
                        if is_design { {t!("Designer")} } else { {t!("Task's agent")} }
                    }
                    span { class: "mx-1 h-4 w-px flex-shrink-0 bg-edge", "aria-hidden": "true" }
                    span { class: "flex min-w-0 items-center gap-1.5 overflow-hidden", "data-testid": "artifact-agent-drawer-runs-on",
                        for (place , value) in runs_on.into_iter().enumerate() {
                            span { key: "{place}", class: "{pill} text-fg-muted", {value} }
                        }
                    }
                    if is_design {
                        TurnTime {
                            started_at: session.design_agent_turn_started_at.clone(),
                            last_turn_ms: session.design_agent_last_turn_ms,
                        }
                    }
                    span { class: "flex-1" }
                    if open {
                        Icon { icon: CHEVRON_DOWN, size: 14.0 }
                    } else {
                        Icon { icon: CHEVRON_UP, size: 14.0 }
                    }
                }
                if now != Phase::Closed {
                    div {
                        onmounted: move |event| body_mounted.keep(&event),
                        class: "relative overflow-hidden",
                        style: "height:{height}px",
                        "data-testid": "artifact-agent-drawer-body",
                        for terminal in [terminal.clone()] {
                            ArtifactAgentTerminal { key: "{terminal.session_id}", terminal: terminal.clone() }
                        }
                    }
                }
            }
        }
    }
}

/// The pane of the terminal. Its session counts as shown while it is there.
#[component]
fn ArtifactAgentTerminal(terminal: AgentTerminal) -> Element {
    let app = use_artifacts_app();
    use_effect_on(terminal.session_id.clone(), {
        let sessions = app.sessions.clone();
        move |session_id| {
            sessions.set(|state| state.register_shell_pane_mount(session_id));
            let session_id = session_id.clone();
            Subscription::new(move || {
                drop(sessions.set(|state| state.release_shell_pane_mount(&session_id)))
            })
        }
    });
    let background = app.elsewhere.terminal_background();
    let session_id = terminal.session_id.clone();
    rsx! {
        div {
            class: "relative h-full px-1 pt-1",
            "data-testid": "artifact-agent-terminal-pane",
            "data-terminal-host": "true",
            "data-session-id": session_id,
            style: "background-color:{background}",
            {app.elsewhere.agent_terminal(terminal)}
        }
    }
}
