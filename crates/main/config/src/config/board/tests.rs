//! Repeats the lists of steps in `fixtures/record/board-database.ts`, and one column's automations.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};

use kangentic_database::{Stamps, project_in_memory, project_in_memory_of_0_74_0};
use kangentic_db_repositories::{BoardRepository, RepositoryError, SwimlaneRepository};
use kangentic_i18n::Text;
use kangentic_port_fixtures::{Case, load};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde_json::{Value, json};

use super::apply::{ApplyContext, ColumnFieldResets, apply_board_config};
use super::automations::{
    AutomationReading, holds_unreadable_automations, plan_column_automations,
};
use super::columns::StoredBoards;
use super::import_columns::import_board_columns;
use super::priorities::{PriorityLevel, board_priority_levels};
use super::split::split_board_config;
use crate::config::Values;
use crate::databases::SoftDatabase;
use crate::fakes::{Quitting, Reports};

const CRATE: &str = env!("CARGO_MANIFEST_DIR");
/// The tables of a recording. Those of 0.74.0 end before the boards.
const TABLES: [&str; 5] = [
    "swimlanes",
    "column_automations",
    "actions",
    "swimlane_transitions",
    "boards",
];

/// What 0.74.0 answers, and then what 0.77.0 does with what came later.
pub(crate) fn recorded(name: &str) -> Vec<Case> {
    let mut cases = load(CRATE, name);
    cases.extend(load(CRATE, &format!("newer/{name}")));
    cases
}

/// `uniqueName`, which another crate ports.
pub(crate) fn unique_name(base: &str, taken: &[String]) -> String {
    let is_taken = |name: &String| {
        taken
            .iter()
            .any(|other| other.to_lowercase() == name.to_lowercase())
    };
    let numbered = (2..).map(|number| format!("{base} {number}"));
    let mut names = std::iter::once(base.to_owned()).chain(numbered);
    names.find(|name| !is_taken(name)).unwrap()
}

/// The recording's clock, which stands still, and its ids, which count up from 1.
#[derive(Default)]
pub(crate) struct CountedStamps(AtomicU32);

impl CountedStamps {
    /// Takes the home board's id back out of the count. 0.74.0 made no board, so its next row has that number.
    pub(crate) fn without_the_home_board(&self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }

    /// Counts it again, for a recording of a later version.
    pub(crate) fn with_the_home_board(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

impl Stamps for CountedStamps {
    fn now(&self) -> String {
        "2026-12-23T09:08:07.654Z".to_owned()
    }

    fn new_id(&self) -> String {
        let number = self.0.fetch_add(1, Ordering::Relaxed) + 1;
        format!("00000000-0000-4000-8000-{number:012}")
    }
}

/// The same value with every key in order. A type of the port has an order of its own for a row's fields.
fn sorted(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(sorted).collect(),
        Value::Object(members) => {
            let members: BTreeMap<_, _> = members
                .into_iter()
                .map(|(key, value)| (key, sorted(value)))
                .collect();
            Value::from_iter(members)
        }
        value => value,
    }
}

#[test]
fn reads_a_columns_automations() {
    let levels = ["None", "Low", "High"].map(|level| PriorityLevel(level.to_owned()));
    for case in recorded("board-column-automations") {
        let version: Value = case.argument(1);
        let reading = AutomationReading {
            format_version: Some(&version),
            priority_levels: &levels,
            translate: Text::english,
            unique_name: &unique_name,
        };
        let column: Value = case.argument(0);
        let plan = plan_column_automations(column.as_object().unwrap(), reading);
        case.assert_returns(&(
            plan.keep_existing,
            plan.warnings,
            sorted(json!(plan.rows)),
            holds_unreadable_automations(column.as_object().into_iter(), reading),
        ));
    }
}

pub(crate) type Tables = Vec<(&'static str, BTreeMap<i64, Values>)>;

pub(crate) fn tables(connection: &Connection, is_newer: bool) -> Tables {
    let tables = TABLES.iter().take(if is_newer { 5 } else { 4 });
    tables
        .map(|table| (*table, rows(connection, table)))
        .collect()
}

fn cell(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => json!(number),
        ValueRef::Real(number) => json!(number),
        ValueRef::Text(text) => json!(std::str::from_utf8(text).unwrap()),
        ValueRef::Blob(bytes) => json!(bytes),
    }
}

fn rows(connection: &Connection, table: &str) -> BTreeMap<i64, Values> {
    let sql = format!("SELECT rowid, * FROM {table}");
    let mut statement = connection.prepare(&sql).unwrap();
    let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let rows = statement.query_map([], |row| {
        let mut values = Values::new();
        for (index, column) in columns.iter().enumerate().skip(1) {
            values.insert(column.clone(), cell(row.get_ref(index)?));
        }
        if table == "column_automations" {
            let config: Value =
                serde_json::from_str(values["config_json"].as_str().unwrap()).unwrap();
            values.insert("config_json".to_owned(), sorted(config));
        }
        Ok((row.get(0)?, values))
    });
    rows.unwrap().map(Result::unwrap).collect()
}

/// The same as `changes` of the recording.
pub(crate) fn changes(before: &Tables, after: &Tables) -> Value {
    let mut changed = Values::new();
    for ((table, before), (_, after)) in before.iter().zip(after) {
        let mut numbers: Vec<&i64> = before.keys().chain(after.keys()).collect();
        numbers.sort_unstable();
        numbers.dedup();
        let mut list = Vec::new();
        for number in numbers {
            let was = before.get(number);
            let Some(is) = after.get(number) else {
                list.push(json!([number, null, []]));
                continue;
            };
            if was == Some(is) {
                continue;
            }
            let old = |column: &String| was.and_then(|was| was.get(column));
            // The recording compares the JSON of a row's configuration by identity, so it always has it.
            let is_new = |column: &String, value: &Value| {
                !value.is_null() && (old(column) != Some(value) || value.is_object())
            };
            let values: Values = is
                .iter()
                .filter(|(column, value)| is_new(column, value))
                .map(|(column, value)| (column.clone(), value.clone()))
                .collect();
            let cleared: Vec<&String> = is
                .iter()
                .filter(|(column, value)| {
                    value.is_null() && old(column).is_some_and(|old| !old.is_null())
                })
                .map(|(column, _)| column)
                .collect();
            list.push(json!([number, values, cleared]));
        }
        if !list.is_empty() {
            changed.insert((*table).to_owned(), list.into());
        }
    }
    changed.into()
}

/// Whether an action of the file leaves out what a new one needs.
fn misses_a_key(config: Option<&Values>) -> bool {
    let actions = config.and_then(|config| config.get("actions")?.as_array());
    actions.into_iter().flatten().any(|action| {
        action["id"].is_null()
            && ["name", "type", "config"]
                .iter()
                .any(|key| action.get(key).is_none())
    })
}

#[test]
fn leaves_the_same_board_and_the_same_files() {
    for case in recorded("board-database") {
        leaves_the_same(&case);
    }
}

/// The board at the top of a file is found by its id, then by the columns it shares with one, then by its name.
/// A wrong answer writes one board over another for the whole team, so every mix of the three is here.
#[test]
fn finds_the_board_at_the_top_of_a_file() {
    for case in load(CRATE, "newer/board-resolution") {
        let stamps = CountedStamps::default();
        let connection = project_in_memory(&stamps).unwrap();
        connection
            .execute_batch(
                "DELETE FROM swimlanes; UPDATE boards SET id = 'home';
                 INSERT INTO swimlanes (id, board_id, name, position, role, color, created_at) VALUES
                 ('todo', 'home', 'To Do', 0, 'todo', '#111111', 't'), ('a', 'home', 'A', 1, NULL, '#111111', 't'),
                 ('done', 'home', 'Done', 2, 'done', '#111111', 't')",
            )
            .unwrap();
        if case.argument::<bool>(0) {
            connection
                .execute_batch(
                    "UPDATE boards SET name = 'Default';
                     INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('bugs', 'Bugfix', 1, 0, 't');
                     INSERT INTO swimlanes (id, board_id, name, position, role, color, created_at) VALUES
                     ('b-todo', 'bugs', 'To Do', 0, 'todo', '#111111', 't'), ('b', 'bugs', 'B', 1, NULL, '#111111', 't'),
                     ('b-done', 'bugs', 'Done', 2, 'done', '#111111', 't')",
                )
                .unwrap();
        }
        let log = quiet_log();
        let levels = board_priority_levels(None, "p");
        let context = ApplyContext {
            connection: &connection,
            stamps: &stamps,
            log: &log,
            unique_name: &unique_name,
            priority_levels: &levels,
            translate: Text::english,
        };
        let applied = apply_board_config(
            &context,
            case.argument(1),
            None,
            &ColumnFieldResets::default(),
        )
        .unwrap();
        let all = |sql: &str| {
            let mut statement = connection.prepare(sql).unwrap();
            let width = statement.column_count();
            let rows = statement.query_map([], |row| {
                (0..width)
                    .map(|index| row.get_ref(index).map(cell))
                    .collect()
            });
            let rows: Vec<Vec<Value>> = rows.unwrap().map(Result::unwrap).collect();
            json!(rows)
        };
        case.assert_returns(&(
            applied.is_applied,
            applied.warnings,
            all("SELECT id, name, position, is_home FROM boards ORDER BY position, id"),
            all("SELECT id, board_id, name, is_ghost FROM swimlanes ORDER BY rowid"),
        ));
    }
}

/// A copy into another project: the values of each column, what the project cannot read, and the first of two equal names.
#[test]
fn fills_a_new_board_with_the_columns_of_another() {
    for case in load(CRATE, "newer/board-import") {
        let stamps = CountedStamps::default();
        let connection = project_in_memory(&stamps).unwrap();
        connection
            .execute_batch("INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('copy', 'Copy', 1, 0, 't')")
            .unwrap();
        let before = tables(&connection, true);
        let log = quiet_log();
        let levels: Vec<String> = case.argument(0);
        let levels: Vec<PriorityLevel> = levels.into_iter().map(PriorityLevel).collect();
        let context = ApplyContext {
            connection: &connection,
            stamps: &stamps,
            log: &log,
            unique_name: &unique_name,
            priority_levels: &levels,
            translate: Text::english,
        };
        let columns: Vec<Values> = case.argument(1);
        let notes = import_board_columns(&context, "copy", &columns).unwrap();
        case.assert_returns(&(notes, changes(&before, &tables(&connection, true))));
    }
}

fn quiet_log() -> SoftDatabase {
    let (reports, quitting) = (Reports::default(), Quitting::default());
    SoftDatabase::new(std::sync::Arc::new(reports), std::sync::Arc::new(quitting))
}

fn leaves_the_same(case: &Case) {
    let stamps = CountedStamps::default();
    let open = if case.is_newer() {
        project_in_memory
    } else {
        project_in_memory_of_0_74_0
    };
    let connection = open(&stamps).unwrap();
    let log = quiet_log();
    let mut levels = board_priority_levels(None, "p");
    let mut answers = Vec::new();
    for step in case.argument::<Vec<Vec<Value>>>(0) {
        let texts = || {
            step[1..]
                .iter()
                .map(|value| value.as_str().unwrap().to_owned())
        };
        let values = |index: usize| step.get(index).and_then(Value::as_object);
        match step[0].as_str().unwrap() {
            "sql" => {
                for sql in texts() {
                    connection.execute_batch(&sql).unwrap();
                }
            }
            "levels" => levels = texts().map(PriorityLevel).collect(),
            "split" => {
                let stored =
                    StoredBoards::read(&connection, &stamps, &log, levels.clone()).unwrap();
                let split = split_board_config(&stored, values(1), values(2), "me");
                let mut answer = vec![json!(split.team), json!(split.local_columns)];
                answer.extend(case.is_newer().then(|| json!(split.local_boards)));
                answers.push(answer.into());
            }
            "apply" => {
                let before = tables(&connection, case.is_newer());
                let context = ApplyContext {
                    connection: &connection,
                    stamps: &stamps,
                    log: &log,
                    priority_levels: &levels,
                    translate: Text::english,
                    unique_name: &unique_name,
                };
                let resets: ColumnFieldResets = step
                    .get(2)
                    .map(|resets| serde_json::from_value(resets.clone()).unwrap())
                    .unwrap_or_default();
                let answer = match apply_board_config(
                    &context,
                    values(1).unwrap().clone(),
                    values(3),
                    &resets,
                ) {
                    Ok(applied) => json!([applied.is_applied, applied.warnings]),
                    // The recording's SQLite takes no missing key, where the real one makes it a null.
                    Err(error @ RepositoryError::Sqlite(_)) if !misses_a_key(values(1)) => {
                        json!(["failed", error.to_string()])
                    }
                    Err(_) => json!("failed"),
                };
                answers.push(json!([
                    answer,
                    changes(&before, &tables(&connection, case.is_newer()))
                ]));
            }
            step => panic!("no step {step}"),
        }
    }
    case.assert_returns(&answers);
}

/// Every row of a table as text, in the order of its key.
fn rows_of(connection: &Connection, table: &str) -> Vec<String> {
    let mut statement = connection
        .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
        .unwrap();
    let count = statement.column_count();
    let rows = statement.query_map([], |row| {
        let text = |value: ValueRef<'_>| match value {
            ValueRef::Text(text) => String::from_utf8_lossy(text).into_owned(),
            value => format!("{value:?}"),
        };
        let values = (0..count).map(|index| row.get_ref(index).map(text));
        Ok(values.collect::<Result<Vec<_>, _>>()?.join(" | "))
    });
    rows.unwrap().map(Result::unwrap).collect()
}

/// The team's file of a project with two boards speaks for its home board. The other one has a column with the same
/// name, an empty one, one that left the file and a task, and none of it is touched.
#[test]
fn a_file_of_the_home_board_leaves_the_other_board_alone() {
    let stamps = CountedStamps::default();
    let connection = project_in_memory(&stamps).unwrap();
    let boards = BoardRepository::new(&connection, &stamps);
    boards
        .create("Bugs".to_owned(), Some("bugs".to_owned()))
        .unwrap();
    connection
        .execute_batch(
            "INSERT INTO swimlanes (id, name, role, position, color, created_at, board_id, is_ghost) VALUES
                ('bugs-to-do', 'To Do', 'todo', 0, '#111111', 't', 'bugs', 0),
                ('bugs-planning', 'Planning', NULL, 1, '#222222', 't', 'bugs', 0),
                ('bugs-ghost', 'Gone', NULL, 2, '#333333', 't', 'bugs', 1),
                ('bugs-done', 'Done', 'done', 3, '#444444', 't', 'bugs', 0);
             INSERT INTO column_automations
                (id, swimlane_id, trigger, type, name, position, enabled, config_json, created_at, updated_at) VALUES
                ('bugs-message', 'bugs-planning', 'entry', 'send_message', 'Say hello', 0, 1, '{}', 't', 't');
             INSERT INTO tasks (id, display_id, title, description, swimlane_id, position, created_at, updated_at)
                VALUES ('bug', 1, 'A bug', '', 'bugs-ghost', 0, 't', 't');",
        )
        .unwrap();
    let home = SwimlaneRepository::new(&connection, &stamps)
        .list_home()
        .unwrap();
    let of_bugs = |table: &str| {
        let mut rows = rows_of(&connection, table);
        rows.retain(|row| row.contains("bug"));
        rows
    };
    let tables = ["swimlanes", "column_automations", "tasks", "boards"];
    let before = tables.map(of_bugs);
    assert_eq!(before.each_ref().map(Vec::len), [4, 1, 1, 1]);

    let (reports, quitting) = (Reports::default(), Quitting::default());
    let log = SoftDatabase::new(std::sync::Arc::new(reports), std::sync::Arc::new(quitting));
    let context = ApplyContext {
        connection: &connection,
        stamps: &stamps,
        log: &log,
        priority_levels: &board_priority_levels(None, "p"),
        translate: Text::english,
        unique_name: &unique_name,
    };
    // Planning is renamed, and every other column of the home board but To Do and Done left the file.
    let file = json!({ "version": 6, "columns": [
        { "id": home[0].id, "name": "To Do", "role": "todo" },
        { "id": home[1].id, "name": "Plan", "automations": [] },
        { "id": home[6].id, "name": "Done", "role": "done" },
    ]});
    let Value::Object(file) = file else {
        unreachable!("the file is an object")
    };
    let applied = apply_board_config(&context, file, None, &ColumnFieldResets::default()).unwrap();
    assert!(applied.is_applied);

    assert_eq!(tables.map(of_bugs), before);
    let home = SwimlaneRepository::new(&connection, &stamps)
        .list_home()
        .unwrap();
    let names: Vec<&str> = home.iter().map(|column| column.name.as_str()).collect();
    assert_eq!(names, ["To Do", "Plan", "Done"]);
}
