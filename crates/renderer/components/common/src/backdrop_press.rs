//! What a press on an overlay's backdrop does, and what one on a toast does not: `src/renderer/utils/backdrop-press.ts`
//! of the desktop app after 0.74.0.
//!
//! A toast lets most presses through, so that the button of a dialog under it still works. Over empty space the press
//! then hits whatever is behind the toast. What closes on a click outside of it asks [`is_press_on_toast`] first, or a
//! near miss of a toast's X closes it. A menu does not ask: it closes on any press outside of it.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use web_sys::Element as WebElement;

use crate::page::{self, ElementRef, WebEvent as _, place_of};

/// The sides of an element in the window.
#[derive(Debug, Clone, Copy)]
struct Sides {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
}

impl Sides {
    fn of(element: &WebElement) -> Self {
        let around = element.get_bounding_client_rect();
        Self {
            left: around.left(),
            right: around.right(),
            top: around.top(),
            bottom: around.bottom(),
        }
    }

    /// A point on an edge counts.
    fn hold(self, (x, y): (f64, f64)) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }
}

/// The ids of the toasts below `root` that are drawn at a point of the window.
///
/// It goes by where the toasts are, because no event names one that lets the pointer through.
#[must_use]
pub fn toast_ids_at_point(point: (f64, f64), root: &WebElement) -> Vec<String> {
    let cards = page::all_in(root, "[data-toast-id]").into_iter();
    cards
        .filter(|card| Sides::of(card).hold(point))
        .map(|card| card.get_attribute("data-toast-id").unwrap_or_default())
        .collect()
}

/// Whether a mouse or pointer event was on a toast.
#[must_use]
pub fn is_press_on_toast(event: &web_sys::Event) -> bool {
    let root = page::document().and_then(|page| page.document_element());
    let (Some(point), Some(root)) = (place_of(event), root) else {
        return false;
    };
    !toast_ids_at_point(point, &root).is_empty()
}

/// Tells a click on the backdrop from a drag that only ends there, such as one that marks text in the dialog.
#[derive(Debug, Default)]
struct Press {
    is_armed: Cell<bool>,
}

impl Press {
    /// Whether the press is on a toast. Its default is then prevented, which keeps the keyboard in the field where
    /// somebody types.
    fn down(&self, is_on_backdrop: bool, is_on_toast: impl FnOnce() -> bool) -> bool {
        let is_on_toast = is_on_backdrop && is_on_toast();
        self.is_armed.set(is_on_backdrop && !is_on_toast);
        is_on_toast
    }

    /// Whether the click is done. As in the original, nobody asks here whether the button went up over a toast.
    fn up(&self, is_on_backdrop: bool) -> bool {
        self.is_armed.take() && is_on_backdrop
    }
}

/// What an overlay's backdrop needs to hear a click on itself.
#[derive(Clone, PartialEq)]
pub struct BackdropPress {
    /// Keep the backdrop's own element in it, with `onmounted`.
    pub backdrop: ElementRef,
    pub onmousedown: Callback<MouseEvent>,
    pub onmouseup: Callback<MouseEvent>,
}

/// Calls `onpress` for a click that begins and ends on the backdrop itself, and did not begin on a toast over it.
pub fn use_backdrop_press(mut onpress: impl FnMut() + 'static) -> BackdropPress {
    let backdrop = page::use_element_ref();
    let press = use_hook(|| Rc::new(Press::default()));
    let onpress = use_callback(move |()| onpress());
    let is_on_backdrop = {
        let backdrop = backdrop.clone();
        move |event: &web_sys::Event| {
            let target = page::target_node(event);
            target.is_some() && target == backdrop.get().map(Into::into)
        }
    };
    let onmousedown = use_callback({
        let (press, is_on_backdrop) = (Rc::clone(&press), is_on_backdrop.clone());
        move |event: MouseEvent| {
            let Some(web) = event.web() else {
                return;
            };
            if press.down(is_on_backdrop(&web), || is_press_on_toast(&web)) {
                event.prevent_default();
            }
        }
    });
    let onmouseup = use_callback(move |event: MouseEvent| {
        let is_on_backdrop = event.web().is_some_and(|web| is_on_backdrop(&web));
        if press.up(is_on_backdrop) {
            onpress.call(());
        }
    });
    BackdropPress {
        backdrop,
        onmousedown,
        onmouseup,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: Sides = Sides {
        left: 10.5,
        right: 20.0,
        top: 30.0,
        bottom: 40.25,
    };

    #[test]
    fn a_toast_is_hit_up_to_its_edges_and_no_further() {
        for inside in [(10.5, 30.0), (20.0, 40.25), (15.0, 35.0)] {
            assert!(CARD.hold(inside), "{inside:?}");
        }
        for outside in [(10.4, 35.0), (20.1, 35.0), (15.0, 29.9), (15.0, 40.3)] {
            assert!(!CARD.hold(outside), "{outside:?}");
        }
    }

    #[test]
    fn a_click_on_the_backdrop_counts_once() {
        let press = Press::default();
        assert!(!press.down(true, || false), "no toast is there");
        assert!(press.up(true));
        assert!(!press.up(true), "a release without a press");
    }

    #[test]
    fn a_drag_out_of_the_dialog_or_into_it_is_no_click() {
        let press = Press::default();
        assert!(!press.down(false, || true), "the dialog is under the toast");
        assert!(!press.up(true));
        assert!(!press.down(true, || false));
        assert!(!press.up(false));
        assert!(!press.up(true), "the press is over");
    }

    #[test]
    fn a_press_on_a_toast_is_no_click_and_leaves_the_keyboard_where_it_is() {
        let press = Press::default();
        assert!(press.down(true, || true));
        assert!(!press.up(true));
    }
}
