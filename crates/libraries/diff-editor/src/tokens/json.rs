//! JSON has a tokenizer of its own in monaco. A port of `features/json/tokenization.js` and the scanner of
//! `jsonc-parser` it reads with: Copyright (c) Microsoft Corporation, under the MIT license too.

use std::ops::Range;
use std::sync::Arc;

/// Where a line of JSON leaves off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JsonState {
    problem: Problem,
    after_colon: bool,
    /// What the line is inside of, the outermost first.
    parents: Vec<Parent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Parent {
    Object,
    Array,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Problem {
    #[default]
    None,
    EndOfComment,
    EndOfString,
    EndOfNumber,
    Unicode,
    Escape,
    Character,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    OpenBrace,
    CloseBrace,
    OpenBracket,
    CloseBracket,
    Colon,
    Comma,
    Constant,
    Text,
    Number,
    LineComment,
    BlockComment,
    Other,
}

/// The kinds of a line's tokens with where each starts, in bytes, and the state after it.
pub(super) fn tokenize(line: &str, state: &JsonState) -> (Vec<(usize, Arc<str>)>, JsonState) {
    let opening = match state.problem {
        Problem::EndOfString => "\"",
        Problem::EndOfComment => "/*",
        _ => "",
    };
    let line = [opening, line].concat();
    let mut scanner = Scanner {
        text: line.as_bytes(),
        position: 0,
        problem: Problem::None,
    };
    let mut state = state.clone();
    let mut tokens = Vec::new();
    while let Some((place, part)) = scanner.scan() {
        let kind = match part {
            Part::OpenBrace | Part::CloseBrace => "delimiter.bracket.json",
            Part::OpenBracket | Part::CloseBracket => "delimiter.array.json",
            Part::Colon => "delimiter.colon.json",
            Part::Comma => "delimiter.comma.json",
            Part::Constant => "keyword.json",
            Part::Text if state.after_colon || state.parents.last() == Some(&Parent::Array) => {
                "string.value.json"
            }
            Part::Text => "string.key.json",
            Part::Number => "number.json",
            Part::LineComment => "comment.line.json",
            Part::BlockComment => "comment.block.json",
            Part::Other => "",
        };
        match part {
            Part::OpenBrace => state.parents.push(Parent::Object),
            Part::OpenBracket => state.parents.push(Parent::Array),
            Part::CloseBrace | Part::CloseBracket => {
                state.parents.pop();
            }
            _ => {}
        }
        if !matches!(part, Part::LineComment | Part::BlockComment | Part::Other) {
            state.after_colon = part == Part::Colon;
        }
        state.problem = scanner.problem;
        tokens.push((place.start.saturating_sub(opening.len()), Arc::from(kind)));
    }
    (tokens, state)
}

struct Scanner<'line> {
    text: &'line [u8],
    position: usize,
    problem: Problem,
}

impl Scanner<'_> {
    fn at(&self, position: usize) -> Option<u8> {
        self.text.get(position).copied()
    }

    fn skip_digits(&mut self) {
        while self
            .at(self.position)
            .is_some_and(|byte| byte.is_ascii_digit())
        {
            self.position += 1;
        }
    }

    fn scan(&mut self) -> Option<(Range<usize>, Part)> {
        self.problem = Problem::None;
        let start = self.position;
        let first = self.at(start)?;
        let single = |scanner: &mut Self, part| {
            scanner.position += 1;
            part
        };
        let part = match first {
            b' ' | b'\t' => {
                while matches!(self.at(self.position), Some(b' ' | b'\t')) {
                    self.position += 1;
                }
                Part::Other
            }
            b'\n' => single(self, Part::Other),
            b'\r' => {
                self.position += if self.at(start + 1) == Some(b'\n') {
                    2
                } else {
                    1
                };
                Part::Other
            }
            b'{' => single(self, Part::OpenBrace),
            b'}' => single(self, Part::CloseBrace),
            b'[' => single(self, Part::OpenBracket),
            b']' => single(self, Part::CloseBracket),
            b':' => single(self, Part::Colon),
            b',' => single(self, Part::Comma),
            b'"' => {
                self.position += 1;
                self.string();
                Part::Text
            }
            b'/' => self.comment(),
            b'-' if !self.at(start + 1).is_some_and(|byte| byte.is_ascii_digit()) => {
                single(self, Part::Other)
            }
            b'-' | b'0'..=b'9' => {
                self.position += usize::from(first == b'-');
                self.number();
                Part::Number
            }
            _ => {
                while self.at(self.position).is_some_and(is_word) {
                    self.position += 1;
                }
                match &self.text[start..self.position] {
                    b"true" | b"false" | b"null" => Part::Constant,
                    _ => Part::Other,
                }
            }
        };
        Some((start..self.position, part))
    }

    fn comment(&mut self) -> Part {
        match self.at(self.position + 1) {
            Some(b'/') => {
                self.position += 2;
                while self
                    .at(self.position)
                    .is_some_and(|byte| !matches!(byte, b'\n' | b'\r'))
                {
                    self.position += 1;
                }
                Part::LineComment
            }
            Some(b'*') => {
                let inside = &self.text[self.position + 2..];
                if let Some(end) = inside.windows(2).position(|pair| pair == b"*/") {
                    self.position += end + 4;
                } else {
                    self.position = self.text.len();
                    self.problem = Problem::EndOfComment;
                }
                Part::BlockComment
            }
            _ => {
                self.position += 1;
                Part::Other
            }
        }
    }

    fn string(&mut self) {
        loop {
            let Some(byte) = self.at(self.position) else {
                self.problem = Problem::EndOfString;
                return;
            };
            match byte {
                b'"' => {
                    self.position += 1;
                    return;
                }
                b'\\' => {
                    self.position += 1;
                    let Some(escaped) = self.at(self.position) else {
                        self.problem = Problem::EndOfString;
                        return;
                    };
                    self.position += 1;
                    match escaped {
                        b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {}
                        b'u' => {
                            let digits = (0..4)
                                .take_while(|index| {
                                    self.at(self.position + index)
                                        .is_some_and(|byte| byte.is_ascii_hexdigit())
                                })
                                .count();
                            self.position += digits;
                            if digits < 4 {
                                self.problem = Problem::Unicode;
                            }
                        }
                        _ => self.problem = Problem::Escape,
                    }
                }
                b'\n' | b'\r' => {
                    self.problem = Problem::EndOfString;
                    return;
                }
                0..=0x1F => {
                    self.problem = Problem::Character;
                    self.position += 1;
                }
                _ => self.position += 1,
            }
        }
    }

    /// Reads a number whose sign is behind it already.
    fn number(&mut self) {
        let starts_with_zero = self.at(self.position) == Some(b'0');
        self.position += 1;
        if !starts_with_zero {
            self.skip_digits();
        }
        if self.at(self.position) == Some(b'.') {
            self.position += 1;
            if !self
                .at(self.position)
                .is_some_and(|byte| byte.is_ascii_digit())
            {
                self.problem = Problem::EndOfNumber;
                return;
            }
            self.skip_digits();
        }
        if matches!(self.at(self.position), Some(b'e' | b'E')) {
            self.position += 1;
            if matches!(self.at(self.position), Some(b'+' | b'-')) {
                self.position += 1;
            }
            if self
                .at(self.position)
                .is_some_and(|byte| byte.is_ascii_digit())
            {
                self.skip_digits();
            } else {
                self.problem = Problem::EndOfNumber;
            }
        }
    }
}

/// `isUnknownContentCharacter`
fn is_word(byte: u8) -> bool {
    !matches!(
        byte,
        b' ' | b'\t' | b'\n' | b'\r' | b'{' | b'}' | b'[' | b']' | b'"' | b':' | b',' | b'/'
    )
}
