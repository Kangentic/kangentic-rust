//! The port's half of `node scripts/port-speed.mjs database`.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

mod board;

use std::cell::Cell;
use std::fs;

use board::Data;
use kangentic_database::{SystemStamps, global_database_path, open_global, open_project};
use kangentic_speed_kit::{Counted, Speed};
use rusqlite::Connection;

#[global_allocator]
static COUNTED: Counted = Counted;

/// Puts a copy of the global database into the data folder. The first half that runs makes it.
fn place_global(speed: &Speed, data: &Data) {
    let made = speed.folder().join("index.db");
    let here = global_database_path(&data.guard);
    if made.exists() {
        fs::copy(made, here).unwrap();
    } else {
        drop(open_global(&data.guard, &SystemStamps).unwrap());
        fs::copy(here, made).unwrap();
    }
}

/// How many tables, indexes and triggers a database has, and how many rows one of its tables.
fn held(connection: &Connection, table: &str) -> String {
    let sql = format!(
        "SELECT (SELECT count(*) FROM sqlite_master) || ' ' || (SELECT count(*) FROM {table})"
    );
    connection.query_row(&sql, [], |row| row.get(0)).unwrap()
}

fn main() {
    let speed = Speed::start();
    let data = Data::new();
    data.place_board(&speed);
    place_global(&speed, &data);
    let project = |id: &str| open_project(&data.guard, id, None, &SystemStamps).unwrap();
    let global = || open_global(&data.guard, &SystemStamps).unwrap();

    speed.once(
        "open and close the global database, the first in the process",
        || drop(global()),
        |()| held(&global(), "projects"),
    );
    speed.once(
        "open and close a board of 2,000 tasks, the first in the process",
        || drop(project("board")),
        |()| held(&project("board"), "tasks"),
    );
    speed.once(
        "make and close a project database, the first in the process",
        || drop(project("first")),
        |()| held(&project("first"), "swimlanes"),
    );
    speed.case(
        "open and close the global database",
        || drop(global()),
        |()| held(&global(), "projects"),
    );
    speed.case(
        "open and close a board of 2,000 tasks",
        || drop(project("board")),
        |()| held(&project("board"), "tasks"),
    );
    let made = Cell::new(0);
    speed.case_from(
        "make and close a project database",
        || {
            made.set(made.get() + 1);
            format!("new-{}", made.get())
        },
        |id| {
            drop(project(&id));
            id
        },
        |id| held(&project(id), "swimlanes"),
    );
}
