//! A terminal of the core, as a page sees it: text comes, and what is typed goes.

/// What a page hears of a terminal it joined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalUpdate {
    /// The next comes once the page says with [`Joined::drawn`] that this is drawn.
    Output(String),
    /// Some output before the next is no longer held, so what is shown has a hole.
    Gap,
    /// The terminal has ended. Nothing comes any more.
    Ended,
    /// The terminal went away with its core. Ask the core for it again.
    Lost,
}

/// What a link does for [`Joined`].
pub trait TerminalEnds {
    fn drawn(&self);
    fn type_text(&self, text: &str);
    fn leave(&self);
}

/// The ends of a link with no terminals.
impl TerminalEnds for () {
    fn drawn(&self) {}
    fn type_text(&self, _text: &str) {}
    fn leave(&self) {}
}

/// Hears a terminal until it is dropped.
#[must_use = "it leaves the terminal when it is dropped"]
pub struct Joined(Box<dyn TerminalEnds>);

impl Joined {
    pub fn new(ends: impl TerminalEnds + 'static) -> Self {
        Self(Box::new(ends))
    }

    /// The last output is drawn.
    pub fn drawn(&self) {
        self.0.drawn();
    }

    /// Arrives in the order of the calls.
    pub fn type_text(&self, text: &str) {
        self.0.type_text(text);
    }
}

impl Drop for Joined {
    fn drop(&mut self) {
        self.0.leave();
    }
}

/// Text from bytes that are cut anywhere, also inside a character. Only [`super::WindowLink`] needs it.
#[derive(Default)]
pub(super) struct Utf8 {
    cut: Vec<u8>,
}

#[cfg_attr(
    not(any(target_family = "wasm", test)),
    expect(dead_code, reason = "only the link in a window reads bytes")
)]
impl Utf8 {
    pub fn decode(&mut self, bytes: &[u8]) -> String {
        let mut all = std::mem::take(&mut self.cut);
        all.extend_from_slice(bytes);
        let mut text = String::with_capacity(all.len());
        let mut chunks = all.utf8_chunks().peekable();
        while let Some(chunk) = chunks.next() {
            text.push_str(chunk.valid());
            let rest = chunk.invalid();
            let is_cut = std::str::from_utf8(rest).is_err_and(|error| error.error_len().is_none());
            if is_cut && chunks.peek().is_none() {
                self.cut = rest.to_vec();
            } else if !rest.is_empty() {
                text.push(char::REPLACEMENT_CHARACTER);
            }
        }
        text
    }

    /// The bytes after a hole do not belong to the ones before it.
    pub fn forget(&mut self) {
        self.cut.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_cut_gives_the_same_text() {
        let whole = "a é 漢 🙂 z";
        for at in 0..=whole.len() {
            let mut decoder = Utf8::default();
            let (first, second) = whole.as_bytes().split_at(at);
            let text = decoder.decode(first) + &decoder.decode(second);
            assert_eq!(text, whole, "cut at {at}");
        }
    }

    #[test]
    fn bad_bytes_are_replaced_and_do_not_wait() {
        let mut decoder = Utf8::default();
        assert_eq!(decoder.decode(b"a\xffb\xe2\x82c"), "a\u{fffd}b\u{fffd}c");
        assert_eq!(decoder.decode(b"\xe2\x82"), "");
        decoder.forget();
        assert_eq!(decoder.decode(b"d"), "d");
    }
}
