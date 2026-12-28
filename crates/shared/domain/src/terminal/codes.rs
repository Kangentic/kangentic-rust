//! Finds the escape sequences of a terminal's output by hand, in one pass over its bytes.
//!
//! The original takes them out with one pattern after the other. That is slow here, because the patterns have
//! no good first byte to look for. Taking a sequence out can also join what stood around it into a new one,
//! which a single pass cannot see, so [`plain_parts`] says when that may happen and the patterns do it then.

const ESCAPE: u8 = b'\x1b';
/// The first byte of `U+0080` to `U+009F` in UTF-8, and of the 32 characters after them.
const BEFORE_CONTROL: u8 = 0xC2;

/// The bytes that stay whatever stands around them: tabs, line ends, and all that is no control character.
static STAYS: [bool; 256] = {
    let mut stays = [false; 256];
    let mut byte = 0;
    while byte < 256 {
        stays[byte] = byte >= 0x20 && byte != 0x7F && byte != BEFORE_CONTROL as usize;
        byte += 1;
    }
    stays[b'\t' as usize] = true;
    stays[b'\n' as usize] = true;
    stays[b'\r' as usize] = true;
    stays
};

/// Gives `keep` each part of `text` between its codes and control characters, in order. False when the
/// patterns could find something else, and then what `keep` got is of no use.
pub(super) fn plain_parts<'text>(text: &'text str, mut keep: impl FnMut(&'text str)) -> bool {
    let bytes = text.as_bytes();
    let mut strings_end = true;
    let (mut start, mut at) = (0, 0);
    while let Some(&byte) = bytes.get(at) {
        if STAYS[usize::from(byte)] {
            at += 1;
            continue;
        }
        let end = match byte {
            ESCAPE => match end_of_code(bytes, at, &mut strings_end) {
                Some(end) => end,
                None => return false,
            },
            BEFORE_CONTROL if matches!(bytes.get(at + 1), Some(0x80..=0x9F)) => return false,
            BEFORE_CONTROL => {
                at += 2;
                continue;
            }
            _ => at + 1,
        };
        if start < at {
            keep(&text[start..at]);
        }
        (start, at) = (end, end);
    }
    if start < text.len() {
        keep(&text[start..]);
    }
    true
}

/// Where the code ends that starts at `start`. `None` when a code right behind it may join with it.
fn end_of_code(bytes: &[u8], start: usize, strings_end: &mut bool) -> Option<usize> {
    let body = start + 2;
    match bytes.get(start + 1) {
        Some(b'[') => {
            let from = |at: usize, first: u8, last: u8| {
                let is_in = |byte: &u8| (first..=last).contains(byte);
                at + bytes[at..].iter().take_while(|byte| is_in(byte)).count()
            };
            let end = from(from(body, 0x30, 0x3F), 0x20, 0x2F);
            match bytes.get(end) {
                Some(0x40..=0x7E) => Some(end + 1),
                Some(&(ESCAPE | BEFORE_CONTROL)) => None,
                _ => Some(body),
            }
        }
        Some(b'P' | b']' | b'X' | b'^' | b'_') => {
            let end = if *strings_end {
                end_of_string(bytes, body)
            } else {
                None
            };
            // One string without an end means that none after it has one.
            *strings_end = end.is_some();
            Some(end.unwrap_or(body))
        }
        Some(&(ESCAPE | BEFORE_CONTROL)) => None,
        Some(0x20..=0x7E) => Some(body),
        _ => Some(start + 1),
    }
}

/// Where a title, a link or another string ends: after `BEL`, `ESC \` or `U+009C`.
fn end_of_string(bytes: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    loop {
        match (bytes.get(at)?, bytes.get(at + 1)) {
            (b'\x07', _) => return Some(at + 1),
            (&ESCAPE, Some(b'\\')) | (&BEFORE_CONTROL, Some(0x9C)) => return Some(at + 2),
            _ => at += 1,
        }
    }
}

/// Text that is put together as a person reads it: `\n` line ends, at most one empty line in a row, and no
/// spaces at the end of a line.
#[derive(Default)]
pub(super) struct Lines {
    text: String,
    /// Line ends in a row, before any is left out.
    ends: usize,
    /// The last character was a carriage return, and a line feed after it is the same line end.
    is_after_return: bool,
}

impl Lines {
    pub(super) fn with_capacity(bytes: usize) -> Self {
        Self {
            text: String::with_capacity(bytes),
            ..Self::default()
        }
    }

    pub(super) fn push(&mut self, part: &str) {
        let mut start = 0;
        for (at, byte) in part.bytes().enumerate() {
            match byte {
                b'\n' | b'\r' => {
                    self.push_within_line(&part[start..at]);
                    self.end_line(byte);
                    start = at + 1;
                }
                // JavaScript also ends a line at U+2028 and U+2029, which stay.
                0xE2 if part[at..].starts_with(['\u{2028}', '\u{2029}']) => {
                    self.push_within_line(&part[start..at]);
                    self.drop_spaces();
                    start = at;
                }
                _ => {}
            }
        }
        self.push_within_line(&part[start..]);
    }

    fn push_within_line(&mut self, part: &str) {
        if !part.is_empty() {
            self.text.push_str(part);
            self.ends = 0;
            self.is_after_return = false;
        }
    }

    fn end_line(&mut self, byte: u8) {
        if byte == b'\n' && std::mem::take(&mut self.is_after_return) {
            return;
        }
        self.is_after_return = byte == b'\r';
        self.drop_spaces();
        if self.ends < 2 {
            self.text.push('\n');
        }
        self.ends += 1;
    }

    fn drop_spaces(&mut self) {
        self.text
            .truncate(self.text.trim_end_matches([' ', '\t']).len());
    }

    pub(super) fn finish(mut self) -> String {
        self.drop_spaces();
        self.text
    }
}
