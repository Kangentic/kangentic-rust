//! When a finger was last lifted, for the canvas and for each card by itself.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// How long after a finger the mouse is taken to be made up by the browser.
const AFTER_TOUCH_MS: f64 = 500.0;

/// The original has one zoom for the canvas and one drag for each card, and each of them counts for itself.
#[derive(Debug, Default)]
pub(super) struct TouchesEnded {
    canvas: RefCell<Option<f64>>,
    cards: RefCell<HashMap<Rc<str>, f64>>,
}

impl TouchesEnded {
    /// A finger was lifted from a card, or from the canvas when there is none.
    pub fn note(&self, card: Option<&str>, now: f64) {
        match card {
            Some(key) => drop(self.cards.borrow_mut().insert(key.into(), now)),
            None => drop(self.canvas.replace(Some(now))),
        }
    }

    pub fn is_recent(&self, card: Option<&str>, now: f64) -> bool {
        let ended = match card {
            Some(key) => self.cards.borrow().get(key).copied(),
            None => *self.canvas.borrow(),
        };
        ended.is_some_and(|ended| now - ended < AFTER_TOUCH_MS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Before, a tap anywhere kept the mouse from every card for half a second.
    #[test]
    fn a_tap_keeps_the_mouse_only_from_what_was_tapped() {
        let touches = TouchesEnded::default();
        touches.note(Some("one"), 1000.0);
        assert!(touches.is_recent(Some("one"), 1499.0));
        assert!(!touches.is_recent(Some("one"), 1500.0));
        assert!(!touches.is_recent(Some("two"), 1001.0));
        assert!(!touches.is_recent(None, 1001.0));

        touches.note(None, 2000.0);
        assert!(touches.is_recent(None, 2001.0));
        assert!(!touches.is_recent(Some("one"), 2001.0));
    }
}
