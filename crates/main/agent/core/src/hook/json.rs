//! JSON as JavaScript holds it, for text that goes back to a CLI or into an events file byte for byte.
//!
//! `serde_json` cannot be used here. A cut after 200 or 2,000 units can leave half an emoji, which JavaScript
//! writes as `"\ud83d"`, and a plan approval echoes a tool's input with whatever halves it holds. Rust's text
//! has no form for a half, so a text is a list of UTF-16 units here.

use indexmap::IndexMap;
use serde_json::Value;

use kangentic_shared_domain::js;

/// A text of JavaScript's: UTF-16 units, halves of an emoji included.
pub type Units = Vec<u16>;

/// `JSON.parse` in the original has no limit. Past this many levels the text counts as broken JSON here, because
/// Rust would run out of stack, which ends the program.
const DEEPEST: usize = 512;

#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Text(Units),
    List(Vec<Json>),
    Object(Members),
}

/// An object's members in the order JavaScript goes through them. `None` is a member that is `undefined`: it is
/// not shown, and keeps its place for a later value.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Members(IndexMap<Units, Option<Json>>);

/// The text is not JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("not JSON")]
pub struct NotJson;

#[must_use]
pub fn units(text: &str) -> Units {
    text.encode_utf16().collect()
}

/// The text with U+FFFD for each half of an emoji, as Node writes it to a file.
#[must_use]
pub fn plain_text(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

/// `text.slice(0, count)`
#[must_use]
pub fn first(units: &[u16], count: usize) -> &[u16] {
    &units[..units.len().min(count)]
}

/// `text.indexOf(part, from)`
#[must_use]
pub fn find(text: &[u16], part: &[u16], from: usize) -> Option<usize> {
    if part.is_empty() {
        return Some(from.min(text.len()));
    }
    let rest = text.get(from..)?;
    let found = rest.windows(part.len()).position(|window| window == part)?;
    Some(from + found)
}

/// `text.includes(part)`
#[must_use]
pub fn includes(text: &[u16], part: &[u16]) -> bool {
    find(text, part, 0).is_some()
}

/// `text.split(part).join(other)`, for a `part` that is not empty.
#[must_use]
pub fn replace_all(text: &[u16], part: &[u16], other: &[u16]) -> Units {
    let mut replaced = Units::with_capacity(text.len());
    let mut from = 0;
    while let Some(at) = find(text, part, from) {
        replaced.extend_from_slice(&text[from..at]);
        replaced.extend_from_slice(other);
        from = at + part.len();
    }
    replaced.extend_from_slice(&text[from..]);
    replaced
}

/// The place of a key JavaScript keeps before all others: a whole number below 2^32 - 1, written plainly.
fn array_index(key: &[u16]) -> Option<u32> {
    let is_digit = |unit: &u16| (0x30..=0x39).contains(unit);
    let is_plain = matches!(key, [0x30])
        || (key.first().is_some_and(|first| *first != 0x30) && key.len() <= 10);
    if !is_plain || !key.iter().all(is_digit) {
        return None;
    }
    let number = key
        .iter()
        .fold(0_u64, |number, unit| number * 10 + u64::from(unit - 0x30));
    u32::try_from(number)
        .ok()
        .filter(|index| *index != u32::MAX)
}

impl Members {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn get(&self, key: &[u16]) -> Option<&Json> {
        self.0.get(key)?.as_ref()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.iter().count()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Units, &Json)> {
        self.0
            .iter()
            .filter_map(|(key, value)| Some((key, value.as_ref()?)))
    }

    /// `object[key] = value`. A key that is there keeps its place.
    pub fn insert(&mut self, key: Units, value: Json) {
        let is_new = !self.0.contains_key(&key);
        let index = array_index(&key);
        self.0.insert(key, Some(value));
        if is_new && index.is_some() {
            // Stable, and `None` has to come last.
            self.0
                .sort_by_key(|key, _| array_index(key).map_or((1, 0), |index| (0, index)));
        }
    }

    /// [`Self::insert`] for a name of ours, which is never a number.
    pub fn set(&mut self, name: &str, value: impl Into<Json>) {
        self.0.insert(units(name), Some(value.into()));
    }

    /// `object[name] = undefined`, which `JSON.stringify` then leaves out.
    pub fn unset(&mut self, name: &str) {
        self.0.insert(units(name), None);
    }

    #[must_use]
    pub fn named(&self, name: &str) -> Option<&Json> {
        self.get(&units(name))
    }
}

impl FromIterator<(Units, Json)> for Members {
    fn from_iter<Source: IntoIterator<Item = (Units, Json)>>(members: Source) -> Self {
        let members = members.into_iter().map(|(key, value)| (key, Some(value)));
        let mut members: IndexMap<Units, Option<Json>> = members.collect();
        if members.keys().any(|key| array_index(key).is_some()) {
            members.sort_by_key(|key, _| array_index(key).map_or((1, 0), |index| (0, index)));
        }
        Self(members)
    }
}

impl From<&str> for Json {
    fn from(text: &str) -> Self {
        Self::Text(units(text))
    }
}

impl From<&[u16]> for Json {
    fn from(text: &[u16]) -> Self {
        Self::Text(text.to_vec())
    }
}

impl From<Units> for Json {
    fn from(text: Units) -> Self {
        Self::Text(text)
    }
}

impl From<bool> for Json {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<f64> for Json {
    fn from(number: f64) -> Self {
        Self::Number(number)
    }
}

impl From<Members> for Json {
    fn from(members: Members) -> Self {
        Self::Object(members)
    }
}

impl From<&Value> for Json {
    fn from(value: &Value) -> Self {
        match value {
            Value::Null => Self::Null,
            Value::Bool(value) => Self::Bool(*value),
            Value::Number(number) => Self::Number(number.as_f64().unwrap_or(f64::NAN)),
            Value::String(text) => Self::from(text.as_str()),
            Value::Array(items) => Self::List(items.iter().map(Self::from).collect()),
            Value::Object(members) => {
                let members = members
                    .iter()
                    .map(|(key, member)| (units(key), Self::from(member)));
                Self::Object(members.collect())
            }
        }
    }
}

impl Json {
    /// `JSON.parse(text)`
    ///
    /// # Errors
    /// When the text is not JSON, or has more than 512 levels.
    pub fn parse(text: &str) -> Result<Self, NotJson> {
        let mut reader = Reader { text, at: 0 };
        let value = reader.value(0)?;
        reader.skip_space();
        if reader.at == text.len() {
            Ok(value)
        } else {
            Err(NotJson)
        }
    }

    /// `JSON.stringify(value)`. It is always whole text, since JavaScript writes half an emoji as an escape.
    #[must_use]
    pub fn stringify(&self) -> String {
        let mut written = String::new();
        self.write(&mut written);
        written
    }

    fn write(&self, written: &mut String) {
        match self {
            Self::Null => written.push_str("null"),
            Self::Bool(value) => written.push_str(if *value { "true" } else { "false" }),
            Self::Number(number) if number.is_finite() => written.push_str(&number_text(*number)),
            Self::Number(_) => written.push_str("null"),
            Self::Text(text) => write_text(text, written),
            Self::List(items) => {
                written.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        written.push(',');
                    }
                    item.write(written);
                }
                written.push(']');
            }
            Self::Object(members) => {
                written.push('{');
                for (index, (key, member)) in members.iter().enumerate() {
                    if index > 0 {
                        written.push(',');
                    }
                    write_text(key, written);
                    written.push(':');
                    member.write(written);
                }
                written.push('}');
            }
        }
    }

    /// `String(value)`. An object whose own `toString` is not a function throws there, and no CLI sends one.
    #[must_use]
    pub fn to_text(&self) -> Units {
        match self {
            Self::Null => units("null"),
            Self::Bool(value) => units(if *value { "true" } else { "false" }),
            Self::Number(number) => units(&number_text(*number)),
            Self::Text(text) => text.clone(),
            Self::List(items) => {
                let mut joined = Units::new();
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        joined.push(u16::from(b','));
                    }
                    if *item != Self::Null {
                        joined.extend(item.to_text());
                    }
                }
                joined
            }
            Self::Object(_) => units("[object Object]"),
        }
    }

    /// `Number(value)`
    #[must_use]
    pub fn to_number(&self) -> f64 {
        match self {
            Self::Null => 0.0,
            Self::Bool(value) => f64::from(u8::from(*value)),
            Self::Number(number) => *number,
            Self::Text(text) => number_of_text(&plain_text(text)),
            Self::List(_) => number_of_text(&plain_text(&self.to_text())),
            Self::Object(_) => f64::NAN,
        }
    }

    /// `Boolean(value)`
    #[must_use]
    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(value) => *value,
            Self::Number(number) => *number != 0.0 && !number.is_nan(),
            Self::Text(text) => !text.is_empty(),
            Self::List(_) | Self::Object(_) => true,
        }
    }

    /// `value && typeof value === 'object'`
    #[must_use]
    pub const fn is_object(&self) -> bool {
        matches!(self, Self::List(_) | Self::Object(_))
    }

    #[must_use]
    pub fn as_text(&self) -> Option<&[u16]> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_list(&self) -> Option<&[Self]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }

    /// `value[key]`, or `None` for `undefined`. The `length` of a list or a text and the letters of a text, which
    /// no hook of ours asks for, are left out.
    #[must_use]
    pub fn get(&self, key: &[u16]) -> Option<&Self> {
        match self {
            Self::Object(members) => members.get(key),
            Self::List(items) => items.get(usize::try_from(array_index(key)?).ok()?),
            _ => None,
        }
    }

    /// `value.name`
    #[must_use]
    pub fn named(&self, name: &str) -> Option<&Self> {
        match self {
            Self::Object(members) => members.named(name),
            _ => None,
        }
    }

    /// `value[key]` with a key out of another JSON value, which JavaScript turns into text first.
    #[must_use]
    pub fn at(&self, key: Option<&Self>) -> Option<&Self> {
        match key? {
            Self::Text(key) => self.get(key),
            key => self.get(&key.to_text()),
        }
    }

    /// `Object.keys(value).length`
    #[must_use]
    pub fn key_count(&self) -> usize {
        match self {
            Self::Object(members) => members.len(),
            Self::List(items) => items.len(),
            Self::Text(text) => text.len(),
            _ => 0,
        }
    }
}

/// `left === right`, where `None` is `undefined`. Two values out of different JSON are never one object.
#[must_use]
pub fn same(left: Option<&Json>, right: Option<&Json>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => !left.is_object() && left == right,
        _ => false,
    }
}

/// `Array.isArray(list) && list.includes(value)`
#[must_use]
pub fn list_includes(list: Option<&Json>, value: Option<&Json>) -> bool {
    let items = list.and_then(Json::as_list).unwrap_or_default();
    value.is_some() && items.iter().any(|item| same(Some(item), value))
}

/// A value in a template text, where a missing one reads `undefined`.
#[must_use]
pub fn shown(value: Option<&Json>) -> String {
    value.map_or_else(
        || "undefined".to_owned(),
        |value| plain_text(&value.to_text()),
    )
}

/// Walks a list of keys down from `root`. `None` without one, or where a step has no such member.
#[must_use]
pub fn value_at_path<'json>(root: Option<&'json Json>, path: Option<&Json>) -> Option<&'json Json> {
    let segments = path?.as_list().filter(|segments| !segments.is_empty())?;
    segments.iter().try_fold(root?, |value, segment| {
        if value.is_object() {
            value.at(Some(segment))
        } else {
            None
        }
    })
}

/// Copies a template, with `fill` applied to every text in it.
#[must_use]
pub fn map_texts(template: &Json, fill: &impl Fn(&[u16]) -> Json) -> Json {
    match template {
        Json::Text(text) => fill(text),
        Json::List(items) => Json::List(items.iter().map(|item| map_texts(item, fill)).collect()),
        Json::Object(members) => {
            let members = members
                .iter()
                .map(|(key, member)| (key.clone(), map_texts(member, fill)));
            Json::Object(members.collect())
        }
        other => other.clone(),
    }
}

/// `String(number)`
fn number_text(number: f64) -> String {
    if number.is_finite() {
        js::stringify(&Value::from(number))
    } else if number.is_nan() {
        "NaN".to_owned()
    } else if number > 0.0 {
        "Infinity".to_owned()
    } else {
        "-Infinity".to_owned()
    }
}

/// `Number(text)`
fn number_of_text(text: &str) -> f64 {
    let text = js::trim(text);
    if text.is_empty() {
        return 0.0;
    }
    let radix = match text.get(..2) {
        Some("0x" | "0X") => Some(16),
        Some("0o" | "0O") => Some(8),
        Some("0b" | "0B") => Some(2),
        _ => None,
    };
    if let Some(radix) = radix {
        let digits: Option<Vec<u32>> = text[2..]
            .chars()
            .map(|digit| digit.to_digit(radix))
            .collect();
        return match digits {
            Some(digits) if !digits.is_empty() => digits.into_iter().fold(0.0, |number, digit| {
                number * f64::from(radix) + f64::from(digit)
            }),
            _ => f64::NAN,
        };
    }
    match text {
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        // Rust reads words such as `inf` and `nan` too.
        _ if text
            .bytes()
            .any(|byte| byte.is_ascii_alphabetic() && !matches!(byte, b'e' | b'E')) =>
        {
            f64::NAN
        }
        _ => text.parse().unwrap_or(f64::NAN),
    }
}

fn write_text(text: &[u16], written: &mut String) {
    written.push('"');
    for character in char::decode_utf16(text.iter().copied()) {
        match character {
            Ok('"') => written.push_str("\\\""),
            Ok('\\') => written.push_str("\\\\"),
            Ok('\u{8}') => written.push_str("\\b"),
            Ok('\u{c}') => written.push_str("\\f"),
            Ok('\n') => written.push_str("\\n"),
            Ok('\r') => written.push_str("\\r"),
            Ok('\t') => written.push_str("\\t"),
            Ok(control) if control < ' ' => {
                written.push_str(&format!("\\u{:04x}", u32::from(control)));
            }
            Ok(character) => written.push(character),
            Err(half) => written.push_str(&format!("\\u{:04x}", half.unpaired_surrogate())),
        }
    }
    written.push('"');
}

struct Reader<'text> {
    text: &'text str,
    at: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn take(&mut self, expected: u8) -> bool {
        let is_there = self.peek() == Some(expected);
        self.at += usize::from(is_there);
        is_there
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn word(&mut self, word: &str, value: Json) -> Result<Json, NotJson> {
        if self.text.as_bytes()[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(NotJson)
        }
    }

    fn value(&mut self, depth: usize) -> Result<Json, NotJson> {
        self.skip_space();
        match self.peek().ok_or(NotJson)? {
            b'{' | b'[' if depth == DEEPEST => Err(NotJson),
            b'{' => self.object(depth),
            b'[' => self.list(depth),
            b'"' => Ok(Json::Text(self.string()?)),
            b't' => self.word("true", Json::Bool(true)),
            b'f' => self.word("false", Json::Bool(false)),
            b'n' => self.word("null", Json::Null),
            _ => self.number(),
        }
    }

    fn object(&mut self, depth: usize) -> Result<Json, NotJson> {
        self.at += 1;
        let mut members = Vec::new();
        self.skip_space();
        if !self.take(b'}') {
            loop {
                self.skip_space();
                if self.peek() != Some(b'"') {
                    return Err(NotJson);
                }
                let key = self.string()?;
                self.skip_space();
                if !self.take(b':') {
                    return Err(NotJson);
                }
                members.push((key, self.value(depth + 1)?));
                self.skip_space();
                if self.take(b'}') {
                    break;
                }
                if !self.take(b',') {
                    return Err(NotJson);
                }
            }
        }
        // A key that comes twice keeps its first place and its last value, as in JavaScript.
        Ok(Json::Object(members.into_iter().collect()))
    }

    fn list(&mut self, depth: usize) -> Result<Json, NotJson> {
        self.at += 1;
        let mut items = Vec::new();
        self.skip_space();
        if !self.take(b']') {
            loop {
                items.push(self.value(depth + 1)?);
                self.skip_space();
                if self.take(b']') {
                    break;
                }
                if !self.take(b',') {
                    return Err(NotJson);
                }
            }
        }
        Ok(Json::List(items))
    }

    fn string(&mut self) -> Result<Units, NotJson> {
        self.at += 1;
        let mut read = Units::new();
        loop {
            let rest = &self.text[self.at..];
            let end = rest
                .bytes()
                .position(|byte| matches!(byte, b'"' | b'\\' | 0..=0x1f))
                .ok_or(NotJson)?;
            read.extend(rest[..end].encode_utf16());
            self.at += end + 1;
            match rest.as_bytes()[end] {
                b'"' => return Ok(read),
                b'\\' => read.push(self.escape()?),
                _ => return Err(NotJson),
            }
        }
    }

    fn escape(&mut self) -> Result<u16, NotJson> {
        let letter = self.peek().ok_or(NotJson)?;
        self.at += 1;
        let unit = match letter {
            b'"' | b'\\' | b'/' => letter,
            b'b' => 8,
            b'f' => 12,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'u' => {
                let digits = self.text.get(self.at..self.at + 4).ok_or(NotJson)?;
                if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
                    return Err(NotJson);
                }
                self.at += 4;
                return u16::from_str_radix(digits, 16).map_err(|_| NotJson);
            }
            _ => return Err(NotJson),
        };
        Ok(u16::from(unit))
    }

    fn digits(&mut self) -> usize {
        let start = self.at;
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.at += 1;
        }
        self.at - start
    }

    fn number(&mut self) -> Result<Json, NotJson> {
        let start = self.at;
        self.take(b'-');
        let starts_with_zero = self.peek() == Some(b'0');
        let whole = self.digits();
        if whole == 0 || (starts_with_zero && whole > 1) {
            return Err(NotJson);
        }
        if self.take(b'.') && self.digits() == 0 {
            return Err(NotJson);
        }
        if self.take(b'e') || self.take(b'E') {
            // An exponent may go without a sign.
            let _ = self.take(b'+') || self.take(b'-');
            if self.digits() == 0 {
                return Err(NotJson);
            }
        }
        // Past the largest number Rust answers infinity, as JavaScript does.
        self.text[start..self.at]
            .parse()
            .map(Json::Number)
            .map_err(|_| NotJson)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// What the original's `JSON.stringify(JSON.parse(text))`, `String` and `Number` say.
    #[test]
    fn reads_and_writes_as_javascript() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "hook-json") {
            let parsed = Json::parse(&case.argument::<String>(0));
            let answer = parsed.ok().map(|value| {
                let number = value.to_number();
                serde_json::json!({
                    "json": value.stringify(),
                    "text": plain_text(&value.to_text()),
                    "number": number_text(number),
                    "truthy": value.is_truthy(),
                    "keys": value.key_count(),
                })
            });
            case.assert_returns(&answer);
        }
    }

    #[test]
    fn refuses_json_that_is_too_deep() {
        let nested = |levels: usize| format!("{}{}", "[".repeat(levels), "]".repeat(levels));
        assert!(Json::parse(&nested(DEEPEST)).is_ok());
        assert_eq!(Json::parse(&nested(DEEPEST + 1)), Err(NotJson));
        assert_eq!(Json::parse(&nested(1_000_000)), Err(NotJson));
    }

    proptest! {
        #[test]
        fn a_text_comes_back_whole(text in proptest::collection::vec(any::<u16>(), 0..40)) {
            let written = Json::Text(text.clone()).stringify();
            prop_assert_eq!(Json::parse(&written), Ok(Json::Text(text)));
        }

        #[test]
        fn a_number_comes_back_whole(number in proptest::num::f64::NORMAL) {
            prop_assert_eq!(Json::parse(&Json::Number(number).stringify()), Ok(Json::Number(number)));
        }

        #[test]
        fn any_text_is_read_without_a_panic(text in ".*") {
            let _ = Json::parse(&text);
        }
    }
}
