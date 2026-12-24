//! Running a statement and reading its rows, as the original's driver does.

use kangentic_shared_types::{Number, OrUnknown, StringEnum};
use rusqlite::types::{FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{Connection, Params, Row};

/// A value of a column. `SQLite` lets any column hold any kind of value, so a text column's number is read as
/// its text.
pub(crate) trait Column: Sized {
    fn read(value: ValueRef<'_>) -> FromSqlResult<Self>;
}

impl Column for String {
    fn read(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value {
            ValueRef::Text(text) => Ok(Self::from_utf8_lossy(text).into_owned()),
            ValueRef::Integer(number) => Ok(number.to_string()),
            ValueRef::Real(number) => Ok(Number::new(number).to_string()),
            ValueRef::Null | ValueRef::Blob(_) => Err(FromSqlError::InvalidType),
        }
    }
}

impl Column for Number {
    fn read(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value {
            ValueRef::Integer(number) => Ok(number.into()),
            ValueRef::Real(number) => Ok(Self::new(number)),
            ValueRef::Null | ValueRef::Text(_) | ValueRef::Blob(_) => Err(FromSqlError::InvalidType),
        }
    }
}

/// `SQLite` has no boolean. The original compares with `=== 1`, so any other value is false.
impl Column for bool {
    fn read(value: ValueRef<'_>) -> FromSqlResult<Self> {
        Ok(match value {
            ValueRef::Integer(number) => number == 1,
            ValueRef::Real(number) => number == 1.0,
            ValueRef::Null | ValueRef::Text(_) | ValueRef::Blob(_) => false,
        })
    }
}

impl<T: StringEnum> Column for OrUnknown<T> {
    fn read(value: ValueRef<'_>) -> FromSqlResult<Self> {
        String::read(value).map(|text| Self::from_text(&text))
    }
}

impl<T: Column> Column for Option<T> {
    fn read(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value {
            ValueRef::Null => Ok(None),
            value => T::read(value).map(Some),
        }
    }
}

/// The value of the column with this name.
pub(crate) fn column<T: Column>(row: &Row<'_>, name: &str) -> rusqlite::Result<T> {
    let index = row.as_ref().column_index(name)?;
    at(row, index)
}

/// The value of the column at this place.
pub(crate) fn at<T: Column>(row: &Row<'_>, index: usize) -> rusqlite::Result<T> {
    let value = row.get_ref(index)?;
    T::read(value)
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(index, value.data_type(), Box::new(error)))
}

/// Builds a struct from the columns that have its fields' names. A field read another way comes after `;`.
macro_rules! from_row {
    ($row:expr => $kind:ident { $($field:ident),* $(,)? $(; $($other:tt)*)? }) => {
        Ok($kind {
            $($field: $crate::sql::column($row, stringify!($field))?,)*
            $($($other)*)?
        })
    };
}
pub(crate) use from_row;

/// One `?` for each of `count` values.
pub(crate) fn places(count: usize) -> String {
    vec!["?"; count].join(", ")
}

/// Runs a statement that returns no rows. Answers how many rows it changed.
pub(crate) fn run(connection: &Connection, sql: &str, params: impl Params) -> rusqlite::Result<usize> {
    connection.prepare_cached(sql)?.execute(params)
}

/// The first row, or `None`.
pub(crate) fn first<T>(
    connection: &Connection,
    sql: &str,
    params: impl Params,
    read: impl FnOnce(&Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<Option<T>> {
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query(params)?;
    rows.next()?.map(read).transpose()
}

/// Whether there is a row.
pub(crate) fn exists(connection: &Connection, sql: &str, params: impl Params) -> rusqlite::Result<bool> {
    connection.prepare_cached(sql)?.exists(params)
}

/// Every row.
pub(crate) fn all<T>(
    connection: &Connection,
    sql: &str,
    params: impl Params,
    read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    connection.prepare_cached(sql)?.query_map(params, read)?.collect()
}

/// The first column of every row.
pub(crate) fn column_of_all<T: Column>(
    connection: &Connection,
    sql: &str,
    params: impl Params,
) -> rusqlite::Result<Vec<T>> {
    all(connection, sql, params, |row| at(row, 0))
}

/// Numbers the rows of `table` from 0 in the order of `ids`. An id with no row is passed over.
pub(crate) fn number_positions(connection: &Connection, table: &str, ids: &[String]) -> rusqlite::Result<()> {
    let mut statement =
        connection.prepare_cached(&format!("UPDATE {table} SET position = ? WHERE id = ?"))?;
    for (position, id) in (0_i64..).zip(ids) {
        statement.execute((position, id))?;
    }
    Ok(())
}
