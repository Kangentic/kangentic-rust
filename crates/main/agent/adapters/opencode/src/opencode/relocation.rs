//! `project-relocation.ts`: a project's folder moved, so OpenCode's own paths into it move too.

use std::collections::HashSet;

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::paths::{replace_path_prefix, to_forward_slash};
use kangentic_database::write_transaction;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, Row};

use super::history::columns_of;
use crate::store::StoreAccess;

const PATH_COLUMNS: [(&str, &str); 7] = [
    ("session", "directory"),
    ("session", "path"),
    ("session_v2", "directory"),
    ("session_v2", "path"),
    ("project", "worktree"),
    ("project_directory", "directory"),
    ("worktree", "directory"),
];

/// `migrateOpenCodeProjectData(oldProjectPath, newProjectPath, dbPath)`. It blocks, and a failure is logged.
pub fn migrate_open_code_project_data(
    access: &StoreAccess,
    platform: Platform,
    old_project_path: &str,
    new_project_path: &str,
    db_path: &str,
) {
    if !access.files.exists(db_path) {
        return;
    }
    let old_path = platform.resolve(&[old_project_path]);
    let new_path = platform.resolve(&[new_project_path]);
    let moved = |path: &str| {
        let joined = replace_path_prefix(path, &old_path, &new_path, platform)?;
        // OpenCode 2 writes forward slashes on Windows, and each path keeps its own kind.
        let moved = if path.contains('\\') {
            joined
        } else {
            to_forward_slash(&joined)
        };
        (!moved.is_empty() && moved != path).then_some(moved)
    };
    let database = access.databases.open_writable(db_path);
    let rewritten = database.and_then(|database| rewrite_paths(&database, &moved));
    if let Err(error) = rewritten {
        tracing::warn!("[OPENCODE_RELOCATE] Failed to rewrite session directories: {error}");
    }
}

/// A path as JavaScript gets it, with U+FFFD for what is no UTF-8. Anything but a text fails, and then no path moves,
/// as in the original.
fn path_of(row: &Row<'_>) -> rusqlite::Result<String> {
    match row.get_ref(1)? {
        ValueRef::Text(bytes) => Ok(String::from_utf8_lossy(bytes).into_owned()),
        _ => row.get(1),
    }
}

fn rewrite_paths(
    database: &Connection,
    moved: &dyn Fn(&str) -> Option<String>,
) -> rusqlite::Result<()> {
    let mut tables = database.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let tables: HashSet<String> = tables
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut applicable = Vec::new();
    for (table, column) in PATH_COLUMNS {
        if !tables.contains(table) {
            continue;
        }
        if columns_of(database, table)?.contains(column) {
            applicable.push((table, column));
        }
    }
    write_transaction(database, |database| {
        for (table, column) in applicable {
            let mut rows = database.prepare(&format!(
                "SELECT rowid AS rowid, \"{column}\" AS value FROM \"{table}\" WHERE \"{column}\" IS NOT NULL"
            ))?;
            let rows = rows.query_map([], |row| Ok((row.get(0)?, path_of(row)?)))?;
            let rows: Vec<(i64, String)> = rows.collect::<rusqlite::Result<_>>()?;
            let mut update = database.prepare(&format!(
                "UPDATE \"{table}\" SET \"{column}\" = ? WHERE rowid = ?"
            ))?;
            for (row_id, path) in rows {
                if let Some(moved) = moved(&path) {
                    // The new path can be taken by a row that must be the only one with it. After that and after any
                    // other error the old row stays, and the rows after it still move.
                    let _ = update.execute((moved, row_id));
                }
            }
        }
        Ok(())
    })
}
