//! Closes the windows of a layer when the person clicks outside them, on something that is no control.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::use_hook;
use kangentic_shared_types::WindowLightDismiss;
use kangentic_ui_common::backdrop_press::is_press_on_toast;
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_hooks::reactive::{use_effect_with, use_store};
use kangentic_ui_stores_board::Subscription;
use wasm_bindgen::JsCast;
use web_sys::{Element, Event};

use crate::app::use_windows_app;
use crate::context::use_window_manager;
use crate::dnd::gesture_page::Pointer;
use crate::light_dismiss::resolve_light_dismiss_targets;
use crate::store::window_close_registry::WindowClosers;
use crate::store::window_store::WindowManager;

/// The layer that a `[data-dismiss-layer]` part of the page belongs to. The Agent Monitor covers the board, so a
/// click on it closes none of the board's windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DismissScope {
    Board,
    Monitor,
    KnowledgeGraph,
    Workflows,
}

impl DismissScope {
    /// The value of the attribute.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Board => "board",
            Self::Monitor => "monitor",
            Self::KnowledgeGraph => "knowledge-graph",
            Self::Workflows => "workflows",
        }
    }
}

/// A press that was ever farther than this from where it began is a drag, in pixels. The Workflows canvas pans by the
/// same number, so that a press there closes or pans and never both.
pub const CLICK_DRAG_THRESHOLD_PX: f64 = 4.0;

/// Controls, a running terminal, and what is marked as no empty space. `[role="button"]` is not here: every
/// column of the board has it.
const EXCLUDED_CONTROL_SELECTOR: &str =
    r#"button, a, input, textarea, select, [contenteditable="true"], [data-no-dismiss], .xterm"#;

/// What is asked of the element under the pointer.
pub trait PressTarget {
    /// Whether it or something around it matches.
    fn is_in(&self, selector: &str) -> bool;
    /// `data-dismiss-layer` of the nearest element that has one.
    fn dismiss_layer(&self) -> Option<String>;
    /// The computed cursor. The browser has to work out the styles for it.
    fn cursor(&self) -> String;
}

impl PressTarget for Element {
    fn is_in(&self, selector: &str) -> bool {
        self.closest(selector).is_ok_and(|found| found.is_some())
    }

    fn dismiss_layer(&self) -> Option<String> {
        let root = self.closest("[data-dismiss-layer]").ok().flatten()?;
        root.get_attribute("data-dismiss-layer")
    }

    fn cursor(&self) -> String {
        let style =
            page::window().and_then(|window| window.get_computed_style(self).ok().flatten());
        style
            .and_then(|style| style.get_property_value("cursor").ok())
            .unwrap_or_default()
    }
}

/// Whether it is empty space of this layer: no window, no card, no control, and nothing with a hand for a cursor.
fn is_dismissible_dead_area(target: Option<&impl PressTarget>, scope: DismissScope) -> bool {
    target.is_some_and(|target| {
        !target.is_in("[data-window-layer-root]")
            && !target.is_in("[data-task-id]")
            && !target.is_in(EXCLUDED_CONTROL_SELECTOR)
            && target.dismiss_layer().as_deref() == Some(scope.name())
            && target.cursor() != "pointer"
    })
}

/// The pointer of an event, and the element it is over.
fn pointer_of(event: &Event) -> Option<(Pointer, Option<Element>)> {
    let target = event.target().and_then(|target| target.dyn_into().ok());
    Some((Pointer::of(event)?, target))
}

fn is_past_click(pointer: Pointer, start: Pointer) -> bool {
    (pointer.x - start.x).hypot(pointer.y - start.y) > CLICK_DRAG_THRESHOLD_PX
}

#[derive(Debug, Clone, Copy)]
struct PendingPress {
    start: Pointer,
    /// A menu or a dialog was open when it began, so it closes that and no window.
    dismissable_layer_was_open: bool,
}

/// Tells a click on empty space from every other press.
#[derive(Debug, Default)]
pub struct DeadSpaceClicks(Cell<Option<PendingPress>>);

impl DeadSpaceClicks {
    /// `is_layer_open` is asked now, because a menu closes itself before the release.
    pub fn down(
        &self,
        pointer: Pointer,
        target: Option<&impl PressTarget>,
        scope: DismissScope,
        is_layer_open: impl FnOnce() -> bool,
    ) {
        let starts = pointer.button == 0 && is_dismissible_dead_area(target, scope);
        self.0.set(starts.then(|| PendingPress {
            start: pointer,
            dismissable_layer_was_open: is_layer_open(),
        }));
    }

    pub fn moved(&self, pointer: Pointer) {
        let pending = self.0.get();
        if pending.is_some_and(|press| {
            press.start.id == pointer.id && is_past_click(pointer, press.start)
        }) {
            self.0.set(None);
        }
    }

    /// Whether the press that ends here was a click on empty space.
    pub fn up(
        &self,
        pointer: Pointer,
        target: Option<&impl PressTarget>,
        scope: DismissScope,
    ) -> bool {
        let press = self.0.take().filter(|press| {
            press.start.id == pointer.id
                && !press.dismissable_layer_was_open
                && !is_past_click(pointer, press.start)
        });
        press.is_some() && is_dismissible_dead_area(target, scope)
    }

    /// The browser took the pointer for itself, and no release comes.
    pub fn cancel(&self) {
        self.0.set(None);
    }
}

/// Asks the windows to close that a click on empty space closes.
pub fn close_by_click(policy: WindowLightDismiss, layer: &WindowManager, closers: &WindowClosers) {
    let state = layer.get();
    let focused = state.focused_window_id.as_deref();
    for id in resolve_light_dismiss_targets(policy, &state.windows, focused) {
        closers.request_close(&id);
    }
}

/// Call it once in each layer, below its provider. How many windows a click closes is a setting, and a window with
/// changes that are not saved asks first.
pub fn use_click_outside_to_close(scope: DismissScope) {
    let app = use_windows_app();
    let layer = use_window_manager().manager;
    let clicks = use_hook(|| Rc::new(DeadSpaceClicks::default()));
    // A setting this version does not know closes nothing.
    let policy = use_store(&app.configs, |state| {
        let policy = state.config.window_light_dismiss.known();
        policy.unwrap_or(WindowLightDismiss::Off)
    });
    use_effect_with((policy, scope), move |&(policy, scope)| {
        let document = page::document().filter(|_| policy != WindowLightDismiss::Off)?;
        let down = {
            let (clicks, app, page) = (Rc::clone(&clicks), app.clone(), document.clone());
            Listener::bubble(&document, "pointerdown", move |event| {
                if is_press_on_toast(&event) {
                    clicks.cancel();
                } else if let Some((pointer, target)) = pointer_of(&event) {
                    clicks.down(pointer, target.as_ref(), scope, || {
                        let menu = page.query_selector("[data-dismissable-layer]");
                        menu.is_ok_and(|menu| menu.is_some()) || app.overlays.is_any_overlay_open()
                    });
                }
            })
        };
        let moved = {
            let clicks = Rc::clone(&clicks);
            Listener::bubble(&document, "pointermove", move |event| {
                if let Some((pointer, _)) = pointer_of(&event) {
                    clicks.moved(pointer);
                }
            })
        };
        let up = {
            let clicks = Rc::clone(&clicks);
            Listener::bubble(&document, "pointerup", move |event| {
                let released = pointer_of(&event);
                if released
                    .is_some_and(|(pointer, target)| clicks.up(pointer, target.as_ref(), scope))
                {
                    close_by_click(policy, &layer, &app.layers.closers);
                }
            })
        };
        let cancel = Listener::bubble(&document, "pointercancel", move |_| clicks.cancel());
        Some(Subscription::new(move || drop((down, moved, up, cancel))))
    });
}
