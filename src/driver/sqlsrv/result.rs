//! `Doctrine\DBAL\Driver\SQLSrv\Result`, over the statement's first result
//! read into memory: `sqlsrv_fetch_array()` moves through the rows,
//! `sqlsrv_rows_affected()` is `-1` for a result set while rows are left
//! to fetch and its row count once they are all fetched.
//!
//! Values come back as sqlsrv gives them with `ReturnDatesAsStrings`:
//! `TINYINT`, `SMALLINT`, `INT` and `BIT` as ints, `REAL` and `FLOAT` as
//! floats, the others (`BIGINT`, `DECIMAL`, dates...) as their text and
//! binary columns as their bytes.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/SQLSrv/Result.php

use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};
use tiberius::{ColumnData, ColumnType};

use crate::Exception;
use crate::driver::Result as DriverResult;
use crate::driver::abstract_sqlserver_driver::odbc::{Outcome, RowSet, char_value};

/// A value as `sqlsrv_fetch_array()` gives it.
fn value(r#type: ColumnType, data: &ColumnData<'_>) -> Value {
    if r#type != ColumnType::SSVariant {
        match data {
            ColumnData::U8(Some(v)) => return Value::Int(i64::from(*v)),
            ColumnData::I16(Some(v)) => return Value::Int(i64::from(*v)),
            ColumnData::I32(Some(v)) => return Value::Int(i64::from(*v)),
            ColumnData::Bit(Some(v)) => return Value::Int(i64::from(*v)),
            ColumnData::F32(Some(v)) => return Value::Float(f64::from(*v)),
            ColumnData::F64(Some(v)) => return Value::Float(*v),
            _ => {}
        }
    }
    char_value(data).map_or(Value::Null, |bytes| Value::String(PhpString::from(bytes)))
}

/// `Doctrine\DBAL\Driver\SQLSrv\Result`.
pub(super) struct Result {
    outcome: Outcome,
    /// The next row of a result set.
    position: usize,
}

impl Result {
    pub(super) fn new(outcome: Outcome) -> Self {
        Self {
            outcome,
            position: 0,
        }
    }

    fn rows(&self) -> Option<&RowSet> {
        match &self.outcome {
            Outcome::Rows(rows) => Some(rows),
            _ => None,
        }
    }

    /// `sqlsrv_fetch_array()`: the next row, or `None`.
    fn next_row(&mut self) -> Option<(&RowSet, usize)> {
        let Outcome::Rows(rows) = &self.outcome else {
            return None;
        };
        if self.position >= rows.rows.len() {
            return None;
        }
        self.position += 1;
        Some((rows, self.position - 1))
    }
}

fn numeric_row(rows: &RowSet, row: usize) -> PhpArray {
    PhpArray::list(
        rows.columns
            .iter()
            .zip(&rows.rows[row])
            .map(|(column, data)| value(column.r#type, data)),
    )
}

fn associative_row(rows: &RowSet, row: usize) -> PhpArray {
    let mut array = PhpArray::new();
    for (column, data) in rows.columns.iter().zip(&rows.rows[row]) {
        array.insert(
            Key::from(PhpString::from(column.name.as_str())),
            value(column.r#type, data),
        );
    }
    array
}

impl DriverResult for Result {
    fn fetch_numeric(&mut self) -> std::result::Result<Option<PhpArray>, Exception> {
        Ok(self.next_row().map(|(rows, row)| numeric_row(rows, row)))
    }

    fn fetch_associative(&mut self) -> std::result::Result<Option<PhpArray>, Exception> {
        Ok(self
            .next_row()
            .map(|(rows, row)| associative_row(rows, row)))
    }

    fn row_count(&self) -> std::result::Result<i64, Exception> {
        Ok(match &self.outcome {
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

    fn free(&mut self) {
        // Fetches and discards the rows, as PDO does.
        if let Outcome::Rows(rows) = &self.outcome {
            self.position = rows.rows.len();
        }
    }

    fn class(&self) -> &'static str {
        "Doctrine\\DBAL\\Driver\\SQLSrv\\Result"
    }
}
