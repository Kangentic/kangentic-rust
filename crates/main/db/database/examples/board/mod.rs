//! The project database that parts of the port read. The first half that runs makes `board.db` of the rows in
//! `board.json`, with its own tables, and every later run of either half copies that file. The original's half is
//! `scripts/port-speed/board.ts`.

use std::fs;
use std::path::{Path, PathBuf};

use kangentic_database::{SystemStamps, open_project, project_database_path};
use kangentic_run_guard::RunGuard;
use kangentic_speed_kit::Speed;
use rusqlite::types::Value as Cell;
use serde_json::{Map, Value};

/// A new data folder below the throwaway home, for this run alone.
pub struct Data {
    folder: PathBuf,
    pub guard: RunGuard,
}

impl Data {
    pub fn new() -> Self {
        let home = std::env::var("PORT_SPEED_HOME").unwrap();
        let folder = Path::new(&home).join(format!("port-{}", std::process::id()));
        fs::create_dir_all(folder.join("projects")).unwrap();
        let guard = RunGuard::new(&folder).unwrap();
        Self { folder, guard }
    }

    /// Puts a copy of the board there, where `open_project` finds it by the id `board`.
    pub fn place_board(&self, speed: &Speed) {
        let made = speed.folder().join("board.db");
        let here = project_database_path(&self.guard, "board").unwrap();
        if made.exists() {
            fs::copy(made, here).unwrap();
            return;
        }
        let rows: Map<String, Value> = serde_json::from_str(&speed.read("board.json")).unwrap();
        let mut connection = open_project(&self.guard, "board", None, &SystemStamps).unwrap();
        let writing = connection.transaction().unwrap();
        writing.execute("DELETE FROM swimlanes", []).unwrap();
        for (table, records) in &rows {
            for record in records.as_array().unwrap() {
                let record = record.as_object().unwrap();
                let columns: Vec<&str> = record.keys().map(String::as_str).collect();
                let sql = format!(
                    "INSERT INTO {table} ({}) VALUES ({})",
                    columns.join(", "),
                    vec!["?"; columns.len()].join(", ")
                );
                let mut insert = writing.prepare_cached(&sql).unwrap();
                insert
                    .execute(rusqlite::params_from_iter(record.values().map(cell)))
                    .unwrap();
            }
        }
        writing.commit().unwrap();
        drop(connection);
        // Opening it again fills the table of past usage, which the app does once.
        drop(open_project(&self.guard, "board", None, &SystemStamps).unwrap());
        fs::copy(here, made).unwrap();
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        // Whatever stays goes with the whole home at the end of the measurement.
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn cell(value: &Value) -> Cell {
    match value {
        Value::Null => Cell::Null,
        Value::Number(number) => number
            .as_i64()
            .map_or_else(|| Cell::Real(number.as_f64().unwrap()), Cell::Integer),
        other => Cell::Text(other.as_str().unwrap().to_owned()),
    }
}
