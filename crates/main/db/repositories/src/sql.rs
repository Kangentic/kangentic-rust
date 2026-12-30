//! Running a statement and reading its rows, as the original's driver does.

use std::cell::{Cell, RefCell};

use kangentic_shared_types::{Number, OrUnknown, StringEnum};
use rusqlite::types::{FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{Connection, Params};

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
            ValueRef::Null | ValueRef::Text(_) | ValueRef::Blob(_) => {
                Err(FromSqlError::InvalidType)
            }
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
        match value {
            // Known values are most of them, and need no text of their own.
            ValueRef::Text(text) => Ok(Self::from_text(&String::from_utf8_lossy(text))),
            value => String::read(value).map(|text| Self::from_text(&text)),
        }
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

/// Where the columns of a statement are, in the order a row's reader asks for them.
///
/// `SQLite` finds a column by comparing its name with every other. A reader asks for the same names in the same
/// order for each row, so only the first row pays for that.
#[derive(Default)]
pub(crate) struct Places {
    known: RefCell<Vec<(&'static str, usize)>>,
}

/// A row, and where its columns are.
pub(crate) struct Row<'row> {
    row: &'row rusqlite::Row<'row>,
    places: &'row Places,
    asked: Cell<usize>,
}

impl<'row> Row<'row> {
    pub(crate) const fn new(row: &'row rusqlite::Row<'row>, places: &'row Places) -> Self {
        Self {
            row,
            places,
            asked: Cell::new(0),
        }
    }

    fn place(&self, name: &'static str) -> rusqlite::Result<usize> {
        let asked = self.asked.replace(self.asked.get() + 1);
        let mut known = self.places.known.borrow_mut();
        if let Some((known_name, index)) = known.get(asked)
            && (std::ptr::eq(*known_name, name) || *known_name == name)
        {
            return Ok(*index);
        }
        let index = self.row.as_ref().column_index(name)?;
        // A row that was read another way than the first one starts the list over from here.
        known.truncate(asked);
        if known.len() == asked {
            known.push((name, index));
        }
        Ok(index)
    }
}

/// The value of the column with this name.
pub(crate) fn column<T: Column>(row: &Row<'_>, name: &'static str) -> rusqlite::Result<T> {
    at(row, row.place(name)?)
}

/// The value of the column at this place.
pub(crate) fn at<T: Column>(row: &Row<'_>, index: usize) -> rusqlite::Result<T> {
    let value = row.row.get_ref(index)?;
    T::read(value).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, value.data_type(), Box::new(error))
    })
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
pub(crate) fn run(
    connection: &Connection,
    sql: &str,
    params: impl Params,
) -> rusqlite::Result<usize> {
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
    let places = Places::default();
    rows.next()?
        .map(|row| read(&Row::new(row, &places)))
        .transpose()
}

/// Whether there is a row.
pub(crate) fn exists(
    connection: &Connection,
    sql: &str,
    params: impl Params,
) -> rusqlite::Result<bool> {
    connection.prepare_cached(sql)?.exists(params)
}

/// Every row.
pub(crate) fn all<T>(
    connection: &Connection,
    sql: &str,
    params: impl Params,
    mut read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    let places = Places::default();
    connection
        .prepare_cached(sql)?
        .query_map(params, |row| read(&Row::new(row, &places)))?
        .collect()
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
pub(crate) fn number_positions(
    connection: &Connection,
    table: &str,
    ids: &[String],
) -> rusqlite::Result<()> {
    let mut statement =
        connection.prepare_cached(&format!("UPDATE {table} SET position = ? WHERE id = ?"))?;
    for (position, id) in (0_i64..).zip(ids) {
        statement.execute((position, id))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use kangentic_shared_types::ActionType;

    use super::*;

    /// A column can hold any kind of value, whatever it was made for.
    #[test]
    fn a_value_of_another_kind_is_read_as_the_original_reads_it() {
        fn one<T: Column>(connection: &Connection, value: &str) -> Option<T> {
            let sql = format!("SELECT {value}");
            first(connection, &sql, [], |row| at(row, 0)).ok().flatten()
        }
        let connection = Connection::open_in_memory().unwrap();
        assert_eq!(one::<String>(&connection, "2.5"), Some("2.5".to_owned()));
        assert_eq!(one::<String>(&connection, "2.0"), Some("2".to_owned()));
        assert_eq!(one::<Number>(&connection, "'2'"), None);
        let kind = one::<OrUnknown<ActionType>>(&connection, "5");
        assert_eq!(kind.as_ref().map(OrUnknown::as_str), Some("5"));
        // The original asks `=== 1`.
        assert_eq!(one::<bool>(&connection, "1.0"), Some(true));
        assert_eq!(one::<bool>(&connection, "0.5"), Some(false));
        assert_eq!(one::<bool>(&connection, "'1'"), Some(false));
        assert_eq!(one::<bool>(&connection, "NULL"), Some(false));
    }

    #[test]
    fn a_row_may_ask_for_its_columns_in_another_order() {
        let connection = Connection::open_in_memory().unwrap();
        let mut is_turned = false;
        let rows: Vec<(String, String)> = all(
            &connection,
            "SELECT 1 AS a, 2 AS b UNION ALL SELECT 3, 4 UNION ALL SELECT 5, 6",
            (),
            |row| {
                is_turned = !is_turned;
                if is_turned {
                    return Ok((column(row, "a")?, column(row, "b")?));
                }
                let b = column(row, "b")?;
                Ok((column(row, "a")?, b))
            },
        )
        .unwrap();
        let rows: Vec<String> = rows.iter().map(|(a, b)| format!("{a} {b}")).collect();
        assert_eq!(rows, ["1 2", "3 4", "5 6"]);
    }
}
