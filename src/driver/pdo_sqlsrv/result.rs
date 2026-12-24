//! `Doctrine\DBAL\Driver\PDO\Result` on a `pdo_sqlsrv` statement: its first
//! result, read into memory. Every value comes back as its text (binary
//! columns as their bytes), `NULL` as null; fetching from a result without
//! columns fails (`IMSSP`, `-15`). `rowCount()` is `-1` while rows are
//! left to fetch and after `closeCursor()`.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: none

use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};

use super::{Pdo, imssp};
use crate::Exception;
use crate::driver::Result as DriverResult;
use crate::driver::abstract_sqlserver_driver::odbc::{Outcome, RowSet, char_value};

/// `PDO\Result` of `pdo_sqlsrv`.
pub(super) struct Result {
    outcome: Outcome,
    /// The next row of a result set.
    position: usize,
    /// `closeCursor()` was called.
    closed: bool,
    /// `PDO::ATTR_CASE`.
    case: i64,
}

impl Result {
    pub(super) fn new(outcome: Outcome, case: i64) -> Self {
        Self {
            outcome,
            position: 0,
            closed: false,
            case,
        }
    }

    fn rows(&self) -> Option<&RowSet> {
        match &self.outcome {
            Outcome::Rows(rows) => Some(rows),
            _ => None,
        }
    }

    /// The next row's values, or `None`.
    fn next_row(&mut self) -> std::result::Result<Option<(&RowSet, usize)>, Exception> {
        let Outcome::Rows(rows) = &self.outcome else {
            return Err(imssp(
                -15,
                "The active result for the query contains no fields.",
            ));
        };
        if self.closed || self.position >= rows.rows.len() {
            return Ok(None);
        }
        self.position += 1;
        Ok(Some((rows, self.position - 1)))
    }
}

fn values(rows: &RowSet, row: usize) -> impl Iterator<Item = Value> + '_ {
    rows.rows[row].iter().map(|data| {
        char_value(data).map_or(Value::Null, |bytes| Value::String(PhpString::from(bytes)))
    })
}

impl DriverResult for Result {
    fn fetch_numeric(&mut self) -> std::result::Result<Option<PhpArray>, Exception> {
        Ok(self
            .next_row()?
            .map(|(rows, row)| PhpArray::list(values(rows, row))))
    }

    fn fetch_associative(&mut self) -> std::result::Result<Option<PhpArray>, Exception> {
        let case = self.case;
        Ok(self.next_row()?.map(|(rows, row)| {
            let mut array = PhpArray::new();
            for (column, value) in rows.columns.iter().zip(values(rows, row)) {
                let name = match case {
                    Pdo::CASE_UPPER => column.name.to_ascii_uppercase(),
                    Pdo::CASE_LOWER => column.name.to_ascii_lowercase(),
                    _ => column.name.clone(),
                };
                array.insert(Key::from(PhpString::from(name)), value);
            }
            array
        }))
    }

    fn row_count(&self) -> std::result::Result<i64, Exception> {
        Ok(match &self.outcome {
            Outcome::Rows(_) if self.closed => -1,
            Outcome::Rows(rows) if self.position >= rows.rows.len() => rows
                .count
                .and_then(|count| i64::try_from(count).ok())
                .unwrap_or(-1),
            Outcome::Count(count) => i64::try_from(*count).unwrap_or(i64::MAX),
            Outcome::Rows(_) | Outcome::Nothing => -1,
        })
    }

    fn column_count(&self) -> std::result::Result<usize, Exception> {
        Ok(self.rows().map_or(0, |rows| rows.columns.len()))
    }

    fn get_column_name(&self, index: i64) -> Option<std::result::Result<PhpString, Exception>> {
        if index < 0 {
            let value_error = Exception::new(
                Exception::VALUE_ERROR,
                "PDOStatement::getColumnMeta(): Argument #1 ($column) must be greater than or equal to 0",
            );
            return Some(Err(Exception::invalid_column_index(
                index,
                Some(value_error),
            )));
        }
        let column = self.rows().and_then(|rows| {
            usize::try_from(index)
                .ok()
                .and_then(|index| rows.columns.get(index))
        });
        Some(
            column
                .map(|column| PhpString::from(column.name.as_str()))
                .ok_or_else(|| Exception::invalid_column_index(index, None)),
        )
    }

    /// `closeCursor()`.
    fn free(&mut self) {
        self.closed = true;
    }

    fn class(&self) -> &'static str {
        "Doctrine\\DBAL\\Driver\\PDO\\Result"
    }
}
