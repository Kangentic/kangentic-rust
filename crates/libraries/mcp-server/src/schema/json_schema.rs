//! A schema as draft-07 JSON schema, key for key what zod writes for a tool's input.

use serde_json::{Map, Value};

use super::{Kind, Pattern, Rest, Rule, Schema};
use crate::javascript::{MAX_SAFE_INTEGER, number_of, object};

pub(super) fn root(schema: &Schema) -> Value {
    let mut json = object([(
        "$schema",
        Value::from("http://json-schema.org/draft-07/schema#"),
    )]);
    json.append(&mut of(schema));
    Value::Object(json)
}

fn nested(schema: &Schema) -> Value {
    Value::Object(of(schema))
}

fn of(schema: &Schema) -> Map<String, Value> {
    let mut json = Map::new();
    match &schema.kind {
        Kind::String => string(schema, &mut json),
        Kind::Number => number(schema, &mut json),
        Kind::Boolean => set(&mut json, "type", "boolean"),
        Kind::Unknown => {}
        // No tool's schema has one, because only the protocol's own shapes use them.
        Kind::AnyObject | Kind::Both(..) => {}
        Kind::Values {
            allowed,
            is_literal,
        } => values(allowed, *is_literal, &mut json),
        Kind::Array { element, .. } => {
            let lengths = Lengths::of(schema);
            lengths.write(&mut json, "minItems", "maxItems");
            set(&mut json, "type", "array");
            set(&mut json, "items", nested(element));
        }
        Kind::Object { shape, rest } => {
            set(&mut json, "type", "object");
            let properties: Map<String, Value> = shape
                .iter()
                .map(|(key, member)| (key.clone(), nested(member)))
                .collect();
            set(&mut json, "properties", properties);
            let required: Vec<&str> = shape
                .iter()
                .filter(|(_, member)| is_required(member))
                .map(|(key, _)| key.as_str())
                .collect();
            if !required.is_empty() {
                set(&mut json, "required", required);
            }
            match rest {
                Rest::Drop => {}
                Rest::Refuse => set(&mut json, "additionalProperties", false),
                Rest::Keep(rest) => set(&mut json, "additionalProperties", nested(rest)),
            }
        }
        Kind::Record { key, value, .. } => {
            set(&mut json, "type", "object");
            set(&mut json, "propertyNames", nested(key));
            set(&mut json, "additionalProperties", nested(value));
            if let Kind::Values { allowed, .. } = &key.kind
                && is_required(value)
            {
                set(&mut json, "required", allowed.clone());
            }
        }
        Kind::Union(options) => {
            set(
                &mut json,
                "anyOf",
                options.iter().map(nested).collect::<Value>(),
            );
        }
        Kind::Nullable(inner) => {
            let null = Value::Object(object([("type", Value::from("null"))]));
            set(&mut json, "anyOf", vec![nested(inner), null]);
        }
        Kind::Optional(inner) => return wrapped(schema, json, inner),
        Kind::Default(inner, value) | Kind::Catch(inner, value) => {
            set(&mut json, "default", value.clone());
            return wrapped(schema, json, inner);
        }
    }
    describe(schema, &mut json);
    compact_type_union(&mut json);
    json
}

/// A wrapper writes its own keys first, then those of the inner schema it does not have.
fn wrapped(schema: &Schema, mut json: Map<String, Value>, inner: &Schema) -> Map<String, Value> {
    describe(schema, &mut json);
    for (key, member) in of(inner) {
        json.entry(key).or_insert(member);
    }
    json
}

fn describe(schema: &Schema, json: &mut Map<String, Value>) {
    if let Some(description) = &schema.description {
        set(json, "description", description.as_str());
    }
}

fn set(json: &mut Map<String, Value>, key: &str, value: impl Into<Value>) {
    json.insert(key.to_owned(), value.into());
}

/// `z.catch` lets a key be left out, and still lists it as required.
fn is_required(schema: &Schema) -> bool {
    match &schema.kind {
        Kind::Catch(inner, _) => is_required(inner),
        _ => schema.when_absent().is_none(),
    }
}

/// `anyOf` over schemas that are nothing but a type becomes a list of types, at the end.
fn compact_type_union(json: &mut Map<String, Value>) {
    let Some(options) = json.get("anyOf").and_then(Value::as_array) else {
        return;
    };
    let mut types: Vec<Value> = Vec::new();
    for option in options {
        let members = option.as_object().filter(|members| members.len() == 1);
        let named = match members.and_then(|members| members.get("type")) {
            Some(Value::Array(several)) => several.clone(),
            Some(single) => vec![single.clone()],
            None => return,
        };
        for name in named {
            if !types.contains(&name) {
                types.push(name);
            }
        }
    }
    json.shift_remove("anyOf");
    let types = if types.len() == 1 {
        types.remove(0)
    } else {
        Value::Array(types)
    };
    set(json, "type", types);
}

/// The tightest lengths the checks ask for.
#[derive(Default)]
struct Lengths {
    least: Option<u64>,
    most: Option<u64>,
}

impl Lengths {
    fn of(schema: &Schema) -> Self {
        let mut lengths = Self::default();
        for check in &schema.checks {
            let (least, most) = match check.rule {
                Rule::MinLength(length) => (Some(length), None),
                Rule::MaxLength(length) => (None, Some(length)),
                Rule::Length(length) => (Some(length), Some(length)),
                _ => continue,
            };
            lengths.least = lengths.least.max(least);
            lengths.most = match (lengths.most, most) {
                (Some(current), Some(most)) => Some(current.min(most)),
                (current, most) => current.or(most),
            };
        }
        lengths
    }

    fn write(&self, json: &mut Map<String, Value>, least: &str, most: &str) {
        if let Some(length) = self.least {
            set(json, least, length);
        }
        if let Some(length) = self.most {
            set(json, most, length);
        }
    }
}

fn string(schema: &Schema, json: &mut Map<String, Value>) {
    set(json, "type", "string");
    Lengths::of(schema).write(json, "minLength", "maxLength");
    let mut patterns: Vec<String> = Vec::new();
    // The last format wins, and a pattern of our own has none to show.
    let mut format = None;
    for check in &schema.checks {
        let pattern = match &check.rule {
            Rule::Url => {
                format = Some("uri");
                continue;
            }
            Rule::Pattern(Pattern { source, .. }) => {
                format = None;
                source.clone()
            }
            Rule::StartsWith(prefix) => {
                format = Some("starts_with");
                format!("^{}.*", escaped(prefix))
            }
            Rule::EndsWith(suffix) => {
                format = Some("ends_with");
                format!(".*{}$", escaped(suffix))
            }
            _ => continue,
        };
        patterns.push(pattern);
    }
    if let Some(format) = format {
        set(json, "format", format);
    }
    if patterns.len() == 1 {
        set(json, "pattern", patterns.remove(0));
    } else if !patterns.is_empty() {
        let all = patterns.into_iter().map(|pattern| {
            Value::Object(object([
                ("type", Value::from("string")),
                ("pattern", Value::from(pattern)),
            ]))
        });
        set(json, "allOf", all.collect::<Value>());
    }
}

/// Plain text as part of a pattern.
fn escaped(text: &str) -> String {
    let mut pattern = String::with_capacity(text.len());
    for character in text.chars() {
        if ".*+?^${}()|[]\\/".contains(character) {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern
}

fn number(schema: &Schema, json: &mut Map<String, Value>) {
    let mut is_whole = false;
    let mut steps: Vec<f64> = Vec::new();
    let (mut least, mut above, mut most, mut below) = (None, None, None, None);
    let raise = |current: &mut Option<f64>, bound: f64| {
        *current = Some(current.map_or(bound, |old| old.max(bound)))
    };
    let lower = |current: &mut Option<f64>, bound: f64| {
        *current = Some(current.map_or(bound, |old| old.min(bound)))
    };
    for check in &schema.checks {
        match check.rule {
            Rule::Whole => {
                is_whole = true;
                raise(&mut least, -MAX_SAFE_INTEGER);
                lower(&mut most, MAX_SAFE_INTEGER);
            }
            Rule::AtLeast { bound, inclusive } => {
                raise(if inclusive { &mut least } else { &mut above }, bound)
            }
            Rule::AtMost { bound, inclusive } => {
                lower(if inclusive { &mut most } else { &mut below }, bound)
            }
            Rule::MultipleOf(step) if !steps.contains(&step.abs()) => steps.push(step.abs()),
            _ => {}
        }
    }
    set(json, "type", if is_whole { "integer" } else { "number" });
    let least = match (above, least) {
        (Some(above), least) if least.is_none_or(|least| above >= least) => {
            Some(("exclusiveMinimum", above))
        }
        (_, least) => least.map(|least| ("minimum", least)),
    };
    let most = match (below, most) {
        (Some(below), most) if most.is_none_or(|most| below <= most) => {
            Some(("exclusiveMaximum", below))
        }
        (_, most) => most.map(|most| ("maximum", most)),
    };
    for (key, bound) in [least, most].into_iter().flatten() {
        set(json, key, number_of(bound));
    }
    let mut steps = steps.into_iter().map(number_of);
    if let Some(step) = steps.next() {
        set(json, "multipleOf", step);
    }
    let others: Vec<Value> = steps
        .map(|step| Value::Object(object([("multipleOf", Value::Number(step))])))
        .collect();
    if !others.is_empty() {
        set(json, "allOf", others);
    }
}

fn values(allowed: &[Value], is_literal: bool, json: &mut Map<String, Value>) {
    let name = |value: &Value| match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) | Value::Object(_) => "object",
    };
    let Some(first) = allowed.first() else {
        set(json, "not", Map::new());
        return;
    };
    if allowed.iter().all(|value| name(value) == name(first)) {
        set(json, "type", name(first));
    }
    if is_literal && allowed.len() == 1 {
        set(json, "const", first.clone());
    } else {
        set(json, "enum", allowed.to_vec());
    }
}
