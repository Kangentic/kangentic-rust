//! Keys, an input method, pasted text and focus.

use super::{Effect, Outcome, Timer, View};
use crate::input::compose::{KeyInText, Later, TextBox};
use crate::input::keys::{Action, Key, press};
use crate::input::{Held, Platform, paste};

/// The marks that keep unfinished text left to right in a box that is laid out right to left.
const LEFT_TO_RIGHT: char = '\u{200e}';

impl View {
    /// Whether the keys held type a character of their own, such as `@` on many keyboards.
    fn is_typing_character(&self, held: Held) -> bool {
        match self.platform {
            Platform::Mac => held.alt && !held.ctrl && !held.meta,
            Platform::Windows => (held.alt && held.ctrl && !held.meta) || held.alt_graph,
            Platform::Linux => false,
        }
    }

    /// A key went down. `is_allowed` is false when the page used the key for something of its own.
    pub fn key_down(&mut self, key: &Key<'_>, text_box: &TextBox, is_allowed: bool) -> Outcome {
        if !key.is_modifier() {
            self.key_down_seen = true;
        }
        if !is_allowed {
            return Outcome::LEFT;
        }
        match self.composition.key_down(key.number, text_box) {
            KeyInText::Taken(later) => {
                if let Some(later) = later {
                    self.read_text_later(later);
                }
                self.follow_input();
                return Outcome::LEFT;
            }
            KeyInText::Handle(Some(text)) => {
                self.composing = None;
                self.send(String::from_utf16_lossy(&text));
            }
            KeyInText::Handle(None) => {}
        }
        if matches!(key.name, "Dead" | "AltGraph") {
            self.dead_key = true;
        }
        let pressed = press(key, self.content().modes().application_cursor_keys, self.platform);
        self.is_box_cursor = key.held.alt;
        let page = self.last_row();
        let text = match pressed.action {
            Action::PageUp => {
                self.scroll_lines(-page);
                return Outcome::TAKEN;
            }
            Action::PageDown => {
                self.scroll_lines(page);
                return Outcome::TAKEN;
            }
            Action::SelectAll => {
                self.select_all();
                None
            }
            Action::Nothing => None,
            Action::Send(text) => Some(text),
        };
        if self.is_typing_character(key.held) && (key.number == 0 || key.number > 47) {
            return Outcome::LEFT;
        }
        let outcome = if pressed.cancel {
            Outcome::TAKEN
        } else {
            Outcome::LEFT
        };
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return outcome;
        };
        // The browser types these itself, which keeps Caps Lock right.
        let is_plain = !key.held.ctrl && !key.held.alt && !key.held.meta;
        if is_plain && matches!(key.name.as_bytes(), [b'A'..=b'Z']) {
            return outcome;
        }
        if std::mem::take(&mut self.dead_key) {
            return outcome;
        }
        if text == "\x03" || text == "\r" {
            self.effects.push(Effect::SetText(String::new()));
        }
        self.start_cursor();
        self.send(text);
        Outcome::TAKEN
    }

    pub fn key_up(&mut self, key: &Key<'_>, is_allowed: bool) {
        self.key_down_seen = false;
        if !is_allowed {
            return;
        }
        if !key.is_modifier() {
            self.effects.push(Effect::Focus);
        }
        self.is_box_cursor = key.held.alt;
        self.key_press_handled = false;
    }

    /// The browser turned a key into a character: `KeyboardEvent.charCode`.
    pub fn key_press(&mut self, character: u32, held: Held, is_allowed: bool) {
        self.key_press_handled = false;
        let is_shortcut = held.alt || held.ctrl || held.meta;
        if !is_allowed || character == 0 || (is_shortcut && !self.is_typing_character(held)) {
            return;
        }
        self.start_cursor();
        // JavaScript keeps the low 16 bits.
        self.send(String::from_utf16_lossy(&[character as u16]));
        self.key_press_handled = true;
        self.dead_key = false;
    }

    /// Text came into the text box with no key the terminal handled, as from an on-screen keyboard:
    /// an `input` event of the type `insertText`.
    pub fn insert(&mut self, text: &str, is_composed: bool) {
        if text.is_empty() || (is_composed && self.key_down_seen) || self.key_press_handled {
            return;
        }
        self.dead_key = false;
        self.send(text.to_owned());
    }

    pub fn start_composing(&mut self, text_box: &TextBox) {
        self.composition.begin(text_box);
        self.composing = Some(String::new());
    }

    pub fn compose(&mut self, text: &str) {
        if let Some(composing) = &mut self.composing {
            *composing = format!("{LEFT_TO_RIGHT}{text}{LEFT_TO_RIGHT}");
        }
        self.read_text_later(Later::ReadEnd);
    }

    pub fn finish_composing(&mut self) {
        self.composing = None;
        let later = self.composition.finish();
        self.read_text_later(later);
    }

    fn read_text_later(&mut self, later: Later) {
        self.start(Timer::TextBox(later), 0);
    }

    pub fn paste(&mut self, text: &str) {
        let is_bracketed = self.content().modes().bracketed_paste;
        self.send(paste(text, is_bracketed));
        self.effects.push(Effect::SetText(String::new()));
    }

    /// The text box got or lost the keyboard.
    pub fn set_focus(&mut self, is_focused: bool) {
        let is_reported = self.content().modes().send_focus;
        if is_focused {
            self.is_focused = true;
            if is_reported {
                self.report_focus();
            }
            if self.is_cursor_started {
                // Only the colors change, so a link is not looked up again.
                self.redraw_marks();
                return;
            }
            self.start_cursor();
        } else {
            self.effects.push(Effect::SetText(String::new()));
            self.is_focused = false;
            self.refresh_cursor();
            if is_reported {
                self.report_focus();
            }
        }
        // The selection has another color without the keyboard.
        self.refresh_all();
    }

    pub(super) fn report_focus(&mut self) {
        let code = if self.is_focused { "\x1b[I" } else { "\x1b[O" };
        self.effects.push(Effect::Send(code.to_owned()));
    }

    fn refresh_cursor(&mut self) {
        let row = self.content().buffer().y;
        self.refresh(crate::model::Dirty {
            first: row,
            last: row,
        });
    }

    fn start_cursor(&mut self) {
        if !self.is_cursor_started {
            self.is_cursor_started = true;
            self.refresh_cursor();
        }
    }

    /// Whether an input method has text it has not finished.
    #[must_use]
    pub const fn is_composing(&self) -> bool {
        self.composition.is_composing()
    }
}
