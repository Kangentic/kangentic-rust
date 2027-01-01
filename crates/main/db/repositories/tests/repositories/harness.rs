//! Repeats the lists of calls in `fixtures/record/` and compares each answer, and the rows each call leaves.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::sync::{Arc, Mutex};

use kangentic_database::{
    DatabaseKind, Stamps, global_in_memory, project_in_memory, project_in_memory_of_0_74_0,
};
use kangentic_db_repositories::{FailureLog, ProjectRoots, RepositoryError, SoftAccess};
use kangentic_port_fixtures::load;
use kangentic_shared_types::Number;
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::files::Disk;

pub const CRATE: &str = env!("CARGO_MANIFEST_DIR");

/// What a call answered, or why it failed.
pub type Answer = Result<Value, RepositoryError>;

/// A clock that stands still until a list of calls moves it, and ids that count up from 1.
pub struct TestStamps {
    now: RefCell<String>,
    ids: Cell<u32>,
}

impl Stamps for TestStamps {
    fn now(&self) -> String {
        self.now.borrow().clone()
    }

    fn new_id(&self) -> String {
        self.ids.set(self.ids.get() + 1);
        format!("00000000-0000-4000-8000-{:012}", self.ids.get())
    }
}

/// What the calls asked of the rest of the app, in order.
#[derive(Clone, Default)]
pub struct Asked(Arc<Mutex<Vec<Value>>>, Arc<Mutex<BTreeSet<String>>>);

impl Asked {
    pub fn push(&self, value: Value) {
        self.0.lock().unwrap().push(value);
    }

    pub fn take(&self) -> Vec<Value> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

impl FailureLog for Asked {
    fn report(&self, error: &(dyn Error + 'static), stage: &'static str) {
        // Each JSON reader words its errors its own way.
        let message = match error.downcast_ref::<serde_json::Error>() {
            Some(_) => "not JSON".to_owned(),
            None => error.to_string(),
        };
        self.push(json!(["reported", stage, message]));
    }

    /// The original's `softly` reports as this stage when no dialog is asked for.
    fn degraded(&self, error: &(dyn Error + 'static), _: SoftAccess) {
        self.report(error, "soft_read");
    }
}

impl ProjectRoots for Asked {
    fn remember(&self, paths: &[&str]) {
        // The original's ledger is a set, so the recording has each folder once.
        for path in paths {
            let entry = json!(["root", path]);
            if self.1.lock().unwrap().insert(entry.to_string()) {
                self.push(entry);
            }
        }
    }
}

/// A database, and what stands in for the rest of the app.
pub struct World {
    pub connection: Connection,
    pub stamps: TestStamps,
    pub asked: Asked,
    pub disk: Disk,
}

/// What a database in memory fails with, or the database.
type Opened = Result<Connection, kangentic_database::DatabaseError>;

impl World {
    pub fn new(kind: DatabaseKind) -> Self {
        Self::with(kind, |stamps| project_in_memory(stamps))
    }

    fn with(kind: DatabaseKind, project: impl FnOnce(&TestStamps) -> Opened) -> Self {
        let stamps = TestStamps {
            now: RefCell::new("2026-12-23T09:08:07.654Z".to_owned()),
            ids: Cell::new(0),
        };
        let connection = match kind {
            DatabaseKind::Global => global_in_memory(&stamps),
            DatabaseKind::Project => project(&stamps),
        };
        Self {
            connection: connection.unwrap(),
            stamps,
            asked: Asked::default(),
            disk: Disk::default(),
        }
    }
}

/// The arguments of a call.
pub struct Values<'a>(&'a [Value]);

impl Values<'_> {
    /// An argument as the port's own type. A missing one is `null`.
    pub fn get<T: DeserializeOwned>(&self, index: usize) -> T {
        let value = self.0.get(index).cloned().unwrap_or_default();
        serde_json::from_value(value.clone())
            .unwrap_or_else(|error| panic!("argument {index}, {value}: {error}"))
    }

    pub fn text(&self, index: usize) -> String {
        self.get(index)
    }

    pub fn optional_text(&self, index: usize) -> Option<String> {
        self.get(index)
    }

    /// An argument that says which priority each one becomes. The recording has it as an object.
    pub fn new_levels(&self, index: usize) -> impl Fn(Number) -> Option<Number> {
        let levels: BTreeMap<String, Number> = self.get(index);
        move |level| levels.get(&level.to_string()).copied()
    }
}

/// An answer as JSON.
pub fn answer<T: Serialize, E: Into<RepositoryError>>(result: Result<T, E>) -> Answer {
    result.map(|value| json!(value)).map_err(Into::into)
}

/// An answer that cannot fail.
pub fn sure<T: Serialize>(value: T) -> Answer {
    Ok(json!(value))
}

/// Repeats every list of calls of a recording. `call` makes one call.
///
/// A recording of 0.74.0 is one of a project without boards. Those in `newer/` have them.
pub fn replay(
    fixture: &str,
    kind: DatabaseKind,
    mut call: impl FnMut(&World, &str, &Values<'_>) -> Answer,
) {
    for case in load(CRATE, fixture) {
        let world = if fixture.starts_with("newer/") {
            World::new(kind)
        } else {
            World::with(kind, |stamps| project_in_memory_of_0_74_0(stamps))
        };
        let mut before = tables(&world.connection);
        let mut left = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(0) {
            let method = step[0].as_str().unwrap();
            let values = Values(&step[1..]);
            match method {
                "sql" => {
                    for index in 0..step.len() - 1 {
                        world.connection.execute_batch(&values.text(index)).unwrap();
                    }
                    before = tables(&world.connection);
                    continue;
                }
                "at" => {
                    world.stamps.now.replace(values.text(0));
                    continue;
                }
                _ => {}
            }
            let mut entry = Map::new();
            match call(&world, method, &values) {
                Ok(Value::Null) => {}
                Ok(value) => {
                    entry.insert("answer".to_owned(), value);
                }
                Err(error) => {
                    let name = match error {
                        RepositoryError::Refused(_) => "RefusalError",
                        RepositoryError::StaleWorkflowRevision { .. } => {
                            "StaleWorkflowRevisionError"
                        }
                        RepositoryError::Failed(_) | RepositoryError::File(_) => "Error",
                        _ => "SqliteError",
                    };
                    entry.insert("threw".to_owned(), json!([name, error.to_string()]));
                }
            }
            let asked = world.asked.take();
            if !asked.is_empty() {
                entry.insert("asked".to_owned(), Value::Array(asked));
            }
            let after = tables(&world.connection);
            let changed = changes(&before, &after);
            if !changed.is_empty() {
                entry.insert("changed".to_owned(), Value::Object(changed));
            }
            before = after;
            left.push(sorted(Value::Object(entry)));
        }
        case.assert_returns(&left);
    }
}

type Tables = BTreeMap<String, BTreeMap<i64, Map<String, Value>>>;

fn tables(connection: &Connection) -> Tables {
    let sql = "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'memory_chunks_fts%'";
    let mut statement = connection.prepare(sql).unwrap();
    let names = statement
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap();
    names
        .map(|name| {
            let name = name.unwrap();
            let rows = rows(connection, &name);
            (name, rows)
        })
        .collect()
}

fn rows(connection: &Connection, table: &str) -> BTreeMap<i64, Map<String, Value>> {
    let mut statement = connection
        .prepare(&format!("SELECT rowid AS row_number, * FROM \"{table}\""))
        .unwrap();
    let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let rows = statement.query_map([], |row| {
        let mut values = Map::new();
        for (index, column) in columns.iter().enumerate().skip(1) {
            values.insert(column.clone(), as_recorded(row.get_ref(index)?));
        }
        Ok((row.get(0)?, values))
    });
    rows.unwrap().collect::<Result<_, _>>().unwrap()
}

fn as_recorded(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => json!(number),
        ValueRef::Real(number) => json!(number),
        ValueRef::Text(text) => json!(std::str::from_utf8(text).unwrap()),
        ValueRef::Blob(bytes) => json!(bytes),
    }
}

/// Per table, the number of each row that changed with its new values. `harness.ts` has the same.
fn changes(before: &Tables, after: &Tables) -> Map<String, Value> {
    let mut changed = Map::new();
    let none = BTreeMap::new();
    for (table, rows) in after {
        let old = before.get(table).unwrap_or(&none);
        let mut numbers: Vec<i64> = old.keys().chain(rows.keys()).copied().collect();
        numbers.sort_unstable();
        numbers.dedup();
        let mut list = Vec::new();
        for number in numbers {
            let Some(row) = rows.get(&number) else {
                list.push(json!([number, null]));
                continue;
            };
            let was = old.get(&number);
            let columns: Map<String, Value> = row
                .iter()
                .filter(|(column, value)| {
                    was.and_then(|was| was.get(*column)).unwrap_or(&Value::Null) != *value
                })
                .map(|(column, value)| (column.clone(), value.clone()))
                .collect();
            if !columns.is_empty() {
                list.push(json!([number, columns]));
            }
        }
        if !list.is_empty() {
            changed.insert(table.clone(), Value::Array(list));
        }
    }
    changed
}

/// The keys in order, as the recording has them.
fn sorted(value: Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        Value::Object(members) => {
            let members: BTreeMap<String, Value> = members.into_iter().collect();
            Value::Object(
                members
                    .into_iter()
                    .map(|(key, member)| (key, sorted(member)))
                    .collect(),
            )
        }
        other => other,
    }
}
