//! When the user last pressed a key in any terminal, so work that can wait does not land between two keys.

use std::cell::Cell;

use serde::Deserialize;

const MODIFIER_KEYS: [&str; 6] = ["Shift", "Control", "Alt", "Meta", "AltGraph", "CapsLock"];

/// The parts of a key press that count.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the modifiers of the page's event"
)]
pub struct TerminalKeydown {
    /// The page's name of the key.
    pub key: String,
    pub ctrl_key: bool,
    pub alt_key: bool,
    pub meta_key: bool,
    /// AltGr, which some layouts need for characters such as `@`.
    pub alt_graph: bool,
}

/// The typing in one window's terminals.
#[derive(Debug)]
pub struct TerminalTyping {
    last_key_at: Cell<f64>,
}

impl Default for TerminalTyping {
    fn default() -> Self {
        Self {
            last_key_at: Cell::new(f64::NEG_INFINITY),
        }
    }
}

impl TerminalTyping {
    /// Records a key pressed in a terminal. A modifier alone is not typing, and a shortcut ends the typing.
    /// Alt with one character is typing too: that is how Option types them on a Mac.
    pub fn note_terminal_keydown(&self, event: &TerminalKeydown, now: f64) {
        if MODIFIER_KEYS.contains(&event.key.as_str()) {
            return;
        }
        let has_command = event.ctrl_key || event.meta_key;
        let alt_types_character = event.alt_key && !has_command && event.key.chars().count() == 1;
        let is_shortcut =
            (has_command || event.alt_key) && !event.alt_graph && !alt_types_character;
        self.last_key_at
            .set(if is_shortcut { f64::NEG_INFINITY } else { now });
    }

    /// Ends the typing. Call it for a pointer press anywhere in the window, before anything else sees that: the
    /// user has moved on.
    pub fn note_pointer_down(&self) {
        self.last_key_at.set(f64::NEG_INFINITY);
    }

    /// Milliseconds since the last key. Infinite before the first one and after a pointer press.
    #[must_use]
    pub fn ms_since_keydown(&self, now: f64) -> f64 {
        now - self.last_key_at.get()
    }
}
