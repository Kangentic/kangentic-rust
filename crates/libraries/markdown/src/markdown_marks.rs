//! Marks set into Markdown before comrak reads it, and taken out of what it read.
//!
//! In two places comrak decides by a character next to another one, and `micromark` decides differently. A letter
//! that is in no text, put between the two, makes both read the same. The third keeps comrak from filling the stack:
//!
//! - `http://localhost:3000` is an address for the original. comrak wants a full stop in the host, so it gets one with
//!   the mark after it.
//! - In `**Done:**🎉` the original looks at half of the emoji, which is no punctuation, and so the asterisks stay as
//!   they are. comrak sees a symbol there. The mark stands between them.
//! - comrak calls itself for each mail address in a line. Behind the `@` of the later ones stands the mark, so it
//!   sees none, and `link_addresses` finds them.

use std::borrow::Cow;

use crate::markdown_autolinks::{is_punctuation, is_space};
use crate::markdown_document_pipeline::{ListItem, Node, PropertyValue};

/// What marks can be: characters for private use, which mean nothing by themselves.
const MARKS: std::ops::RangeInclusive<char> = '\u{e000}'..='\u{f8ff}';

pub(crate) struct Marked<'a> {
    pub(crate) text: Cow<'a, str>,
    mark: Option<char>,
}

impl<'a> Marked<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        let unmarked = Self {
            text: Cow::Borrowed(text),
            mark: None,
        };
        let mut places = plain_hosts(text);
        places.extend(emoji_beside_marks(text).map(|at| (at, false)));
        places.extend(later_mail_signs(text).map(|at| (at, false)));
        if places.is_empty() {
            return unmarked;
        }
        // A text that holds all 6,400 of them is read with none.
        let Some(mark) = MARKS.into_iter().find(|&mark| !text.contains(mark)) else {
            return unmarked;
        };
        places.sort_unstable();
        let mut marked = String::with_capacity(text.len() + places.len() * 4);
        let mut copied = 0;
        for (at, is_host) in places {
            marked.push_str(&text[copied..at]);
            if is_host {
                marked.push('.');
            }
            marked.push(mark);
            copied = at;
        }
        marked.push_str(&text[copied..]);
        Self {
            text: Cow::Owned(marked),
            mark: Some(mark),
        }
    }

    /// The text without marks. In an address they are percent-encoded.
    pub(crate) fn clean(&self, text: &mut String) {
        let Some(mark) = self.mark else { return };
        if text.contains(mark) {
            *text = text.replace(&format!(".{mark}"), "").replace(mark, "");
        }
        let mut buffer = [0; 4];
        let bytes = mark.encode_utf8(&mut buffer).bytes();
        let encoded: String = bytes.map(|byte| format!("%{byte:02X}")).collect();
        if text.contains(&encoded) {
            *text = text
                .replace(&format!(".{encoded}"), "")
                .replace(&encoded, "");
        }
    }

    pub(crate) fn clean_all(&self, nodes: &mut [Node]) {
        if self.mark.is_none() {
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
fn plain_hosts(text: &str) -> Vec<(usize, bool)> {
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
        is_plain.then_some((at + slashes.len() + host.len(), true))
    });
    ends.collect()
}

/// How many mail addresses in a line are left to comrak.
const MAIL_SIGNS: usize = 200;

/// The places behind the `@` in a line that has more of them, but for those in `<a@b.example>`.
fn later_mail_signs(text: &str) -> impl Iterator<Item = usize> {
    let is_name = |character: char| !matches!(character, '<' | '@' | ' ' | '\t' | '\r' | '\n');
    let mut in_line = 0;
    let signs = text.char_indices().filter(move |&(_, character)| {
        match character {
            '@' => in_line += 1,
            '\r' | '\n' => in_line = 0,
            _ => {}
        }
        character == '@' && in_line > MAIL_SIGNS
    });
    signs
        .filter(move |&(at, _)| !text[..at].trim_end_matches(is_name).ends_with('<'))
        .map(|(at, sign)| at + sign.len_utf8())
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
    use super::{MARKS, Marked};

    #[test]
    fn a_mark_is_a_character_the_text_does_not_have() {
        let marked = Marked::new("\u{e000} http://box/a **\u{1f389}");
        assert_eq!(
            marked.text,
            "\u{e000} http://box.\u{e001}/a **\u{e001}\u{1f389}"
        );
        let mut address = "http://box.%EE%80%81/%EE%80%80".to_owned();
        marked.clean(&mut address);
        assert_eq!(address, "http://box/%EE%80%80");
    }

    #[test]
    fn a_text_that_has_them_all_gets_none() {
        let text: String = MARKS.chain(" http://box".chars()).collect();
        let marked = Marked::new(&text);
        assert_eq!(marked.text, text);
        let mut shown = text.clone();
        marked.clean(&mut shown);
        assert_eq!(shown, text);
    }
}
