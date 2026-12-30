//! Compares a ported function with what the TypeScript original returned.
//!
//! `node scripts/port-record.mjs crates/<name>/fixtures/record.ts` runs the original and writes one
//! `fixtures/<fixture>.json` per recorded function. A test loads that file and hands each case to the
//! port:
//!
//! ```ignore
//! for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "parse-branch") {
//!     let input: String = case.argument(0);
//!     case.assert_returns(&parse_branch(&input));
//! }
//! ```
//!
//! JavaScript has values JSON has no form for. They arrive as their nearest plain value, in arguments
//! and in the expected result alike: a `Map` with text keys is an object and any other is a list of
//! pairs, a `Set` and bytes are lists, a `Date` is its ISO text, a big integer is a number when it fits,
//! and `NaN` and the infinities are `null`. Half an emoji becomes U+FFFD, because Rust text cannot hold
//! it. Read the exact form with [`Case::raw_argument`].
//!
//! A dev-dependency only: everything here panics on a mismatch, which is how a test fails.
#![expect(
    clippy::panic,
    reason = "a test helper reports a mismatch by panicking"
)]

mod log;

use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs;
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

pub use log::{Log, keep_every_line};

/// The key `port-record.mjs` marks a value JSON has no form for with.
const TAG: &str = "$js";

/// One call of the original: what went in, and what came out.
#[derive(Debug, Clone)]
pub struct Case {
    label: String,
    input: Vec<Value>,
    outcome: Outcome,
    files: BTreeMap<String, String>,
    files_after: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
enum Outcome {
    Returned(Value),
    Threw(String),
}

/// Every recorded case of `fixture`, in the crate at `crate_dir` (`env!("CARGO_MANIFEST_DIR")`).
///
/// # Panics
/// When the file is missing, is not a recording, or holds no case.
#[must_use]
pub fn load(crate_dir: &str, fixture: &str) -> Vec<Case> {
    let file = Path::new(crate_dir)
        .join("fixtures")
        .join(format!("{fixture}.json"));
    let text =
        fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
    parse(&text, fixture).unwrap_or_else(|problem| panic!("{}: {problem}", file.display()))
}

/// Puts this program into the folder the recorder works in on Windows. There the original gives `/Users/dev` the drive of
/// the working folder, and a checkout can be on another drive than the recorder was. Elsewhere it does nothing.
///
/// It holds for the whole program, so no test beside it may name a file by a relative path.
///
/// # Panics
/// When Windows does not say where it is.
pub fn work_on_the_drive_of_the_recorder() {
    #[cfg(windows)]
    {
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| panic!("no SystemRoot"));
        std::env::set_current_dir(&windows)
            .unwrap_or_else(|error| panic!("{}: {error}", windows.display()));
    }
}

fn parse(text: &str, fixture: &str) -> Result<Vec<Case>, String> {
    let recording: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let cases = recording
        .get("cases")
        .and_then(Value::as_array)
        .ok_or("no list of cases")?;
    if cases.is_empty() {
        return Err("no cases, so the test would pass on nothing".to_owned());
    }
    cases
        .iter()
        .enumerate()
        .map(|(index, case)| {
            let input = case
                .get("input")
                .and_then(Value::as_array)
                .ok_or(format!("case {index} has no input"))?;
            let outcome = match (
                case.get("output"),
                case.get("threw").and_then(Value::as_str),
            ) {
                (Some(output), None) => Outcome::Returned(output.clone()),
                (None, Some(message)) => Outcome::Threw(message.to_owned()),
                _ => {
                    return Err(format!(
                        "case {index} needs either an output or a thrown message"
                    ));
                }
            };
            Ok(Case {
                label: format!("{fixture} case {index}"),
                input: input.clone(),
                outcome,
                files: files(case.get("files")),
                files_after: files(case.get("filesAfter")),
            })
        })
        .collect()
}

/// The files a recording holds, path to text.
fn files(recorded: Option<&Value>) -> BTreeMap<String, String> {
    let members = recorded.and_then(Value::as_object).into_iter().flatten();
    members
        .filter_map(|(path, text)| Some((path.clone(), plain(text.clone()).as_str()?.to_owned())))
        .collect()
}

impl Case {
    /// Argument `index` as the port's own type. A missing or `undefined` argument reads as `null`, so
    /// take it as an `Option`.
    ///
    /// # Panics
    /// When the recorded argument does not fit `T`.
    #[must_use]
    pub fn argument<T: DeserializeOwned>(&self, index: usize) -> T {
        let recorded = self.input.get(index).cloned().unwrap_or(Value::Null);
        serde_json::from_value(plain(recorded))
            .unwrap_or_else(|error| panic!("{}: argument {index}: {error}", self.label))
    }

    /// Argument `index` exactly as recorded, tags included.
    #[must_use]
    pub fn raw_argument(&self, index: usize) -> Option<&Value> {
        self.input.get(index)
    }

    /// What the original returned, as Rust sees it. Nothing when it threw.
    #[must_use]
    pub fn returned(&self) -> Option<Value> {
        match &self.outcome {
            Outcome::Returned(recorded) => Some(plain(recorded.clone())),
            Outcome::Threw(_) => None,
        }
    }

    /// The files the original found, path to text. Hand them to the port's fake file system.
    #[must_use]
    pub fn files(&self) -> &BTreeMap<String, String> {
        &self.files
    }

    /// The original left exactly these files.
    ///
    /// # Panics
    /// When a file is missing, is new, or holds other text.
    pub fn assert_files(&self, actual: &BTreeMap<String, String>) {
        assert_eq!(
            actual, &self.files_after,
            "{}: the files differ, port on the left",
            self.label
        );
    }

    /// The original returned this value for these arguments. Object keys have to come in the same
    /// order, because the app writes them to files and compares the text.
    ///
    /// # Panics
    /// When the values differ, or the original threw.
    pub fn assert_returns<T: Serialize>(&self, actual: &T) {
        let actual = serde_json::to_value(actual).unwrap_or_else(|error| {
            panic!("{}: the result does not serialize: {error}", self.label)
        });
        match &self.outcome {
            Outcome::Threw(message) => {
                panic!(
                    "{}: the original threw {message:?}, the port returned {actual}",
                    self.label
                )
            }
            Outcome::Returned(recorded) => {
                if let Some(difference) =
                    first_difference(&plain(recorded.clone()), &actual, "result")
                {
                    panic!(
                        "{}: {difference}\n  input: {}",
                        self.label,
                        Value::Array(self.input.clone())
                    );
                }
            }
        }
    }

    /// The original returned this value, or threw an error with exactly this text.
    ///
    /// # Panics
    /// When the outcomes differ.
    pub fn assert_result<T: Serialize, E: Display>(&self, actual: &Result<T, E>) {
        match (&self.outcome, actual) {
            (_, Ok(value)) => self.assert_returns(value),
            (Outcome::Threw(message), Err(error)) => {
                assert_eq!(
                    &error.to_string(),
                    message,
                    "{}: the error text differs",
                    self.label
                );
            }
            (Outcome::Returned(recorded), Err(error)) => {
                panic!(
                    "{}: the original returned {recorded}, the port failed with {error}",
                    self.label
                )
            }
        }
    }
}

fn is_undefined(value: &Value) -> bool {
    value.get(TAG).and_then(Value::as_str) == Some("undefined")
}

/// A recorded value as Rust sees it. `undefined` is gone from an object, and `null` anywhere else.
fn plain(value: Value) -> Value {
    if let Some(tag) = value.get(TAG).and_then(Value::as_str) {
        return plain_tagged(tag, value.get("value").cloned().unwrap_or_default());
    }
    match value {
        Value::Array(items) => Value::Array(items.into_iter().map(plain).collect()),
        Value::Object(members) => Value::Object(
            members
                .into_iter()
                .filter(|(_, member)| !is_undefined(member))
                .map(|(key, member)| (key, plain(member)))
                .collect::<Map<String, Value>>(),
        ),
        other => other,
    }
}

fn plain_tagged(tag: &str, value: Value) -> Value {
    match (tag, value) {
        ("utf16", Value::Array(units)) => {
            let units: Vec<u16> = units
                .iter()
                .filter_map(|unit| u16::try_from(unit.as_u64()?).ok())
                .collect();
            Value::String(String::from_utf16_lossy(&units))
        }
        ("bigint", Value::String(digits)) => digits
            .parse::<i64>()
            .map_or(Value::String(digits), Value::from),
        ("Map", Value::Array(pairs)) => {
            let pairs: Vec<Value> = pairs.into_iter().map(plain).collect();
            let members: Option<Map<String, Value>> = pairs
                .iter()
                .map(|pair| Some((pair.get(0)?.as_str()?.to_owned(), pair.get(1)?.clone())))
                .collect();
            members.map_or(Value::Array(pairs), Value::Object)
        }
        ("Set", Value::Array(items)) => Value::Array(items.into_iter().map(plain).collect()),
        ("undefined" | "number", _) => Value::Null,
        // Date, RegExp, Error and bytes hold a plain value already.
        (_, value) => value,
    }
}

/// Where `actual` first differs from what the original returned, or `None` when it is the same.
fn first_difference(recorded: &Value, actual: &Value, at: &str) -> Option<String> {
    let differs = || {
        Some(format!(
            "{at}: the original has {recorded}, the port has {actual}"
        ))
    };
    match (recorded, actual) {
        (Value::Object(recorded_members), Value::Object(actual_members)) => {
            let expected_keys: Vec<&String> = recorded_members.keys().collect();
            let actual_keys: Vec<&String> = actual_members.keys().collect();
            if expected_keys != actual_keys {
                return Some(format!(
                    "{at}: the original has the keys {expected_keys:?}, the port has {actual_keys:?}"
                ));
            }
            recorded_members
                .iter()
                .zip(actual_members.values())
                .find_map(|((key, member), actual_member)| {
                    first_difference(member, actual_member, &format!("{at}.{key}"))
                })
        }
        (Value::Array(recorded_items), Value::Array(actual_items)) => {
            if recorded_items.len() != actual_items.len() {
                return Some(format!(
                    "{at}: the original has {} items, the port has {}",
                    recorded_items.len(),
                    actual_items.len()
                ));
            }
            recorded_items
                .iter()
                .zip(actual_items)
                .enumerate()
                .find_map(|(index, (item, actual_item))| {
                    first_difference(item, actual_item, &format!("{at}[{index}]"))
                })
        }
        // JavaScript has one number type and writes 1.0 as 1, so whole numbers compare by value.
        (Value::Number(recorded_number), Value::Number(actual_number)) => {
            if recorded_number == actual_number
                || recorded_number.as_f64() == actual_number.as_f64()
            {
                None
            } else {
                differs()
            }
        }
        _ if recorded == actual => None,
        _ => differs(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn case(outcome: &Value) -> Case {
        let mut recorded = json!({ "input": [{ "name": "a", "note": { "$js": "undefined" } }] });
        for (key, value) in outcome.as_object().unwrap() {
            recorded[key.as_str()] = value.clone();
        }
        let text = json!({ "cases": [recorded] }).to_string();
        parse(&text, "sample").unwrap().remove(0)
    }

    /// `JSON.parse` reads every number exactly. `serde_json` does so only with `float_roundtrip`.
    #[test]
    fn reads_a_number_exactly() {
        let read: Result<f64, _> = serde_json::from_str("51.248178375505404");
        assert_eq!(read.ok(), "51.248178375505404".parse().ok());
    }

    #[test]
    fn passes_on_the_same_value() {
        case(&json!({ "output": { "b": 1, "a": [true, null] } }))
            .assert_returns(&json!({ "b": 1.0, "a": [true, null] }));
    }

    #[test]
    #[should_panic(expected = "result.a[1]: the original has 2, the port has 3")]
    fn names_the_place_that_differs() {
        case(&json!({ "output": { "a": [1, 2] } })).assert_returns(&json!({ "a": [1, 3] }));
    }

    #[test]
    #[should_panic(expected = "the original has the keys")]
    fn fails_on_another_key_order() {
        case(&json!({ "output": { "b": 1, "a": 2 } })).assert_returns(&json!({ "a": 2, "b": 1 }));
    }

    #[test]
    fn reads_an_undefined_member_as_a_missing_key() {
        let recorded = json!({ "output": { "a": 1, "b": { "$js": "undefined" } } });
        case(&recorded).assert_returns(&json!({ "a": 1 }));
        let expected = plain(recorded["output"].clone());
        assert!(first_difference(&expected, &json!({ "a": 1, "b": null }), "result").is_some());
        assert_eq!(case(&recorded).argument::<Value>(0), json!({ "name": "a" }));
    }

    #[test]
    #[should_panic(expected = "the original threw \"No branch\"")]
    fn fails_when_the_original_threw_and_the_port_did_not() {
        case(&json!({ "threw": "No branch" })).assert_result(&Ok::<_, String>(1));
    }

    #[test]
    #[should_panic(expected = "the error text differs")]
    fn fails_on_another_error_text() {
        case(&json!({ "threw": "No branch" })).assert_result(&Err::<Value, _>("no branch"));
    }

    #[test]
    fn reads_the_values_json_has_no_form_for() {
        let tagged = |tag: &str, value: Value| plain(json!({ "$js": tag, "value": value }));
        assert_eq!(
            tagged("Map", json!([["b", 1], ["a", 2]])).to_string(),
            r#"{"b":1,"a":2}"#
        );
        assert_eq!(tagged("Map", json!([[1, "a"]])), json!([[1, "a"]]));
        assert_eq!(
            tagged("Set", json!([{ "$js": "undefined" }, 2])),
            json!([null, 2])
        );
        assert_eq!(tagged("bytes", json!([0, 255])), json!([0, 255]));
        assert_eq!(
            tagged("Date", json!("2026-01-01T00:00:00.000Z")),
            json!("2026-01-01T00:00:00.000Z")
        );
        assert_eq!(tagged("bigint", json!("12")), json!(12));
        assert_eq!(tagged("number", json!("NaN")), Value::Null);
        assert_eq!(tagged("utf16", json!([97, 0xD83D])), json!("a\u{FFFD}"));
    }

    #[test]
    fn hands_over_the_files_before_and_compares_them_after() {
        let recorded =
            case(&json!({ "output": null, "files": { "/a": "1" }, "filesAfter": { "/b": "2" } }));
        assert_eq!(recorded.files()["/a"], "1");
        recorded.assert_files(&BTreeMap::from([("/b".to_owned(), "2".to_owned())]));
        let unchanged = recorded.files().clone();
        assert!(std::panic::catch_unwind(|| recorded.assert_files(&unchanged)).is_err());
    }

    #[test]
    fn refuses_a_recording_with_no_cases() {
        assert!(parse(r#"{ "cases": [] }"#, "sample").is_err());
        assert!(parse(r#"{ "cases": [{ "input": [] }] }"#, "sample").is_err());
    }
}
