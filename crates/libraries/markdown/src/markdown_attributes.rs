//! The properties of a Markdown node as the attributes React writes for them.

use dioxus::core::{Attribute, AttributeValue};

use crate::js;
use crate::markdown_document_pipeline::{Element as Node, ListItem, PropertyValue};

/// How React writes a value of a property.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// As text. `true` writes nothing.
    Text,
    /// Is there or is not.
    Flag,
    /// As text, `true` included.
    Data,
    /// Only what JavaScript takes for a number, and only from 1 when `true`.
    Number(bool),
}

use Kind::{Data, Flag, Number, Text};

/// Each property a node can have after `markdown_document_pipeline` made it safe, and its attribute.
#[rustfmt::skip]
const ATTRIBUTES: &[(&str, &str, Kind)] = &[
    ("abbr", "abbr", Text), ("accept", "accept", Text), ("acceptCharset", "accept-charset", Text),
    ("accessKey", "accesskey", Text), ("action", "action", Text), ("align", "align", Text), ("alt", "alt", Text),
    ("ariaDescribedBy", "aria-describedby", Data), ("ariaLabel", "aria-label", Data),
    ("ariaLabelledBy", "aria-labelledby", Data), ("axis", "axis", Text), ("border", "border", Text),
    ("cellPadding", "cellpadding", Text), ("cellSpacing", "cellspacing", Text), ("char", "char", Text),
    ("charOff", "charoff", Text), ("charSet", "charset", Text), ("checked", "checked", Flag),
    ("cite", "cite", Text), ("className", "class", Text), ("clear", "clear", Text), ("colSpan", "colspan", Text),
    ("color", "color", Text), ("cols", "cols", Number(true)), ("compact", "compact", Text),
    ("coords", "coords", Text), ("dataFootnoteBackref", "data-footnote-backref", Data),
    ("dataFootnoteRef", "data-footnote-ref", Data), ("dataFootnotes", "data-footnotes", Data),
    ("dateTime", "datetime", Text), ("dir", "dir", Text), ("disabled", "disabled", Flag),
    ("encType", "enctype", Text), ("frame", "frame", Text), ("hSpace", "hspace", Text),
    ("headers", "headers", Text), ("height", "height", Text), ("href", "href", Text),
    ("hrefLang", "hreflang", Text), ("htmlFor", "for", Text), ("id", "id", Text), ("isMap", "ismap", Text),
    ("itemProp", "itemprop", Text), ("itemScope", "itemscope", Flag), ("itemType", "itemtype", Text),
    ("label", "label", Text), ("lang", "lang", Text), ("longDesc", "longdesc", Text),
    ("maxLength", "maxlength", Text), ("media", "media", Text), ("method", "method", Text),
    ("multiple", "multiple", Flag), ("name", "name", Text), ("noHref", "nohref", Text),
    ("noShade", "noshade", Text), ("noWrap", "nowrap", Text), ("open", "open", Flag),
    ("prompt", "prompt", Text), ("readOnly", "readonly", Flag), ("rev", "rev", Text),
    ("rowSpan", "rowspan", Number(false)), ("rows", "rows", Number(true)), ("rules", "rules", Text),
    ("scope", "scope", Text), ("selected", "selected", Text), ("shape", "shape", Text),
    ("size", "size", Number(true)), ("span", "span", Number(true)), ("src", "src", Text),
    ("srcSet", "srcset", Text), ("start", "start", Number(false)), ("summary", "summary", Text),
    ("tabIndex", "tabindex", Text), ("title", "title", Text), ("type", "type", Text),
    ("useMap", "usemap", Text), ("vAlign", "valign", Text), ("value", "value", Text), ("width", "width", Text),
];

/// Lists with a comma between their items. The others have a space.
const WITH_COMMAS: [&str; 3] = ["accept", "coords", "srcSet"];

/// The attributes of an element, but for those in `without`, sorted as Dioxus needs them.
#[must_use]
pub fn attributes(node: &Node, without: &[&str]) -> Vec<Attribute> {
    let mut attributes = Vec::new();
    for (property, value) in &node.properties {
        if without.contains(&property.as_str()) {
            continue;
        }
        if property == "align" && matches!(node.tag_name.as_str(), "td" | "th") {
            // One property of the style, never the text of all of it. A document says what stands here, and the
            // browser takes only a value of `text-align`.
            let value = text_of(property, value);
            attributes.push(Attribute::new("text-align", value, Some("style"), false));
            continue;
        }
        let known = ATTRIBUTES.iter().find(|(known, _, _)| known == property);
        let Some((_, name, kind)) = known else {
            continue;
        };
        let kind = match (property.as_str(), node.tag_name.as_str()) {
            // It is a state of a box, and a plain attribute of anything else.
            ("checked", tag_name) if tag_name != "input" => Text,
            _ => *kind,
        };
        if let Some(value) = written(kind, property, value) {
            attributes.push(Attribute::new(name, value, None, false));
        }
    }
    attributes.sort_by_key(|attribute| attribute.name);
    attributes
}

/// The text of a property, which React hands a component as it is.
#[must_use]
pub fn text(node: &Node, property: &str) -> Option<String> {
    node.properties
        .get(property)
        .map(|value| text_of(property, value))
}

fn text_of(property: &str, value: &PropertyValue) -> String {
    match value {
        PropertyValue::Flag(flag) => flag.to_string(),
        PropertyValue::Number(number) => number.to_string(),
        PropertyValue::Text(text) => text.clone(),
        PropertyValue::List(items) => {
            let shown = |item: &ListItem| match item {
                ListItem::Number(number) => number.to_string(),
                ListItem::Text(text) => text.clone(),
            };
            let separator = if WITH_COMMAS.contains(&property) {
                ", "
            } else {
                " "
            };
            items.iter().map(shown).collect::<Vec<_>>().join(separator)
        }
    }
}

fn written(kind: Kind, property: &str, value: &PropertyValue) -> Option<AttributeValue> {
    let text = text_of(property, value);
    if property == "src" && text.is_empty() {
        // The browser would load the page itself.
        return None;
    }
    match (kind, value) {
        (Flag, PropertyValue::Flag(false)) => None,
        (Flag, PropertyValue::Text(text)) if text.is_empty() => None,
        (Flag, _) => Some(AttributeValue::Bool(true)),
        (Text, PropertyValue::Flag(_)) => None,
        (Number(from_one), _) => {
            let number = match value {
                PropertyValue::Flag(flag) => f64::from(*flag),
                _ => js::number(&text)?,
            };
            (!from_one || number >= 1.0).then_some(AttributeValue::Text(text))
        }
        (Text | Data, _) => Some(AttributeValue::Text(text)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As one property the browser drops it. As the text of the style it would set all of them.
    #[test]
    fn an_alignment_sets_nothing_but_the_alignment() {
        let align = PropertyValue::Text("left;position:fixed".to_owned());
        let cell = Node {
            tag_name: "td".to_owned(),
            properties: std::iter::once(("align".to_owned(), align)).collect(),
            children: Vec::new(),
        };
        let written = attributes(&cell, &[]);
        assert_eq!(written.len(), 1);
        assert_eq!(
            (written[0].name, written[0].namespace),
            ("text-align", Some("style"))
        );
    }
}
