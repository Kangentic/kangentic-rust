//! `{{name}}` in a text the user wrote.

use std::borrow::Cow;

use indexmap::IndexMap;
use kangentic_shared_domain::templates::TEMPLATE_VARIABLE;

use crate::js;

/// What each name stands for.
pub type TemplateVars = IndexMap<String, String>;

/// `vars[name]`.
///
/// A kept bug: the original looks the name up on a plain object, which also has the members every JavaScript
/// object has. So `{{constructor}}` is replaced by that function's text, not left as an unknown name.
fn value_of<'vars>(vars: &'vars TemplateVars, name: &str) -> Option<Cow<'vars, str>> {
    if let Some(value) = vars.get(name) {
        return Some(Cow::Borrowed(value));
    }
    let function = match name {
        "constructor" => "Object",
        "__proto__" => return Some(Cow::Borrowed("[object Object]")),
        "__defineGetter__"
        | "__defineSetter__"
        | "__lookupGetter__"
        | "__lookupSetter__"
        | "hasOwnProperty"
        | "isPrototypeOf"
        | "propertyIsEnumerable"
        | "toLocaleString"
        | "toString"
        | "valueOf" => name,
        _ => return None,
    };
    Some(Cow::Owned(format!(
        "function {function}() {{ [native code] }}"
    )))
}

/// The template with each known name replaced. An unknown one stays as it is.
#[must_use]
pub fn interpolate_template(template: &str, vars: &TemplateVars) -> String {
    let replaced = TEMPLATE_VARIABLE.replace_all(template, |found: &regex::Captures<'_>| {
        value_of(vars, &found[1]).map_or_else(|| found[0].to_owned(), Cow::into_owned)
    });
    replaced.into_owned()
}

/// The template with each name replaced, unknown and empty ones by nothing. The gap such a name leaves in the
/// template's own text is closed, and a value is never changed.
#[must_use]
pub fn interpolate_task_template(template: &str, vars: &TemplateVars) -> String {
    enum Segment<'vars> {
        Text(String),
        Value(Cow<'vars, str>),
    }
    let mut segments: Vec<Segment<'_>> = Vec::new();
    let push_text = |segments: &mut Vec<Segment<'_>>, text: &str| match segments.last_mut() {
        _ if text.is_empty() => {}
        Some(Segment::Text(last)) => last.push_str(text),
        _ => segments.push(Segment::Text(text.to_owned())),
    };
    let mut copied = 0;
    for found in TEMPLATE_VARIABLE.captures_iter(template) {
        let whole = found.get_match();
        push_text(&mut segments, &template[copied..whole.start()]);
        copied = whole.end();
        if let Some(value) = value_of(vars, &found[1]).filter(|value| !value.is_empty()) {
            segments.push(Segment::Value(value));
        }
    }
    push_text(&mut segments, &template[copied..]);

    let last = segments.len().saturating_sub(1);
    let written = segments
        .iter()
        .enumerate()
        .map(|(index, segment)| match segment {
            Segment::Value(value) => value.clone().into_owned(),
            Segment::Text(text) => {
                let text = without_gaps(text);
                let text = if index == 0 {
                    js::trim_start(&text)
                } else {
                    &text
                };
                let text = if index == last {
                    js::trim_end(text)
                } else {
                    text
                };
                text.to_owned()
            }
        });
    written.collect()
}

/// Each run of spaces and tabs as one space, and none before a line end.
fn without_gaps(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find([' ', '\t']) {
        kept.push_str(&rest[..start]);
        rest = rest[start..].trim_start_matches([' ', '\t']);
        if !rest.starts_with('\n') && !rest.starts_with("\r\n") {
            kept.push(' ');
        }
    }
    kept + rest
}
