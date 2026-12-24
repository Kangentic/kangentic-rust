//! The shape of a tool's arguments, built the way the app builds it with zod.
//!
//! ```
//! use kangentic_mcp_server::schema::{SchemaExt, array, number, object, one_of, string};
//!
//! let arguments = object()
//!     .field("title", string().min(1).max(200).describe("The task's title."))
//!     .field("labels", array(string()).optional().describe("Its labels."))
//!     .field("limit", number().int().positive().max(50).default_to(20))
//!     .field("scope", one_of(["board", "backlog"]).optional());
//! assert_eq!(
//!     arguments.check(&serde_json::json!({ "limit": 0 })).unwrap_err().to_string(),
//!     "Invalid input: expected string, received undefined at title\n\
//!      Too small: expected number to be >0 at limit",
//! );
//! ```
//!
//! The order of the calls counts, as it does in zod: checks run in the order they were added, and
//! `.optional().describe(..)` writes another key order than `.describe(..).optional()`.

mod check;
mod json_schema;

use indexmap::IndexMap;
use regex::{Regex, RegexBuilder};
use serde_json::Value;

use crate::issue::Issues;

/// Any schema. The functions of this module build one.
#[derive(Debug, Clone)]
pub struct Schema {
    pub(crate) kind: Kind,
    checks: Vec<Check>,
    description: Option<String>,
    message: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) enum Kind {
    String,
    Number,
    Boolean,
    Unknown,
    /// `z.enum`, or `z.literal` when `is_literal`.
    Values {
        allowed: Vec<Value>,
        is_literal: bool,
    },
    Array {
        element: Box<Schema>,
        issue_limit: Option<usize>,
    },
    Object {
        shape: IndexMap<String, Schema>,
        rest: Rest,
    },
    Record {
        key: Box<Schema>,
        value: Box<Schema>,
        issue_limit: Option<usize>,
    },
    Union(Vec<Schema>),
    Optional(Box<Schema>),
    Nullable(Box<Schema>),
    Default(Box<Schema>, Value),
    Catch(Box<Schema>, Value),
    /// The protocol's `AssertObject`: any object or list. No tool uses it.
    AnyObject,
    /// Both have to fit. The protocol uses it, no tool does.
    Both(Box<Schema>, Box<Schema>),
}

/// What an object does with a key it does not name.
#[derive(Debug, Clone)]
pub(crate) enum Rest {
    Drop,
    Refuse,
    Keep(Box<Schema>),
}

#[derive(Debug, Clone)]
struct Check {
    rule: Rule,
    message: Option<String>,
}

#[derive(Debug, Clone)]
enum Rule {
    MinLength(u64),
    MaxLength(u64),
    Length(u64),
    Trim,
    Url,
    Pattern(Pattern),
    StartsWith(String),
    EndsWith(String),
    AtLeast { bound: f64, inclusive: bool },
    AtMost { bound: f64, inclusive: bool },
    Whole,
    MultipleOf(f64),
}

impl Schema {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            checks: Vec::new(),
            description: None,
            message: None,
        }
    }

    /// The words for a value that does not fit, in place of zod's.
    #[must_use]
    pub fn message(mut self, words: impl Into<String>) -> Self {
        self.message = Some(words.into());
        self
    }

    /// The cleaned value, or everything that is wrong with it.
    ///
    /// # Errors
    /// When the value does not fit.
    pub fn check(&self, value: &Value) -> Result<Value, Issues> {
        let outcome = self.run(Some(value));
        if outcome.issues.is_empty() {
            Ok(outcome.value.unwrap_or_default())
        } else {
            Err(Issues(outcome.issues))
        }
    }

    /// The JSON schema an agent's tool list shows.
    #[must_use]
    pub fn to_json_schema(&self) -> Value {
        json_schema::root(self)
    }

    fn push(&mut self, rule: Rule) {
        self.checks.push(Check { rule, message: None });
    }

    /// The words for the last check, or for the schema itself while it has none.
    fn say(&mut self, words: String) {
        match self.checks.last_mut() {
            Some(check) => check.message = Some(words),
            None => self.message = Some(words),
        }
    }
}

/// What every schema can become.
pub trait SchemaExt: Into<Schema> {
    /// The value may be left out.
    #[must_use]
    fn optional(self) -> Schema {
        Schema::new(Kind::Optional(Box::new(self.into())))
    }

    /// The value may be `null`.
    #[must_use]
    fn nullable(self) -> Schema {
        Schema::new(Kind::Nullable(Box::new(self.into())))
    }

    /// Stands in for a value that was left out. It is not checked.
    #[must_use]
    fn default_to(self, value: impl Into<Value>) -> Schema {
        Schema::new(Kind::Default(Box::new(self.into()), value.into()))
    }

    /// Stands in for a value that does not fit.
    #[must_use]
    fn catch(self, value: impl Into<Value>) -> Schema {
        Schema::new(Kind::Catch(Box::new(self.into()), value.into()))
    }

    /// What the agent reads about the value.
    #[must_use]
    fn describe(self, description: impl Into<String>) -> Schema {
        let mut schema = self.into();
        schema.description = Some(description.into());
        schema
    }
}

impl<T: Into<Schema>> SchemaExt for T {}

/// A text, with the checks only a text has.
#[derive(Debug, Clone)]
pub struct StringSchema(Schema);

/// A number, with the checks only a number has.
#[derive(Debug, Clone)]
pub struct NumberSchema(Schema);

/// A list, with the checks only a list has.
#[derive(Debug, Clone)]
pub struct ArraySchema(Schema);

/// An object with named fields. A tool's arguments are one.
#[derive(Debug, Clone)]
pub struct ObjectSchema {
    shape: IndexMap<String, Schema>,
    rest: Rest,
    message: Option<String>,
}

impl From<StringSchema> for Schema {
    fn from(schema: StringSchema) -> Self {
        schema.0
    }
}

impl From<NumberSchema> for Schema {
    fn from(schema: NumberSchema) -> Self {
        schema.0
    }
}

impl From<ArraySchema> for Schema {
    fn from(schema: ArraySchema) -> Self {
        schema.0
    }
}

impl From<ObjectSchema> for Schema {
    fn from(object: ObjectSchema) -> Self {
        let mut schema = Self::new(Kind::Object {
            shape: object.shape,
            rest: object.rest,
        });
        schema.message = object.message;
        schema
    }
}

/// `z.string()`
#[must_use]
pub fn string() -> StringSchema {
    StringSchema(Schema::new(Kind::String))
}

/// `z.number()`
#[must_use]
pub fn number() -> NumberSchema {
    NumberSchema(Schema::new(Kind::Number))
}

/// `z.boolean()`
#[must_use]
pub fn boolean() -> Schema {
    Schema::new(Kind::Boolean)
}

/// `z.unknown()`: anything, but not nothing. Leaving it out is an error unless it is optional.
#[must_use]
pub fn unknown() -> Schema {
    Schema::new(Kind::Unknown)
}

/// `z.enum([..])`
#[must_use]
pub fn one_of<T: Into<String>>(values: impl IntoIterator<Item = T>) -> Schema {
    Schema::new(Kind::Values {
        allowed: values
            .into_iter()
            .map(|value| Value::String(value.into()))
            .collect(),
        is_literal: false,
    })
}

/// `z.literal(value)`
#[must_use]
pub fn literal(value: impl Into<Value>) -> Schema {
    literals([value.into()])
}

/// `z.literal([..])`
#[must_use]
pub fn literals(values: impl IntoIterator<Item = Value>) -> Schema {
    Schema::new(Kind::Values {
        allowed: values.into_iter().collect(),
        is_literal: true,
    })
}

/// `z.array(element)`
#[must_use]
pub fn array(element: impl Into<Schema>) -> ArraySchema {
    ArraySchema(Schema::new(Kind::Array {
        element: Box::new(element.into()),
        issue_limit: None,
    }))
}

/// `z.object({..})`. Keys it does not name are dropped.
#[must_use]
pub fn object() -> ObjectSchema {
    ObjectSchema {
        shape: IndexMap::new(),
        rest: Rest::Drop,
        message: None,
    }
}

/// `z.record(key, value)`. The key is a text, or a [`one_of`] whose every key is then required.
#[must_use]
pub fn record(key: impl Into<Schema>, value: impl Into<Schema>) -> Schema {
    Schema::new(Kind::Record {
        key: Box::new(key.into()),
        value: Box::new(value.into()),
        issue_limit: None,
    })
}

/// `z.union([..])`
#[must_use]
pub fn union(options: impl IntoIterator<Item = Schema>) -> Schema {
    Schema::new(Kind::Union(options.into_iter().collect()))
}

/// The protocol's `AssertObject`.
pub(crate) fn any_object() -> Schema {
    Schema::new(Kind::AnyObject)
}

/// `z.intersection(left, right)`, for a value nobody reads back: it keeps what `left` made of it.
pub(crate) fn both(left: impl Into<Schema>, right: impl Into<Schema>) -> Schema {
    Schema::new(Kind::Both(Box::new(left.into()), Box::new(right.into())))
}

/// The protocol library stops reading its own lists and records at the tenth issue.
pub(crate) fn limited(schema: impl Into<Schema>) -> Schema {
    let mut schema = schema.into();
    if let Kind::Array { issue_limit, .. } | Kind::Record { issue_limit, .. } = &mut schema.kind {
        *issue_limit = Some(10);
    }
    schema
}

impl StringSchema {
    fn with(mut self, rule: Rule) -> Self {
        self.0.push(rule);
        self
    }

    /// At least this many characters.
    #[must_use]
    pub fn min(self, length: u64) -> Self {
        self.with(Rule::MinLength(length))
    }

    /// At most this many characters.
    #[must_use]
    pub fn max(self, length: u64) -> Self {
        self.with(Rule::MaxLength(length))
    }

    /// Exactly this many characters.
    #[must_use]
    pub fn length(self, length: u64) -> Self {
        self.with(Rule::Length(length))
    }

    /// Strips the space around the text. Checks added after it see the stripped text.
    #[must_use]
    pub fn trim(self) -> Self {
        self.with(Rule::Trim)
    }

    /// An address any URL parser takes, `mailto:` included.
    #[must_use]
    pub fn url(self) -> Self {
        self.with(Rule::Url)
    }

    /// Text this pattern matches.
    #[must_use]
    pub fn regex(self, pattern: Pattern) -> Self {
        self.with(Rule::Pattern(pattern))
    }

    /// Text that starts with `prefix`.
    #[must_use]
    pub fn starts_with(self, prefix: impl Into<String>) -> Self {
        self.with(Rule::StartsWith(prefix.into()))
    }

    /// Text that ends with `suffix`.
    #[must_use]
    pub fn ends_with(self, suffix: impl Into<String>) -> Self {
        self.with(Rule::EndsWith(suffix.into()))
    }

    /// The words for the last check, or for a value that is no text when no check came before.
    #[must_use]
    pub fn message(mut self, words: impl Into<String>) -> Self {
        self.0.say(words.into());
        self
    }
}

impl NumberSchema {
    fn with(mut self, rule: Rule) -> Self {
        self.0.push(rule);
        self
    }

    /// A whole number JavaScript holds exactly.
    #[must_use]
    pub fn int(self) -> Self {
        self.with(Rule::Whole)
    }

    /// This number or more.
    #[must_use]
    pub fn min(self, bound: impl Into<f64>) -> Self {
        self.with(Rule::AtLeast {
            bound: bound.into(),
            inclusive: true,
        })
    }

    /// This number or less.
    #[must_use]
    pub fn max(self, bound: impl Into<f64>) -> Self {
        self.with(Rule::AtMost {
            bound: bound.into(),
            inclusive: true,
        })
    }

    /// More than this number.
    #[must_use]
    pub fn greater_than(self, bound: impl Into<f64>) -> Self {
        self.with(Rule::AtLeast {
            bound: bound.into(),
            inclusive: false,
        })
    }

    /// Less than this number.
    #[must_use]
    pub fn less_than(self, bound: impl Into<f64>) -> Self {
        self.with(Rule::AtMost {
            bound: bound.into(),
            inclusive: false,
        })
    }

    /// More than zero.
    #[must_use]
    pub fn positive(self) -> Self {
        self.greater_than(0)
    }

    /// A multiple of `step`.
    #[must_use]
    pub fn multiple_of(self, step: impl Into<f64>) -> Self {
        self.with(Rule::MultipleOf(step.into()))
    }

    /// The words for the last check, or for a value that is no number when no check came before.
    #[must_use]
    pub fn message(mut self, words: impl Into<String>) -> Self {
        self.0.say(words.into());
        self
    }
}

impl ArraySchema {
    fn with(mut self, rule: Rule) -> Self {
        self.0.push(rule);
        self
    }

    /// At least this many items.
    #[must_use]
    pub fn min(self, length: u64) -> Self {
        self.with(Rule::MinLength(length))
    }

    /// At most this many items.
    #[must_use]
    pub fn max(self, length: u64) -> Self {
        self.with(Rule::MaxLength(length))
    }

    /// Exactly this many items.
    #[must_use]
    pub fn length(self, length: u64) -> Self {
        self.with(Rule::Length(length))
    }

    /// The words for the last check, or for a value that is no list when no check came before.
    #[must_use]
    pub fn message(mut self, words: impl Into<String>) -> Self {
        self.0.say(words.into());
        self
    }
}

impl ObjectSchema {
    /// Adds a field. One of the same name is replaced where it stands, as `.extend` does.
    #[must_use]
    pub fn field(mut self, name: impl Into<String>, schema: impl Into<Schema>) -> Self {
        self.shape.insert(name.into(), schema.into());
        self
    }

    /// Takes a field away. Nothing happens when there is none.
    #[must_use]
    pub fn omit(mut self, name: &str) -> Self {
        self.shape.shift_remove(name);
        self
    }

    /// Whether it names this field.
    #[must_use]
    pub fn has_field(&self, name: &str) -> bool {
        self.shape.contains_key(name)
    }

    /// A key it does not name is an error.
    #[must_use]
    pub fn strict(mut self) -> Self {
        self.rest = Rest::Refuse;
        self
    }

    /// A key it does not name is kept as it is.
    #[must_use]
    pub fn loose(self) -> Self {
        self.catchall(unknown())
    }

    /// A key it does not name is kept when its value fits `schema`.
    #[must_use]
    pub fn catchall(mut self, schema: impl Into<Schema>) -> Self {
        self.rest = Rest::Keep(Box::new(schema.into()));
        self
    }

    /// The words for a value that is no object, or has a key a strict one refuses.
    #[must_use]
    pub fn message(mut self, words: impl Into<String>) -> Self {
        self.message = Some(words.into());
        self
    }

    /// The cleaned value, or everything that is wrong with it.
    ///
    /// # Errors
    /// When the value does not fit.
    pub fn check(&self, value: &Value) -> Result<Value, Issues> {
        Schema::from(self.clone()).check(value)
    }

    /// The JSON schema an agent's tool list shows.
    #[must_use]
    pub fn to_json_schema(&self) -> Value {
        Schema::from(self.clone()).to_json_schema()
    }
}

/// A JavaScript regular expression.
///
/// Only one that means the same in Rust is taken. `.`, `\s`, `[^a]`, a backreference and a look-ahead
/// are refused, and so is every flag but `i`. The app's tools use none of them.
#[derive(Debug, Clone)]
pub struct Pattern {
    source: String,
    flags: String,
    regex: Regex,
}

/// A pattern Rust would read another way, or not at all.
#[derive(Debug, thiserror::Error)]
#[error("the pattern /{pattern}/{flags} does not mean the same in Rust")]
pub struct PatternError {
    pattern: String,
    flags: String,
}

impl Pattern {
    /// The pattern `/source/flags`.
    ///
    /// # Errors
    /// When Rust would read it another way than JavaScript does.
    pub fn new(source: &str, flags: &str) -> Result<Self, PatternError> {
        let refused = || PatternError {
            pattern: source.to_owned(),
            flags: flags.to_owned(),
        };
        let has_space_class = source.contains("\\s") || source.contains("\\S");
        if !matches!(flags, "" | "i") || has_space_class || !source.is_ascii() {
            return Err(refused());
        }
        // Without Unicode, `\d`, `\w`, `\b` and `i` mean ASCII, as in JavaScript. The library then
        // refuses by itself what could match half a character, such as `.` and `[^a]`.
        let regex = RegexBuilder::new(source)
            .unicode(false)
            .case_insensitive(flags == "i")
            .build()
            .map_err(|_| refused())?;
        Ok(Self {
            source: with_escaped_slashes(source),
            flags: flags.to_owned(),
            regex,
        })
    }
}

/// `RegExp.prototype.source`, which writes a bare `/` as `\/`, except inside brackets.
fn with_escaped_slashes(source: &str) -> String {
    let mut escaped = String::with_capacity(source.len());
    let (mut after_backslash, mut in_brackets) = (false, false);
    for character in source.chars() {
        if character == '/' && !after_backslash && !in_brackets {
            escaped.push('\\');
        }
        match character {
            '[' if !after_backslash => in_brackets = true,
            ']' if !after_backslash => in_brackets = false,
            _ => {}
        }
        after_backslash = character == '\\' && !after_backslash;
        escaped.push(character);
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorded::build;
    use kangentic_port_fixtures::{Case, load};
    use serde_json::json;

    fn answers(case: &Case, with_issues: bool) -> Value {
        let schema = build(&case.argument::<Value>(0));
        let answers: Vec<Value> = case
            .argument::<Vec<Value>>(1)
            .iter()
            .map(|value| match schema.check(value) {
                Ok(value) => json!({ "value": value }),
                Err(issues) if with_issues => {
                    json!({ "text": issues.to_string(), "issues": issues.to_json_text() })
                }
                Err(issues) => json!({ "text": issues.to_string() }),
            })
            .collect();
        json!({ "schema": schema.to_json_schema(), "answers": answers })
    }

    #[test]
    fn has_the_same_json_schema_and_the_same_words() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "schemas") {
            case.assert_returns(&answers(&case, true));
        }
    }

    #[test]
    fn does_so_for_every_tool_of_the_app() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "tool-schemas") {
            case.assert_returns(&answers(&case, false));
        }
    }

    #[test]
    fn refuses_a_pattern_rust_reads_another_way() {
        for (source, flags) in [
            (".", ""),
            ("\\s", ""),
            ("[^a]", ""),
            ("(a)\\1", ""),
            ("a(?=b)", ""),
            ("é", "i"),
            ("a", "g"),
        ] {
            assert!(Pattern::new(source, flags).is_err(), "/{source}/{flags}");
        }
        assert!(Pattern::new("^\\w+-[0-9]{2}$", "i").is_ok());
    }

    #[test]
    fn a_replaced_field_keeps_its_place() {
        let shape = object()
            .field("workflow", string())
            .field("project", string())
            .field("title", string())
            .omit("project")
            .field("workflow", string().optional());
        assert!(!shape.has_field("project"));
        assert_eq!(
            shape.to_json_schema().to_string(),
            r#"{"$schema":"http://json-schema.org/draft-07/schema#","type":"object","properties":{"workflow":{"type":"string"},"title":{"type":"string"}},"required":["title"]}"#
        );
    }
}
