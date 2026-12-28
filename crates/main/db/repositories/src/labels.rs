//! Changes to a label or a priority level in every row that has it. Tasks and backlog tasks keep both alike, and
//! the original has these methods in each repository.

use indexmap::IndexSet;
use kangentic_database::write_transaction;
use kangentic_shared_types::Number;
use rusqlite::Connection;

use crate::error::{RepositoryError, Result, as_json};
use crate::js::parse_json;
use crate::sql::{all, at, run};

/// The rows that keep labels.
#[derive(Clone, Copy)]
pub(crate) enum Labelled {
    Tasks,
    BacklogTasks,
}

impl Labelled {
    const fn table(self) -> &'static str {
        match self {
            Self::Tasks => "tasks",
            Self::BacklogTasks => "backlog_tasks",
        }
    }
}

/// Answers how many rows had the label. A row that has the new one too keeps one of them.
pub(crate) fn rename_label(
    connection: &Connection,
    rows: Labelled,
    old_name: &str,
    new_name: &str,
    now: &str,
) -> Result<usize> {
    change_labels(connection, rows, now, |mut labels| {
        let label = labels.iter_mut().find(|label| *label == old_name)?;
        new_name.clone_into(label);
        let unique: IndexSet<String> = labels.into_iter().collect();
        Some(unique.into_iter().collect())
    })
}

/// Answers how many rows had the label.
pub(crate) fn delete_label(
    connection: &Connection,
    rows: Labelled,
    name: &str,
    now: &str,
) -> Result<usize> {
    change_labels(connection, rows, now, |mut labels| {
        let count = labels.len();
        labels.retain(|label| label != name);
        (labels.len() < count).then_some(labels)
    })
}

fn change_labels(
    connection: &Connection,
    rows: Labelled,
    now: &str,
    change: impl Fn(Vec<String>) -> Option<Vec<String>>,
) -> Result<usize> {
    let table = rows.table();
    let sql = format!("SELECT id, labels FROM {table}");
    let stored: Vec<(String, String)> =
        all(connection, &sql, [], |row| Ok((at(row, 0)?, at(row, 1)?)))?;
    write_transaction(connection, |connection| {
        let sql = format!("UPDATE {table} SET labels = ?, updated_at = ? WHERE id = ?");
        let mut changed = 0;
        for (id, labels) in stored {
            let labels = parse_json(&labels).ok().and_then(&change);
            if let Some(labels) = labels {
                run(connection, &sql, [&as_json(&labels)?, now, &id])?;
                changed += 1;
            }
        }
        Ok::<_, RepositoryError>(changed)
    })
}

/// Gives each row the level `new_level` has for its own. Answers how many rows changed.
pub(crate) fn remap_priorities(
    connection: &Connection,
    rows: Labelled,
    new_level: impl Fn(Number) -> Option<Number>,
    now: &str,
) -> Result<usize> {
    let table = rows.table();
    let sql = format!("SELECT id, priority FROM {table}");
    let stored: Vec<(String, Number)> =
        all(connection, &sql, [], |row| Ok((at(row, 0)?, at(row, 1)?)))?;
    write_transaction(connection, |connection| {
        let sql = format!("UPDATE {table} SET priority = ?, updated_at = ? WHERE id = ?");
        let mut changed = 0;
        for (id, priority) in stored {
            if let Some(level) = new_level(priority).filter(|level| *level != priority) {
                run(connection, &sql, (level.get(), now, id))?;
                changed += 1;
            }
        }
        Ok::<_, RepositoryError>(changed)
    })
}
