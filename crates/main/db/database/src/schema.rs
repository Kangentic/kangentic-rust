//! The tables, indexes and triggers of 0.77.0, and whether a file holds them.
//!
//! `schema/global.sql` and `schema/project.sql` are what the Electron app leaves in an empty database,
//! word for word. A database that was updated has the same columns in another order, so a file is
//! compared by what its tables hold, not by its text. A file of 0.74.0 lacks what came later
//! ([`Schema::added_tables`] and [`Schema::added_columns`]), and gets it when it is opened.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use rusqlite::Connection;

/// Which of the two databases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatabaseKind {
    /// `index.db`: the projects, the hosts and the accounts.
    Global,
    /// `projects/<id>.db`: one project's board, sessions and usage.
    Project,
}

/// A column that a version after 0.74.0 added to a table.
#[derive(Debug)]
pub(crate) struct AddedColumn {
    table: &'static str,
    name: &'static str,
    /// The `ALTER TABLE` of the version that added it, so that the file holds the same text.
    sql: &'static str,
}

/// One database as 0.77.0 leaves it.
pub(crate) struct Schema {
    script: &'static str,
    /// Tables that came after 0.74.0. A file without one gets it.
    added_tables: &'static [&'static str],
    /// Columns that came after 0.74.0. Each may be empty, so 0.74.0 still adds rows to such a file.
    added_columns: &'static [AddedColumn],
    /// Indexes the original makes together with their table and never again. A file without one was
    /// not made by 0.74.0.
    made_once: &'static [&'static str],
    /// Dropped on each open, because an older version of the app makes them again when it opens the file.
    obsolete: &'static str,
    /// The keys in `schema_meta` that say a change to the rows was made. Without one, the tables
    /// look right and hold rows 0.74.0 would read wrongly.
    pub(crate) changes_made: &'static [&'static str],
    parsed: OnceLock<Vec<Statement>>,
    /// What each table of the script holds. It is read once, and only when a file has a table whose
    /// statement is written another way, as every updated board has.
    expected: OnceLock<BTreeMap<&'static str, Table>>,
}

static GLOBAL: Schema = Schema {
    script: include_str!("schema/global.sql"),
    added_tables: &[],
    added_columns: &[],
    made_once: &[],
    obsolete: "",
    changes_made: &[],
    parsed: OnceLock::new(),
    expected: OnceLock::new(),
};

static PROJECT: Schema = Schema {
    script: include_str!("schema/project.sql"),
    added_tables: &["boards"],
    added_columns: &[AddedColumn {
        table: "swimlanes",
        name: "board_id",
        sql: "ALTER TABLE swimlanes ADD COLUMN board_id TEXT DEFAULT NULL",
    }],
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
    expected: OnceLock::new(),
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

/// What a file of 0.74.0 or later lacks, and gets when it is opened.
#[derive(Default)]
pub(crate) struct Missing {
    columns: Vec<&'static AddedColumn>,
    /// Indexes and triggers, which the original makes again on each open, and the tables that came later.
    statements: Vec<&'static Statement>,
}

impl Missing {
    pub(crate) fn is_empty(&self) -> bool {
        self.columns.is_empty() && self.statements.is_empty()
    }
}

/// How a file compares with the schema.
pub(crate) enum Contents {
    /// No table yet.
    Empty,
    /// The tables of 0.74.0 or later, without these parts.
    Current(Missing),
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
        self.parsed.get_or_init(|| {
            self.script
                .split(";\n\n")
                .filter_map(Statement::parse)
                .collect()
        })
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
        let mut missing = Missing::default();
        let mut updated_tables = Vec::new();
        for statement in self.statements() {
            let kind = statement.kind.word();
            let found = stored
                .iter()
                .find(|object| object.kind == kind && object.name == statement.name);
            match found {
                Some(object) if squash(&object.sql) == squash(statement.sql) => {}
                Some(_) if statement.is_plain_table() => updated_tables.push(statement.name),
                Some(_) => {
                    differences.push(format!("the {kind} {} is another one", statement.name))
                }
                None if self.added_tables.contains(&statement.name) => {
                    missing.statements.push(statement);
                }
                None if statement.kind == ObjectKind::Table => {
                    differences.push(format!("there is no table {}", statement.name));
                }
                None if self.made_once.contains(&statement.name) => {
                    // One of these has had two names. A board from before the change keeps the old one.
                    let renamed = stored.iter().any(|object| {
                        object.kind == kind
                            && index_target(&object.sql) == index_target(statement.sql)
                    });
                    if !renamed {
                        differences.push(format!("there is no index {}", statement.name));
                    }
                }
                None => missing.statements.push(statement),
            }
        }
        if !updated_tables.is_empty() {
            let tables = self.expected_tables()?;
            for table in updated_tables {
                if let Some(expected) = tables.get(table) {
                    let found = Table::read(connection, table)?;
                    let added: Vec<&AddedColumn> = self
                        .added_columns
                        .iter()
                        .filter(|column| {
                            column.table == table && !found.columns.contains_key(column.name)
                        })
                        .collect();
                    expected.compare(&found, table, &added, &mut differences);
                    missing.columns.extend(added);
                }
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

    fn expected_tables(&'static self) -> rusqlite::Result<&'static BTreeMap<&'static str, Table>> {
        if let Some(tables) = self.expected.get() {
            return Ok(tables);
        }
        let fresh = Connection::open_in_memory()?;
        self.create(&fresh)?;
        let tables = self
            .statements()
            .iter()
            .filter(|statement| statement.is_plain_table())
            .map(|statement| Ok((statement.name, Table::read(&fresh, statement.name)?)))
            .collect::<rusqlite::Result<_>>()?;
        Ok(self.expected.get_or_init(|| tables))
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

    /// Drop what older versions made, and make what a file is missing. The columns come first, because an
    /// index can be on one.
    pub(crate) fn restore(
        &self,
        connection: &Connection,
        missing: &Missing,
    ) -> rusqlite::Result<()> {
        connection.execute_batch(self.obsolete)?;
        for column in &missing.columns {
            connection.execute_batch(column.sql)?;
        }
        for statement in &missing.statements {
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

struct Column {
    /// The type, then every rule a pragma reports.
    description: String,
    /// Whether a row can be added without a value for it.
    may_be_left_out: bool,
}

/// What a table holds, whatever the order of its columns.
struct Table {
    columns: BTreeMap<String, Column>,
    /// The column each foreign key is on, and what it refers to.
    foreign_keys: Vec<(String, String)>,
    unique: Vec<String>,
    /// How often the statement has each word that no pragma reports.
    words: Vec<usize>,
}

impl Table {
    fn read(connection: &Connection, table: &str) -> rusqlite::Result<Self> {
        let mut columns = connection.prepare(
            "SELECT name, type, \"notnull\", dflt_value, pk, hidden FROM pragma_table_xinfo(?1)",
        )?;
        let columns = columns
            .query_map([table], |row| {
                let mut description: String = row.get(1)?;
                let required: bool = row.get(2)?;
                let default: Option<String> = row.get(3)?;
                let may_be_left_out = !required || default.is_some();
                if required {
                    description.push_str(" NOT NULL");
                }
                // `DEFAULT NULL` and no default are the same.
                match default {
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
                let column = Column {
                    description,
                    may_be_left_out,
                };
                Ok((row.get(0)?, column))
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
            foreign_keys: connection
                .prepare(
                    "SELECT \"from\", \"table\" || '(' || coalesce(\"to\", '') || ') ' || on_update || ' ' || on_delete
                     FROM pragma_foreign_key_list(?1) ORDER BY 1, 2",
                )?
                .query_map([table], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?,
            unique: connection
                .prepare(
                    "SELECT list.origin || ' ' || (SELECT group_concat(name) FROM pragma_index_info(list.name))
                     FROM pragma_index_list(?1) AS list WHERE list.origin <> 'c' ORDER BY 1",
                )?
                .query_map([table], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?,
            words: ["AUTOINCREMENT", "CHECK(", "COLLATE", ")WITHOUTROWID", ")STRICT"]
                .iter()
                .map(|word| squashed.matches(word).count())
                .collect(),
        })
    }

    /// Add what `found` lacks or has otherwise, but for the columns in `added`, which it gets. A column
    /// that is unknown here is no difference, and neither are its rules, because a later version adds
    /// columns this way. One that every new row must fill is a difference, because no row could be added.
    fn compare(
        &self,
        found: &Self,
        table: &str,
        added: &[&AddedColumn],
        differences: &mut Vec<String>,
    ) {
        let is_added = |name: &String| added.iter().any(|column| column.name == name);
        for (name, expected) in self.columns.iter().filter(|(name, _)| !is_added(name)) {
            match found.columns.get(name) {
                Some(column) if column.description == expected.description => {}
                Some(column) => differences.push(format!(
                    "the column {table}.{name} is {}, not {}",
                    column.description, expected.description
                )),
                None => differences.push(format!("there is no column {table}.{name}")),
            }
        }
        let unknown = |name: &String| !self.columns.contains_key(name);
        let mut later_columns = false;
        for (name, column) in found.columns.iter().filter(|(name, _)| unknown(name)) {
            later_columns = true;
            if !column.may_be_left_out {
                differences.push(format!(
                    "the column {table}.{name} is unknown and needs a value"
                ));
            }
        }
        let foreign_keys = found
            .foreign_keys
            .iter()
            .filter(|(column, _)| !unknown(column));
        if !self.foreign_keys.iter().eq(foreign_keys) {
            differences.push(format!("the table {table} refers to other rows"));
        }
        // The words of a later column cannot be told from the others, so there may be more of them.
        let same_words = self.words == found.words
            || (later_columns
                && self
                    .words
                    .iter()
                    .zip(&found.words)
                    .all(|(least, count)| count >= least));
        if self.unique != found.unique || !same_words {
            differences.push(format!("the table {table} has other rules"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_statement_of_a_script_is_read() {
        for (schema, tables, indexes, triggers) in [(&GLOBAL, 7, 3, 0), (&PROJECT, 40, 54, 5)] {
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
