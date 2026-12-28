//! A reader for the XML inside an Office file: elements, attributes and text, in order. It never fails, and
//! reads what it can of a broken part.

use std::borrow::Cow;
use std::iter::from_fn;
use std::sync::LazyLock;

use indexmap::IndexMap;
use kangentic_shared_domain::js::{is_space, trim};
use regex::Regex;

/// An element's attributes, by the names as written, prefix included.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attributes<'xml>(IndexMap<&'xml str, Cow<'xml, str>>);

impl<'xml> Attributes<'xml> {
    fn read(body: &'xml str) -> Self {
        static ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| {
            const SPACE: &str = r"\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";
            let source = format!(r#"([^{SPACE}=/]+)[{SPACE}]*=[{SPACE}]*(?:"([^"]*)"|'([^']*)')"#);
            #[expect(
                clippy::expect_used,
                reason = "the pattern is a constant, and the tests use it"
            )]
            Regex::new(&source).expect("a pattern in the source is valid")
        });
        let mut attributes = Self::default();
        for found in ATTRIBUTE.captures_iter(body) {
            let name = found.get(1).map_or("", |name| name.as_str());
            let value = found.get(2).or_else(|| found.get(3));
            let value = decode_xml_entities(value.map_or("", |value| value.as_str()));
            attributes.0.insert(name, value);
        }
        attributes
    }

    /// The value under exactly this name.
    #[must_use]
    pub fn exact(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(AsRef::as_ref)
    }

    /// The value under this name with a prefix, `r:id` for `id`.
    #[must_use]
    pub(super) fn prefixed(&self, name: &str) -> Option<&str> {
        let (_, value) = self
            .0
            .iter()
            .find(|(written, _)| written.contains(':') && local_name(written) == name)?;
        Some(value)
    }

    /// The value under this name, with a prefix or without.
    #[must_use]
    pub(super) fn any(&self, name: &str) -> Option<&str> {
        self.exact(name).or_else(|| self.prefixed(name))
    }

    /// Every attribute, in the order written.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(name, value)| (*name, value.as_ref()))
    }
}

/// Names have no prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XmlEvent<'xml> {
    Open {
        name: &'xml str,
        attributes: Attributes<'xml>,
    },
    Close {
        name: &'xml str,
    },
    Text(Cow<'xml, str>),
}

fn local_name(name: &str) -> &str {
    name.split_once(':').map_or(name, |(_, local)| local)
}

/// What a name between `&` and `;` stands for.
///
/// The original looks it up in a plain object, so the names every JavaScript object has come out as the text of
/// that function. Kept as it is.
fn named_entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "constructor" => "function Object() { [native code] }",
        "hasOwnProperty" => "function hasOwnProperty() { [native code] }",
        "isPrototypeOf" => "function isPrototypeOf() { [native code] }",
        "propertyIsEnumerable" => "function propertyIsEnumerable() { [native code] }",
        "toLocaleString" => "function toLocaleString() { [native code] }",
        "toString" => "function toString() { [native code] }",
        "valueOf" => "function valueOf() { [native code] }",
        _ => return None,
    })
}

enum Reference {
    Text(&'static str),
    Code(u32),
}

/// The reference that `text` starts with, just after its `&`, and how long it is.
fn reference(text: &str) -> Option<(Reference, usize)> {
    let end =
        text.find(|character: char| !character.is_ascii_alphanumeric() && character != '#')?;
    if !text[end..].starts_with(';') {
        return None;
    }
    let body = &text[..end];
    let found = if let Some(number) = body.strip_prefix('#') {
        let (digits, radix) = number
            .strip_prefix('x')
            .map_or((number, 10), |hex| (hex, 16));
        if digits.is_empty() || !digits.chars().all(|digit| digit.is_digit(radix)) {
            return None;
        }
        // A number too large for `u32` is no character either.
        let code = u32::from_str_radix(digits, radix)
            .ok()
            .filter(|code| (1..=0x0010_FFFF).contains(code))?;
        Reference::Code(code)
    } else if body.chars().all(|letter| letter.is_ascii_alphabetic()) {
        Reference::Text(named_entity(body)?)
    } else {
        return None;
    };
    Some((found, end + 1))
}

/// `&amp;`, `&#65;` and `&#x42;` as the characters they stand for. One it does not know stays as written.
#[must_use]
pub fn decode_xml_entities(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    // Half an emoji can be written as a reference of its own, and two halves in a row are the emoji.
    let mut units: Vec<u16> = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        units.extend(rest[..at].encode_utf16());
        let after = &rest[at + 1..];
        rest = match reference(after) {
            Some((Reference::Text(replacement), length)) => {
                units.extend(replacement.encode_utf16());
                &after[length..]
            }
            Some((Reference::Code(code), length)) => {
                match char::from_u32(code) {
                    Some(character) => units.extend(character.encode_utf16(&mut [0; 2]).iter()),
                    None => units.extend(u16::try_from(code)),
                }
                &after[length..]
            }
            None => {
                units.push(u16::from(b'&'));
                after
            }
        };
    }
    units.extend(rest.encode_utf16());
    Cow::Owned(String::from_utf16_lossy(&units))
}

/// Where the tag ends whose inside starts at `from`. A `>` inside quotes does not end it.
fn tag_end(xml: &str, from: usize) -> Option<usize> {
    let mut quote = None;
    for (index, byte) in xml.bytes().enumerate().skip(from) {
        match (quote, byte) {
            (Some(open), _) if byte == open => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(byte),
            (None, b'>') => return Some(index),
            (None, _) => {}
        }
    }
    None
}

/// The parts of an XML text, in order.
pub fn xml_events(xml: &str) -> impl Iterator<Item = XmlEvent<'_>> {
    let mut index = 0;
    let mut closing = None;
    from_fn(move || {
        if let Some(name) = closing.take() {
            return Some(XmlEvent::Close { name });
        }
        // Where the search for `end` from `from` leaves off: after it, or at the end of the text.
        let past = |from: usize, end: &str| {
            xml[from..]
                .find(end)
                .map_or(xml.len(), |found| from + found + end.len())
        };
        while index < xml.len() {
            let Some(open) = xml[index..].find('<').map(|found| index + found) else {
                let text = &xml[index..];
                index = xml.len();
                return Some(XmlEvent::Text(decode_xml_entities(text)));
            };
            if open > index {
                let text = &xml[index..open];
                index = open;
                return Some(XmlEvent::Text(decode_xml_entities(text)));
            }
            let tag = &xml[open..];
            if tag.starts_with("<!--") {
                index = past(open + 4, "-->");
                continue;
            }
            if tag.starts_with("<![CDATA[") {
                let start = open + 9;
                let end = xml[start..].find("]]>").map(|found| start + found);
                index = end.map_or(xml.len(), |end| end + 3);
                let text = &xml[start..end.unwrap_or(xml.len())];
                if !text.is_empty() {
                    return Some(XmlEvent::Text(Cow::Borrowed(text)));
                }
                continue;
            }
            if tag.starts_with("<?") || tag.starts_with("<!") {
                index = past(open, ">");
                continue;
            }
            let Some(end) = tag_end(xml, open + 1) else {
                index = xml.len();
                return None;
            };
            index = end + 1;
            let inner = &xml[open + 1..end];
            if let Some(name) = inner.strip_prefix('/') {
                return Some(XmlEvent::Close {
                    name: local_name(trim(name)),
                });
            }
            let body = inner.strip_suffix('/');
            let is_closed = body.is_some();
            let body = body.unwrap_or(inner);
            let name_end = body
                .find(|character: char| is_space(character) || matches!(character, '/' | '>'))
                .unwrap_or(body.len());
            if name_end == 0 {
                continue;
            }
            let name = local_name(&body[..name_end]);
            if is_closed {
                closing = Some(name);
            }
            return Some(XmlEvent::Open {
                name,
                attributes: Attributes::read(&body[name_end..]),
            });
        }
        None
    })
}

/// The same, without the elements named in `skip` and all that is in them.
///
/// A file that closes more than it opens can bring the depth to -1, which the original also writes for "nothing is
/// skipped". An element to skip that opens there is shown. Kept as it is.
pub(super) fn walk<'xml>(
    xml: &'xml str,
    skip: &'static [&'static str],
) -> impl Iterator<Item = XmlEvent<'xml>> {
    const NOTHING: i64 = -1;
    let mut skipping_at = NOTHING;
    let mut depth = 0_i64;
    xml_events(xml).filter(move |event| match event {
        XmlEvent::Open { name, .. } => {
            depth += 1;
            if skipping_at == NOTHING && skip.contains(name) {
                skipping_at = depth;
            }
            skipping_at == NOTHING
        }
        XmlEvent::Close { .. } => {
            let is_shown = skipping_at == NOTHING;
            if skipping_at == depth {
                skipping_at = NOTHING;
            }
            depth -= 1;
            is_shown
        }
        XmlEvent::Text(_) => skipping_at == NOTHING,
    })
}
