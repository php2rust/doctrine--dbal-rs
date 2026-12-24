//! `Doctrine\DBAL\Driver\PDO\Result` on a `pdo_oci` statement: the
//! execution reads the rows of the first round trip (100, the prefetch),
//! the rest come from the server as they are fetched.
//!
//! Values come back as `pdo_oci` gives them: text (numbers, dates and
//! intervals in the session's formats), a `RAW` as its hex digits, a
//! `BLOB`, `CLOB` or `NCLOB` as a stream, `NULL` as null. A LOB stream
//! reads the column's locator, which the next row fetched replaces: the
//! streams of earlier rows read the latest row's LOB (empty for `NULL`).
//! Fetching from a statement without a result set fails (`ORA-24374`);
//! after `closeCursor()` there is nothing to fetch.
//! `rowCount()` is `0` for a query and the rows changed for another
//! statement.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PDO/Result.php

use std::fmt::Write as _;

use php2rs_compatibility_tools::value::stream::{self, Resource};
use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};

use super::{Pdo, statement_error};
use crate::Exception;
use crate::driver::Result as DriverResult;
use crate::driver::abstract_oracle_driver::oci_client::{Cell, Executed, OciCall, OciError};

/// A value as `PDOStatement::fetch()` gives it.
fn value(cell: &Cell) -> Value {
    match cell {
        Cell::Null => Value::Null,
        Cell::Text(bytes) => Value::String(PhpString::from(bytes.clone())),
        Cell::Raw(bytes) => {
            let mut hex = String::with_capacity(bytes.len() * 2);
            for byte in bytes {
                let _ = write!(hex, "{byte:02X}");
            }
            Value::String(PhpString::from(hex))
        }
        Cell::Lob(bytes) => Value::Resource(stream::temp_stream(bytes)),
    }
}

/// Makes a stream read `bytes` from where it stands: they are written at
/// its end, and it is moved to them.
fn reread(stream: &Resource, bytes: &[u8]) {
    let Ok(_) = stream::fseek(stream, 0, 2) else {
        return;
    };
    let Ok(Some(end)) = stream::ftell(stream) else {
        return;
    };
    let _ = stream::fwrite(stream, bytes);
    let _ = stream::fseek(stream, end, 0);
}

/// `PDO\Result` of `pdo_oci`.
pub(super) struct Result {
    executed: Executed,
    /// The next row of a result set.
    position: usize,
    /// `closeCursor()` was called.
    closed: bool,
    /// `PDO::ATTR_CASE`.
    case: i64,
    /// By column, the LOB streams given so far.
    streams: Vec<Vec<Resource>>,
}

impl Result {
    pub(super) fn new(executed: Executed, case: i64) -> Self {
        Self {
            executed,
            position: 0,
            closed: false,
            case,
            streams: Vec::new(),
        }
    }

    /// The next row, `None` at the end, or the error of a statement
    /// without a result set.
    fn next_row(&mut self) -> std::result::Result<Option<Vec<Value>>, Exception> {
        if self.closed {
            return Ok(None);
        }
        if !self.executed.is_query {
            return Err(statement_error(&OciError::ora(
                24_374,
                "ORA-24374: define not done before fetch or execute and fetch",
                OciCall::Fetch,
            )));
        }
        let Some(row) = self
            .executed
            .row(self.position)
            .map_err(|e| statement_error(&e))?
        else {
            return Ok(None);
        };
        self.position += 1;
        self.streams.resize_with(row.len(), Vec::new);
        let mut values = Vec::with_capacity(row.len());
        for (cell, streams) in row.iter().zip(&mut self.streams) {
            let bytes: &[u8] = match cell {
                Cell::Lob(bytes) => bytes,
                _ => &[],
            };
            for earlier in streams.iter() {
                reread(earlier, bytes);
            }
            let value = value(cell);
            if let Value::Resource(resource) = &value {
                streams.push(resource.clone());
            }
            values.push(value);
        }
        Ok(Some(values))
    }

    fn column_name(&self, index: usize) -> Option<String> {
        self.executed
            .columns
            .get(index)
            .map(|column| match self.case {
                Pdo::CASE_UPPER => column.name.to_ascii_uppercase(),
                Pdo::CASE_LOWER => column.name.to_ascii_lowercase(),
                _ => column.name.clone(),
            })
    }
}

impl DriverResult for Result {
    fn fetch_numeric(&mut self) -> std::result::Result<Option<PhpArray>, Exception> {
        Ok(self.next_row()?.map(PhpArray::list))
    }

    fn fetch_associative(&mut self) -> std::result::Result<Option<PhpArray>, Exception> {
        let names: Vec<String> = (0..self.executed.columns.len())
            .filter_map(|index| self.column_name(index))
            .collect();
        Ok(self.next_row()?.map(|row| {
            let mut array = PhpArray::new();
            for (name, value) in names.iter().zip(row) {
                array.insert(Key::from(PhpString::from(name.as_str())), value);
            }
            array
        }))
    }

    fn row_count(&self) -> std::result::Result<i64, Exception> {
        Ok(if self.executed.is_query {
            0
        } else {
            i64::try_from(self.executed.rows_affected).unwrap_or(i64::MAX)
        })
    }

    fn column_count(&self) -> std::result::Result<usize, Exception> {
        Ok(self.executed.columns.len())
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
        Some(
            usize::try_from(index)
                .ok()
                .and_then(|index| self.column_name(index))
                .map(PhpString::from)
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
