//! Shared by the tests: fixed time and ids, a data folder, and everything a database holds.
#![expect(dead_code, reason = "each test file uses a part of this")]

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};

use kangentic_database::{DatabaseKind, Stamps, open_global, open_project};
use kangentic_run_guard::RunGuard;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Map, Value, json};
use tempfile::TempDir;

pub const KINDS: [DatabaseKind; 2] = [DatabaseKind::Global, DatabaseKind::Project];

/// The time the recordings hold, and ids that count from 1 as theirs do.
#[derive(Default)]
pub struct FixedStamps {
    ids: Cell<u32>,
}

impl Stamps for FixedStamps {
    fn now(&self) -> String {
        "2026-12-23T09:08:07.654Z".to_owned()
    }

    fn new_id(&self) -> String {
        self.ids.set(self.ids.get() + 1);
        format!("00000000-0000-4000-8000-{:012}", self.ids.get())
    }
}

/// A data folder of its own, deleted with the value.
pub struct DataFolder {
    folder: TempDir,
    pub guard: RunGuard,
}

impl DataFolder {
    pub fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        fs::create_dir(guard.data_dir().join("projects")).unwrap();
        Self { folder, guard }
    }

    /// The folder as other programs can read it. The guard's own path is in the long form on Windows.
    pub fn path(&self) -> &Path {
        self.folder.path()
    }

    /// Where the database of `kind` is. The project is always `board`.
    pub fn file(&self, kind: DatabaseKind) -> PathBuf {
        match kind {
            DatabaseKind::Global => self.folder.path().join("index.db"),
            DatabaseKind::Project => self.folder.path().join("projects").join("board.db"),
        }
    }

    pub fn open(
        &self,
        kind: DatabaseKind,
        stamps: &dyn Stamps,
    ) -> Result<Connection, kangentic_database::OpenFailure> {
        match kind {
            DatabaseKind::Global => open_global(&self.guard, stamps),
            DatabaseKind::Project => open_project(&self.guard, "board", None, stamps),
        }
    }

    /// Every file in the folder with its bytes.
    pub fn files(&self) -> Vec<(PathBuf, Vec<u8>)> {
        let mut files = Vec::new();
        for folder in [
            self.folder.path().to_path_buf(),
            self.folder.path().join("projects"),
        ] {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_file() {
                    files.push((path.clone(), fs::read(path).unwrap()));
                }
            }
        }
        files.sort();
        files
    }
}

/// Open a file that is there, without the crate under test.
pub fn plain(file: &Path) -> Connection {
    Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap()
}

/// Each table, index and trigger, in the order it was made.
pub fn objects(connection: &Connection) -> Value {
    query(
        connection,
        "SELECT type, name, tbl_name, sql FROM sqlite_schema ORDER BY rowid",
    )
}

pub fn object_names(connection: &Connection) -> Vec<String> {
    strings(
        connection,
        "SELECT type || ' ' || name FROM sqlite_schema ORDER BY rowid",
    )
}

/// The first column of each row.
pub fn strings(connection: &Connection, sql: &str) -> Vec<String> {
    connection
        .prepare(sql)
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Every row of every table, the search index's own tables included.
pub fn rows(connection: &Connection) -> Map<String, Value> {
    strings(
        connection,
        "SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY rowid",
    )
    .into_iter()
    .map(|table| {
        let rows = query(connection, &format!("SELECT * FROM \"{table}\""));
        (table, rows)
    })
    .collect()
}

pub fn filled_rows(connection: &Connection) -> Map<String, Value> {
    rows(connection)
        .into_iter()
        .filter(|(_, rows)| rows.as_array().is_some_and(|rows| !rows.is_empty()))
        .collect()
}

pub fn query(connection: &Connection, sql: &str) -> Value {
    let mut statement = connection.prepare(sql).unwrap();
    let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let rows = statement
        .query_map([], |row| {
            columns
                .iter()
                .enumerate()
                .map(|(index, column)| Ok((column.clone(), as_recorded(row.get_ref(index)?))))
                .collect::<rusqlite::Result<Map<String, Value>>>()
        })
        .unwrap();
    Value::Array(rows.map(|row| Value::Object(row.unwrap())).collect())
}

/// A value as the recorder writes it: JavaScript has no `1.0`, and bytes are a list.
fn as_recorded(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => json!(number),
        #[expect(clippy::cast_possible_truncation, reason = "whole")]
        ValueRef::Real(number) if number.fract() == 0.0 => json!(number as i64),
        ValueRef::Real(number) => json!(number),
        ValueRef::Text(text) => json!(std::str::from_utf8(text).unwrap()),
        ValueRef::Blob(bytes) => json!(bytes),
    }
}
