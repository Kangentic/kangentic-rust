//! What a viewer does that is made wider by hand: it stays inline, however wide it gets, until something else than its
//! size asks for both texts side by side. A port of that part of `diffEditorWidget.js` and `diffEditorOptions.js`.

use std::rc::Weak;

use super::diff::{State, act};
use super::dom::listen::Order;
use super::dom::timer::Timer;
use super::{Error, window};
use crate::view::draw::shape::Resize;

/// How long after the last change of its size it still counts as the same, in milliseconds.
const REST: i32 = 200;

/// A size that is changing.
#[derive(Default)]
pub(super) struct Resizing {
    pub size: Resize,
    ending: Option<Timer>,
}

impl State {
    pub(super) fn listen_to_resizes(&mut self) -> Result<(), Error> {
        let window = window()?;
        self.hear(
            &window,
            "resize",
            Order::Usual,
            |state, _: &web_sys::Event| {
                state.resizing.size.window_changes += 1;
                state.end_resizing_later()
            },
        );
        for name in ["mousedown", "touchstart"] {
            self.hear(&window, name, Order::First, |state, _: &web_sys::Event| {
                state.resizing.size.is_down = true;
                Ok(())
            });
        }
        for name in ["mouseup", "touchend", "touchcancel"] {
            self.hear(&window, name, Order::First, |state, _: &web_sys::Event| {
                if state.resizing.size.is_down {
                    state.resizing = Resizing::default();
                }
                Ok(())
            });
        }
        Ok(())
    }

    fn end_resizing_later(&mut self) -> Result<(), Error> {
        let itself = Weak::clone(&self.itself);
        self.resizing.ending = Some(Timer::after(REST, move || {
            act(&itself, |state| {
                if state.resizing.size.is_down {
                    return state.end_resizing_later();
                }
                state.resizing = Resizing::default();
                Ok(())
            });
        })?);
        Ok(())
    }

    /// Decides whether it stays inline at a new width: `setWidth`.
    pub(super) fn see_width(&mut self, old: f64, new: f64) -> Result<(), Error> {
        if old.total_cmp(&new).is_ne() {
            let stays = self.resizing.size.stays_inline(old, new, &self.options);
            self.stays_inline = stays.unwrap_or(self.stays_inline);
            self.end_resizing_later()?;
        }
        Ok(())
    }
}
