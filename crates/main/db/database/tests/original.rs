//! The port and the app on one file. The app's side is its own code on its own driver, in a Node
//! process that ends by itself (`original.mjs`). Every file is in a temp folder.

use crate::common;

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use common::{DataFolder, FixedStamps, KINDS, objects, plain, rows};
use kangentic_database::{DatabaseKind, write_transaction};
use rusqlite::Connection;
use rusqlite::types::Value as SqlValue;
use serde_json::{Map, Value, json};

/// The app's process. It is waited for even when a test fails, so that it does not hold a file of the
/// temp folder when that is deleted.
struct App {
    process: Child,
    output: BufReader<ChildStdout>,
}

impl App {
    fn line(&mut self) -> String {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        line
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // With its input closed it stops waiting for a line, and ends by itself.
        drop(self.process.stdin.take());
        let _ = self.process.wait();
    }
}

fn start_app(data: &DataFolder, kind: DatabaseKind, action: &str) -> App {
    let crate_folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut process = Command::new("node")
        .arg(crate_folder.join("tests").join("original.mjs"))
        .arg(data.path())
        .arg(if kind == DatabaseKind::Global {
            "global"
        } else {
            "project"
        })
        .arg(data.file(kind))
        .arg(action)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let output = BufReader::new(process.stdout.take().unwrap());
    App { process, output }
}

/// Open the file as the app does, and return what it reports of its connection.
fn open_in_app(data: &DataFolder, kind: DatabaseKind) -> Value {
    let mut app = start_app(data, kind, "open");
    let line = app.line();
    assert!(app.process.wait().unwrap().success());
    serde_json::from_str(&line).unwrap()
}

fn pragma(connection: &Connection, name: &str) -> Value {
    let value: SqlValue = connection
        .query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))
        .unwrap();
    match value {
        SqlValue::Integer(number) => json!(number),
        SqlValue::Text(text) => json!(text),
        other => panic!("{name}: {other:?}"),
    }
}

// runs-here: it starts Node on original.mjs and a temp file, and Node starts esbuild to bundle. Both
// end by themselves. No agent is started and no process is ended.
#[test]
fn a_connection_has_the_settings_of_the_app() {
    for kind in KINDS {
        let data = DataFolder::new();
        let in_app = open_in_app(&data, kind);
        let connection = data.open(kind, &FixedStamps::default()).unwrap();
        let settings: Map<String, Value> = in_app["pragmas"]
            .as_object()
            .unwrap()
            .keys()
            .map(|name| (name.clone(), pragma(&connection, name)))
            .collect();
        assert_eq!(Value::Object(settings), in_app["pragmas"]);
        assert_eq!(in_app["pragmas"]["synchronous"], 1);
        let double_quoted_text = connection.prepare("SELECT \"no such column\"").is_ok();
        assert_eq!(json!(double_quoted_text), in_app["doubleQuotedText"]);
    }
}

// runs-here: it starts Node on original.mjs and a temp file, and Node starts esbuild to bundle. Both
// end by themselves. No agent is started and no process is ended.
#[test]
fn a_file_the_app_made_opens_here_and_stays_as_it_is() {
    for kind in KINDS {
        let data = DataFolder::new();
        open_in_app(&data, kind);
        let file = data.file(kind);
        let left_by_app = (objects(&plain(&file)), rows(&plain(&file)));
        let connection = data.open(kind, &FixedStamps::default()).unwrap();
        let opened = (objects(&connection), rows(&connection));
        if kind == DatabaseKind::Project {
            assert_only_boards_were_added(&left_by_app, &opened);
            // 0.74.0 opens it again, with its boards, and changes nothing. So does the port after it.
            open_in_app(&data, kind);
            assert_eq!((objects(&connection), rows(&connection)), opened);
            drop(connection);
            let again = data.open(kind, &FixedStamps::default()).unwrap();
            assert_eq!((objects(&again), rows(&again)), opened);
        } else {
            assert_eq!(opened, left_by_app);
            let made_here = DataFolder::new();
            let connection = made_here.open(kind, &FixedStamps::default()).unwrap();
            assert_eq!(objects(&connection), left_by_app.0);
        }
    }
}

type Held = (Value, Map<String, Value>);

/// All that the app left is there, and what came after 0.74.0 beside it.
fn assert_only_boards_were_added(before: &Held, after: &Held) {
    let objects = |held: &Held| held.0.as_array().unwrap().clone();
    let (old, new) = (objects(before), objects(after));
    let changed: Vec<&Value> = old
        .iter()
        .filter(|object| !new.contains(object))
        .map(|object| &object["name"])
        .collect();
    assert_eq!(changed, ["swimlanes"]);
    let added: Vec<&Value> = new[old.len()..]
        .iter()
        .map(|object| &object["name"])
        .collect();
    assert_eq!(
        added,
        [
            "boards",
            "sqlite_autoindex_boards_1",
            "idx_boards_home",
            "idx_tasks_archived_by_column"
        ]
    );
    let mut rows = after.1.clone();
    let boards = rows.remove("boards").unwrap();
    assert_eq!(boards.as_array().unwrap().len(), 1);
    for lane in rows["swimlanes"].as_array_mut().unwrap() {
        let board = lane.as_object_mut().unwrap().remove("board_id");
        assert_eq!(board.as_ref(), Some(&boards[0]["id"]));
    }
    assert_eq!(rows, before.1);
}

// runs-here: it starts Node on original.mjs and a temp file, and Node starts esbuild to bundle. Both
// end by themselves. No agent is started and no process is ended.
#[test]
fn a_file_made_here_opens_in_the_app_and_stays_as_it_is() {
    for kind in KINDS {
        let data = DataFolder::new();
        let connection = data.open(kind, &FixedStamps::default()).unwrap();
        let made = (objects(&connection), rows(&connection));
        open_in_app(&data, kind);
        assert_eq!((objects(&connection), rows(&connection)), made);
        drop(connection);
        assert_eq!(
            (
                objects(&plain(&data.file(kind))),
                rows(&plain(&data.file(kind)))
            ),
            made
        );
    }
}

/// Each side reads a counter, adds one and adds a row, in one transaction. A write that was lost, or
/// that read a value the other side replaced, shows in the counter.
// runs-here: it starts Node on original.mjs and a temp file, and Node starts esbuild to bundle. Both
// end by themselves. No agent is started and no process is ended.
#[test]
fn both_write_one_file_at_the_same_time_and_nothing_is_lost() {
    let data = DataFolder::new();
    let connection = data
        .open(DatabaseKind::Project, &FixedStamps::default())
        .unwrap();
    let mut app = start_app(&data, DatabaseKind::Project, "write");
    assert_eq!(app.line().trim(), "ready");

    let from_app = |connection: &Connection| -> i64 {
        connection
            .query_row(
                "SELECT COUNT(*) FROM backlog_tasks WHERE title = 'app'",
                [],
                |row| row.get(0),
            )
            .unwrap()
    };
    let mut written = 0_i64;
    let mut write = || {
        write_transaction(&connection, |connection| -> rusqlite::Result<()> {
            let value: String = connection.query_row(
                "SELECT value FROM project_meta WHERE key = 'display_id_high_water'",
                [],
                |row| row.get(0),
            )?;
            let position: i64 = value.parse().unwrap();
            connection.execute(
                "UPDATE project_meta SET value = ?1 WHERE key = 'display_id_high_water'",
                [(position + 1).to_string()],
            )?;
            connection.execute(
                "INSERT INTO backlog_tasks (id, title, position, created_at, updated_at) VALUES (?1, 'port', ?2, 't', 't')",
                rusqlite::params![format!("port-{written}"), position],
            )?;
            Ok(())
        })
        .unwrap();
        written += 1;
        written
    };
    // One side can write all its rows while the other waits for the lock. So this has a row before the first of the app,
    // and 50 after it, which the app goes on for.
    write();
    let mut go = app.process.stdin.take().unwrap();
    go.write_all(b"go\n").unwrap();
    let started = Instant::now();
    while write() < 300 || from_app(&connection) < 50 {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the app wrote nothing"
        );
    }
    for _ in 0..50 {
        write();
    }
    let line = app.line();
    assert!(app.process.wait().unwrap().success());
    let written_by_app: i64 = line.trim().parse().unwrap();

    let total = written + written_by_app;
    let (count, positions, counter): (i64, i64, String) = connection
        .query_row(
            "SELECT COUNT(*), COUNT(DISTINCT position),
                    (SELECT value FROM project_meta WHERE key = 'display_id_high_water')
               FROM backlog_tasks",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (count, positions, counter),
        (total, total, total.to_string())
    );
    assert_eq!(from_app(&connection), written_by_app);
    assert_eq!(pragma(&connection, "integrity_check"), "ok");

    // They took turns: each side has rows before and after some of the other's.
    let turns: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM backlog_tasks AS one JOIN backlog_tasks AS next
                ON next.position = one.position + 1 AND next.title <> one.title",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(turns >= 2, "{turns} turns in {total} writes");
}
