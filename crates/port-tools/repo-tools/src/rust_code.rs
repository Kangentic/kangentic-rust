//! Reads Rust as text: what is code in it, and what is a comment or a string.

use std::sync::LazyLock;

use regex::Regex;

use crate::patterns::pattern;

static CHARACTER: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^'(?:\\(?:u\{[^}]*\}|x[0-9a-fA-F]{2}|.)|[^\\'])'"));

pub fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Where the `<` that a text begins with is closed.
pub fn angle_end(text: &str) -> usize {
    let (mut depth, mut before) = (0_i32, 0);
    for (index, byte) in text.bytes().enumerate() {
        match byte {
            b'<' => depth += 1,
            b'>' if before != b'-' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return index + 1;
        }
        before = byte;
    }
    text.len()
}

/// Goes over a text and blanks what is no code.
struct Blanker<'t> {
    text: &'t [u8],
    code: Vec<u8>,
    is_comment: Vec<bool>,
}

impl Blanker<'_> {
    fn wipe(&mut self, from: usize, to: usize, is_comment: bool) {
        for index in from..to.min(self.text.len()) {
            if self.code[index] != b'\n' {
                self.code[index] = b' ';
            }
            self.is_comment[index] |= is_comment;
        }
    }

    fn find(&self, from: usize, wanted: &[u8]) -> Option<usize> {
        let rest = self.text.get(from..)?;
        rest.windows(wanted.len())
            .position(|part| part == wanted)
            .map(|at| from + at)
    }

    /// Wipes a string whose inside begins at `start`, and gives where its quote is.
    fn plain_string(&mut self, start: usize) -> usize {
        let mut end = start;
        while end < self.text.len() && self.text[end] != b'"' {
            end += if self.text[end] == b'\\' { 2 } else { 1 };
        }
        self.wipe(start, end, false);
        end
    }

    fn block_comment(&self, start: usize) -> usize {
        let (mut depth, mut end) = (1, start + 2);
        while end < self.text.len() && depth > 0 {
            match self.text.get(end..end + 2) {
                Some(b"/*") => (depth, end) = (depth + 1, end + 2),
                Some(b"*/") => (depth, end) = (depth - 1, end + 2),
                _ => end += 1,
            }
        }
        end
    }

    /// The number of `#` of a raw string that begins here, and where its inside begins.
    fn raw_string(&self, index: usize) -> Option<(usize, usize)> {
        let prefix = usize::from(matches!(self.text[index], b'b' | b'c'));
        let rest = self.text[index + prefix..].strip_prefix(b"r")?;
        let hashes = rest.iter().take_while(|byte| **byte == b'#').count();
        (rest.get(hashes) == Some(&b'"')).then_some((hashes, index + prefix + hashes + 2))
    }
}

/// The code of a text, and which of its bytes are a comment.
pub fn blank(text: &str) -> (String, Vec<bool>) {
    let bytes = text.as_bytes();
    let mut blanker = Blanker {
        text: bytes,
        code: bytes.to_vec(),
        is_comment: vec![false; bytes.len()],
    };
    let mut index = 0;
    while index < bytes.len() {
        let next = bytes.get(index + 1);
        let begins_a_word = index == 0 || !is_word(bytes[index - 1]);
        index = match bytes[index] {
            b'/' if next == Some(&b'/') => {
                let end = blanker.find(index, b"\n").unwrap_or(bytes.len());
                blanker.wipe(index, end, true);
                end
            }
            b'/' if next == Some(&b'*') => {
                let end = blanker.block_comment(index);
                blanker.wipe(index, end, true);
                end
            }
            b'"' => blanker.plain_string(index + 1) + 1,
            b'b' | b'c' if begins_a_word && next == Some(&b'"') => {
                blanker.plain_string(index + 2) + 1
            }
            b'r' | b'b' | b'c' if begins_a_word => match blanker.raw_string(index) {
                Some((hashes, start)) => {
                    let close = [&b"\""[..], &b"#".repeat(hashes)].concat();
                    let end = blanker.find(start, &close).unwrap_or(bytes.len());
                    blanker.wipe(start, end, false);
                    end + 1 + hashes
                }
                None => index + 1,
            },
            // A character, or a lifetime such as 'a, which has no closing quote.
            b'\'' => match CHARACTER.find(&text[index..]) {
                Some(found) => {
                    blanker.wipe(index + 1, index + found.end() - 1, false);
                    index + found.end()
                }
                None => index + 1,
            },
            _ => index + 1,
        };
    }
    (
        String::from_utf8_lossy(&blanker.code).into_owned(),
        blanker.is_comment,
    )
}
