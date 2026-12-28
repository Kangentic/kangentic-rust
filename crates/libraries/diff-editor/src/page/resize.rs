//! What a viewer does that is made wider by hand: it stays inline, however wide it gets, until something else than its
//! size asks for both texts side by side. A port of that part of `diffEditorWidget.js` and `diffEditorOptions.js`.

use std::rc::Weak;

use super::diff::{INLINE_UP_TO, State, act};
use super::listen::Order;
use super::timer::Timer;
use super::{Error, window};

/// How long after the last change of its size it still counts as the same, in milliseconds.
const REST: i32 = 200;

/// A size that is changing.
#[derive(Default)]
pub(super) struct Resizing {
    /// How wide it was before.
    from: Option<f64>,
    by_pointer: bool,
    /// How often the window changed its size. Once is no drag.
    window_changes: usize,
    is_down: bool,
    ending: Option<Timer>,
}

impl State {
    pub(super) fn listen_to_resizes(&mut self) -> Result<(), Error> {
        let window = window()?;
        self.listen(
            &window,
            "resize",
            Order::Usual,
            |state, _: &web_sys::Event| {
                state.resizing.window_changes += 1;
                state.end_resizing_later()
            },
        )?;
        for name in ["mousedown", "touchstart"] {
            self.listen(&window, name, Order::First, |state, _: &web_sys::Event| {
                state.resizing.is_down = true;
                Ok(())
            })?;
        }
        for name in ["mouseup", "touchend", "touchcancel"] {
            self.listen(&window, name, Order::First, |state, _: &web_sys::Event| {
                if state.resizing.is_down {
                    state.resizing = Resizing::default();
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    fn end_resizing_later(&mut self) -> Result<(), Error> {
        let itself = Weak::clone(&self.itself);
        self.resizing.ending = Some(Timer::after(REST, move || {
            act(&itself, |state| {
                if state.resizing.is_down {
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
        let mut by_hand_from = None;
        if old.total_cmp(&new).is_ne() {
            let resizing = &mut self.resizing;
            let from = *resizing.from.get_or_insert(old);
            resizing.by_pointer |= resizing.is_down;
            if resizing.by_pointer || resizing.window_changes > 1 {
                by_hand_from = Some(from);
            }
            self.end_resizing_later()?;
        }
        if new <= INLINE_UP_TO {
            self.stays_inline = false;
        } else if by_hand_from.is_some_and(|from| from <= INLINE_UP_TO)
            && self.options.is_side_by_side
            && self.options.is_inline_when_narrow
        {
            self.stays_inline = true;
        }
        Ok(())
    }
}
