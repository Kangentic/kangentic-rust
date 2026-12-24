//! Typing through an input method, such as for Japanese. The browser puts the text in a hidden text box,
//! and this works out what of it to send.
//!
//! Follows `browser/input/CompositionHelper.ts` of xterm.js. The text box changes only after its event, so
//! most answers come from a timer of 0 ms, a [`Later`].
//! Copyright (c) 2016 The xterm.js authors. MIT License.

/// The hidden text box, in the UTF-16 units the browser counts it in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextBox {
    pub text: Vec<u16>,
    pub start: usize,
    pub end: usize,
}

impl TextBox {
    /// As JavaScript's `substring`: the ends may come in either order, and past the end is the end.
    fn between(&self, start: usize, end: usize) -> &[u16] {
        let [start, end] = [start, end].map(|at| at.min(self.text.len()));
        &self.text[start.min(end)..start.max(end)]
    }
}

/// What waits until the browser has changed the text box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Later {
    ReadEnd,
    Send { start: usize, suffix: Vec<u16> },
    ReadChange { before: Vec<u16> },
}

#[derive(Debug, Default)]
pub(crate) struct Composition {
    is_composing: bool,
    is_sending: bool,
    is_reading: bool,
    start: usize,
    end: usize,
    /// What was in the box after the place the text goes.
    suffix: Vec<u16>,
    already_sent: usize,
}

const CAPS_LOCK: u32 = 20;
/// The number of any key an input method takes for itself.
const TAKEN: u32 = 229;

/// The first place `wanted` is at, as JavaScript's `replace` finds it.
fn without(text: &[u16], wanted: &[u16]) -> Vec<u16> {
    let found = if wanted.is_empty() {
        Some(0)
    } else {
        text.windows(wanted.len()).position(|part| part == wanted)
    };
    found.map_or_else(
        || text.to_vec(),
        |at| [&text[..at], &text[at + wanted.len()..]].concat(),
    )
}

impl Composition {
    pub(crate) const fn is_composing(&self) -> bool {
        self.is_composing
    }

    pub(crate) fn begin(&mut self, text_box: &TextBox) {
        self.is_composing = true;
        self.start = text_box.start.min(text_box.end);
        self.end = text_box.start.max(text_box.end);
        self.suffix = text_box.between(self.end, text_box.text.len()).to_vec();
        self.already_sent = 0;
    }

    pub(crate) fn finish(&mut self) -> Later {
        self.is_composing = false;
        self.is_sending = true;
        Later::Send {
            start: self.start,
            suffix: self.suffix.clone(),
        }
    }

    /// Whether the terminal handles the key itself. A key that ends the text by itself, such as Enter,
    /// sends it first.
    pub(crate) fn key_down(&mut self, number: u32, text_box: &TextBox) -> KeyInText {
        let mut send = None;
        if self.is_composing || self.is_sending {
            if matches!(number, CAPS_LOCK | TAKEN | 16..=18) {
                return KeyInText::Taken(None);
            }
            self.is_composing = false;
            self.is_sending = false;
            send = Some(text_box.between(self.start, self.end).to_vec());
        }
        if number != TAKEN {
            return KeyInText::Handle(send);
        }
        if self.is_reading {
            return KeyInText::Taken(None);
        }
        self.is_reading = true;
        KeyInText::Taken(Some(Later::ReadChange {
            before: text_box.text.clone(),
        }))
    }

    /// Runs what waited. Returns the text to send.
    pub(crate) fn run(&mut self, later: &Later, text_box: &TextBox) -> Option<Vec<u16>> {
        match later {
            Later::ReadEnd => {
                self.end = self.start.max(text_box.end);
                None
            }
            Later::Send { start, suffix } => {
                if !self.is_sending {
                    return None;
                }
                self.is_sending = false;
                let start = start + self.already_sent;
                let text = if self.is_composing {
                    // The next text began before this one was read, so this one ends where that starts.
                    text_box.between(start, self.start)
                } else {
                    let length = text_box.text.len();
                    let end = if text_box.text.ends_with(suffix) {
                        length - suffix.len()
                    } else {
                        length
                    };
                    text_box.between(start, end.max(start))
                };
                (!text.is_empty()).then(|| text.to_vec())
            }
            Later::ReadChange { before } => {
                self.is_reading = false;
                if self.is_composing {
                    return None;
                }
                let now = &text_box.text;
                let added = without(now, before);
                self.already_sent = added.len();
                match now.len().cmp(&before.len()) {
                    std::cmp::Ordering::Greater => Some(added),
                    std::cmp::Ordering::Less => Some(vec![0x7f]),
                    std::cmp::Ordering::Equal => (now != before).then(|| now.clone()),
                }
            }
        }
    }
}

pub(crate) enum KeyInText {
    /// The input method has the key.
    Taken(Option<Later>),
    /// The terminal handles the key, after it sent the text the key ended.
    Handle(Option<Vec<u16>>),
}
