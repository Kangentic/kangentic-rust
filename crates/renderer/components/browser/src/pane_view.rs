//! The parts [`BrowserPaneActive`](crate::browser_pane) is drawn from. They are one component in the original, and hold
//! no state here either.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::browser::{MAX_ZOOM, MIN_ZOOM};
use kangentic_shared_domain::js::round;
use kangentic_shared_types::{BrowserViewportOverride, PopOutDescriptor, PopOutTaskParams};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::WebEvent;
use kangentic_ui_hooks::agents::use_agent_drive_veil::AgentDriveVeilState;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    ARROW_LEFT, ARROW_RIGHT, CIRCLE_STOP, IconData, LOADER_CIRCLE, MONITOR, PIN, ROTATE_CCW, SEND,
    ZOOM_IN, ZOOM_OUT,
};
use kangentic_ui_pop_out::pop_out_button::PopOutButton;
use kangentic_ui_utils_text::look::tooltip::tip_label;
use wasm_bindgen::JsCast;

use crate::annotations::annotation_bar::AnnotationBar;
use crate::browser_crashed_state::BrowserCrashedState;
use crate::pane::{BarBox, Pane, PaneState};
use crate::use_browser_url::PaneOwner;
use crate::use_drawing_overlay::{DrawingOverlay, PageOverlay, Pointer};

/// How far a zoom may be from its limit and still be at it.
const ZOOM_SLACK: f64 = 1e-6;

/// Runs `act` on the pane for each event.
fn on<Data: 'static>(pane: &Pane, act: fn(&Pane)) -> impl Fn(Event<Data>) + 'static {
    let pane = pane.clone();
    move |_| act(&pane)
}

/// `aria-hidden` and the `data-` flags, which are there with either value.
fn flag(is_on: bool) -> &'static str {
    if is_on { "true" } else { "false" }
}

fn divider() -> Element {
    rsx! {
        div { class: "w-px h-5 bg-edge mx-1 flex-shrink-0", "aria-hidden": "true" }
    }
}

/// The row with the address.
pub(crate) fn toolbar(
    pane: &Pane,
    state: &PaneState,
    project_default: Option<&str>,
    owner: &PaneOwner,
    is_pop_out: bool,
) -> Element {
    let (submits, types, reloads) = (pane.clone(), pane.clone(), pane.clone());
    let pop_out = owner
        .project_id
        .clone()
        .filter(|id| !is_pop_out && !id.is_empty());
    let pop_out = pop_out.map(|project_id| {
        PopOutDescriptor::Browser(PopOutTaskParams {
            task_id: owner.task_id.clone(),
            project_id,
        })
    });
    rsx! {
        form {
            onsubmit: move |event| {
                event.prevent_default();
                submits.navigate();
            },
            class: "flex items-center gap-1 px-2 py-1.5 border-b border-edge flex-shrink-0",
            "data-testid": "browser-url-form",
            // A window of its own closes by its own button.
            if !is_pop_out {
                {close_button(pane)}
                {divider()}
            }
            {history_button(pane, ARROW_LEFT, state.can_go_back, t!("No earlier page"), t!("Back"), Pane::go_back)}
            {history_button(pane, ARROW_RIGHT, state.can_go_forward, t!("No forward page"), t!("Forward"), Pane::go_forward)}
            Tooltip {
                label: t!("Reload", context: "Action"),
                keys: "browser.reload",
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: on(&reloads, Pane::reload),
                        class: "p-1.5 text-fg-muted hover:text-fg hover:bg-surface-hover rounded transition-colors",
                        "aria-label": t!("Reload", context: "Action"),
                        ..tip,
                        Icon { icon: ROTATE_CCW, size: 14.0 }
                    }
                },
            }
            input {
                r#type: "text",
                value: "{state.url_input}",
                oninput: move |event| types.type_url(event.value()),
                placeholder: "https://example.com",
                class: "flex-1 bg-surface-input text-fg text-xs px-2 py-1 rounded border border-edge-input focus:outline-none focus:border-accent min-w-0",
                spellcheck: "false",
                "data-testid": "browser-url-input",
            }
            // Enter in the field sends the form.
            button { r#type: "submit", class: "hidden", "aria-hidden": "true", tabindex: "-1" }
            {pin_button(pane, state, project_default)}
            {divider()}
            // One stands in for the other. The zoom is part of the size an agent gave the page, so both would change
            // one value.
            if let Some(viewport) = &state.viewport_override {
                {viewport_chip(pane, viewport, state.zoom_factor)}
            } else {
                {zoom_pill(pane, state.zoom_factor)}
            }
            if let Some(descriptor) = pop_out {
                {divider()}
                PopOutButton { descriptor, label: t!("Open in new window") }
            }
        }
    }
}

fn close_button(pane: &Pane) -> Element {
    let pane = pane.clone();
    rsx! {
        Tooltip {
            label: t!("Close the browser and free its memory. Show reopens the page."),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: on(&pane, Pane::close_browser),
                    class: "flex items-center gap-1.5 px-2 py-1 rounded border border-red-400/30 bg-red-400/10 text-xs text-red-300 hover:bg-red-400/20 hover:text-red-200 transition-colors flex-shrink-0 whitespace-nowrap",
                    "aria-label": t!("Close browser"),
                    "data-testid": "browser-close",
                    ..tip,
                    Icon { icon: CIRCLE_STOP, size: 18.0 }
                    {t!("Close browser")}
                }
            },
        }
    }
}

/// Back or Forward. `nowhere` says why it is off.
fn history_button(
    pane: &Pane,
    icon: IconData,
    is_on: bool,
    nowhere: String,
    name: String,
    go: fn(&Pane),
) -> Element {
    let pane = pane.clone();
    rsx! {
        Tooltip {
            label: tip_label(!is_on, Some(&nowhere), Some(&name)),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: on(&pane, go),
                    disabled: !is_on,
                    class: "p-1.5 text-fg-muted hover:text-fg hover:bg-surface-hover rounded transition-colors disabled:opacity-30 disabled:hover:bg-transparent disabled:hover:text-fg-muted disabled:cursor-default",
                    "aria-label": name.clone(),
                    ..tip,
                    Icon { icon: icon.clone(), size: 14.0 }
                }
            },
        }
    }
}

fn pin_button(pane: &Pane, state: &PaneState, project_default: Option<&str>) -> Element {
    let pane = pane.clone();
    let is_pinning = state.pinning;
    let is_default = project_default.is_some_and(|url| !url.is_empty() && url == state.current_url);
    let (tip, name, look) = if is_default {
        let label = t!("This URL is the project default");
        let look = "bg-accent/15 border-accent/40 text-accent-fg cursor-default";
        (label.clone(), label, look)
    } else {
        (
            t!("Save as project default for all tasks"),
            t!("Save as project default"),
            "bg-surface-input border-edge-input text-fg-muted hover:text-fg hover:bg-surface-hover hover:border-accent/50",
        )
    };
    let (stroke_width, fill) = if is_default {
        (2.0, "currentColor")
    } else {
        (1.75, "none")
    };
    rsx! {
        Tooltip {
            label: tip,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: on(&pane, Pane::save_as_project_default),
                    disabled: is_default || is_pinning,
                    class: "flex items-center justify-center self-stretch aspect-square rounded border transition-colors flex-shrink-0 {look}",
                    "aria-label": name.clone(),
                    "data-testid": "browser-pin-project",
                    ..tip,
                    if is_pinning {
                        Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                    } else {
                        Icon { icon: PIN, size: 14.0, stroke_width, fill }
                    }
                }
            },
        }
    }
}

/// The size an agent gave the page, as the page has it and not as the agent asked for it.
fn viewport_chip(pane: &Pane, viewport: &BrowserViewportOverride, zoom_factor: f64) -> Element {
    let pane = pane.clone();
    let (width, height) = (
        viewport.measured.width.get(),
        viewport.measured.height.get(),
    );
    let zoom_percent = round(zoom_factor * 100.0);
    let is_scaled = (zoom_factor - 1.0).abs() > 0.005;
    rsx! {
        div {
            class: "flex items-stretch h-7 bg-surface-input border border-edge-input rounded overflow-hidden flex-shrink-0",
            "data-testid": "browser-viewport-chip",
            Tooltip {
                label: t!(
                    "An agent set this page to render at {viewportWidth} x {viewportHeight} CSS pixels. Reset to use the pane's own size again.",
                    viewportWidth = width,
                    viewportHeight = height,
                ),
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        class: "flex items-center gap-1 px-2 text-[11px] text-accent whitespace-nowrap tabular-nums",
                        ..tip,
                        Icon { icon: MONITOR, size: 11.0 }
                        {t!("{viewportWidth} x {viewportHeight}", viewportWidth = width, viewportHeight = height)}
                        if is_scaled {
                            span { class: "text-accent/70", {t!("at {zoomPercent}%", zoomPercent = zoom_percent)} }
                        }
                    }
                },
            }
            Tooltip {
                label: t!("Reset this page to the pane's own size"),
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: on(&pane, Pane::clear_viewport),
                        class: "px-2 py-1 text-[11px] text-fg-muted hover:text-fg hover:bg-surface-hover transition-colors border-l border-edge-input",
                        "aria-label": t!("Reset viewport"),
                        "data-testid": "browser-viewport-reset",
                        ..tip,
                        {t!("Reset", context: "Action")}
                    }
                },
            }
        }
    }
}

/// Zoom out or Zoom in.
struct ZoomStep {
    icon: IconData,
    is_at_end: bool,
    at_end: String,
    name: String,
    keys: &'static str,
    test_id: &'static str,
    step: fn(&Pane),
}

fn zoom_step(pane: &Pane, step: ZoomStep) -> Element {
    let pane = pane.clone();
    let ZoomStep {
        icon,
        is_at_end,
        at_end,
        name,
        keys,
        test_id,
        step,
    } = step;
    rsx! {
        Tooltip {
            label: tip_label(is_at_end, Some(&at_end), Some(&name)),
            keys: (!is_at_end).then(|| keys.to_owned()),
            detail: (!is_at_end).then(|| t!("Or Ctrl+scroll wheel")),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: on(&pane, step),
                    disabled: is_at_end,
                    class: "p-1.5 text-fg-muted hover:text-fg hover:bg-surface-hover transition-colors disabled:opacity-30 disabled:hover:bg-transparent disabled:hover:text-fg-muted disabled:cursor-default",
                    "aria-label": name.clone(),
                    "data-testid": test_id,
                    ..tip,
                    Icon { icon: icon.clone(), size: 14.0 }
                }
            },
        }
    }
}

fn zoom_pill(pane: &Pane, zoom_factor: f64) -> Element {
    let resets = pane.clone();
    let zoom_percent = round(zoom_factor * 100.0);
    let zoom_out = ZoomStep {
        icon: ZOOM_OUT,
        is_at_end: zoom_factor <= MIN_ZOOM + ZOOM_SLACK,
        at_end: t!("Already at the smallest zoom"),
        name: t!("Zoom out"),
        keys: "browser.zoomOut",
        test_id: "browser-zoom-out",
        step: Pane::zoom_out,
    };
    let zoom_in = ZoomStep {
        icon: ZOOM_IN,
        is_at_end: zoom_factor >= MAX_ZOOM - ZOOM_SLACK,
        at_end: t!("Already at the largest zoom"),
        name: t!("Zoom in"),
        keys: "browser.zoomIn",
        test_id: "browser-zoom-in",
        step: Pane::zoom_in,
    };
    rsx! {
        div {
            class: "flex items-stretch h-7 bg-surface-input border border-edge-input rounded overflow-hidden",
            "data-testid": "browser-zoom-pill",
            {zoom_step(pane, zoom_out)}
            Tooltip {
                label: t!("Reset zoom to 100%"),
                keys: "browser.zoomReset",
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: on(&resets, Pane::reset_zoom),
                        class: "px-1.5 py-1 text-xs text-fg-muted hover:text-fg hover:bg-surface-hover transition-colors tabular-nums min-w-[3.25rem]",
                        "aria-label": t!("Reset zoom (current {zoomPercent}%)", zoomPercent = zoom_percent),
                        "data-testid": "browser-zoom-reset",
                        ..tip,
                        "{zoom_percent}"
                        "%"
                    }
                },
            }
            {zoom_step(pane, zoom_in)}
        }
    }
}

/// The canvas Mark mode draws on. It lies over the page and gets the mouse only then.
pub(crate) fn ink(
    pane: &Pane,
    canvas: &PageOverlay,
    overlay: &DrawingOverlay,
    is_marking: bool,
) -> Element {
    let on_pointer = |act: fn(&DrawingOverlay, Pointer)| {
        let (canvas, overlay) = (canvas.clone(), overlay.clone());
        move |event: PointerEvent| {
            if let Some(pointer) = event.web().and_then(|event| canvas.pointer_of(&event)) {
                act(&overlay, pointer);
            }
        }
    };
    let (kept, wheels, scrolls) = (canvas.0.clone(), canvas.clone(), pane.clone());
    let (pointer_events, cursor) = if is_marking {
        ("auto", "crosshair")
    } else {
        ("none", "default")
    };
    rsx! {
        canvas {
            onmounted: move |event| kept.keep(&event),
            // A press leaves the keyboard in the note.
            onmousedown: move |event| event.prevent_default(),
            onpointerdown: on_pointer(DrawingOverlay::pointer_down),
            onpointermove: on_pointer(DrawingOverlay::pointer_move),
            onpointerup: on_pointer(DrawingOverlay::pointer_up),
            onpointercancel: on_pointer(DrawingOverlay::pointer_up),
            onpointerleave: on_pointer(DrawingOverlay::pointer_leave),
            onwheel: move |event: WheelEvent| {
                let Some(event) = event.web().filter(|_| is_marking) else {
                    return;
                };
                if let (Some(point), Some(wheel)) = (wheels.point_of(&event), event.dyn_ref()) {
                    scrolls.mark_wheel(wheel, point);
                }
            },
            // `KEEPS_PANE_FOCUS_ATTRIBUTE`
            "data-keeps-pane-focus": "",
            style: "position: absolute; inset: 0px; width: 100%; height: 100%; pointer-events: {pointer_events}; cursor: {cursor};",
            "data-testid": "browser-overlay",
        }
    }
}

/// The bar with Mark and Undo, and what hides a page that has not painted or that stopped.
pub(crate) fn page_covers(pane: &Pane, state: &PaneState, can_undo: bool) -> Element {
    let (moves, toggles, undoes, reloads) = (
        pane.clone(),
        pane.clone(),
        pane.annotations().clone(),
        pane.clone(),
    );
    rsx! {
        AnnotationBar {
            bar: pane.elements().bar.clone(),
            corner: state.bar_corner,
            oncornerchange: move |corner| moves.move_bar(corner),
            mark_active: state.mark_mode,
            can_undo,
            faded: state.stroke_active,
            ontogglemark: move |()| toggles.toggle_mark(),
            onundo: move |()| undoes.undo(),
        }
        if !state.page_ready {
            div {
                class: "absolute inset-0 flex items-center justify-center bg-surface pointer-events-none",
                "data-testid": "browser-pane-page-loading",
                Icon { icon: LOADER_CIRCLE, size: 20.0, class: "animate-spin text-fg-muted" }
            }
        }
        if let Some(kind) = state.crash_kind {
            BrowserCrashedState { kind, onreload: move |()| reloads.reload() }
        }
    }
}

/// What shows that an agent has the page. The first layer takes the mouse from it at once. The second one says so, and
/// fades: slowly when the agent is done, and fast when the user stopped it.
pub(crate) fn agent_layers(
    pane: &Pane,
    bar: BarBox,
    veil: AgentDriveVeilState,
    reason: Option<&str>,
) -> Element {
    let AgentDriveVeilState {
        visible,
        blocking,
        stopped,
    } = veil;
    let block_class = if blocking {
        "opacity-100 pointer-events-auto"
    } else {
        "opacity-0 pointer-events-none"
    };
    let veil_class = match (visible, stopped) {
        (true, _) => "opacity-100 duration-200",
        (false, true) => "opacity-0 duration-100",
        (false, false) => "opacity-0 duration-500",
    };
    let pulse = if visible { "kng-drive-pulse" } else { "" };
    // The words keep clear of the bar in either corner at the bottom.
    let padding = bar.width + 14;
    let height = if bar.height == 0 {
        String::new()
    } else {
        format!(" height: {}px;", bar.height)
    };
    let label = pane.elements().drive_label.clone();
    rsx! {
        div {
            class: "absolute inset-0 cursor-default transition-opacity duration-150 {block_class}",
            "data-testid": "browser-agent-blocking",
            "data-blocking": flag(blocking),
            "aria-hidden": flag(!blocking),
            div { class: "absolute inset-0 ring-2 ring-inset ring-accent/70 {pulse}" }
        }
        div {
            class: "absolute inset-0 pointer-events-none transition-opacity {veil_class}",
            "data-testid": "browser-agent-driving",
            "data-driving": flag(visible),
            "aria-hidden": flag(!visible),
            div { class: "absolute inset-0 bg-[rgb(113_113_122/0.26)]" }
            div {
                class: "absolute inset-x-0 bottom-2 flex items-center justify-center",
                style: "padding-inline: {padding}px;{height}",
                "data-testid": "browser-agent-driving-row",
                span {
                    onmounted: move |event| label.keep(&event),
                    class: "flex min-w-0 items-center gap-1.5 rounded bg-[rgb(9_11_18/0.82)] px-2 py-1 text-[11px] text-fg",
                    "data-testid": "browser-agent-driving-label",
                    span { class: "h-1.5 w-1.5 shrink-0 rounded-full bg-active {pulse}" }
                    span { class: "truncate",
                        if let Some(reason) = reason.filter(|reason| !reason.is_empty()) {
                            {t!("Agent is {driveReason}", driveReason = reason)}
                        } else {
                            {t!("Agent is driving")}
                        }
                    }
                }
            }
        }
    }
}

/// The one note, while there is no annotation.
pub(crate) fn single_note(pane: &Pane, state: &PaneState, overlay: &DrawingOverlay) -> Element {
    let is_sending = state.sending;
    let (types, kept) = (pane.clone(), pane.elements().note.clone());
    let send = {
        let (pane, overlay) = (pane.clone(), overlay.clone());
        move || pane.send(&overlay)
    };
    let enters = send.clone();
    rsx! {
        div { class: "flex items-center gap-2 px-2 py-1.5 border-t border-edge",
            input {
                onmounted: move |event| kept.keep(&event),
                r#type: "text",
                value: "{state.note}",
                oninput: move |event| types.type_note(event.value()),
                onkeydown: move |event| {
                    if event.key() != Key::Enter || event.modifiers().shift() || is_sending {
                        return;
                    }
                    event.prevent_default();
                    enters();
                },
                placeholder: t!("What should the agent do with this?"),
                class: "flex-1 bg-surface-input text-fg text-xs px-2 py-1 rounded border border-edge-input focus:outline-none focus:border-accent min-w-0",
                spellcheck: "true",
                "data-testid": "browser-note-input",
            }
            Tooltip {
                label: t!("Send to agent"),
                detail: t!("Enter in the note also sends"),
                draw: move |tip: Vec<Attribute>| {
                    let send = send.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| send(),
                            disabled: is_sending,
                            class: "flex items-center gap-1 px-3 py-1 text-xs text-accent-on bg-accent-emphasis hover:bg-accent rounded transition-colors disabled:opacity-50",
                            "data-testid": "browser-send",
                            ..tip,
                            if is_sending {
                                Icon { icon: LOADER_CIRCLE, size: 12.0, class: "animate-spin" }
                            } else {
                                Icon { icon: SEND, size: 12.0 }
                            }
                            {t!("Send")}
                        }
                    }
                },
            }
        }
    }
}
