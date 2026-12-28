//! `recorded-pty-grid.ts` and `table-exists.ts`.
//!
//! `statement-cache.ts` is `rusqlite`'s own `prepare_cached`, which keeps a statement with its connection.
//! [`Databases`](super::Databases) gives each connection room for them.

use kangentic_db_repositories::TerminalGrid;
use kangentic_shared_types::Number;
use rusqlite::{Connection, OptionalExtension};

/// The terminal size a session's record holds. None unless it has both.
#[must_use]
pub fn recorded_pty_grid(columns: Option<Number>, rows: Option<Number>) -> Option<TerminalGrid> {
    Some(TerminalGrid {
        cols: columns?,
        rows: rows?,
    })
}

/// Whether the database has the table. The search worker opens a project's database without bringing it up to
/// date, so one that the app has not opened yet can lack a new table. The answer can change while a connection
/// is open, so it is asked each time.
///
/// # Errors
/// When `SQLite` cannot say.
pub fn table_exists(connection: &Connection, table: &str) -> rusqlite::Result<bool> {
    connection
        .prepare_cached("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?")?
        .query_row([table], |_| Ok(()))
        .optional()
        .map(|found| found.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_needs_both_sizes() {
        let number = |value: f64| Some(Number::new(value));
        assert!(recorded_pty_grid(number(80.0), None).is_none());
        assert!(recorded_pty_grid(None, number(24.0)).is_none());
        assert_eq!(
            recorded_pty_grid(number(80.0), number(0.0)),
            Some(TerminalGrid {
                cols: Number::new(80.0),
                rows: Number::new(0.0)
            })
        );
    }

    #[test]
    fn a_table_is_there_once_it_is_made() {
        let connection = Connection::open_in_memory().unwrap();
        assert!(!table_exists(&connection, "items").unwrap());
        connection
            .execute_batch("CREATE TABLE items (id); CREATE INDEX of_items ON items (id)")
            .unwrap();
        assert!(table_exists(&connection, "items").unwrap());
        assert!(!table_exists(&connection, "of_items").unwrap());
        assert!(!table_exists(&connection, "ITEMS").unwrap());
    }
}
