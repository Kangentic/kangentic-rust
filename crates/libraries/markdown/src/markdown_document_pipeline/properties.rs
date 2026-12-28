//! HTML attributes as hast properties, and back: `property-information`, and the parts of `hastscript`
//! and `hast-util-to-parse5` that read it.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

use super::tree::{ListItem, Properties, PropertyValue};
use crate::js;

/// Which names an element's attributes go by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Space {
    Html,
    Svg,
}

struct Info<'a> {
    property: Cow<'a, str>,
    attribute: Cow<'a, str>,
    kinds: Kinds<'a>,
}

/// One letter for each way a value is read. `fixtures/record/markdown-tables.ts` names them.
#[derive(Clone, Copy)]
struct Kinds<'a>(&'a str);

impl Kinds<'_> {
    fn boolean(self) -> bool {
        self.0.contains('b')
    }
    fn overloaded_boolean(self) -> bool {
        self.0.contains('o')
    }
    fn number(self) -> bool {
        self.0.contains('n')
    }
    fn space_separated(self) -> bool {
        self.0.contains('s')
    }
    fn comma_separated(self) -> bool {
        self.0.contains('c')
    }
    fn comma_or_space_separated(self) -> bool {
        self.0.contains('m')
    }
}

type Table = HashMap<String, (&'static str, &'static str, &'static str)>;

static HTML: LazyLock<Table> = LazyLock::new(|| table(include_str!("html-properties.txt")));
static SVG: LazyLock<Table> = LazyLock::new(|| table(include_str!("svg-properties.txt")));

fn table(text: &'static str) -> Table {
    let mut table = Table::new();
    for line in text.lines() {
        let mut fields = line.split(' ');
        if let (Some(property), Some(attribute), Some(kinds)) =
            (fields.next(), fields.next(), fields.next())
        {
            table.insert(property.to_lowercase(), (property, attribute, kinds));
            table.insert(attribute.to_lowercase(), (property, attribute, kinds));
        }
    }
    table
}

/// `find(schema, name)`: what is known of an attribute or a property.
fn find(space: Space, name: &str) -> Info<'_> {
    let table = match space {
        Space::Html => &HTML,
        Space::Svg => &SVG,
    };
    if let Some(&(property, attribute, kinds)) = table.get(&name.to_lowercase()) {
        return Info {
            property: property.into(),
            attribute: attribute.into(),
            kinds: Kinds(kinds),
        };
    }
    let (property, attribute) = data_names(name).unwrap_or((name.into(), name.into()));
    Info {
        property,
        attribute,
        kinds: Kinds(""),
    }
}

/// The property and the attribute of a `data-*` name, whichever of the two it is.
fn data_names(name: &str) -> Option<(Cow<'_, str>, Cow<'_, str>)> {
    let rest = name.get(4..).filter(|rest| !rest.is_empty())?;
    let is_data = name
        .get(..4)
        .is_some_and(|start| start.eq_ignore_ascii_case("data"));
    let is_valid = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.:".contains(&byte);
    if !is_data || !rest.bytes().all(is_valid) {
        return None;
    }
    if let Some(rest) = rest.strip_prefix('-') {
        let mut camel = String::from("data");
        let mut characters = rest.chars().peekable();
        while let Some(character) = characters.next() {
            match characters.peek() {
                Some(next) if character == '-' && next.is_ascii_lowercase() => {
                    camel.push(next.to_ascii_uppercase());
                    characters.next();
                }
                // Only the first letter, and only when no dash came before it.
                _ if camel.len() == 4 => camel.push(character.to_ascii_uppercase()),
                _ => camel.push(character),
            }
        }
        return Some((camel.into(), name.into()));
    }
    let has_dashed_letter = rest
        .as_bytes()
        .windows(2)
        .any(|pair| pair[0] == b'-' && pair[1].is_ascii_lowercase());
    if has_dashed_letter {
        return Some((name.into(), name.into()));
    }
    let mut dashed = String::from("data");
    for character in rest.chars() {
        if character.is_ascii_uppercase() || dashed.len() == 4 {
            dashed.push('-');
        }
        dashed.push(character.to_ascii_lowercase());
    }
    Some((name.into(), dashed.into()))
}

/// The attributes a parser would have read for `properties`.
pub(super) fn to_attributes(space: Space, properties: &Properties) -> Vec<(String, String)> {
    let mut attributes = Vec::new();
    for (property, value) in properties {
        let info = find(space, property);
        let value = match value {
            PropertyValue::Flag(false) => continue,
            PropertyValue::Flag(true) => String::new(),
            PropertyValue::Number(number) if info.kinds.boolean() && number.get() == 0.0 => {
                continue;
            }
            PropertyValue::Number(number) => number.to_string(),
            PropertyValue::Text(text) if info.kinds.boolean() && text.is_empty() => continue,
            PropertyValue::Text(text) => text.clone(),
            PropertyValue::List(items) => {
                let mut items: Vec<String> = items.iter().map(item_text).collect();
                let has_commas = info.kinds.comma_separated();
                // The parser drops an empty item at the end, so one more goes after it.
                if has_commas && items.last().is_some_and(String::is_empty) {
                    items.push(String::new());
                }
                let separator = if has_commas { ", " } else { " " };
                js::trim(&items.join(separator)).to_owned()
            }
        };
        attributes.push((info.attribute.into_owned(), value));
    }
    attributes
}

fn item_text(item: &ListItem) -> String {
    match item {
        ListItem::Number(number) => number.to_string(),
        ListItem::Text(text) => text.clone(),
    }
}

/// Sets the property an attribute stands for: `addProperty` in `hastscript`.
pub(super) fn add_attribute(space: Space, properties: &mut Properties, name: &str, value: &str) {
    let info = find(space, name);
    let list = |items: Vec<&str>| {
        PropertyValue::List(
            items
                .into_iter()
                .map(|item| match primitive(&info, item) {
                    PropertyValue::Number(number) => ListItem::Number(number),
                    _ => ListItem::Text(item.to_owned()),
                })
                .collect(),
        )
    };
    let mut value = if info.kinds.space_separated() {
        list(space_separated(value))
    } else if info.kinds.comma_separated() {
        list(comma_separated(value))
    } else if info.kinds.comma_or_space_separated() {
        list(space_separated(&comma_separated(value).join(" ")))
    } else {
        primitive(&info, value)
    };
    // `<p.note class="wide">` is a paragraph with both classes.
    if info.property == "className"
        && let (Some(PropertyValue::List(existing)), PropertyValue::List(added)) =
            (properties.get("className"), &value)
    {
        value = PropertyValue::List(existing.iter().chain(added).cloned().collect());
    }
    properties.insert(info.property.into_owned(), value);
}

fn primitive(info: &Info<'_>, value: &str) -> PropertyValue {
    if info.kinds.number()
        && !value.is_empty()
        && let Some(number) = js::number(value)
    {
        return PropertyValue::Number(number.into());
    }
    let is_flag = info.kinds.boolean() || info.kinds.overloaded_boolean();
    if is_flag && (value.is_empty() || value.to_lowercase() == info.property.to_lowercase()) {
        return PropertyValue::Flag(true);
    }
    value.into()
}

fn space_separated(value: &str) -> Vec<&str> {
    let value = js::trim(value);
    if value.is_empty() {
        return Vec::new();
    }
    // A trimmed text starts and ends on something else, so only runs of spaces leave a part empty.
    value
        .split([' ', '\t', '\n', '\r', '\u{c}'])
        .filter(|part| !part.is_empty())
        .collect()
}

fn comma_separated(value: &str) -> Vec<&str> {
    let mut tokens: Vec<&str> = value.split(',').map(js::trim).collect();
    if tokens.last() == Some(&"") {
        tokens.pop();
    }
    tokens
}
