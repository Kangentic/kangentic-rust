//! A long list, drawn in pieces, so that the press that opens it is answered first. The original draws it whole.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_page::effects::use_effect_on;

use crate::page::{self, Frame, Timeout};

/// How many of `count` things to draw now: `piece` of them at once, and as many more after each frame that was shown.
/// Outside a browser it is all of them.
#[must_use]
pub fn use_in_pieces(count: usize, piece: usize) -> usize {
    let mut limit = use_signal(|| piece);
    let now = limit();
    let is_left = now < count;
    use_effect_on((now, is_left), move |(_, is_left)| {
        // A frame calls back before it is drawn, and the timer after it.
        let after_it = Rc::new(RefCell::new(None::<Timeout>));
        let frame = is_left.then(|| {
            let after_it = Rc::clone(&after_it);
            Frame::new(move || {
                after_it.replace(Timeout::new(0, move || limit.set(now + piece)));
            })
        });
        (frame, after_it)
    });
    if page::window().is_none() {
        count
    } else {
        now.min(count)
    }
}
