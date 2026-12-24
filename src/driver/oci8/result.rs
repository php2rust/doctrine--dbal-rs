//! `Doctrine\DBAL\Driver\OCI8\Result`: the execution reads the rows of the
//! first round trip (`oci8.default_prefetch`, 100), and
//! `oci_fetch_array()` reads the rest from the server as it goes, so a
//! change on the server in between fails the fetch (`ORA-04068`).
//! `oci_num_rows()` is the rows fetched so far (the rows a statement
//! changed for another statement).
//!
//! Values come back as oci8 gives them with `OCI_RETURN_NULLS |
//! OCI_RETURN_LOBS`: text (numbers, dates and intervals in the session's
//! formats), the bytes of a `RAW` or `BLOB`, or `null`. Associative keys
//! are the column names as the server describes them (upper case unless
//! quoted).
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/OCI8/Result.php

use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};

use super::exception::error;
use crate::Exception;
use crate::driver::Result as DriverResult;
use crate::driver::abstract_oracle_driver::oci_client::{Cell, Executed, OciCall, OciError};

/// A value as `oci_fetch_array()` gives it.
fn value(cell: &Cell) -> Value {
    match cell {
        Cell::Null => Value::Null,
        Cell::Text(bytes) | Cell::Raw(bytes) | Cell::Lob(bytes) => {
            Value::String(PhpString::from(bytes.clone()))
        }
    }
}

/// `Doctrine\DBAL\Driver\OCI8\Result`.
pub(super) struct Result {
    executed: Executed,
    /// The next row of a result set.
    position: usize,
    /// `free()` (`oci_cancel()`) was called.
    freed: bool,
}

impl Result {
    pub(super) fn new(executed: Executed) -> Self {
        Self {
            executed,
            position: 0,
            freed: false,
        }
    }

    /// `oci_fetch_array()`: the next row, `None` at the end, or the error
    /// of a statement without a result set or a cancelled one.
    fn next_row(&mut self) -> std::result::Result<Option<&[Cell]>, Exception> {
        if !self.executed.is_query {
            return Err(error(&OciError::ora(
                24_374,
                "ORA-24374: define not done before fetch or execute and fetch",
                OciCall::Fetch,
            )));
        }
        if self.freed {
            return Err(error(&OciError::ora(
                1_002,
                "ORA-01002: fetch out of sequence",
                OciCall::Fetch,
            )));
        }
        let Some(row) = self.executed.row(self.position).map_err(|e| error(&e))? else {
            return Ok(None);
        };
        self.position += 1;
        Ok(Some(row))
    }
}

impl DriverResult for Result {
    fn fetch_numeric(&mut self) -> std::result::Result<Option<PhpArray>, Exception> {
        Ok(self
            .next_row()?
            .map(|row| PhpArray::list(row.iter().map(value))))
    }

    fn fetch_associative(&mut self) -> std::result::Result<Option<PhpArray>, Exception> {
        let columns = self.executed.columns.clone();
        Ok(self.next_row()?.map(|row| {
            let mut array = PhpArray::new();
            for (column, cell) in columns.iter().zip(row) {
                array.insert(
                    Key::from(PhpString::from(column.name.as_str())),
                    value(cell),
                );
            }
            array
        }))
    }

    /// `oci_fetch_all()`: the rows left, none on a cancelled statement or
    /// a statement without a result set.
    fn fetch_all_numeric(&mut self) -> std::result::Result<Vec<PhpArray>, Exception> {
        let mut rows = Vec::new();
        if !self.executed.is_query || self.freed {
            return Ok(rows);
        }
        while let Some(row) = self.fetch_numeric()? {
            rows.push(row);
        }
        Ok(rows)
    }

    fn fetch_all_associative(&mut self) -> std::result::Result<Vec<PhpArray>, Exception> {
        let mut rows = Vec::new();
        if !self.executed.is_query || self.freed {
            return Ok(rows);
        }
        while let Some(row) = self.fetch_associative()? {
            rows.push(row);
        }
        Ok(rows)
    }

    /// `oci_fetch_all()` by column: on a cancelled statement or one
    /// without a result set it leaves no column to return.
    fn fetch_first_column(&mut self) -> std::result::Result<Vec<Value>, Exception> {
        if !self.executed.is_query || self.freed {
            return Err(Exception::new(
                Exception::TYPE_ERROR,
                "Doctrine\\DBAL\\Driver\\OCI8\\Result::fetchFirstColumn(): Return value must be of type array, null returned",
            ));
        }
        Ok(self
            .fetch_all_numeric()?
            .into_iter()
            .filter_map(|row| row.get(&Key::Int(0)).cloned())
            .collect())
    }

    fn row_count(&self) -> std::result::Result<i64, Exception> {
        let count = if self.executed.is_query {
            self.position as u64
        } else {
            self.executed.rows_affected
        };
        Ok(i64::try_from(count).unwrap_or(i64::MAX))
    }

    fn column_count(&self) -> std::result::Result<usize, Exception> {
        Ok(self.executed.columns.len())
    }

    fn get_column_name(&self, index: i64) -> Option<std::result::Result<PhpString, Exception>> {
        let column = usize::try_from(index)
            .ok()
            .and_then(|index| self.executed.columns.get(index));
        Some(
            column
                .map(|column| PhpString::from(column.name.as_str()))
                .ok_or_else(|| Exception::invalid_column_index(index, None)),
        )
    }

    /// `oci_cancel()`.
    fn free(&mut self) {
        self.freed = true;
    }

    fn class(&self) -> &'static str {
        "Doctrine\\DBAL\\Driver\\OCI8\\Result"
    }
}
