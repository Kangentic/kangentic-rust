//! A query an agent writes itself: `handleQueryDb` of `inspect-commands.ts`.
//!
//! The answers are the ones of `better-sqlite3`, the original's SQLite library, down to its own errors.

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_launch::text::slice_keeping_pairs;
use kangentic_shared_domain::js::{in_property_order, length, trim};
use kangentic_shared_types::Number;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, Error, Statement};
use serde_json::{Map, Value, json};

use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::params::Params;
use crate::response::CommandResponse;

const MAX_ROWS: usize = 100;
/// `MAX_CELL_CHARS_ONE_ROW`
const MAX_CELL_CHARS_ONE_ROW: usize = 20_000;
/// `MAX_CELL_CHARS_MANY_ROWS`
const MAX_CELL_CHARS_MANY_ROWS: usize = 1_000;

enum Cell {
    Null,
    Number(Number),
    Text(String),
    Blob(Vec<u8>),
}

impl Cell {
    fn read(value: ValueRef<'_>) -> Self {
        match value {
            ValueRef::Null => Self::Null,
            // JavaScript has one kind of number, so a large one loses its last digits.
            ValueRef::Integer(number) => Self::Number(Number::from(number)),
            ValueRef::Real(number) => Self::Number(Number::new(number)),
            ValueRef::Text(text) => Self::Text(String::from_utf8_lossy(text).into_owned()),
            ValueRef::Blob(bytes) => Self::Blob(bytes.to_vec()),
        }
    }

    /// `String(value)`, and `NULL` for null.
    fn text(&self) -> String {
        match self {
            Self::Null => "NULL".to_owned(),
            Self::Number(number) => number.to_string(),
            Self::Text(text) => text.clone(),
            Self::Blob(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        }
    }

    fn json(&self) -> Value {
        match self {
            Self::Null => Value::Null,
            Self::Number(number) => json!(number),
            Self::Text(text) => json!(text),
            Self::Blob(bytes) => json!({ "type": "Buffer", "data": bytes }),
        }
    }
}

/// A row by the names of its columns. Two columns of one name are one, with the value of the last.
type Cells = IndexMap<String, Cell>;

/// SQLite's own words for an error.
fn words_of(error: &Error) -> String {
    match error {
        Error::Empty => "The supplied SQL string contains no statements".to_owned(),
        Error::SqlInputError { msg, .. } => msg.clone(),
        error => error.to_string(),
    }
}

const MORE_THAN_ONE: &str = "The supplied SQL string contains more than one statement";

/// The one call to SQLite itself.
mod first_statement {
    use std::ffi::{c_char, c_int};
    use std::ptr;

    use rusqlite::{Connection, ffi};

    /// How many bytes of the text its first statement takes. `None` when that is no statement SQLite can read.
    pub(super) fn length(connection: &Connection, sql: &str) -> Option<usize> {
        let bytes = c_int::try_from(sql.len()).ok()?;
        let start = sql.as_ptr().cast::<c_char>();
        let mut statement = ptr::null_mut();
        let mut rest = ptr::null();
        // SAFETY: the handle is open for as long as the borrow lasts. `start` has `bytes` readable bytes, and SQLite
        // reads no more than that. Both results are written to variables that outlive the call.
        let code = unsafe {
            ffi::sqlite3_prepare_v3(
                connection.handle(),
                start,
                bytes,
                0,
                &raw mut statement,
                &raw mut rest,
            )
        };
        if code != ffi::SQLITE_OK || statement.is_null() {
            return None;
        }
        // SAFETY: the statement was made above, and nothing else has it.
        unsafe { ffi::sqlite3_finalize(statement) };
        rest.addr().checked_sub(start.addr())
    }
}

/// Whether more than comments follows the first statement, as `better-sqlite3` looks for it. The text ends at a zero
/// byte for it.
fn holds_more(rest: &str) -> bool {
    let mut rest = rest.split('\0').next().unwrap_or_default();
    loop {
        rest = rest.trim_start_matches([' ', ';', '\t', '\n', '\u{b}', '\u{c}', '\r']);
        let after = if let Some(comment) = rest.strip_prefix("/*") {
            comment.split_once("*/")
        } else if let Some(comment) = rest.strip_prefix("--") {
            comment.split_once('\n')
        } else {
            return !rest.is_empty();
        };
        rest = after.map_or("", |(_, after)| after);
    }
}

/// `db.prepare(sql)`. `rusqlite` also reads what follows the first statement, and SQLite carries out many a `PRAGMA`
/// while it reads it. So the rest is looked at as text, and never given to SQLite.
fn prepare<'a>(database: &'a Connection, sql: &str) -> std::result::Result<Statement<'a>, String> {
    let first =
        first_statement::length(database, sql).and_then(|length| sql.split_at_checked(length));
    let (first, rest) = first.unwrap_or((sql, ""));
    if holds_more(rest) {
        return Err(MORE_THAN_ONE.to_owned());
    }
    database.prepare(first).map_err(|error| words_of(&error))
}

/// Why a statement cannot run as it is: the library checks this before it asks SQLite.
fn refusal(statement: &Statement<'_>) -> Option<&'static str> {
    if statement.column_count() == 0 {
        return Some("This statement does not return data. Use run() instead");
    }
    let parameters = statement.parameter_count();
    let has_names = (1..=parameters).any(|index| statement.parameter_name(index).is_some());
    match parameters {
        0 => None,
        _ if has_names => Some("Missing named parameters"),
        _ => Some("Too few parameter values were provided"),
    }
}

/// `db.prepare(sql).all()`
fn all(database: &Connection, sql: &str) -> std::result::Result<Vec<Cells>, String> {
    let words = |error: Error| words_of(&error);
    let mut statement = prepare(database, sql)?;
    if let Some(refusal) = refusal(&statement) {
        return Err(refusal.to_owned());
    }
    let mut found = Vec::new();
    let mut rows = statement.raw_query();
    while let Some(row) = rows.next().map_err(words)? {
        let statement: &Statement<'_> = row.as_ref();
        let mut cells = Cells::new();
        for index in 0..statement.column_count() {
            let name = statement.column_name(index).map_err(words)?.to_owned();
            cells.insert(name, Cell::read(row.get_ref(index).map_err(words)?));
        }
        found.push(cells);
    }
    Ok(found)
}

/// Keeps a database from being written, as long as it lives.
struct ReadOnly<'a>(&'a Connection);

impl<'a> ReadOnly<'a> {
    fn new(database: &'a Connection) -> rusqlite::Result<Self> {
        database.pragma_update(None, "query_only", true)?;
        Ok(Self(database))
    }
}

impl Drop for ReadOnly<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.0.pragma_update(None, "query_only", false) {
            tracing::error!("[query_db] The database stays read-only: {error}");
        }
    }
}

/// `stripTrailingSemicolon`
fn without_last_semicolon(sql: &str) -> &str {
    trim(sql.strip_suffix(';').unwrap_or(sql))
}

/// `escapeMarkdownCell`
fn in_a_table(text: &str) -> String {
    text.replace('\\', r"\\")
        .replace('|', r"\|")
        .replace('\n', " ")
}

fn data_of(row: &Cells) -> Map<String, Value> {
    let members = row.iter().map(|(name, cell)| (name.clone(), cell.json()));
    let members: Map<String, Value> = members.collect();
    let in_order = in_property_order(&members).into_iter();
    in_order
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

fn read(sql: &str, context: &CommandContext) -> std::result::Result<Vec<Cells>, String> {
    let database = context.database().map_err(|error| error.to_string())?;
    let _guard = ReadOnly::new(&database).map_err(|error| words_of(&error))?;
    let capped = format!(
        "SELECT * FROM ({}) LIMIT {}",
        without_last_semicolon(sql),
        MAX_ROWS + 1
    );
    all(&database, &capped).or_else(|_| all(&database, sql))
}

/// `query_db`
pub(crate) fn query_db(params: Params<'_>, context: &CommandContext) -> Result<CommandResponse> {
    let sql = params.text("sql").map(trim).unwrap_or_default();
    if sql.is_empty() {
        return decline("sql parameter is required.");
    }
    let mut rows = read(sql, context)
        .map_err(|reason| CommandError::declined(format!("Query failed: {reason}")))?;
    let has_more = rows.len() > MAX_ROWS;
    rows.truncate(MAX_ROWS);
    let data: Vec<Map<String, Value>> = rows.iter().map(data_of).collect();
    let Some(first) = data.first() else {
        return Ok(CommandResponse::message(
            "Query returned 0 rows.".to_owned(),
        ));
    };
    let columns: Vec<&str> = first.keys().map(String::as_str).collect();
    let cell_chars = if rows.len() == 1 {
        MAX_CELL_CHARS_ONE_ROW
    } else {
        MAX_CELL_CHARS_MANY_ROWS
    };
    let mut cut_columns = IndexSet::new();
    let dashes = vec!["---"; columns.len()];
    let mut lines = vec![
        format!("| {} |", columns.join(" | ")),
        format!("| {} |", dashes.join(" | ")),
    ];
    for row in &rows {
        let mut cells = Vec::new();
        for column in &columns {
            let text = row.get(*column).map_or_else(String::new, Cell::text);
            if length(&text) <= cell_chars {
                cells.push(in_a_table(&text));
                continue;
            }
            cut_columns.insert(*column);
            let kept = isize::try_from(cell_chars - 3).unwrap_or(isize::MAX);
            cells.push(format!(
                "{}...",
                in_a_table(slice_keeping_pairs(&text, kept))
            ));
        }
        lines.push(format!("| {} |", cells.join(" | ")));
    }
    lines.push(String::new());
    lines.push(if has_more {
        format!("Showing the first {MAX_ROWS} rows (more exist; add a LIMIT or WHERE to narrow the result).")
    } else {
        format!("{} row(s).", rows.len())
    });
    if !cut_columns.is_empty() {
        let named = cut_columns.into_iter().collect::<Vec<_>>().join(", ");
        lines.push(format!(
            "Values longer than {cell_chars} characters were cut ({named}). Select one row for up to {MAX_CELL_CHARS_ONE_ROW}, or substr(column, start, length) for any part."
        ));
    }
    Ok(CommandResponse::told(lines.join("\n"), json!(data)))
}
