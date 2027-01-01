use std::rc::Rc;

use crate::components::pane_focus::KEEPS_PANE_FOCUS_ATTRIBUTE;
use dioxus::prelude::*;
use kangentic_ui_common::overlays::overlay_phase::{OverlayVariant, use_overlay_phase};
use kangentic_ui_common::page::{self, ElementRef, Listener, WebEvent, use_element_ref};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{use_effect_after_children, use_effect_on};
use wasm_bindgen::JsCast;

use super::window_content::WindowContent;
use super::window_resize_handles::WindowResizeHandles;
use crate::app::use_windows_app;
use crate::context::use_window_manager;
use crate::dnd::gesture_page::{change_layout, length};
use crate::dnd::use_window_drag::use_window_drag;
use crate::dnd::use_window_resize::use_window_resize;
use crate::store::geometry::{ContainerSize, PixelRect, fractional_to_pixels};
use crate::store::types::{FractionalRect, ManagedWindow, WindowState};

/// What takes the keyboard itself, or has text to select.
const TAKES_THE_PRESS: [&str; 4] = [
    "button, a, input, textarea, select, [role=\"button\"], [role=\"menuitem\"], [contenteditable=\"true\"]",
    ".xterm",
    "[data-testid=\"conversation-view\"]",
    "webview",
];

/// The part of the layer that a window covers.
fn frame_rect(
    window: &ManagedWindow,
    container: ContainerSize,
    tiled: Option<PixelRect>,
    fills_layer: bool,
) -> PixelRect {
    let tiled = tiled.filter(|_| window.state == WindowState::Tiled);
    match tiled {
        _ if fills_layer || window.state == WindowState::Maximized => {
            fractional_to_pixels(FractionalRect::FULL, container)
        }
        Some(tiled) => tiled,
        None => fractional_to_pixels(window.geometry, container),
    }
}

/// Keeps the keyboard in the window's terminal when the person presses something that has no use for it.
fn keep_terminal_focus(event: &web_sys::Event, frame: &ElementRef) {
    let target = event
        .target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok());
    let Some(target) = target else {
        return;
    };
    // The selectors are ours, and each of them can be read.
    let is_in = |selector: &str| target.closest(selector).ok().flatten().is_some();
    let keeps_focus = format!("[{KEEPS_PANE_FOCUS_ATTRIBUTE}]");
    if TAKES_THE_PRESS.into_iter().any(is_in) || is_in(&keeps_focus) {
        return;
    }
    event.prevent_default();
    let terminal = frame
        .get()
        .and_then(|frame| frame.query_selector(".xterm-helper-textarea").ok()?);
    if let Some(terminal) = terminal {
        page::focus(&terminal);
    }
}

/// One window: its place, its edges, and the way it comes and goes.
#[component]
pub fn WindowFrame(
    window: Shared<ManagedWindow>,
    container_size: ContainerSize,
    overlay: ElementRef,
    /// Its place among the tiles, for a tiled window.
    tiled_rect: Option<PixelRect>,
) -> Element {
    let app = use_windows_app();
    let context = use_window_manager();
    let (manager, layer) = (context.manager, context.layer);
    let frame = use_element_ref();
    let host_arranged = layer.host_arranged;
    let id = window.id.clone();

    let is_focused = use_store(manager.store(), {
        let id = id.clone();
        move |state| state.focused_window_id.as_deref() == Some(&id)
    });
    let shows_focus_border = use_store(manager.store(), move |state| {
        !host_arranged || (state.expanded_window_id.is_none() && state.windows.len() > 1)
    });
    let expanded_window_id = use_store(manager.store(), move |state| {
        state.expanded_window_id.clone().filter(|_| host_arranged)
    });
    let is_expanded = expanded_window_id.as_ref() == Some(&id);
    let is_behind_expanded = expanded_window_id.is_some() && !is_expanded;

    let finish_close = {
        let (manager, layer, id, frame) = (
            manager.clone(),
            Rc::clone(&layer),
            id.clone(),
            frame.clone(),
        );
        let page = app.gestures();
        move || {
            let current = manager.get().window(&id).cloned();
            let Some(current) = current.filter(|current| !current.parked) else {
                return;
            };
            let is_tiled = current.state == WindowState::Tiled;
            let should_park = layer.should_park_on_close;
            let park_or_drop = {
                let manager = manager.clone();
                move || {
                    if should_park.is_some_and(|should_park| should_park.call(current.clone())) {
                        manager.park_window(&current.id);
                    } else {
                        manager.close_window(&current.id);
                    }
                }
            };
            if is_tiled {
                change_layout(page.pane(&frame).as_ref(), park_or_drop);
            } else {
                park_or_drop();
            }
        }
    };
    let overlay_phase = use_overlay_phase(
        OverlayVariant::Dialog,
        window.skip_enter_animation,
        finish_close,
    );
    // A parked window that is shown again must not still be on its way out.
    use_effect_on(window.parked, move |is_parked| {
        if *is_parked {
            overlay_phase.mark_visible();
        }
    });
    let request_close = use_callback(move |()| overlay_phase.request_close());

    let drag = use_window_drag(&id, &frame, &overlay);
    let resize = use_window_resize(&id, &frame, &overlay);
    let title_bar_pointer_down = {
        let drag = drag.clone();
        use_callback(move |event: PointerEvent| drag.title_bar_pointer_down(&event))
    };
    let release = {
        let (drag, resize) = (drag.clone(), resize.clone());
        use_callback(move |event: PointerEvent| {
            drag.frame_pointer_up(&event);
            resize.handle_pointer_up(&event);
        })
    };
    let press_handle = {
        let resize = resize.clone();
        move |(direction, event): (_, PointerEvent)| resize.handle_pointer_down(direction, &event)
    };

    // The original hears both on the way down (`onPointerDownCapture`), which Dioxus has no handler for. A menu of
    // this window that is drawn at the end of the page is not in the frame's element, so those come bubbling.
    let focus = {
        let (manager, id) = (manager.clone(), id.clone());
        use_callback(move |()| manager.focus_window(&id))
    };
    use_effect_after_children((), {
        let frame = frame.clone();
        move |()| {
            let element = frame.get()?;
            let press = Listener::capture(&element, "pointerdown", move |_| focus.call(()));
            let mouse = Listener::capture(&element, "mousedown", move |event| {
                keep_terminal_focus(&event, &frame);
            });
            Some((press, mouse))
        }
    });
    let is_outside = {
        let frame = frame.clone();
        move |event: &web_sys::Event| !frame.contains(page::target_node(event).as_ref())
    };
    let press_outside = {
        let is_outside = is_outside.clone();
        move |event: PointerEvent| {
            if event.web().is_some_and(|event| is_outside(&event)) {
                focus.call(());
            }
        }
    };
    let mouse_outside = {
        let frame = frame.clone();
        move |event: MouseEvent| {
            if let Some(event) = event.web().filter(|event| is_outside(event)) {
                keep_terminal_focus(&event, &frame);
            }
        }
    };

    let is_maximized = window.state == WindowState::Maximized;
    let is_tiled = window.state == WindowState::Tiled;
    let rect = frame_rect(
        &window,
        container_size,
        tiled_rect,
        is_expanded || is_behind_expanded,
    );
    let is_hidden = window.is_dormant() || is_behind_expanded;
    let resizes = app.resizes.clone();
    use_effect_on((rect.width, rect.height, window.state), move |_| {
        resizes.schedule()
    });

    let focus_border = if shows_focus_border {
        "focus-within:border-accent/40"
    } else {
        ""
    };
    let corners = if is_maximized || is_tiled || host_arranged {
        "rounded-none"
    } else {
        "rounded-lg"
    };
    let shadow = if is_tiled || host_arranged {
        ""
    } else {
        "shadow-2xl"
    };
    let animation = overlay_phase.content_class();
    let (mounted, animated) = (frame.clone(), frame);
    rsx! {
        div {
            onmounted: move |event| mounted.keep(&event),
            onpointerdown: press_outside,
            onmousedown: mouse_outside,
            onpointermove: move |event| {
                drag.frame_pointer_move(&event);
                resize.handle_pointer_move(&event);
            },
            onpointerup: move |event| release.call(event),
            onpointercancel: move |event| release.call(event),
            onanimationend: move |event| overlay_phase.animation_ended(&event, &animated),
            position: "absolute",
            left: length(rect.left),
            top: length(rect.top),
            width: length(rect.width),
            height: length(rect.height),
            z_index: "{window.z_index}",
            opacity: is_hidden.then_some("0"),
            pointer_events: is_hidden.then_some("none"),
            "aria-hidden": is_hidden.then_some("true"),
            "inert": is_hidden.then_some(kangentic_ui_kit::INERT),
            "data-expanded": is_expanded.then_some("true"),
            class: "pointer-events-auto group bg-surface-raised border border-edge {focus_border} {corners} {shadow} flex flex-col overflow-hidden {animation}",
            "data-testid": "window-frame-{id}",
            WindowContent {
                window: window.clone(),
                is_focused,
                is_maximized,
                title_bar_pointer_down,
                request_close,
            }
            if !is_maximized && !is_tiled && !host_arranged {
                WindowResizeHandles { window_id: id.clone(), onpress: press_handle }
            }
        }
    }
}
