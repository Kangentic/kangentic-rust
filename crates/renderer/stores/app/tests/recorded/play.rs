//! Plays a recorded scenario on the port. `fixtures/record/stage.ts` says what each part means.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_port_fixtures::Case;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::config::deep_merge_config;
use kangentic_shared_types::AppConfig;
use kangentic_ui_stores::window::Window as _;
use kangentic_ui_stores::{Rows, State};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::fake_window::FakeWindow;
use crate::stage::Stage;

/// What an action gave back: at once, or later. The error is the text of what it threw.
pub enum Gave {
    Now(Value),
    Later(LocalBoxFuture<'static, Result<Value, String>>),
}

/// The result of an action that gives nothing back at once, whatever the port returns.
pub fn nothing<T>(_: T) -> Gave {
    Gave::Now(Value::Null)
}

pub fn now(value: impl Serialize) -> Gave {
    Gave::Now(json!(value))
}

pub fn later<T: Serialize>(work: impl Future<Output = T> + 'static) -> Gave {
    Gave::Later(Box::pin(async { Ok(json!(work.await)) }))
}

pub fn or_error<T: Serialize>(
    work: impl Future<Output = Result<T, CaughtError>> + 'static,
) -> Gave {
    Gave::Later(Box::pin(async {
        let result = work.await;
        result
            .map(|value| json!(value))
            .map_err(|error| error.message)
    }))
}

/// The arguments of a step, read one by one.
pub struct Arguments(Vec<Value>);

impl Arguments {
    /// A missing argument reads as `null`.
    pub fn at<T: DeserializeOwned>(&self, index: usize) -> T {
        read(self.0.get(index).cloned().unwrap_or_default())
    }

    pub fn text(&self, index: usize) -> &str {
        self.0[index].as_str().unwrap()
    }

    pub fn maybe_text(&self, index: usize) -> Option<&str> {
        self.0.get(index).and_then(Value::as_str)
    }

    pub fn flag(&self, index: usize) -> bool {
        self.0[index].as_bool().unwrap()
    }

    /// Whether the step gives this argument at all, `null` included.
    pub fn has(&self, index: usize) -> bool {
        self.0.len() > index
    }
}

pub fn read<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value.clone()).unwrap_or_else(|error| panic!("{value}: {error}"))
}

/// The value with sorted keys, because the order a store writes them in says nothing.
pub fn plain(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(plain).collect(),
        Value::Object(members) => {
            let members: BTreeMap<String, Value> = members.into_iter().collect();
            members
                .into_iter()
                .map(|(key, member)| (key, plain(member)))
                .collect()
        }
        other => other,
    }
}

/// How the fields of a store are written: the maps whose order counts, and the lists whose rows do.
pub struct Shown<S> {
    pub ordered: &'static [&'static str],
    /// Large objects, of which only the members that differ from before are written.
    pub differences: &'static [&'static str],
    #[expect(clippy::type_complexity, reason = "one closure of a table")]
    pub rows: Option<fn(&S, &S, &str) -> Option<Value>>,
}

impl<S> Default for Shown<S> {
    fn default() -> Self {
        Self {
            ordered: &[],
            differences: &[],
            rows: None,
        }
    }
}

/// A list of rows as a recording shows it: a row the list had before is only its key.
pub fn rows_since<T: Serialize>(now: &Rows<T>, before: &Rows<T>, key: fn(&T) -> &str) -> Value {
    let known: HashSet<*const T> = before
        .iter()
        .map(|row| std::ptr::from_ref::<T>(row))
        .collect();
    now.iter()
        .map(|row| {
            if known.contains(&std::ptr::from_ref::<T>(row)) {
                json!(format!("={}", key(row)))
            } else {
                plain(json!(row))
            }
        })
        .collect()
}

/// The fields of these names, in the order of the alphabet.
pub fn fields<S: State + Serialize>(
    now: &S,
    before: &S,
    names: &[&str],
    shown: &Shown<S>,
) -> Value {
    let (mut written, mut written_before) = (json!(now), json!(before));
    let mut names = names.to_vec();
    names.sort_unstable();
    names
        .into_iter()
        .map(|name| {
            let rows = shown.rows.and_then(|rows| rows(now, before, name));
            let value = rows.unwrap_or_else(|| match written[name].take() {
                Value::Object(members) if shown.ordered.contains(&name) => members
                    .into_iter()
                    .map(|(key, member)| json!([key, plain(member)]))
                    .collect(),
                value if shown.differences.contains(&name) => {
                    differences(value, written_before[name].take())
                }
                value => plain(value),
            });
            (name.to_owned(), value)
        })
        .collect::<Map<String, Value>>()
        .into()
}

fn differences(now: Value, before: Value) -> Value {
    let (now, before): (Map<String, Value>, Map<String, Value>) =
        (read(plain(now)), read(plain(before)));
    let keys: BTreeSet<&String> = now.keys().chain(before.keys()).collect();
    let value =
        |members: &Map<String, Value>, key: &String| members.get(key).cloned().unwrap_or_default();
    keys.into_iter()
        .filter(|key| value(&now, key) != value(&before, key))
        .map(|key| (key.clone(), value(&now, key)))
        .collect::<Map<String, Value>>()
        .into()
}

/// The settings a scenario names, over the defaults.
pub fn settings_of(settings: &Value) -> Value {
    let Value::Object(defaults) = json!(AppConfig::default()) else {
        unreachable!("the settings are an object")
    };
    deep_merge_config(defaults, settings.as_object().unwrap()).into()
}

pub fn play(case: &Case) {
    let scenario: Value = case.argument(0);
    let window = Rc::new(FakeWindow::new(scenario["replies"].clone()));
    let stage = Stage::new(&window, &scenario);

    let settled: Rc<RefCell<Vec<Value>>> = Rc::default();
    let mut parts = Vec::new();
    let list = |key: &str| scenario[key].as_array().cloned().unwrap_or_default();
    let steps_before = list("before");
    for step in steps_before.iter().chain(&list("steps")) {
        let before = stage.now();
        if let Some(name) = step["do"].as_str() {
            let arguments = Arguments(step["with"].as_array().cloned().unwrap_or_default());
            let (settles, action) = (Rc::clone(&settled), name.to_owned());
            match stage.act(name, &arguments) {
                Gave::Now(value) => settled
                    .borrow_mut()
                    .push(json!([name, "gave", plain(value)])),
                Gave::Later(work) => window.spawn(Box::pin(async move {
                    let entry = match work.await {
                        Ok(value) => json!([action, "gave", plain(value)]),
                        Err(message) => json!([action, "threw", message]),
                    };
                    settles.borrow_mut().push(entry);
                })),
            }
        } else if let Some(name) = step["push"].as_str() {
            stage.act(name, &Arguments(step["with"].as_array().cloned().unwrap()));
        } else if let Some(milliseconds) = step["wait"].as_i64() {
            window.wait(milliseconds);
        } else if let Some(settings) = step.get("settings") {
            let global = step.get("global").unwrap_or(settings);
            window.settle_call("config.get", 0, Ok(settings_of(settings)));
            window.settle_call("config.getGlobal", 0, Ok(settings_of(global)));
        } else {
            let (name, outcome) = match step["answer"].as_str() {
                Some(name) => (name, Ok(step.get("value").cloned().unwrap_or_default())),
                None => {
                    let name = step["fail"].as_str().unwrap();
                    let unanswered = format!("Error: No handler registered for '{name}'");
                    let message = step["message"].as_str().unwrap_or(&unanswered);
                    let message = format!("Error invoking remote method '{name}': {message}");
                    (name, Err(message))
                }
            };
            window.settle_call(name, step["nth"].as_i64().unwrap_or_default(), outcome);
        }
        window.run();

        let mut part = Map::new();
        let log = window.log.take();
        if !log.is_empty() {
            part.insert("log".to_owned(), log.into());
        }
        stage.changes_since(&before, &mut part);
        let settled = settled.take();
        if !settled.is_empty() {
            part.insert("settled".to_owned(), settled.into());
        }
        parts.push(Value::Object(part));
    }
    parts.drain(..steps_before.len());
    case.assert_returns(&parts);
}
