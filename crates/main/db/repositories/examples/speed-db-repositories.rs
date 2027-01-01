//! The port's half of `node scripts/port-speed.mjs db-repositories`.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

#[path = "../../database/examples/board/mod.rs"]
mod board;

use board::Data;
use kangentic_database::{SystemStamps, open_project};
use kangentic_db_repositories::{
    AttachmentRepository, LocalAttachmentFiles, SessionRepository, SwimlaneRepository,
    TaskRepository,
};
use kangentic_shared_types::{TaskCreateInput, TaskUpdateInput};
use kangentic_speed_kit::{Counted, Speed};
use serde::Serialize;
use serde_json::{Value, json};

#[global_allocator]
static COUNTED: Counted = Counted;

/// A row as JSON with its keys in order. A missing value and null are one here, as they are in the database.
fn sorted(row: &impl Serialize) -> Value {
    let Value::Object(fields) = serde_json::to_value(row).unwrap() else {
        return Value::Null;
    };
    let mut fields: Vec<_> = fields
        .into_iter()
        .filter(|(_, value)| !value.is_null())
        .collect();
    fields.sort_by(|one, other| one.0.cmp(&other.0));
    Value::Object(fields.into_iter().collect())
}

/// How many rows, and all of the first and the last one.
fn ends<T: Serialize>(rows: &[T]) -> String {
    let [first, last] = [rows.first(), rows.last()].map(|row| sorted(row.unwrap()));
    format!("{} {first} {last}", rows.len())
}

fn main() {
    let speed = Speed::start();
    let data = Data::new();
    data.place_board(&speed);
    let connection = open_project(&data.guard, "board", None, &SystemStamps).unwrap();
    // As `config` opens it.
    connection.set_prepared_statement_cache_capacity(64);
    let stamps = SystemStamps;
    let tasks = TaskRepository::new(&connection, &stamps);
    let swimlanes = SwimlaneRepository::new(&connection, &stamps);
    let sessions = SessionRepository::new(&connection, &stamps);
    let attachments = AttachmentRepository::new(&connection, &stamps, &LocalAttachmentFiles);
    // The first call prepares its statement, and the kit sizes its groups by the first call it sees.
    let _ = (
        swimlanes.list_home().unwrap(),
        attachments.list("task-7").unwrap(),
        tasks.get_by_id("task-1234").unwrap(),
    );

    speed.case(
        "list the 2,000 tasks of a board",
        || tasks.list(None).unwrap(),
        |rows| ends(rows),
    );
    speed.case(
        "list the tasks of one column",
        || tasks.list(Some("lane-3")).unwrap(),
        |rows| ends(rows),
    );
    speed.case(
        "list the 7 columns",
        || swimlanes.list_home().unwrap(),
        |rows| ends(rows),
    );
    speed.case(
        "list all 2,000 sessions",
        || sessions.list_all().unwrap(),
        |rows| ends(rows),
    );
    speed.case(
        "list a task's attachments",
        || attachments.list("task-7").unwrap(),
        |rows| ends(rows),
    );
    speed.case(
        "one task by its id",
        || tasks.get_by_id("task-1234").unwrap(),
        |row| sorted(row).to_string(),
    );

    let description = "What the task is about, in some words. ".repeat(8);
    let create: TaskCreateInput = serde_json::from_value(json!({
        "title": "A new task", "description": description, "swimlane_id": "lane-0", "labels": ["port"], "priority": 2,
    }))
    .unwrap();
    speed.case_from(
        "create a task",
        || create.clone(),
        |input| tasks.create(input).unwrap(),
        |task| format!("{} {} {}", task.title, task.description, json!(task.labels)),
    );
    let update: TaskUpdateInput = serde_json::from_value(json!({
        "id": "task-1234", "title": "Another title", "description": description, "priority": 1,
    }))
    .unwrap();
    speed.case_from(
        "update a task",
        || update.clone(),
        |input| tasks.update(input).unwrap(),
        |task| format!("{} {} {}", task.title, task.description, json!(task.labels)),
    );
}
