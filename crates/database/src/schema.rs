//! The tables, indexes and triggers of 0.74.0, and whether a file holds them.
//!
//! `schema/global.sql` and `schema/project.sql` are what `src/main/db/migrations/` leaves in an empty
//! database, word for word. A database that was updated to 0.74.0 has the same columns in another
//! order, so a file is compared by what its tables hold, not by its text.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use rusqlite::{Connection, params};

/// Which of the two databases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatabaseKind {
    /// `index.db`: the projects, the hosts and the accounts.
    Global,
    /// `projects/<id>.db`: one project's board, sessions and usage.
    Project,
}

/// One database as 0.74.0 leaves it.
pub(crate) struct Schema {
    script: &'static str,
    /// Indexes the original makes together with their table and never again. A file without one was
    /// not made by 0.74.0.
    made_once: &'static [&'static str],
    /// Dropped on each open, because an older version that opened the file since brings them back.
    obsolete: &'static str,
    /// The keys in `schema_meta` that say a change to the rows was made. Without one, the tables
    /// look right and hold rows 0.74.0 would read wrongly.
    pub(crate) changes_made: &'static [&'static str],
    parsed: OnceLock<Vec<Statement>>,
}

static GLOBAL: Schema = Schema {
    script: include_str!("schema/global.sql"),
    made_once: &[],
    obsolete: "",
    changes_made: &[],
    parsed: OnceLock::new(),
};

static PROJECT: Schema = Schema {
    script: include_str!("schema/project.sql"),
    made_once: &[
        "idx_task_attachments_task_id",
        "idx_backlog_position",
        "idx_backlog_external",
        "idx_backlog_attachments_task_id",
        "idx_tasks_display_id",
    ],
    obsolete: "
        DROP TRIGGER IF EXISTS trg_sessions_delete_transcript;
        DROP INDEX IF EXISTS idx_memory_chunks_doc;
        DROP TRIGGER IF EXISTS trg_memory_chunks_ai;
        DROP TRIGGER IF EXISTS trg_memory_chunks_ad;
        DROP TRIGGER IF EXISTS trg_memory_chunks_au;
        DROP TRIGGER IF EXISTS trg_sessions_delete_memory;
        DROP INDEX IF EXISTS idx_command_terminal_history_ended;
    ",
    // In the order the original writes them.
    changes_made: &[
        "automations_migrated_at",
        "artifacts_folded_at",
        "workflow_task_holds_released_at",
        "text_match_not_stripped_at",
        "task_filters_two_lists_at",
    ],
    parsed: OnceLock::new(),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ObjectKind {
    Table,
    Index,
    Trigger,
}

impl ObjectKind {
    fn word(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::Index => "index",
            Self::Trigger => "trigger",
        }
    }
}

/// One `CREATE` statement of a script.
#[derive(Debug)]
pub(crate) struct Statement {
    kind: ObjectKind,
    name: &'static str,
    sql: &'static str,
}

/// A table, index or trigger in a file.
struct Stored {
    kind: String,
    name: String,
    sql: String,
}

/// How a file compares with the schema.
pub(crate) enum Contents {
    /// No table yet.
    Empty,
    /// The tables of 0.74.0, without these indexes and triggers. 0.74.0 makes them again on each open.
    Current(Vec<&'static Statement>),
    /// Something else.
    Other(Vec<String>),
}

impl DatabaseKind {
    pub(crate) fn schema(self) -> &'static Schema {
        match self {
            Self::Global => &GLOBAL,
            Self::Project => &PROJECT,
        }
    }
}

impl Schema {
    fn statements(&'static self) -> &'static [Statement] {
        self.parsed
            .get_or_init(|| self.script.split(";\n\n").filter_map(Statement::parse).collect())
    }

    pub(crate) fn create(&'static self, connection: &Connection) -> rusqlite::Result<()> {
        connection.execute_batch(self.script)
    }

    /// Compare a file with the schema. This reads and never writes.
    pub(crate) fn compare(&'static self, connection: &Connection) -> rusqlite::Result<Contents> {
        let stored = stored_objects(connection)?;
        if stored.is_empty() {
            return Ok(Contents::Empty);
        }
        let mut differences = Vec::new();
        let mut missing = Vec::new();
        let mut updated_tables = Vec::new();
        for statement in self.statements() {
            let kind = statement.kind.word();
            let found = stored
                .iter()
                .find(|object| object.kind == kind && object.name == statement.name);
            match found {
                Some(object) if squash(&object.sql) == squash(statement.sql) => {}
                Some(_) if statement.is_plain_table() => updated_tables.push(statement.name),
                Some(_) => differences.push(format!("the {kind} {} is another one", statement.name)),
                None if statement.kind == ObjectKind::Table => {
                    differences.push(format!("there is no table {}", statement.name));
                }
                None if self.made_once.contains(&statement.name) => {
                    // One of these has had two names. A board from before the change keeps the old one.
                    let renamed = stored.iter().any(|object| {
                        object.kind == kind && index_target(&object.sql) == index_target(statement.sql)
                    });
                    if !renamed {
                        differences.push(format!("there is no index {}", statement.name));
                    }
                }
                None => missing.push(statement),
            }
        }
        if !updated_tables.is_empty() {
            let fresh = Connection::open_in_memory()?;
            self.create(&fresh)?;
            for table in updated_tables {
                let expected = Table::read(&fresh, table)?;
                expected.compare(&Table::read(connection, table)?, table, &mut differences);
            }
        }
        if differences.is_empty() {
            differences.extend(self.changes_not_made(connection)?);
        }
        Ok(if differences.is_empty() {
            Contents::Current(missing)
        } else {
            Contents::Other(differences)
        })
    }

    fn changes_not_made(&self, connection: &Connection) -> rusqlite::Result<Vec<String>> {
        let mut not_made = Vec::new();
        for key in self.changes_made {
            let made: bool = connection.query_row(
                "SELECT EXISTS (SELECT 1 FROM schema_meta WHERE key = ?1)",
                [key],
                |row| row.get(0),
            )?;
            if !made {
                not_made.push(format!("its rows were never changed for {key}"));
            }
        }
        Ok(not_made)
    }

    /// Drop what older versions made, and make the indexes and triggers a file is missing.
    pub(crate) fn restore(
        &self,
        connection: &Connection,
        missing: &[&'static Statement],
    ) -> rusqlite::Result<()> {
        connection.execute_batch(self.obsolete)?;
        for statement in missing {
            connection.execute_batch(statement.sql)?;
        }
        Ok(())
    }
}

impl Statement {
    fn parse(text: &'static str) -> Option<Self> {
        let sql = text.trim().trim_end_matches(';');
        let mut words = sql.split_whitespace().skip(1);
        let kind = loop {
            match words.next()? {
                "TABLE" => break ObjectKind::Table,
                "INDEX" => break ObjectKind::Index,
                "TRIGGER" => break ObjectKind::Trigger,
                _ => {}
            }
        };
        Some(Self {
            kind,
            name: words.next()?.trim_matches('"'),
            sql,
        })
    }

    /// A table whose columns can be in another order. The search index is a virtual table, which has
    /// only ever been made in one form.
    fn is_plain_table(&self) -> bool {
        self.kind == ObjectKind::Table && !self.sql.starts_with("CREATE VIRTUAL")
    }
}

fn stored_objects(connection: &Connection) -> rusqlite::Result<Vec<Stored>> {
    connection
        .prepare("SELECT type, name, sql FROM sqlite_schema WHERE sql IS NOT NULL")?
        .query_map([], |row| {
            Ok(Stored {
                kind: row.get(0)?,
                name: row.get(1)?,
                sql: row.get(2)?,
            })
        })?
        .collect()
}

/// The statement without spaces and quotes. A renamed table or column leaves quotes behind.
fn squash(sql: &str) -> String {
    sql.chars()
        .filter(|character| !character.is_whitespace() && *character != '"')
        .collect()
}

/// What an index covers, without its name: `UNIQUE` or not, the table, the columns and the condition.
fn index_target(sql: &str) -> (bool, Option<String>) {
    let target = sql.split_once(" ON ").map(|(_, target)| squash(target));
    (sql.starts_with("CREATE UNIQUE"), target)
}

/// What a table holds, whatever the order of its columns.
struct Table {
    columns: BTreeMap<String, String>,
    foreign_keys: Vec<String>,
    unique: Vec<String>,
    /// How often the statement has each word that no pragma reports.
    words: Vec<usize>,
}

impl Table {
    fn read(connection: &Connection, table: &str) -> rusqlite::Result<Self> {
        let mut columns = connection
            .prepare("SELECT name, type, \"notnull\", dflt_value, pk, hidden FROM pragma_table_xinfo(?1)")?;
        let columns = columns
            .query_map([table], |row| {
                let mut description: String = row.get(1)?;
                if row.get(2)? {
                    description.push_str(" NOT NULL");
                }
                // `DEFAULT NULL` and no default are the same.
                match row.get::<_, Option<String>>(3)? {
                    Some(default) if default != "NULL" => {
                        description.push_str(" DEFAULT ");
                        description.push_str(&default);
                    }
                    _ => {}
                }
                match row.get(4)? {
                    0 => {}
                    place => description.push_str(&format!(" KEY {place}")),
                }
                if row.get::<_, i64>(5)? != 0 {
                    description.push_str(" HIDDEN");
                }
                Ok((row.get(0)?, description))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let sql: String = connection.query_row(
            "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = ?1",
            [table],
            |row| row.get(0),
        )?;
        let squashed = squash(&sql).to_uppercase();
        Ok(Self {
            columns,
            foreign_keys: texts(
                connection,
                "SELECT \"from\" || ' to ' || \"table\" || '(' || coalesce(\"to\", '') || ') ' || on_update || ' ' || on_delete
                 FROM pragma_foreign_key_list(?1) ORDER BY 1",
                table,
            )?,
            unique: texts(
                connection,
                "SELECT list.origin || ' ' || (SELECT group_concat(name) FROM pragma_index_info(list.name))
                 FROM pragma_index_list(?1) AS list WHERE list.origin <> 'c' ORDER BY 1",
                table,
            )?,
            words: ["AUTOINCREMENT", "CHECK(", "COLLATE", ")WITHOUTROWID", ")STRICT"]
                .iter()
                .map(|word| squashed.matches(word).count())
                .collect(),
        })
    }

    /// Add what `found` lacks or has otherwise. A column 0.74.0 does not know is no difference: it
    /// reads such a file too, and a later version adds columns this way.
    fn compare(&self, found: &Self, table: &str, differences: &mut Vec<String>) {
        for (name, expected) in &self.columns {
            match found.columns.get(name) {
                Some(column) if column == expected => {}
                Some(column) => {
                    differences.push(format!("the column {table}.{name} is {column}, not {expected}"));
                }
                None => differences.push(format!("there is no column {table}.{name}")),
            }
        }
        if self.foreign_keys != found.foreign_keys {
            differences.push(format!("the table {table} refers to other rows"));
        }
        if self.unique != found.unique || self.words != found.words {
            differences.push(format!("the table {table} has other rules"));
        }
    }
}

fn texts(connection: &Connection, sql: &str, table: &str) -> rusqlite::Result<Vec<String>> {
    connection
        .prepare(sql)?
        .query_map(params![table], |row| row.get(0))?
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_statement_of_a_script_is_read() {
        for (schema, tables, indexes, triggers) in [(&GLOBAL, 7, 3, 0), (&PROJECT, 39, 52, 5)] {
            let count = |kind| {
                schema
                    .statements()
                    .iter()
                    .filter(|statement| statement.kind == kind)
                    .count()
            };
            assert_eq!(
                (
                    count(ObjectKind::Table),
                    count(ObjectKind::Index),
                    count(ObjectKind::Trigger)
                ),
                (tables, indexes, triggers)
            );
            assert_eq!(
                schema.script.matches("CREATE ").count(),
                tables + indexes + triggers
            );
        }
        let last_table = PROJECT
            .statements()
            .iter()
            .find(|statement| statement.name == "session_messages_sent");
        assert!(last_table.is_some_and(Statement::is_plain_table));
    }
}
