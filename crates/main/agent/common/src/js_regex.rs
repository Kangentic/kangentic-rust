//! JavaScript's regular expressions.
//!
//! The same source means other things in Rust: its `\s`, `\w`, `\d` and `\b` take all of Unicode, its `.` and
//! `$` know one line end where JavaScript knows four, and its `i` flag takes a Kelvin sign for a `k`. So a
//! pattern of the original is copied as it is, and [`JsRegex`] rewrites it.

use std::collections::HashMap;
use std::sync::LazyLock;

use fancy_regex::{Captures, Regex, RegexBuilder};

/// The characters of JavaScript's `\s`, for inside a class.
const SPACES: &str = r"\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}";
const WORD: &str = "0-9A-Za-z_";
const DIGITS: &str = "0-9";
/// JavaScript's line ends.
const LINE_ENDS: &str = r"\n\r\u{2028}\u{2029}";

/// A regular expression that matches what it matches in JavaScript.
///
/// It reads what the original's patterns use: groups, classes, quantifiers, look-around, `\s \w \d \b` and
/// `\u` escapes, with the flags `i` and `m`. The caller picks between one match and all, so `g` says nothing.
#[derive(Debug, Clone)]
pub struct JsRegex(Regex);

impl JsRegex {
    /// `new RegExp(source, flags)` for a source that is a constant, or one built from escaped text.
    ///
    /// # Panics
    /// When the source is no pattern, which only a mistake in this crate's own source can cause.
    #[must_use]
    pub fn new(source: &str, flags: &str) -> Self {
        let translated = Translator::translate(source, flags.contains('i'), flags.contains('m'));
        // The original has no limit on how long it tries.
        let regex = RegexBuilder::new(&translated)
            .backtrack_limit(usize::MAX)
            .build();
        #[expect(
            clippy::expect_used,
            reason = "the patterns are constants, and the tests use every one"
        )]
        Self(regex.expect("a pattern in the source is valid"))
    }

    /// `regex.test(text)`
    #[must_use]
    pub fn is_match(&self, text: &str) -> bool {
        // With no limit set, the only error left is one of memory.
        self.0.is_match(text).unwrap_or(false)
    }

    /// `regex.exec(text)`
    #[must_use]
    pub fn captures<'text>(&self, text: &'text str) -> Option<Captures<'text, str>> {
        self.0.captures(text).unwrap_or(None)
    }

    /// One group of the first match: `regex.exec(text)?.[group]`.
    #[must_use]
    pub fn group<'text>(&self, text: &'text str, group: usize) -> Option<&'text str> {
        self.captures(text)?.get(group).map(|found| found.as_str())
    }

    /// `text.matchAll(regex)`
    pub fn captures_iter<'text>(
        &self,
        text: &'text str,
    ) -> impl Iterator<Item = Captures<'text, str>> {
        self.0.captures_iter(text).map_while(Result::ok)
    }

    /// `text.match(regex) ?? []`, with the flag `g`.
    #[must_use]
    pub fn all<'text>(&self, text: &'text str) -> Vec<&'text str> {
        self.0
            .find_iter(text)
            .map_while(Result::ok)
            .map(|found| found.as_str())
            .collect()
    }

    /// `text.replace(regex, replacement)`: the first match only. The replacement is plain text.
    #[must_use]
    pub fn replace(&self, text: &str, replacement: &str) -> String {
        match self.0.find(text) {
            Ok(Some(found)) => [&text[..found.start()], replacement, &text[found.end()..]].concat(),
            _ => text.to_owned(),
        }
    }

    /// `text.replaceAll(regex, replacement)`. The replacement is plain text.
    #[must_use]
    pub fn replace_all(&self, text: &str, replacement: &str) -> String {
        self.replace_all_with(text, |_| replacement.to_owned())
    }

    /// `text.replaceAll(regex, (...) => replacement)`
    #[must_use]
    pub fn replace_all_with(
        &self,
        text: &str,
        mut replacement: impl FnMut(&Captures<'_, str>) -> String,
    ) -> String {
        let mut replaced = String::with_capacity(text.len());
        let mut copied = 0;
        for captures in self.captures_iter(text) {
            let Some(found) = captures.get(0) else {
                continue;
            };
            replaced.push_str(&text[copied..found.start()]);
            replaced.push_str(&replacement(&captures));
            copied = found.end();
        }
        replaced.push_str(&text[copied..]);
        replaced
    }

    /// `text.split(regex)`, for a pattern with no groups that never matches nothing.
    #[must_use]
    pub fn split<'text>(&self, text: &'text str) -> Vec<&'text str> {
        let mut parts = Vec::new();
        let mut start = 0;
        for found in self.0.find_iter(text).map_while(Result::ok) {
            parts.push(&text[start..found.start()]);
            start = found.end();
        }
        parts.push(&text[start..]);
        parts
    }
}

/// A pattern of the original, made once.
#[macro_export]
macro_rules! js_regex {
    ($source:expr) => {
        $crate::js_regex!($source, "")
    };
    ($source:expr, $flags:expr) => {{
        static PATTERN: std::sync::LazyLock<$crate::js_regex::JsRegex> =
            std::sync::LazyLock::new(|| $crate::js_regex::JsRegex::new($source, $flags));
        &*PATTERN
    }};
}

/// `text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')`: a text as a pattern for itself.
#[must_use]
pub fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if ".*+?^${}()|[]\\".contains(character) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

struct Translator<'source> {
    rest: std::iter::Peekable<std::str::Chars<'source>>,
    ignore_case: bool,
    multi_line: bool,
    written: String,
}

/// What one escape stands for.
enum Escape {
    /// The characters of a class, and whether it is every character but those.
    Class(&'static str, bool),
    Literal(char),
}

impl<'source> Translator<'source> {
    fn translate(source: &'source str, ignore_case: bool, multi_line: bool) -> String {
        let mut translator = Self {
            rest: source.chars().peekable(),
            ignore_case,
            multi_line,
            written: String::with_capacity(source.len() * 2),
        };
        while let Some(character) = translator.rest.next() {
            translator.next(character);
        }
        translator.written
    }

    fn next(&mut self, character: char) {
        match character {
            '\\' => self.escape(),
            '[' => self.class(),
            '.' => self.written.push_str(&format!("[^{LINE_ENDS}]")),
            '^' if self.multi_line => self.written.push_str(&format!("(?:^|(?<=[{LINE_ENDS}]))")),
            '$' if self.multi_line => self.written.push_str(&format!("(?:$|(?=[{LINE_ENDS}]))")),
            '(' => self.group_start(),
            '{' if !self.at_quantifier() => self.literal('{'),
            '^' | '$' | '|' | ')' | '*' | '+' | '?' | '{' => self.written.push(character),
            // The rest of a quantifier.
            '0'..='9' | ',' | '}' => {
                if character == '}' && !self.in_quantifier() {
                    self.literal('}');
                } else {
                    self.written.push(character);
                }
            }
            other => self.literal(other),
        }
    }

    /// Whether what follows a `{` makes it a quantifier: `{2}`, `{2,}` or `{2,3}`.
    fn at_quantifier(&self) -> bool {
        let inside: String = self
            .rest
            .clone()
            .take_while(|character| *character != '}')
            .collect();
        let closed = self.rest.clone().any(|character| character == '}');
        closed
            && inside.starts_with(|character: char| character.is_ascii_digit())
            && inside
                .chars()
                .all(|character| character.is_ascii_digit() || character == ',')
    }

    /// Whether the `}` just read ends a quantifier.
    fn in_quantifier(&self) -> bool {
        let before = self
            .written
            .trim_end_matches(|character: char| character.is_ascii_digit() || character == ',');
        before.ends_with('{') && !before.ends_with(r"\{")
    }

    /// `(`, with the `?:`, `?=`, `?!`, `?<=`, `?<!` or `?<name>` that may follow it.
    fn group_start(&mut self) {
        self.written.push('(');
        if self.rest.next_if_eq(&'?').is_none() {
            return;
        }
        self.written.push('?');
        for character in self.rest.by_ref() {
            self.written.push(character);
            if matches!(character, ':' | '=' | '!' | '>') {
                break;
            }
        }
    }

    fn literal(&mut self, character: char) {
        let spellings = self.spellings(character);
        if let [only] = spellings.as_slice() {
            push_escaped(&mut self.written, *only);
            return;
        }
        self.written.push('[');
        for spelling in spellings {
            push_escaped(&mut self.written, spelling);
        }
        self.written.push(']');
    }

    fn spellings(&self, character: char) -> Vec<char> {
        if self.ignore_case {
            either_case(character)
        } else {
            vec![character]
        }
    }

    fn escape(&mut self) {
        match self.rest.peek() {
            Some('b') => {
                self.rest.next();
                self.written.push_str(&format!(
                    "(?:(?<=[{WORD}])(?![{WORD}])|(?<![{WORD}])(?=[{WORD}]))"
                ));
            }
            // The text of an earlier group.
            Some('1'..='9') => self.written.push('\\'),
            _ => match self.read_escape() {
                Some(Escape::Class(characters, negated)) => {
                    let not = if negated { "^" } else { "" };
                    self.written.push_str(&format!("[{not}{characters}]"));
                }
                Some(Escape::Literal(character)) => self.literal(character),
                None => {}
            },
        }
    }

    /// What the characters after a backslash stand for, inside a class or outside one.
    fn read_escape(&mut self) -> Option<Escape> {
        let escape = match self.rest.next()? {
            's' => Escape::Class(SPACES, false),
            'S' => Escape::Class(SPACES, true),
            'w' => Escape::Class(WORD, false),
            'W' => Escape::Class(WORD, true),
            'd' => Escape::Class(DIGITS, false),
            'D' => Escape::Class(DIGITS, true),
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
        self.written.push('[');
        if self.rest.next_if_eq(&'^').is_some() {
            self.written.push('^');
        }
        while let Some(character) = self.rest.next() {
            if character == ']' {
                break;
            }
            let start = self.class_atom(character);
            if !self.range_follows() {
                if let Some(start) = start {
                    self.class_member(start);
                }
                continue;
            }
            self.rest.next();
            let end = self.rest.next().and_then(|next| self.class_atom(next));
            match (start, end) {
                (Some(start), Some(end)) => self.class_range(start, end),
                // A class escape at one end makes no range: both ends and the `-` are members.
                (start, end) => {
                    for member in start.into_iter().chain(['-']).chain(end) {
                        self.class_member(member);
                    }
                }
            }
        }
        self.written.push(']');
    }

    /// One character of a class. A class escape is written at once, as it cannot bound a range.
    fn class_atom(&mut self, character: char) -> Option<char> {
        if character != '\\' {
            return Some(character);
        }
        match self.read_escape()? {
            Escape::Class(characters, false) => self.written.push_str(characters),
            Escape::Class(characters, true) => {
                self.written.push_str(&format!("[^{characters}]"));
            }
            Escape::Literal(character) => return Some(character),
        }
        None
    }

    fn class_member(&mut self, character: char) {
        for spelling in self.spellings(character) {
            push_escaped(&mut self.written, spelling);
        }
    }

    /// Whether a `-` and the other end of a range follow the character just read.
    fn range_follows(&self) -> bool {
        let mut ahead = self.rest.clone();
        ahead.next() == Some('-') && !matches!(ahead.next(), None | Some(']'))
    }

    fn class_range(&mut self, start: char, end: char) {
        let mut push = |from: char, to: char| {
            push_escaped(&mut self.written, from);
            self.written.push('-');
            push_escaped(&mut self.written, to);
        };
        push(start, end);
        if !self.ignore_case {
            return;
        }
        for (first, last) in [('a', 'z'), ('A', 'Z')] {
            let (from, to) = (start.max(first), end.min(last));
            if from <= to {
                let other_case = |character: char| char::from(character as u8 ^ 0x20);
                push(other_case(from), other_case(to));
            }
        }
    }
}

fn push_escaped(written: &mut String, character: char) {
    if r"\.+*?()|[]{}^$#&-~".contains(character) {
        written.push('\\');
    }
    written.push(character);
}

/// What a character is compared as under JavaScript's `i` flag without its `u` flag: its capital, unless
/// that takes several characters or turns a letter outside ASCII into one inside it.
fn canonical(character: char) -> char {
    let mut upper = character.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(single), None)
            if u32::from(character) <= 0xFFFF
                && u32::from(single) <= 0xFFFF
                && (character.is_ascii() || !single.is_ascii()) =>
        {
            single
        }
        _ => character,
    }
}

/// Every character that is the same as this one under the `i` flag, itself first.
pub(crate) fn either_case(character: char) -> Vec<char> {
    static SAME: LazyLock<HashMap<char, Vec<char>>> = LazyLock::new(|| {
        let mut same: HashMap<char, Vec<char>> = HashMap::new();
        for character in '\0'..='\u{FFFF}' {
            let capital = canonical(character);
            if capital != character {
                same.entry(capital).or_default().push(character);
            }
        }
        same
    });
    let capital = canonical(character);
    let mut all = vec![character];
    let others = SAME.get(&capital).into_iter().flatten().copied();
    all.extend(
        [capital]
            .into_iter()
            .chain(others)
            .filter(|other| *other != character),
    );
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_what_the_same_pattern_matches_in_javascript() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "js-regex") {
            let regex = JsRegex::new(&case.argument::<String>(0), &case.argument::<String>(1));
            let texts: Vec<String> = case.argument(2);
            let groups_of = |found: Captures<'_, str>| -> Vec<Option<String>> {
                let groups = found.iter();
                groups
                    .map(|group| group.map(|group| group.as_str().to_owned()))
                    .collect()
            };
            let found: Vec<_> = texts
                .iter()
                .map(|text| {
                    let matches: Vec<_> = regex.captures_iter(text).map(groups_of).collect();
                    let first = regex.replace(text, "<$1>");
                    (matches, first, regex.replace_all(text, "<$1>"))
                })
                .collect();
            case.assert_returns(&found);
        }
    }

    #[test]
    fn escapes_a_text_as_the_original() {
        let text = r"C:\a (b)\[c]{d}^$.*+?|e-f";
        assert_eq!(escape(text), r"C:\\a \(b\)\\\[c\]\{d\}\^\$\.\*\+\?\|e-f");
        assert_eq!(
            JsRegex::new(&escape(text), "i")
                .all(&text.to_uppercase())
                .len(),
            1
        );
    }

    #[test]
    fn splits_as_javascript_does() {
        assert_eq!(
            JsRegex::new(r"\r?\n", "").split("a\r\n\nb\r"),
            ["a", "", "b\r"]
        );
        assert_eq!(JsRegex::new(r"\s+", "").split(" a b"), ["", "a", "b"]);
    }

    #[test]
    fn reads_the_rare_escapes_of_a_class_as_javascript_does() {
        let regex = JsRegex::new(r"[\v\f\b]+", "");
        assert_eq!(regex.all("a\u{B}\u{C}\u{8}b v f"), ["\u{B}\u{C}\u{8}"]);
    }
}
