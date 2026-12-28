//! Keeps only what GitHub keeps of a document: `hast-util-sanitize` with its default schema, less `title`.

use super::tree::{Element, ListItem, Node, Properties, PropertyValue};

/// What a property may hold on an element.
#[derive(Clone, Copy)]
enum Allowed {
    /// Any value.
    Any(&'static str),
    /// This text and no other.
    Text(&'static str, &'static str),
    /// `true`.
    Set(&'static str),
    /// A class naming a code block's language: `/^language-./`.
    LanguageClass(&'static str),
}

use Allowed::{Any, LanguageClass, Set, Text};

impl Allowed {
    const fn property(self) -> &'static str {
        match self {
            Any(property) | Text(property, _) | Set(property) | LanguageClass(property) => property,
        }
    }
}

const CLASS: &str = "className";

fn allowed_on(tag_name: &str) -> &'static [Allowed] {
    match tag_name {
        "a" => &[
            Any("ariaDescribedBy"),
            Any("ariaLabel"),
            Any("ariaLabelledBy"),
            Any("dataFootnoteBackref"),
            Any("dataFootnoteRef"),
            Text(CLASS, "data-footnote-backref"),
            Any("href"),
        ],
        "blockquote" | "del" | "ins" | "q" => &[Any("cite")],
        "code" => &[LanguageClass(CLASS)],
        "div" => &[Any("itemScope"), Any("itemType")],
        "dl" | "summary" | "table" => &[
            Any("ariaDescribedBy"),
            Any("ariaLabel"),
            Any("ariaLabelledBy"),
        ],
        "h2" => &[Text(CLASS, "sr-only")],
        "img" => &[
            Any("ariaDescribedBy"),
            Any("ariaLabel"),
            Any("ariaLabelledBy"),
            Any("longDesc"),
            Any("src"),
        ],
        "input" => &[Set("disabled"), Text("type", "checkbox")],
        "li" => &[Text(CLASS, "task-list-item")],
        "ol" | "ul" => &[
            Any("ariaDescribedBy"),
            Any("ariaLabel"),
            Any("ariaLabelledBy"),
            Text(CLASS, "contains-task-list"),
        ],
        "section" => &[Any("dataFootnotes"), Text(CLASS, "footnotes")],
        "source" => &[Any("srcSet")],
        _ => &[],
    }
}

/// The properties every element may keep. `title` is not one of them: a document's own `title` would be
/// a native tooltip, and the app shows none (`.claude/rules/one-tooltip.md`).
#[rustfmt::skip]
const ALLOWED_ON_ALL: &[&str] = &[
    "abbr", "accept", "acceptCharset", "accessKey", "action", "align", "alt", "axis", "border", "cellPadding",
    "cellSpacing", "char", "charOff", "charSet", "checked", "clear", "colSpan", "color", "cols", "compact",
    "coords", "dateTime", "dir", "encType", "frame", "hSpace", "headers", "height", "hrefLang", "htmlFor", "id",
    "isMap", "itemProp", "label", "lang", "maxLength", "media", "method", "multiple", "name", "noHref", "noShade",
    "noWrap", "open", "prompt", "readOnly", "rev", "rowSpan", "rows", "rules", "scope", "selected", "shape",
    "size", "span", "start", "summary", "tabIndex", "useMap", "vAlign", "value", "width",
];

#[rustfmt::skip]
const TAG_NAMES: &[&str] = &[
    "a", "b", "blockquote", "br", "code", "dd", "del", "details", "div", "dl", "dt", "em", "h1", "h2", "h3", "h4",
    "h5", "h6", "hr", "i", "img", "input", "ins", "kbd", "li", "ol", "p", "picture", "pre", "q", "rp", "rt",
    "ruby", "s", "samp", "section", "source", "span", "strike", "strong", "sub", "summary", "sup", "table",
    "tbody", "td", "tfoot", "th", "thead", "tr", "tt", "ul", "var",
];

/// Set on these so that an id in a document never meets one of the app's own.
const PREFIXED: [&str; 4] = ["ariaDescribedBy", "ariaLabelledBy", "id", "name"];
pub(super) const ID_PREFIX: &str = "user-content-";

/// The safe copy of `children`. An element that is not allowed leaves its contents behind.
pub(super) fn sanitize(children: Vec<Node>) -> Vec<Node> {
    let mut safe = Vec::new();
    keep_safe(children, false, &mut safe);
    safe
}

fn keep_safe(children: Vec<Node>, in_table: bool, safe: &mut Vec<Node>) {
    for child in children {
        match child {
            Node::Text { .. } => safe.push(child),
            Node::Comment { .. } | Node::Raw { .. } => {}
            Node::Element(element) => {
                let Element {
                    tag_name,
                    properties,
                    children,
                } = element;
                if tag_name == "script" {
                    continue;
                }
                let is_table_part = matches!(
                    tag_name.as_str(),
                    "tbody" | "td" | "th" | "thead" | "tfoot" | "tr"
                );
                let inside_table = in_table || tag_name == "table";
                if TAG_NAMES.contains(&tag_name.as_str()) && (in_table || !is_table_part) {
                    let mut contents = Vec::new();
                    keep_safe(children, inside_table, &mut contents);
                    safe.push(Node::Element(Element {
                        properties: safe_properties(&tag_name, properties),
                        tag_name,
                        children: contents,
                    }));
                } else {
                    keep_safe(children, inside_table, safe);
                }
            }
        }
    }
}

fn safe_properties(tag_name: &str, properties: Properties) -> Properties {
    let specific = allowed_on(tag_name);
    let mut safe = Properties::new();
    for (property, value) in properties {
        let definition = specific
            .iter()
            .find(|allowed| allowed.property() == property)
            .copied();
        let general = ALLOWED_ON_ALL
            .iter()
            .find(|allowed| **allowed == property)
            .map(|allowed| Any(allowed));
        let value = definition
            .and_then(|allowed| safe_value(allowed, &value))
            .or_else(|| general.and_then(|allowed| safe_value(allowed, &value)));
        if let Some(value) = value {
            safe.insert(property, value);
        }
    }
    if tag_name == "input" {
        safe.entry("disabled".to_owned())
            .or_insert(PropertyValue::Flag(true));
        safe.entry("type".to_owned())
            .or_insert_with(|| "checkbox".into());
    }
    safe
}

/// A list keeps its safe items, and stays even when none is left: `<a class="button">` ends with
/// `className: []`.
fn safe_value(allowed: Allowed, value: &PropertyValue) -> Option<PropertyValue> {
    match value {
        PropertyValue::List(items) => Some(PropertyValue::List(
            items
                .iter()
                .filter_map(|item| {
                    let value = match item {
                        ListItem::Number(number) => PropertyValue::Number(*number),
                        ListItem::Text(text) => PropertyValue::Text(text.clone()),
                    };
                    match safe_primitive(allowed, value)? {
                        PropertyValue::Number(number) => Some(ListItem::Number(number)),
                        PropertyValue::Text(text) => Some(ListItem::Text(text)),
                        PropertyValue::Flag(_) | PropertyValue::List(_) => None,
                    }
                })
                .collect(),
        )),
        primitive => safe_primitive(allowed, primitive.clone()),
    }
}

fn safe_primitive(allowed: Allowed, value: PropertyValue) -> Option<PropertyValue> {
    let text = match &value {
        PropertyValue::Flag(flag) => flag.to_string(),
        PropertyValue::Number(number) => number.to_string(),
        PropertyValue::Text(text) => text.clone(),
        PropertyValue::List(_) => return None,
    };
    let property = allowed.property();
    let is_allowed = has_safe_protocol(property, &text)
        && match allowed {
            Any(_) => true,
            Text(_, expected) => value == expected.into(),
            Set(_) => value == PropertyValue::Flag(true),
            LanguageClass(_) => text
                .strip_prefix("language-")
                .and_then(|language| language.chars().next())
                .is_some_and(|first| !crate::js::is_line_break(first)),
        };
    if !is_allowed {
        return None;
    }
    if PREFIXED.contains(&property) {
        return Some(PropertyValue::Text(format!("{ID_PREFIX}{text}")));
    }
    Some(value)
}

/// Whether an address is relative, or uses a protocol GitHub lets through for this property.
fn has_safe_protocol(property: &str, address: &str) -> bool {
    let protocols: &[&str] = match property {
        "href" => &["http", "https", "irc", "ircs", "mailto", "xmpp"],
        "cite" | "longDesc" | "src" => &["http", "https"],
        _ => return true,
    };
    // A colon after one of the others is part of a path, a query or a fragment.
    match address.find([':', '?', '#', '/']) {
        Some(at) if address[at..].starts_with(':') => protocols.contains(&&address[..at]),
        _ => true,
    }
}
