use std::time::Duration;

use serde_json::{Value, json};

use crate::{Page, Result, Text};

/// What can be asserted about the elements of a selector. The names are those of `expect(locator)` in Playwright.
#[derive(Clone, Debug)]
pub enum Check {
    Visible,
    Hidden,
    Attached,
    Enabled,
    Disabled,
    Editable,
    Empty,
    Focused,
    Checked,
    /// At least this part of it is in view. 0 is any part.
    InViewport(f64),
    Count(usize),
    /// The whole text, with each stretch of spaces taken as one.
    Text(Text),
    ContainsText(Text),
    /// The text of each element, in their order.
    Texts(Vec<Text>),
    /// These are in some of the elements, in this order. There can be elements between them.
    ContainsTexts(Vec<Text>),
    Value(Text),
    /// The whole `class`, or a pattern in it.
    Class(Text),
    Attribute(String, Text),
    /// Whatever its value.
    SomeAttribute(String),
    Css(String, Text),
    /// The name can go on into what the property holds, such as `dataset.kind`.
    JsProperty(String, Value),
    AccessibleName(Text),
    AccessibleDescription(Text),
}

/// An assertion that did not hold in its time.
#[derive(Clone, Debug, thiserror::Error)]
#[error("it found {found} {reason}")]
pub struct Unmet {
    /// What the last look saw, such as the text that is there.
    pub found: Value,
    pub reason: String,
}

/// A value with its kind, all the way down, as the engine compares it.
fn typed(value: &Value) -> Value {
    let (kind, value) = match value {
        Value::Null => ("null", Value::Null),
        Value::Bool(_) => ("boolean", value.clone()),
        Value::Number(number) if number.is_f64() => ("number", value.clone()),
        Value::Number(_) => ("integer", value.clone()),
        Value::String(_) => ("string", value.clone()),
        Value::Array(all) => ("array", all.iter().map(typed).collect()),
        Value::Object(all) => {
            let typed = all.iter().map(|(key, value)| (key.clone(), typed(value)));
            ("object", Value::Object(typed.collect()))
        }
    };
    json!({ "type": kind, "value": value })
}

impl Check {
    fn matcher(&self) -> Value {
        let flag = |kind: &str| json!({ "kind": kind, "expected": true });
        let text = |kind: &str, text: &Text| json!({ "kind": kind, "expected": text.wanted() });
        let named = |kind: &str, name: &str, text: Value| json!({ "kind": kind, "name": name, "expected": text });
        match self {
            Self::Visible => flag("visible"),
            Self::Hidden => flag("hidden"),
            Self::Attached => flag("attached"),
            Self::Enabled => flag("enabled"),
            Self::Disabled => flag("disabled"),
            Self::Editable => flag("editable"),
            Self::Empty => flag("empty"),
            Self::Focused => flag("focused"),
            Self::Checked => json!({ "kind": "checked", "checked": true }),
            Self::InViewport(ratio) => json!({ "kind": "viewport", "ratio": ratio }),
            Self::Count(count) => json!({ "kind": "count", "expected": count }),
            Self::Text(words) => text("text", words),
            Self::ContainsText(words) => {
                json!({ "kind": "text", "expected": words.wanted(), "contains": true })
            }
            Self::Texts(texts) => {
                let texts: Vec<Value> = texts.iter().map(Text::wanted).collect();
                json!({ "kind": "text", "array": true, "expected": texts })
            }
            Self::ContainsTexts(texts) => {
                let texts: Vec<Value> = texts.iter().map(Text::wanted).collect();
                json!({ "kind": "text", "array": true, "expected": texts, "contains": true })
            }
            Self::Value(words) => text("value", words),
            Self::Class(words) => text("class", words),
            Self::Attribute(name, words) => named("attribute", name, words.wanted()),
            Self::SomeAttribute(name) => {
                let any = json!({ "kind": "regex", "pattern": "", "flags": "" });
                named("attribute", name, any)
            }
            Self::Css(name, words) => named("css", name, words.wanted()),
            Self::JsProperty(name, value) => named("js_property", name, typed(value)),
            Self::AccessibleName(words) => text("accessible_name", words),
            Self::AccessibleDescription(words) => text("accessible_description", words),
        }
    }

    /// Whether more than one element is an error.
    fn is_about_one(&self) -> bool {
        !matches!(
            self,
            Self::Count(_) | Self::Texts(_) | Self::ContainsTexts(_)
        )
    }
}

impl Page {
    /// Looks again and again until the check holds, or until `limit` is over. With `is_not` it waits for the opposite.
    pub fn expect(
        &self,
        selector: &str,
        check: &Check,
        is_not: bool,
        limit: Duration,
    ) -> Result<Result<(), Unmet>> {
        self.look(selector, check, is_not, check.is_about_one(), limit)
    }

    pub(crate) fn look(
        &self,
        selector: &str,
        check: &Check,
        is_not: bool,
        is_strict: bool,
        limit: Duration,
    ) -> Result<Result<(), Unmet>> {
        let mut matcher = check.matcher();
        matcher["negated"] = json!(is_not);
        matcher["strict"] = json!(is_strict);
        let answer = self.engine().assert_selector(selector, &matcher, limit)?;
        Ok(if answer.passed {
            Ok(())
        } else {
            Err(Unmet {
                found: answer.actual,
                reason: answer.log,
            })
        })
    }
}
