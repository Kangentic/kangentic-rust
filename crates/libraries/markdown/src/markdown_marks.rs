//! Marks set into Markdown before comrak reads it, and taken out of what it read.
//!
//! In some places comrak decides by a character next to another one, and `micromark` decides differently. A letter
//! that is in no text, put between the two, makes both read the same. Each of these has a letter of its own, so that what
//! was set beside it is known from what the text had there:
//!
//! - `http://localhost:3000` is an address for the original. comrak wants a full stop in the host, so it gets one with
//!   the mark after it.
//! - The backslashes of `markdown_ticks` stand behind a mark.
//! - In `**Done:**🎉` the original looks at half of the emoji, which is no punctuation, and so the asterisks stay as
//!   they are. comrak sees a symbol there. The mark stands between them.
//! - comrak calls itself for each mail address in a line, which fills the stack. Behind the `@` of the later ones stands
//!   the same mark, so it sees none, and `link_addresses` finds them.

use std::borrow::Cow;

use crate::markdown_autolinks::{is_punctuation, is_space};
use crate::markdown_document_pipeline::{ListItem, Node, PropertyValue};

/// What marks can be: characters for private use, which mean nothing by themselves.
const MARKS: std::ops::RangeInclusive<char> = '\u{e000}'..='\u{f8ff}';

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Marks {
    /// Behind the full stop of a host.
    host: char,
    /// Before the backslash of an unclosed backtick.
    tick: char,
    /// By itself.
    between: char,
}

impl Marks {
    /// Marks the text does not have, written in no way it could have them. `None` for a text that holds nearly all 6,400.
    fn for_text(text: &str) -> Option<Self> {
        let has_codes = text.contains(['%', '&']);
        let lowercase = has_codes.then(|| text.to_ascii_lowercase());
        let is_free = |mark: &char| {
            let number = u32::from(*mark);
            let is_coded = |text: &String| {
                let written = [
                    encoded(*mark).to_ascii_lowercase(),
                    format!("{number:x};"),
                    format!("{number};"),
                ];
                written.iter().any(|written| text.contains(written))
            };
            !text.contains(*mark) && !lowercase.as_ref().is_some_and(is_coded)
        };
        let mut free = MARKS.filter(is_free);
        Some(Self {
            host: free.next()?,
            tick: free.next()?,
            between: free.next()?,
        })
    }
}

/// The character in an address.
fn encoded(character: char) -> String {
    let mut buffer = [0; 4];
    let bytes = character.encode_utf8(&mut buffer).bytes();
    bytes.map(|byte| format!("%{byte:02X}")).collect()
}

/// The text with something set in at each place. The places are in order.
fn with_set_in(text: &str, places: &[(usize, &str)]) -> String {
    let added: usize = places.iter().map(|(_, set_in)| set_in.len()).sum();
    let mut marked = String::with_capacity(text.len() + added);
    let mut copied = 0;
    for (at, set_in) in places {
        marked.push_str(&text[copied..*at]);
        marked.push_str(set_in);
        copied = *at;
    }
    marked.push_str(&text[copied..]);
    marked
}

pub(crate) struct Marked<'a> {
    pub(crate) text: Cow<'a, str>,
    marks: Option<Marks>,
}

impl<'a> Marked<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        let hosts = plain_hosts(text);
        let between: Vec<usize> = emoji_beside_marks(text)
            .chain(later_mail_signs(text))
            .collect();
        let mut marked = Self {
            text: Cow::Borrowed(text),
            marks: None,
        };
        if hosts.is_empty() && between.is_empty() {
            return marked;
        }
        marked.marks = Marks::for_text(text);
        if let Some(marks) = marked.marks {
            let (host, mark) = (format!(".{}", marks.host), marks.between.to_string());
            let hosts = hosts.into_iter().map(|at| (at, host.as_str()));
            let between = between.into_iter().map(|at| (at, mark.as_str()));
            let mut places: Vec<(usize, &str)> = hosts.chain(between).collect();
            places.sort_unstable();
            marked.text = with_set_in(text, &places).into();
        }
        marked
    }

    /// Sets a backslash before each of these backticks, which are in order.
    pub(crate) fn escape_ticks(&mut self, ticks: &[usize]) {
        self.marks = self.marks.or_else(|| Marks::for_text(&self.text));
        if let Some(marks) = self.marks {
            let backslash = format!("{}\\", marks.tick);
            let places: Vec<(usize, &str)> =
                ticks.iter().map(|&at| (at, backslash.as_str())).collect();
            self.text = with_set_in(&self.text, &places).into();
        }
    }

    /// The text without marks, and without what was set in beside them. In an address they are percent-encoded.
    pub(crate) fn clean(&self, text: &mut String) {
        let Some(marks) = self.marks else { return };
        for (mark, before, after) in [
            (marks.host, ".", ""),
            (marks.tick, "", "\\"),
            (marks.between, "", ""),
        ] {
            if text.contains(mark) {
                let set_in = format!("{before}{mark}{after}");
                *text = text.replace(&set_in, "").replace(mark, "");
            }
            if text.contains('%') {
                let mark = encoded(mark);
                let set_in = format!("{before}{mark}{}", after.replace('\\', "%5C"));
                *text = text.replace(&set_in, "").replace(&mark, "");
            }
        }
    }

    pub(crate) fn clean_all(&self, nodes: &mut [Node]) {
        if self.marks.is_none() {
            return;
        }
        for node in nodes {
            match node {
                Node::Text { value } | Node::Raw { value } | Node::Comment { value } => {
                    self.clean(value);
                }
                Node::Element(element) => {
                    for value in element.properties.values_mut() {
                        match value {
                            PropertyValue::Text(value) => self.clean(value),
                            PropertyValue::List(items) => {
                                for item in items {
                                    if let ListItem::Text(item) = item {
                                        self.clean(item);
                                    }
                                }
                            }
                            PropertyValue::Flag(_) | PropertyValue::Number(_) => {}
                        }
                    }
                    self.clean_all(&mut element.children);
                }
            }
        }
    }
}

/// The ends of the hosts of web addresses that have no full stop in them.
fn plain_hosts(text: &str) -> Vec<usize> {
    let ends = text.match_indices("://").filter_map(|(at, slashes)| {
        let protocol = &text.as_bytes()[..at];
        let is_web = [&b"http"[..], b"https"].iter().any(|web| {
            let start = protocol.len().checked_sub(web.len());
            start.is_some_and(|start| protocol[start..].eq_ignore_ascii_case(web))
        });
        let rest = &text[at + slashes.len()..];
        let is_part = |character: char| {
            matches!(character, '-' | '.' | '_')
                || !(is_space(character) || is_punctuation(character))
        };
        let host = rest.trim_start_matches(is_part).len();
        let host = rest[..rest.len() - host].trim_end_matches(['.', '_']);
        let is_plain =
            is_web && !host.is_empty() && !host.starts_with(['-', '_']) && !host.contains('.');
        is_plain.then_some(at + slashes.len() + host.len())
    });
    ends.collect()
}

/// How many mail addresses in a line are left to comrak.
const MAIL_SIGNS: usize = 200;

/// The places behind the `@` in a line that has more of them, but for those in `<a@b.example>`.
fn later_mail_signs(text: &str) -> impl Iterator<Item = usize> {
    let mut in_line = 0;
    text.char_indices().filter_map(move |(at, character)| {
        let length = match character {
            '@' => 1,
            '&' => written_mail_sign(&text[at..])?,
            '\r' | '\n' => {
                in_line = 0;
                return None;
            }
            _ => return None,
        };
        in_line += 1;
        (in_line > MAIL_SIGNS && !is_in_angles(text, at)).then_some(at + length)
    })
}

/// Whether the `@` at `at` is in something like `<a@b.example>`.
fn is_in_angles(text: &str, at: usize) -> bool {
    let is_inside =
        |character: char| !matches!(character, '<' | '>' | '@' | ' ' | '\t' | '\r' | '\n');
    let (before, after) = (&text[..at], &text[at + 1..]);
    before.trim_end_matches(is_inside).ends_with('<')
        && after.trim_start_matches(is_inside).starts_with('>')
}

/// How long the entity is with which `text` begins, when it stands for an `@`.
fn written_mail_sign(text: &str) -> Option<usize> {
    const NAME: &str = "&commat;";
    if text.starts_with(NAME) {
        return Some(NAME.len());
    }
    let number = text.strip_prefix("&#")?;
    // Markdown reads at most seven digits.
    let end = number.bytes().take(9).position(|byte| byte == b';')?;
    let digits = &number[..end];
    let code = match digits.strip_prefix(['x', 'X']) {
        Some(digits) => u32::from_str_radix(digits, 16),
        None => digits.parse(),
    };
    (code == Ok(u32::from('@'))).then_some(text.len() - number.len() + end + 1)
}

/// The places between `*`, `_` or `~` and a symbol past the first 65,536 characters.
fn emoji_beside_marks(text: &str) -> impl Iterator<Item = usize> {
    let is_mark = |character: char| matches!(character, '*' | '_' | '~');
    text.char_indices()
        .filter(|(_, character)| character.len_utf8() == 4)
        .flat_map(move |(at, character)| {
            let end = at + character.len_utf8();
            let before = text[..at].ends_with(is_mark).then_some(at);
            let after = text[end..].starts_with(is_mark).then_some(end);
            before.into_iter().chain(after)
        })
}

#[cfg(test)]
mod tests {
    use super::{MARKS, Marked, written_mail_sign};

    #[test]
    fn a_mark_is_a_character_the_text_does_not_have() {
        let text = "\u{e000} %ee%80%81 &#xE002; &#57347; http://box/a.**\u{1f389} `";
        let mut marked = Marked::new(text);
        marked.escape_ticks(&[marked.text.len() - 1]);
        let expected = "\u{e000} %ee%80%81 &#xE002; &#57347; http://box.\u{e004}/a.**\u{e006}\u{1f389} \u{e005}\\`";
        assert_eq!(marked.text, expected);
        let mut cleaned = expected.to_owned();
        marked.clean(&mut cleaned);
        assert_eq!(cleaned, text);
        let mut address = "http://box.%EE%80%84/%EE%80%80%EE%80%85%5C%60%5C.%EE%80%86".to_owned();
        marked.clean(&mut address);
        assert_eq!(address, "http://box/%EE%80%80%60%5C.");
    }

    #[test]
    fn a_mail_sign_can_be_written_as_a_number_or_a_name() {
        for sign in ["&#64;", "&#0000064;", "&#x40;", "&#X0040;", "&commat;"] {
            assert_eq!(written_mail_sign(&format!("{sign}b")), Some(sign.len()));
        }
        for other in [
            "&",
            "&#64",
            "&#65;",
            "&#x64;",
            "&#;",
            "&amp;",
            "&#\u{4e2d}\u{4e2d}\u{4e2d};",
        ] {
            assert_eq!(written_mail_sign(other), None, "{other}");
        }
    }

    #[test]
    fn a_text_that_has_them_all_gets_none() {
        let text: String = MARKS.chain(" http://box".chars()).collect();
        let mut marked = Marked::new(&text);
        marked.escape_ticks(&[0]);
        assert_eq!(marked.text, text);
        let mut shown = text.clone();
        marked.clean(&mut shown);
        assert_eq!(shown, text);
    }
}
