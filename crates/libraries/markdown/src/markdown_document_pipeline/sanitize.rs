//! Keeps only what GitHub keeps of a document: `hast-util-sanitize` with its default schema, less `title`.

use std::borrow::Cow;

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
    let is_set = matches!(value, PropertyValue::Flag(true));
    let shown = match value {
        PropertyValue::List(items) => {
            let safe = items.iter().filter_map(|item| safe_item(allowed, item));
            return Some(PropertyValue::List(safe.collect()));
        }
        PropertyValue::Flag(flag) => Cow::Owned(flag.to_string()),
        PropertyValue::Number(number) => Cow::Owned(number.to_string()),
        PropertyValue::Text(text) => Cow::Borrowed(text.as_str()),
    };
    let is_text = matches!(value, PropertyValue::Text(_));
    let safe = is_allowed(allowed, &shown, is_text, is_set);
    safe.then(|| prefixed(allowed, &shown).map_or_else(|| value.clone(), PropertyValue::Text))
}

fn safe_item(allowed: Allowed, item: &ListItem) -> Option<ListItem> {
    let shown = match item {
        ListItem::Number(number) => Cow::Owned(number.to_string()),
        ListItem::Text(text) => Cow::Borrowed(text.as_str()),
    };
    let is_text = matches!(item, ListItem::Text(_));
    let safe = is_allowed(allowed, &shown, is_text, false);
    safe.then(|| prefixed(allowed, &shown).map_or_else(|| item.clone(), ListItem::Text))
}

/// `is_text` is false for a number or a flag that only reads as `shown`, and `is_set` is true for the flag `true`.
fn is_allowed(allowed: Allowed, shown: &str, is_text: bool, is_set: bool) -> bool {
    has_safe_protocol(allowed.property(), shown)
        && match allowed {
            Any(_) => true,
            Text(_, expected) => is_text && shown == expected,
            Set(_) => is_set,
            LanguageClass(_) => shown
                .strip_prefix("language-")
                .and_then(|language| language.chars().next())
                .is_some_and(|first| !crate::js::is_line_break(first)),
        }
}

fn prefixed(allowed: Allowed, shown: &str) -> Option<String> {
    let is_prefixed = PREFIXED.contains(&allowed.property());
    is_prefixed.then(|| format!("{ID_PREFIX}{shown}"))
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
