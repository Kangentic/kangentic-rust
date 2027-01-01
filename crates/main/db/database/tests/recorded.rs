//! What the crate leaves in a database, against what the original left there (`fixtures/record.ts` and
//! `fixtures/newer/record.ts`).

use crate::common;

use common::{DataFolder, FixedStamps, filled_rows, object_names, objects, rows, strings};
use kangentic_database::{DEFAULT_SWIMLANES, DatabaseKind, global_in_memory, project_in_memory};
use kangentic_port_fixtures::load;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Map, Value, json};

const CRATE: &str = env!("CARGO_MANIFEST_DIR");

#[test]
fn a_new_database_holds_every_table_and_row_the_original_makes() {
    for (kind, fixture) in [
        (DatabaseKind::Global, "create-global"),
        (DatabaseKind::Project, "newer/create-project"),
    ] {
        for case in load(CRATE, fixture) {
            let data = DataFolder::new();
            let connection = data.open(kind, &FixedStamps::default()).unwrap();
            let left = json!({ "objects": objects(&connection), "rows": rows(&connection) });
            case.assert_returns(&left);

            let in_memory = match kind {
                DatabaseKind::Global => global_in_memory(&FixedStamps::default()),
                DatabaseKind::Project => project_in_memory(&FixedStamps::default()),
            }
            .unwrap();
            case.assert_returns(
                &json!({ "objects": objects(&in_memory), "rows": rows(&in_memory) }),
            );
        }
    }
}

#[test]
fn opening_again_makes_the_repairs_the_original_makes() {
    for (kind, fixture) in [
        (DatabaseKind::Global, "open-global-again"),
        (DatabaseKind::Project, "newer/open-project-again"),
    ] {
        for case in load(CRATE, fixture) {
            let data = DataFolder::new();
            let stamps = FixedStamps::default();
            let connection = data.open(kind, &stamps).unwrap();
            for change in case.argument::<Vec<String>>(0) {
                connection.execute_batch(&change).unwrap();
            }
            drop(connection);
            let connection = data.open(kind, &stamps).unwrap();
            let mut names = object_names(&connection);
            names.sort();
            case.assert_returns(&json!({ "objects": names, "rows": filled_rows(&connection) }));
        }
    }
}

#[derive(Deserialize)]
struct Left {
    objects: Vec<StoredObject>,
    rows: Map<String, Value>,
}

#[derive(Deserialize)]
struct StoredObject {
    name: String,
    sql: Option<String>,
}

/// A file 0.74.0 left gets the boards, as the original gives them to it, and nothing else in it changes.
/// One is new. The other was made in March 2026 and updated to 0.74.0: it has its columns in another
/// order, and one index under its old name.
#[test]
fn a_file_of_an_older_version_gets_what_came_later() {
    for case in load(CRATE, "newer/open-file-of-older-version") {
        let name: String = case.argument(0);
        let text = std::fs::read_to_string(format!("{CRATE}/fixtures/{name}.json")).unwrap();
        let recording: Value = serde_json::from_str(&text).unwrap();
        let left: Left = serde_json::from_value(recording["cases"][0]["output"].clone()).unwrap();
        let has = |index: &str| left.objects.iter().any(|object| object.name == index);
        assert!(!has("boards"));
        assert_eq!(
            has("idx_backlog_attachments_item_id"),
            name == "upgrade-project"
        );

        let data = DataFolder::new();
        let file = data.file(DatabaseKind::Project);
        let connection = Connection::open(&file).unwrap();
        rebuild(&connection, &left);
        drop(connection);

        let connection = data
            .open(DatabaseKind::Project, &FixedStamps::default())
            .unwrap();
        case.assert_returns(
            &json!({ "objects": objects(&connection), "rows": filled_rows(&connection) }),
        );
        drop(connection);

        let bytes = std::fs::read(&file).unwrap();
        drop(
            data.open(DatabaseKind::Project, &FixedStamps::default())
                .unwrap(),
        );
        assert!(
            bytes == std::fs::read(&file).unwrap(),
            "{name} changed again"
        );
    }
}

/// Make the recorded database again: its statements in order, then its rows.
fn rebuild(connection: &Connection, left: &Left) {
    let made_by_sqlite =
        |name: &str| name.starts_with("sqlite_") || name.starts_with("memory_chunks_fts");
    connection
        .execute_batch("PRAGMA foreign_keys = OFF")
        .unwrap();
    for object in &left.objects {
        if let Some(sql) = &object.sql
            && (!made_by_sqlite(&object.name) || object.name == "memory_chunks_fts")
        {
            connection.execute_batch(sql).unwrap();
        }
    }
    for (table, rows) in left.rows.iter().filter(|(table, _)| !made_by_sqlite(table)) {
        for row in rows.as_array().unwrap() {
            let row = row.as_object().unwrap();
            let columns: Vec<String> = row.keys().map(|column| format!("\"{column}\"")).collect();
            let values: Vec<String> = row
                .values()
                .map(|value| match value {
                    Value::Null => "NULL".to_owned(),
                    Value::String(text) => format!("'{}'", text.replace('\'', "''")),
                    number => number.to_string(),
                })
                .collect();
            let insert = format!(
                "INSERT INTO \"{table}\" ({}) VALUES ({})",
                columns.join(", "),
                values.join(", ")
            );
            connection.execute_batch(&insert).unwrap();
        }
    }
}

#[test]
fn the_seven_columns_are_the_ones_a_new_board_gets() {
    let connection = project_in_memory(&FixedStamps::default()).unwrap();
    let names = strings(&connection, "SELECT name FROM swimlanes ORDER BY position");
    assert_eq!(names, DEFAULT_SWIMLANES.map(|lane| lane.name));
}
