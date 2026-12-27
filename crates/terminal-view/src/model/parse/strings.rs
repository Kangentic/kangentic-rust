//! The text of an open OSC or DCS code.
//!
//! Follows `common/parser/OscParser.ts`, `common/parser/DcsParser.ts` and `common/StringBuilder.ts` of xterm.js.
//! Copyright (c) 2019, 2026 The xterm.js authors. MIT License.

/// xterm drops a text that is longer than this, in UTF-16 units.
const LONGEST: usize = 10_000_000;
/// The memory of a longer text goes back when its code ends.
const KEPT_CAPACITY: usize = 4096;

/// Text that arrives in parts. Only a text somebody reads is kept.
#[derive(Default)]
pub(super) struct Text {
    text: String,
    units: usize,
    is_kept: bool,
}

impl Text {
    /// Starts an empty text in place of the last one.
    pub(super) fn open(&mut self, is_kept: bool) {
        self.close();
        self.is_kept = is_kept;
    }

    pub(super) fn push(&mut self, part: &str) {
        if !self.is_kept {
            return;
        }
        self.units += if part.is_ascii() {
            part.len()
        } else {
            part.encode_utf16().count()
        };
        if self.units > LONGEST {
            self.close();
        } else {
            self.text.push_str(part);
        }
    }

    /// The text, unless nobody reads it or it was too long.
    pub(super) fn get(&self) -> Option<&str> {
        self.is_kept.then_some(self.text.as_str())
    }

    pub(super) fn close(&mut self) {
        if self.text.capacity() > KEPT_CAPACITY {
            self.text = String::new();
        }
        self.text.clear();
        self.units = 0;
        self.is_kept = false;
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Part {
    /// The digits before the first `;`.
    #[default]
    Number,
    Data,
    /// Something else than a digit came before the first `;`, so the code is nothing.
    Broken,
}

/// An open OSC: a number, and after a `;` its data.
#[derive(Default)]
pub(super) struct SystemCommand {
    part: Part,
    /// None without a digit. No code has the largest number, where a longer one stops.
    number: Option<u32>,
    data: Text,
}

impl SystemCommand {
    pub(super) fn open(&mut self) {
        self.part = Part::Number;
        self.number = None;
        self.data.close();
    }

    /// `is_read` says for a number whether anybody reads its data.
    pub(super) fn push(&mut self, mut part: &str, is_read: impl Fn(u32) -> bool) {
        if self.part == Part::Number {
            let digits = part.bytes().take_while(u8::is_ascii_digit).count();
            for digit in part.bytes().take(digits) {
                let number = self.number.unwrap_or(0).saturating_mul(10);
                self.number = Some(number.saturating_add(u32::from(digit - b'0')));
            }
            match part.as_bytes().get(digits) {
                None => return,
                Some(b';') => {
                    self.part = Part::Data;
                    self.data.open(self.number.is_some_and(is_read));
                    part = &part[digits + 1..];
                }
                Some(_) => self.part = Part::Broken,
            }
        }
        if self.part == Part::Data {
            self.data.push(part);
        }
    }

    /// The number and the data. A code with no `;` has empty data.
    pub(super) fn get(&self) -> Option<(u32, &str)> {
        let data = match self.part {
            Part::Number => "",
            Part::Data => self.data.get()?,
            Part::Broken => return None,
        };
        Some((self.number?, data))
    }

    pub(super) fn close(&mut self) {
        self.data.close();
    }
}
