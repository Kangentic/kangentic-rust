//! Checks a value the way zod does: the same cleaned value, and the same issues in the same order.

use indexmap::IndexMap;
use serde_json::{Map, Value};
use url::Url;

use super::{Check, Kind, Rest, Rule, Schema};
use crate::issue::{After, Issue, Step};
use crate::javascript::{
    MAX_SAFE_INTEGER, is_prototype_key, number_of, object, same_primitive, trim,
};

/// What a schema made of a value. `None` is JavaScript's `undefined`.
pub(super) struct Outcome {
    pub(super) value: Option<Value>,
    pub(super) issues: Vec<Issue>,
}

/// What an object does with a key that was left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Absent {
    /// Nothing takes its place.
    Allowed,
    /// The schema puts a value in its place.
    Filled,
}

impl Outcome {
    fn fits(value: Option<Value>) -> Self {
        Self {
            value,
            issues: Vec::new(),
        }
    }

    fn fails(value: Option<&Value>, issue: Issue) -> Self {
        Self {
            value: value.cloned(),
            issues: vec![issue],
        }
    }

    fn is_aborted(&self) -> bool {
        self.issues.iter().any(|issue| issue.after != After::GoOn)
    }

    /// Whether as many issues were found as the protocol library reads at most.
    fn is_at_limit(&self, issue_limit: Option<usize>) -> bool {
        issue_limit.is_some_and(|limit| self.issues.len() >= limit)
    }

    /// Takes over the issues of the value at `step`.
    fn add_nested(&mut self, step: impl FnOnce() -> Step, issues: Vec<Issue>) {
        if issues.is_empty() {
            return;
        }
        let step = step();
        for mut issue in issues {
            issue.path.insert(0, step.clone());
            self.issues.push(issue);
        }
    }
}

impl Schema {
    pub(super) fn run(&self, input: Option<&Value>) -> Outcome {
        if let (Kind::Array { .. }, Some(Value::Array(items))) = (&self.kind, input)
            && let Some(issue) = self.too_many_items(input, items.len())
        {
            return Outcome::fails(input, issue);
        }
        let mut outcome = self.parse(input);
        self.run_checks(&mut outcome);
        outcome
    }

    /// How the schema takes a key that was left out, or `None` when it has to be there.
    pub(super) fn when_absent(&self) -> Option<Absent> {
        match &self.kind {
            Kind::Optional(inner) | Kind::Catch(inner, _) => {
                Some(inner.when_absent().unwrap_or(Absent::Allowed))
            }
            Kind::Default(..) => Some(Absent::Filled),
            Kind::Nullable(inner) => inner.when_absent(),
            Kind::Union(options) => {
                let mut found = options.iter().filter_map(Schema::when_absent);
                let first = found.next()?;
                Some(
                    if first == Absent::Filled || found.any(|absent| absent == Absent::Filled) {
                        Absent::Filled
                    } else {
                        Absent::Allowed
                    },
                )
            }
            _ => None,
        }
    }

    /// Whether the cleaned value may be missing.
    fn may_stay_absent(&self) -> bool {
        match &self.kind {
            Kind::Optional(_) => true,
            Kind::Nullable(inner) | Kind::Catch(inner, _) => inner.may_stay_absent(),
            Kind::Union(options) => options.iter().any(Schema::may_stay_absent),
            _ => false,
        }
    }

    fn issue(&self, facts: Map<String, Value>, words: String, after: After) -> Issue {
        Issue {
            facts,
            path: Vec::new(),
            message: self.message.clone().unwrap_or(words),
            after,
        }
    }

    fn wrong_type(&self, expected: &str, input: Option<&Value>) -> Outcome {
        let facts = object([
            ("expected", Value::from(expected)),
            ("code", Value::from("invalid_type")),
        ]);
        let words = format!(
            "Invalid input: expected {expected}, received {}",
            type_name(input)
        );
        Outcome::fails(input, self.issue(facts, words, After::Stop))
    }

    fn unrecognized(&self, keys: &[&String]) -> Issue {
        let facts = object([
            ("code", Value::from("unrecognized_keys")),
            ("keys", keys.iter().map(|key| key.as_str()).collect()),
        ]);
        let named: Vec<String> = keys.iter().map(|key| format!("\"{key}\"")).collect();
        let plural = if keys.len() > 1 { "s" } else { "" };
        self.issue(
            facts,
            format!("Unrecognized key{plural}: {}", named.join(", ")),
            After::GoOn,
        )
    }

    fn parse(&self, input: Option<&Value>) -> Outcome {
        match (&self.kind, input) {
            (Kind::Unknown, _)
            | (Kind::String, Some(Value::String(_)))
            | (Kind::Number, Some(Value::Number(_)))
            | (Kind::Boolean, Some(Value::Bool(_)))
            | (Kind::AnyObject, Some(Value::Array(_) | Value::Object(_))) => {
                Outcome::fits(input.cloned())
            }
            (Kind::String, _) => self.wrong_type("string", input),
            (Kind::Number, _) => self.wrong_type("number", input),
            (Kind::Boolean, _) => self.wrong_type("boolean", input),
            (Kind::AnyObject, _) => {
                let facts = object([("code", Value::from("custom"))]);
                Outcome::fails(
                    input,
                    self.issue(facts, "Invalid input".to_owned(), After::GoOn),
                )
            }
            (Kind::Values { allowed, .. }, _) => self.parse_values(allowed, input),
            (
                Kind::Array {
                    element,
                    issue_limit,
                },
                Some(Value::Array(items)),
            ) => {
                let mut outcome = Outcome::fits(None);
                let mut cleaned = Vec::with_capacity(items.len());
                for (index, item) in items.iter().enumerate() {
                    if outcome.is_at_limit(*issue_limit) {
                        break;
                    }
                    let result = element.run(Some(item));
                    outcome.add_nested(|| Step::Index(index), result.issues);
                    cleaned.push(result.value.unwrap_or_default());
                }
                outcome.value = Some(Value::Array(cleaned));
                stop_at_limit(&mut outcome, *issue_limit);
                outcome
            }
            (Kind::Array { .. }, _) => self.wrong_type("array", input),
            (Kind::Object { shape, rest }, Some(Value::Object(members))) => {
                self.parse_object(shape, rest, members)
            }
            (Kind::Object { .. }, _) => self.wrong_type("object", input),
            (
                Kind::Record {
                    key,
                    value,
                    issue_limit,
                },
                Some(Value::Object(members)),
            ) => {
                let mut outcome = match &key.kind {
                    Kind::Values { allowed, .. } => {
                        self.parse_closed_record(allowed, value, members)
                    }
                    _ => self.parse_open_record(key, value, members, *issue_limit),
                };
                stop_at_limit(&mut outcome, *issue_limit);
                outcome
            }
            (Kind::Record { .. }, _) => self.wrong_type("record", input),
            (Kind::Union(options), _) => self.parse_union(options, input),
            (Kind::Optional(inner), None) if inner.when_absent() != Some(Absent::Filled) => {
                Outcome::fits(None)
            }
            (Kind::Optional(inner), None) => {
                let result = inner.run(None);
                Outcome::fits(result.value.filter(|_| result.issues.is_empty()))
            }
            (Kind::Nullable(_), Some(Value::Null)) => Outcome::fits(Some(Value::Null)),
            (Kind::Default(_, value), None) => Outcome::fits(Some(value.clone())),
            (Kind::Optional(inner) | Kind::Nullable(inner) | Kind::Default(inner, _), _) => {
                inner.run(input)
            }
            (Kind::Catch(inner, value), _) => {
                let result = inner.run(input);
                Outcome::fits(if result.issues.is_empty() {
                    result.value
                } else {
                    Some(value.clone())
                })
            }
            (Kind::Both(left, right), _) => {
                let mut outcome = left.run(input);
                outcome.issues.append(&mut right.run(input).issues);
                outcome
            }
        }
    }

    fn parse_values(&self, allowed: &[Value], input: Option<&Value>) -> Outcome {
        if input.is_some_and(|input| allowed.iter().any(|value| same_primitive(value, input))) {
            return Outcome::fits(input.cloned());
        }
        let facts = object([
            ("code", Value::from("invalid_value")),
            ("values", Value::from(allowed.to_vec())),
        ]);
        // Quotes inside a text are not escaped, which is zod's doing.
        let named: Vec<String> = allowed
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map_or_else(|| value.to_string(), |text| format!("\"{text}\""))
            })
            .collect();
        let words = if named.len() == 1 {
            format!("Invalid input: expected {}", named[0])
        } else {
            format!("Invalid option: expected one of {}", named.join("|"))
        };
        Outcome::fails(input, self.issue(facts, words, After::Stop))
    }

    fn parse_object(
        &self,
        shape: &IndexMap<String, Schema>,
        rest: &Rest,
        members: &Map<String, Value>,
    ) -> Outcome {
        let mut outcome = Outcome::fits(None);
        let mut cleaned = Map::new();
        for (key, schema) in shape.iter().filter(|(key, _)| !is_prototype_key(key)) {
            let member = members.get(key);
            let mut result = schema.run(member);
            if member.is_none() {
                let absent = schema.when_absent();
                // Left out and allowed to be. A field that would put a value in its place, and failed to, is
                // left out as well.
                if schema.may_stay_absent()
                    && (absent == Some(Absent::Allowed) || !result.issues.is_empty())
                {
                    continue;
                }
                // A field that has to be there and took `undefined` all the same, as `unknown` does.
                if absent.is_none() {
                    if result.issues.is_empty() {
                        let facts = object([
                            ("code", Value::from("invalid_type")),
                            ("expected", Value::from("nonoptional")),
                        ]);
                        // Raised by no schema, so a message of the field's own does not apply.
                        result.issues.push(Issue {
                            facts,
                            path: Vec::new(),
                            message: "Invalid input: expected nonoptional, received undefined"
                                .to_owned(),
                            after: After::Stop,
                        });
                    }
                    result.value = None;
                }
            }
            outcome.add_nested(|| Step::Key(key.clone()), result.issues);
            if let Some(value) = result.value {
                cleaned.insert(key.clone(), value);
            }
        }
        let unnamed = members.iter().filter(|(key, _)| !shape.contains_key(*key));
        match rest {
            Rest::Drop => {}
            Rest::Refuse => {
                let keys: Vec<&String> = unnamed.map(|(key, _)| key).collect();
                if !keys.is_empty() {
                    outcome.issues.push(self.unrecognized(&keys));
                }
            }
            Rest::Keep(schema) => {
                for (key, member) in unnamed.filter(|(key, _)| !is_prototype_key(key)) {
                    let result = schema.run(Some(member));
                    outcome.add_nested(|| Step::Key(key.clone()), result.issues);
                    if let Some(value) = result.value {
                        cleaned.insert(key.clone(), value);
                    }
                }
            }
        }
        outcome.value = Some(Value::Object(cleaned));
        outcome
    }

    /// A record whose keys are listed. Each has to be there, unless its value may be left out, and no other
    /// may be.
    ///
    /// zod keeps the key of a value that was left out, with `undefined` in it. JSON has no such value, so the
    /// key is left out here.
    fn parse_closed_record(
        &self,
        allowed: &[Value],
        value: &Schema,
        members: &Map<String, Value>,
    ) -> Outcome {
        let mut outcome = Outcome::fits(None);
        let mut cleaned = Map::new();
        for key in allowed.iter().filter_map(Value::as_str) {
            let result = value.run(members.get(key));
            outcome.add_nested(|| Step::Key(key.to_owned()), result.issues);
            if let Some(member) = result.value {
                cleaned.insert(key.to_owned(), member);
            }
        }
        let others: Vec<&String> = members
            .keys()
            .filter(|key| !allowed.iter().any(|name| name == key.as_str()))
            .collect();
        if !others.is_empty() {
            outcome.issues.push(self.unrecognized(&others));
        }
        outcome.value = Some(Value::Object(cleaned));
        outcome
    }

    fn parse_open_record(
        &self,
        key: &Schema,
        value: &Schema,
        members: &Map<String, Value>,
        issue_limit: Option<usize>,
    ) -> Outcome {
        let mut outcome = Outcome::fits(None);
        let mut cleaned = Map::new();
        for (name, member) in members.iter().filter(|(name, _)| !is_prototype_key(name)) {
            if outcome.is_at_limit(issue_limit) {
                break;
            }
            let step = || Step::Key(name.clone());
            let name_result = key.run(Some(&Value::String(name.clone())));
            if !name_result.issues.is_empty() {
                let facts = object([
                    ("code", Value::from("invalid_key")),
                    ("origin", Value::from("record")),
                    (
                        "issues",
                        name_result.issues.iter().map(Issue::to_json).collect(),
                    ),
                ]);
                let issue = self.issue(facts, "Invalid key in record".to_owned(), After::Stop);
                outcome.add_nested(step, vec![issue]);
                continue;
            }
            let result = value.run(Some(member));
            outcome.add_nested(step, result.issues);
            if let (Some(Value::String(name)), Some(member)) = (name_result.value, result.value) {
                cleaned.insert(name, member);
            }
        }
        outcome.value = Some(Value::Object(cleaned));
        outcome
    }

    fn parse_union(&self, options: &[Schema], input: Option<&Value>) -> Outcome {
        if let [only] = options {
            return only.run(input);
        }
        let mut failed = Vec::with_capacity(options.len());
        for option in options {
            let result = option.run(input);
            if result.issues.is_empty() {
                return result;
            }
            failed.push(result);
        }
        // An option the value fits but for a check, such as a text that is too long, speaks for the union.
        let mut near = failed
            .iter()
            .enumerate()
            .filter(|(_, result)| !result.is_aborted());
        if let (Some((index, _)), None) = (near.next(), near.next()) {
            return failed.swap_remove(index);
        }
        let errors: Value = failed
            .iter()
            .map(|result| result.issues.iter().map(Issue::to_json).collect::<Value>())
            .collect();
        let facts = object([("code", Value::from("invalid_union")), ("errors", errors)]);
        Outcome::fails(
            input,
            self.issue(facts, "Invalid input".to_owned(), After::Stop),
        )
    }

    /// A list over a limit that comes before every other check is refused unread.
    fn too_many_items(&self, input: Option<&Value>, count: usize) -> Option<Issue> {
        let check = self
            .checks
            .iter()
            .take_while(|check| check.rule.is_length())
            .find(|check| matches!(check.rule, Rule::MaxLength(most) | Rule::Length(most) if count as u64 > most))?;
        let mut issue = self.length_issue(check, input?)?;
        issue.after = After::StopAll;
        Some(issue)
    }

    fn run_checks(&self, outcome: &mut Outcome) {
        let mut is_aborted = outcome.is_aborted();
        for check in &self.checks {
            let is_length = check.rule.is_length();
            let skipped = if is_length {
                outcome
                    .issues
                    .iter()
                    .any(|issue| issue.after == After::StopAll)
            } else {
                is_aborted
            };
            let Some(value) = outcome.value.as_mut().filter(|_| !skipped) else {
                continue;
            };
            let issue = if is_length {
                self.length_issue(check, value)
            } else {
                self.value_issue(check, value)
            };
            if let Some(issue) = issue {
                is_aborted |= issue.after != After::GoOn;
                outcome.issues.push(issue);
            }
        }
    }

    fn check_issue(&self, check: &Check, facts: Map<String, Value>, words: String) -> Issue {
        let mut issue = self.issue(facts, words, After::GoOn);
        if let Some(message) = &check.message {
            issue.message.clone_from(message);
        }
        issue
    }

    /// A length check also runs on a value of the wrong type that has a length, so a list where a text
    /// belongs can be too short as well. That is zod's doing. It does the same for an object with a
    /// `length` key, which this leaves out.
    fn length_issue(&self, check: &Check, value: &Value) -> Option<Issue> {
        let (origin, unit, length) = match value {
            Value::String(text) => ("string", "characters", text.chars().count() as u64),
            Value::Array(items) => ("array", "items", items.len() as u64),
            _ => return None,
        };
        let (is_small, bound, is_exact) = match check.rule {
            Rule::MinLength(least) if length < least => (true, least, false),
            Rule::MaxLength(most) if length > most => (false, most, false),
            Rule::Length(exact) if length != exact => (length < exact, exact, true),
            _ => return None,
        };
        let (code, key, size) = if is_small {
            ("too_small", "minimum", "small")
        } else {
            ("too_big", "maximum", "big")
        };
        let mut facts = object([
            ("origin", Value::from(origin)),
            ("code", Value::from(code)),
            (key, Value::from(bound)),
            ("inclusive", Value::from(true)),
        ]);
        let sign = match (is_exact, is_small) {
            (true, _) => "exactly ",
            (false, true) => ">=",
            (false, false) => "<=",
        };
        if is_exact {
            facts.insert("exact".to_owned(), Value::from(true));
        }
        let words = format!("Too {size}: expected {origin} to have {sign}{bound} {unit}");
        Some(self.check_issue(check, facts, words))
    }

    fn value_issue(&self, check: &Check, value: &mut Value) -> Option<Issue> {
        match value {
            Value::String(text) => self.string_issue(check, text),
            Value::Number(number) => self.number_issue(check, number.as_f64()?),
            _ => None,
        }
    }

    fn string_issue(&self, check: &Check, text: &mut String) -> Option<Issue> {
        let format = |name: &str| {
            object([
                ("origin", Value::from("string")),
                ("code", Value::from("invalid_format")),
                ("format", Value::from(name)),
            ])
        };
        let (facts, words) = match &check.rule {
            Rule::Trim => {
                *text = trim(text).to_owned();
                return None;
            }
            Rule::Url => {
                let trimmed = trim(text);
                if Url::parse(trimmed).is_ok() {
                    *text = trimmed.replace(['\t', '\n', '\r'], "");
                    return None;
                }
                let facts = object([
                    ("code", Value::from("invalid_format")),
                    ("format", Value::from("url")),
                ]);
                (facts, "Invalid URL".to_owned())
            }
            Rule::Pattern(pattern) if !pattern.regex.is_match(text) => {
                let shown = format!("/{}/{}", pattern.source, pattern.flags);
                let mut facts = format("regex");
                facts.insert("pattern".to_owned(), Value::from(shown.as_str()));
                (facts, format!("Invalid string: must match pattern {shown}"))
            }
            Rule::StartsWith(prefix) if !text.starts_with(prefix.as_str()) => {
                let mut facts = format("starts_with");
                facts.insert("prefix".to_owned(), Value::from(prefix.as_str()));
                (
                    facts,
                    format!("Invalid string: must start with \"{prefix}\""),
                )
            }
            Rule::EndsWith(suffix) if !text.ends_with(suffix.as_str()) => {
                let mut facts = format("ends_with");
                facts.insert("suffix".to_owned(), Value::from(suffix.as_str()));
                (facts, format!("Invalid string: must end with \"{suffix}\""))
            }
            _ => return None,
        };
        Some(self.check_issue(check, facts, words))
    }

    fn number_issue(&self, check: &Check, number: f64) -> Option<Issue> {
        let (is_small, bound, inclusive) = match check.rule {
            Rule::Whole if number.fract() != 0.0 => {
                let facts = object([
                    ("expected", Value::from("int")),
                    ("format", Value::from("safeint")),
                    ("code", Value::from("invalid_type")),
                ]);
                let mut issue = self.check_issue(
                    check,
                    facts,
                    "Invalid input: expected int, received number".to_owned(),
                );
                issue.after = After::StopAll;
                return Some(issue);
            }
            Rule::Whole if number.abs() > MAX_SAFE_INTEGER => {
                return Some(self.unsafe_integer(check, number > 0.0));
            }
            Rule::AtLeast { bound, inclusive }
                if number < bound || (!inclusive && number <= bound) =>
            {
                (true, bound, inclusive)
            }
            Rule::AtMost { bound, inclusive }
                if number > bound || (!inclusive && number >= bound) =>
            {
                (false, bound, inclusive)
            }
            Rule::MultipleOf(step) if !is_multiple(number, step) => {
                let step = number_of(step);
                let words = format!("Invalid number: must be a multiple of {step}");
                let facts = object([
                    ("origin", Value::from("number")),
                    ("code", Value::from("not_multiple_of")),
                    ("divisor", Value::Number(step)),
                ]);
                return Some(self.check_issue(check, facts, words));
            }
            _ => return None,
        };
        let bound = number_of(bound);
        let (code, key, size, sign) = if is_small {
            ("too_small", "minimum", "small", '>')
        } else {
            ("too_big", "maximum", "big", '<')
        };
        let or_equal = if inclusive { "=" } else { "" };
        let words = format!("Too {size}: expected number to be {sign}{or_equal}{bound}");
        let facts = object([
            ("origin", Value::from("number")),
            ("code", Value::from(code)),
            (key, Value::Number(bound)),
            ("inclusive", Value::from(inclusive)),
        ]);
        Some(self.check_issue(check, facts, words))
    }

    fn unsafe_integer(&self, check: &Check, is_big: bool) -> Issue {
        let (code, key, bound, size, sign) = if is_big {
            ("too_big", "maximum", MAX_SAFE_INTEGER, "big", "<=")
        } else {
            ("too_small", "minimum", -MAX_SAFE_INTEGER, "small", ">=")
        };
        let bound = number_of(bound);
        let words = format!("Too {size}: expected int to be {sign}{bound}");
        let facts = object([
            ("code", Value::from(code)),
            (key, Value::Number(bound)),
            (
                "note",
                Value::from("Integers must be within the safe integer range."),
            ),
            ("origin", Value::from("int")),
            ("inclusive", Value::from(true)),
        ]);
        self.check_issue(check, facts, words)
    }
}

/// Once a list reached its limit the rest is unread, so nothing may build on it.
fn stop_at_limit(outcome: &mut Outcome, issue_limit: Option<usize>) {
    if outcome.is_at_limit(issue_limit) {
        for issue in &mut outcome.issues {
            issue.after = After::StopAll;
        }
    }
}

fn is_multiple(number: f64, step: f64) -> bool {
    let ratio = number / step;
    (ratio - ratio.round()).abs() < 4.0 * f64::EPSILON * ratio.abs().max(1.0)
}

fn type_name(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}
