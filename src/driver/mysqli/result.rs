//! `Doctrine\DBAL\Driver\Mysqli\Result`, over PHP's `mysqli_result`: the
//! rows of the statement, which `mysqli_stmt::get_result()` stores.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/Mysqli/Result.php

use std::collections::VecDeque;

use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};

use crate::Exception;
use crate::driver::Result as DriverResult;

/// `Doctrine\DBAL\Driver\Mysqli\Result`.
pub(super) struct Result {
    /// The columns of `$this->result`, or `None` when it is `false` (a
    /// statement without a result set, or after `free()`).
    columns: Option<Vec<PhpString>>,
    rows: VecDeque<Vec<Value>>,
    /// `mysqli_result::$num_rows`, or `mysqli_stmt::$affected_rows`
    /// without a result (the same number after `free()`).
    row_count: i64,
}

impl Result {
    /// The result can be only instantiated by its driver connection or
    /// statement.
    pub(super) fn new(
        columns: Option<Vec<PhpString>>,
        rows: VecDeque<Vec<Value>>,
        affected_rows: i64,
    ) -> Self {
        let row_count = if columns.is_some() {
            i64::try_from(rows.len()).unwrap_or(i64::MAX)
        } else {
            affected_rows
        };
        Self {
            columns,
            rows,
            row_count,
        }
    }

    fn fetch_row(&mut self) -> Option<Vec<Value>> {
        self.columns.as_ref()?;
        self.rows.pop_front()
    }
}

impl DriverResult for Result {
    fn fetch_numeric(&mut self) -> std::result::Result<Option<PhpArray>, Exception> {
        Ok(self.fetch_row().map(PhpArray::list))
    }

    fn fetch_associative(&mut self) -> std::result::Result<Option<PhpArray>, Exception> {
        let Some(row) = self.fetch_row() else {
            return Ok(None);
        };
        let mut array = PhpArray::new();
        for (name, value) in self.columns.iter().flatten().zip(row) {
            array.insert(Key::from(name.clone()), value);
        }
        Ok(Some(array))
    }

    fn row_count(&self) -> std::result::Result<i64, Exception> {
        Ok(self.row_count)
    }

    fn column_count(&self) -> std::result::Result<usize, Exception> {
        Ok(self.columns.as_ref().map_or(0, Vec::len))
    }

    fn free(&mut self) {
        self.columns = None;
        self.rows.clear();
    }

    fn get_column_name(&self, index: i64) -> Option<std::result::Result<PhpString, Exception>> {
        let Some(columns) = &self.columns else {
            return Some(Err(Exception::invalid_column_index(index, None)));
        };
        // `mysqli_result::fetch_field_direct()`.
        let value_error = |message: &str| {
            Err(Exception::invalid_column_index(
                index,
                Some(Exception::new(
                    Exception::VALUE_ERROR,
                    format!("mysqli_result::fetch_field_direct(): Argument #1 ($index) {message}"),
                )),
            ))
        };
        if index < 0 {
            return Some(value_error("must be greater than or equal to 0"));
        }
        Some(
            match usize::try_from(index).ok().and_then(|i| columns.get(i)) {
                Some(name) => Ok(name.clone()),
                None => value_error("must be less than the number of fields for this result set"),
            },
        )
    }

    fn class(&self) -> &'static str {
        "Doctrine\\DBAL\\Driver\\Mysqli\\Result"
    }
}
