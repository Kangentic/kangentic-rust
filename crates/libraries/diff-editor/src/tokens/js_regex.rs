//! The regular expressions of monaco's grammars, which are JavaScript's.
//!
//! The same source means other things in Rust: there `\s`, `\w`, `\d` and `\b` take all of Unicode, and `.` knows one
//! line end where JavaScript knows four. The grammars use groups, classes, quantifiers and lookahead. They use no
//! lookbehind, no named group and no reference to an earlier group.

use std::iter::Peekable;
use std::ops::Range;
use std::str::Chars;

const SPACES: &str = r"\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}";
const WORD: &str = "0-9A-Za-z_";
const DIGITS: &str = "0-9";

/// A regular expression that matches what it matches in JavaScript.
#[derive(Debug)]
pub(crate) enum JsRegex {
    Plain(regex::Regex),
    /// One that looks ahead, which the faster kind cannot do.
    Looking(Box<fancy_regex::Regex>),
}

impl JsRegex {
    /// `new RegExp(source, flags)`, or nothing for a source that is no pattern.
    pub(crate) fn new(source: &str, ignore_case: bool) -> Option<Self> {
        let looks = source.contains("(?=") || source.contains("(?!");
        let translated = Translator::translate(source, ignore_case, looks);
        if looks {
            let regex = fancy_regex::RegexBuilder::new(&translated)
                .backtrack_limit(usize::MAX)
                .build();
            regex.ok().map(|regex| Self::Looking(Box::new(regex)))
        } else {
            regex::Regex::new(&translated).ok().map(Self::Plain)
        }
    }

    /// Where the first match is, in bytes.
    pub(crate) fn find(&self, text: &str) -> Option<Range<usize>> {
        match self {
            Self::Plain(regex) => regex.find(text).map(|found| found.range()),
            Self::Looking(regex) => regex.find(text).ok().flatten().map(|found| found.range()),
        }
    }

    /// Where the first match is that starts at a byte or after it.
    pub(crate) fn find_at(&self, text: &str, start: usize) -> Option<Range<usize>> {
        match self {
            Self::Plain(regex) => regex.find_at(text, start).map(|found| found.range()),
            Self::Looking(regex) => {
                let found = regex.find_from_pos(text, start).ok().flatten();
                found.map(|found| found.range())
            }
        }
    }

    /// The first match and its groups: `text.match(regex)`.
    pub(crate) fn groups<'text>(&self, text: &'text str) -> Option<Vec<Option<&'text str>>> {
        match self {
            Self::Plain(regex) => regex.captures(text).map(|found| {
                found
                    .iter()
                    .map(|group| group.map(|group| group.as_str()))
                    .collect()
            }),
            Self::Looking(regex) => regex.captures(text).ok().flatten().map(|found| {
                found
                    .iter()
                    .map(|group| group.map(|group| group.as_str()))
                    .collect()
            }),
        }
    }

    pub(crate) fn has_groups(&self) -> bool {
        match self {
            Self::Plain(regex) => regex.captures_len() > 1,
            Self::Looking(regex) => regex.captures_len() > 1,
        }
    }
}

/// `escapeRegExpCharacters(text)`
pub(crate) fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if r"\{}*+?|^$.[]()".contains(character) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

/// What one escape stands for.
enum Escape {
    /// The characters of a class, and whether it is every character but those.
    Class(String, bool),
    Literal(char),
}

struct Translator<'source> {
    rest: Peekable<Chars<'source>>,
    ignore_case: bool,
    looks: bool,
    written: String,
}

impl<'source> Translator<'source> {
    fn translate(source: &'source str, ignore_case: bool, looks: bool) -> String {
        let mut translator = Self {
            rest: source.chars().peekable(),
            ignore_case,
            looks,
            written: String::with_capacity(source.len() * 2),
        };
        while let Some(character) = translator.rest.next() {
            translator.one(character);
        }
        translator.written
    }

    fn one(&mut self, character: char) {
        match character {
            '\\' => self.escape(),
            '[' => self.class(),
            '.' => self.written.push_str(r"[^\n\r\u{2028}\u{2029}]"),
            '(' => {
                self.written.push('(');
                if self.rest.next_if_eq(&'?').is_some() {
                    self.written.push('?');
                    self.written.extend(self.rest.next());
                }
            }
            '{' => match self.quantifier() {
                Some(quantifier) => {
                    self.written.push_str(&quantifier);
                    self.rest.nth(quantifier.chars().count() - 2);
                }
                None => self.literal('{'),
            },
            '^' | '$' | '|' | ')' | '*' | '+' | '?' => self.written.push(character),
            other => self.literal(other),
        }
    }

    /// `{2}`, `{2,}` or `{2,3}`, when that is what the `{` just read starts.
    fn quantifier(&self) -> Option<String> {
        let mut inside = String::from("{");
        for character in self.rest.clone() {
            inside.push(character);
            match character {
                '}' => return (inside.len() > 2 && !inside.starts_with("{,")).then_some(inside),
                '0'..='9' | ',' => {}
                _ => return None,
            }
        }
        None
    }

    fn escape(&mut self) {
        if self.rest.next_if_eq(&'b').is_some() {
            // The kind that looks ahead does not know the short way to say it.
            if self.looks {
                self.written.push_str(
                    "(?:(?<=[0-9A-Za-z_])(?![0-9A-Za-z_])|(?<![0-9A-Za-z_])(?=[0-9A-Za-z_]))",
                );
            } else {
                self.written.push_str(r"(?-u:\b)");
            }
            return;
        }
        match self.read_escape() {
            Some(Escape::Class(characters, negated)) => {
                self.written.push_str(if negated { "[^" } else { "[" });
                self.written.push_str(&characters);
                self.written.push(']');
            }
            Some(Escape::Literal(character)) => self.literal(character),
            None => {}
        }
    }

    /// What the characters after a backslash stand for, inside a class or outside one.
    fn read_escape(&mut self) -> Option<Escape> {
        let class = |characters: &str, negated| Escape::Class(characters.to_owned(), negated);
        let escape = match self.rest.next()? {
            's' => class(SPACES, false),
            'S' => class(SPACES, true),
            'w' => class(WORD, false),
            'W' => class(WORD, true),
            'd' => class(DIGITS, false),
            'D' => class(DIGITS, true),
            'p' => {
                let mut name = String::from(r"\p");
                for character in self.rest.by_ref() {
                    name.push(character);
                    if character == '}' {
                        break;
                    }
                }
                Escape::Class(name, false)
            }
            't' => Escape::Literal('\t'),
            'n' => Escape::Literal('\n'),
            'r' => Escape::Literal('\r'),
            'v' => Escape::Literal('\u{B}'),
            'f' => Escape::Literal('\u{C}'),
            'b' => Escape::Literal('\u{8}'),
            '0' => Escape::Literal('\0'),
            'x' => Escape::Literal(self.code(2)?),
            'u' => Escape::Literal(self.code(4)?),
            other => Escape::Literal(other),
        };
        Some(escape)
    }

    fn code(&mut self, digits: usize) -> Option<char> {
        let code: String = self.rest.by_ref().take(digits).collect();
        char::from_u32(u32::from_str_radix(&code, 16).ok()?)
    }

    fn class(&mut self) {
        let negated = self.rest.next_if_eq(&'^').is_some();
        if self.rest.next_if_eq(&']').is_some() {
            // `[^]` is any character at all, and `[]` is none.
            self.written.push_str(if negated {
                "(?s:.)"
            } else {
                r"[^\x00-\u{10FFFF}]"
            });
            return;
        }
        self.written.push_str(if negated { "[^" } else { "[" });
        while let Some(character) = self.rest.next() {
            let start = match character {
                ']' => break,
                '\\' => match self.read_escape() {
                    Some(Escape::Class(characters, false)) => {
                        self.written.push_str(&characters);
                        continue;
                    }
                    Some(Escape::Class(characters, true)) => {
                        self.written.push_str(&format!("[^{characters}]"));
                        continue;
                    }
                    Some(Escape::Literal(character)) => character,
                    None => continue,
                },
                other => other,
            };
            match self.range_end() {
                Some(end) => self.class_range(start, end),
                None => self.spellings(start),
            }
        }
        self.written.push(']');
    }

    /// The `z` of `a-z`, when a range follows the character just read.
    fn range_end(&mut self) -> Option<char> {
        let mut ahead = self.rest.clone();
        if ahead.next() != Some('-') {
            return None;
        }
        match ahead.next() {
            None | Some(']') => return None,
            // A class ends no range, so the `-` stands for itself.
            Some('\\') if ahead.next().is_some_and(|next| "sSwWdDp".contains(next)) => return None,
            Some(_) => {}
        }
        self.rest.next();
        match self.rest.next()? {
            '\\' => match self.read_escape()? {
                Escape::Literal(character) => Some(character),
                Escape::Class(..) => None,
            },
            other => Some(other),
        }
    }

    fn class_range(&mut self, start: char, end: char) {
        let mut push = |from: char, to: char| {
            push_escaped(&mut self.written, from);
            self.written.push('-');
            push_escaped(&mut self.written, to);
        };
        push(start, end);
        // JavaScript sees a character past the first 65,536 as two halves, and such a range holds both.
        if start < '\u{D7FF}' && ('\u{E000}'..='\u{FFFF}').contains(&end) {
            push('\u{10000}', '\u{10FFFF}');
        }
        if !self.ignore_case {
            return;
        }
        for (first, last) in [('a', 'z'), ('A', 'Z')] {
            let (from, to) = (start.max(first), end.min(last));
            if from <= to {
                push(other_case(from), other_case(to));
            }
        }
    }

    fn literal(&mut self, character: char) {
        if self.ignore_case && other_case(character) != character {
            self.written.push('[');
            self.spellings(character);
            self.written.push(']');
        } else {
            push_escaped(&mut self.written, character);
        }
    }

    fn spellings(&mut self, character: char) {
        push_escaped(&mut self.written, character);
        if self.ignore_case && other_case(character) != character {
            push_escaped(&mut self.written, other_case(character));
        }
    }
}

fn push_escaped(written: &mut String, character: char) {
    if r"\.+*?()|[]{}^$#&-~".contains(character) {
        written.push('\\');
    }
    written.push(character);
}

/// A letter in its other case. No grammar that ignores case names a letter outside ASCII.
fn other_case(character: char) -> char {
    if character.is_ascii_lowercase() {
        character.to_ascii_uppercase()
    } else {
        character.to_ascii_lowercase()
    }
}
