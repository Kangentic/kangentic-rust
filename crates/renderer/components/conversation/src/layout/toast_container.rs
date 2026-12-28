//! The toasts of a window: `ToastContainer.tsx`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::page::{
    ElementRef, Frame, Listener, all_in, document, use_element_ref, window,
};
use kangentic_ui_hooks::reactive::{use_followed, use_store};
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores_board::screen::use_effect_on;

use super::toast_item::ToastItem;
use crate::app::{LayoutApp, use_layout_app};
use crate::page::{PassiveListener, place_of};

/// Above the status bar of the main window.
const MAIN_WINDOW_BOTTOM_OFFSET_PX: u32 = 40;

/// Holds the countdown of each toast the pointer is over. The toasts let clicks through, so they hear no pointer
/// themselves, and the window's is compared with where they are.
struct HoverHold {
    app: LayoutApp,
    container: ElementRef,
    last_point: Cell<Option<(f64, f64)>>,
    hovered: RefCell<Vec<String>>,
    is_on: Cell<bool>,
    is_waiting: Cell<bool>,
    frame: RefCell<Option<Frame>>,
}

impl HoverHold {
    fn apply(&self) {
        let mut now_hovered = Vec::new();
        if let Some((x, y)) = self.last_point.get()
            && let Some(container) = self.container.get()
        {
            for card in all_in(&container, "[data-toast-id]") {
                let around = card.get_bounding_client_rect();
                let is_over = x >= around.left()
                    && x <= around.right()
                    && y >= around.top()
                    && y <= around.bottom();
                if is_over {
                    now_hovered.push(card.get_attribute("data-toast-id").unwrap_or_default());
                }
            }
        }
        let now = self.app.clock.now().into();
        let before = self.hovered.replace(now_hovered.clone());
        for id in before.iter().filter(|id| !now_hovered.contains(id)) {
            self.app
                .toasts
                .set(|toasts| toasts.release_countdown(id, now));
        }
        for id in now_hovered.iter().filter(|id| !before.contains(id)) {
            self.app.toasts.set(|toasts| toasts.hold_countdown(id, now));
        }
    }

    fn move_to(self: &Rc<Self>, point: Option<(f64, f64)>) {
        self.last_point.set(point);
        if self.is_waiting.replace(true) {
            return;
        }
        let this = Rc::clone(self);
        self.frame.replace(Frame::new(move || {
            this.is_waiting.set(false);
            this.apply();
        }));
    }

    fn leave(&self) {
        self.last_point.set(None);
        self.apply();
    }

    /// Follows the pointer until what comes back is dropped.
    fn follow(self: &Rc<Self>) -> Option<Subscription> {
        let (window, root) = (window()?, document()?.document_element()?);
        self.is_on.set(true);
        let this = Rc::clone(self);
        let moves = PassiveListener::new(&window, "pointermove", move |event| {
            this.move_to(place_of(&event))
        });
        let this = Rc::clone(self);
        let blurs = Listener::bubble(&window, "blur", move |_| this.leave());
        let this = Rc::clone(self);
        let leaves = Listener::bubble(&root, "pointerleave", move |_| this.leave());
        let this = Rc::clone(self);
        Some(Subscription::new(move || {
            drop((moves, blurs, leaves));
            this.frame.take();
            this.is_waiting.set(false);
            this.leave();
            this.is_on.set(false);
        }))
    }
}

fn use_hover_hold(app: &LayoutApp, container: &ElementRef, active: bool, toast_count: usize) {
    let hold = use_hook(|| {
        Rc::new(HoverHold {
            app: app.clone(),
            container: container.clone(),
            last_point: Cell::default(),
            hovered: RefCell::default(),
            is_on: Cell::default(),
            is_waiting: Cell::default(),
            frame: RefCell::default(),
        })
    });
    use_effect_on(active, {
        let hold = Rc::clone(&hold);
        move |active| active.then(|| hold.follow())
    });
    // A toast that came or went moved the others.
    use_effect_on(toast_count, move |_| {
        if hold.is_on.get() {
            hold.apply();
        }
    });
}

#[component]
pub fn ToastContainer(
    /// How far above the edge of the window the last one ends.
    #[props(default = MAIN_WINDOW_BOTTOM_OFFSET_PX)]
    bottom_offset_px: u32,
) -> Element {
    let app = use_layout_app();
    let toasts = use_store(app.toasts.store(), |state| state.toasts.clone());
    let gate = use_outside().overlay_gate();
    let overlay_open = {
        let followed = gate.clone();
        use_followed(
            move |changed| {
                let registration = followed.subscribe(changed);
                vec![Subscription::new(move || drop(registration))]
            },
            move || gate.is_any_overlay_open(),
        )
    };
    let container = use_element_ref();
    let has_timed_toast = toasts.iter().any(|toast| !toast.persistent);
    use_hover_hold(&app, &container, has_timed_toast, toasts.len());
    let dismiss = use_callback(move |id: String| {
        app.toasts.set(|toasts| toasts.dismiss_toast(&id));
    });
    if toasts.is_empty() {
        return VNode::empty();
    }
    rsx! {
        div {
            onmounted: move |event| container.keep(&event),
            role: "status",
            "aria-live": "polite",
            "inert": overlay_open.then_some(kangentic_ui_kit::INERT),
            "data-toast-gate": if overlay_open { "closed" } else { "open" },
            class: "pointer-events-none fixed right-3 z-[60] flex flex-col items-end gap-2",
            style: "bottom:{bottom_offset_px}px",
            for toast in toasts.iter() {
                ToastItem {
                    key: "{toast.id}",
                    toast: toast.clone(),
                    on_dismiss: dismiss,
                    interactive: !overlay_open,
                }
            }
        }
    }
}
