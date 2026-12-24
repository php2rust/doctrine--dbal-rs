//! `Doctrine\DBAL\Driver\SQLite3\Result`, over PHP's `SQLite3Result`: a
//! fetch steps the statement again from its start after `query()` or
//! `execute()` reset it, and again after the last row.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/SQLite3/Result.php

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};

use super::{Prepared, Sqlite3, exception, lock, run_all};
use crate::Exception;
use crate::driver::Result as DriverResult;
use crate::driver::pdo_sqlite::Bound;

/// PHP's `SQLite3Result`: the statement, its arguments, and the rows of
/// the run being fetched (`None` when the statement is reset).
struct Sqlite3ResultHandle {
    connection: Arc<Mutex<Sqlite3>>,
    prepared: Prepared,
    arguments: Vec<(usize, Bound)>,
    rows: Option<VecDeque<Vec<Value>>>,
}

impl Sqlite3ResultHandle {
    /// `fetchArray()`: the next row, or `None` (`false`) after the last
    /// one, which resets the statement. An error is the extension's
    /// `SQLite3Exception`, which the driver lets through.
    fn fetch_array(&mut self) -> std::result::Result<Option<Vec<Value>>, Exception> {
        if self.rows.is_none() {
            let rows = run_all(
                &lock(&self.connection).connection,
                &self.prepared,
                &self.arguments,
            )
            .map_err(|e| exception::failed(Some("Unable to execute statement"), &e))?;
            self.rows = Some(rows.into());
        }
        let row = self.rows.as_mut().and_then(VecDeque::pop_front);
        if row.is_none() {
            self.rows = None;
        }
        Ok(row)
    }
}

/// `Doctrine\DBAL\Driver\SQLite3\Result`.
pub(super) struct Result {
    result: Option<Sqlite3ResultHandle>,
    changes: i64,
}

impl Result {
    /// The result can be only instantiated by its driver connection or
    /// statement.
    pub(super) fn new(
        connection: Arc<Mutex<Sqlite3>>,
        prepared: Prepared,
        arguments: Vec<(usize, Bound)>,
        changes: i64,
    ) -> Self {
        Self {
            result: Some(Sqlite3ResultHandle {
                connection,
                prepared,
                arguments,
                rows: None,
            }),
            changes,
        }
    }
}

impl DriverResult for Result {
    fn fetch_numeric(&mut self) -> std::result::Result<Option<PhpArray>, Exception> {
        let Some(result) = self.result.as_mut() else {
            return Ok(None);
        };

        Ok(result.fetch_array()?.map(PhpArray::list))
    }

    fn fetch_associative(&mut self) -> std::result::Result<Option<PhpArray>, Exception> {
        let Some(result) = self.result.as_mut() else {
            return Ok(None);
        };

        let Some(row) = result.fetch_array()? else {
            return Ok(None);
        };
        let mut array = PhpArray::new();
        for (name, value) in result.prepared.columns.iter().zip(row) {
            array.insert(Key::from(name.clone()), value);
        }
        Ok(Some(array))
    }

    fn row_count(&self) -> std::result::Result<i64, Exception> {
        Ok(self.changes)
    }

    fn column_count(&self) -> std::result::Result<usize, Exception> {
        Ok(self
            .result
            .as_ref()
            .map_or(0, |result| result.prepared.columns.len()))
    }

    fn get_column_name(&self, index: i64) -> Option<std::result::Result<PhpString, Exception>> {
        let name = self.result.as_ref().and_then(|result| {
            usize::try_from(index)
                .ok()
                .and_then(|index| result.prepared.columns.get(index))
        });

        Some(
            name.cloned()
                .ok_or_else(|| Exception::invalid_column_index(index, None)),
        )
    }

    fn free(&mut self) {
        // finalize()
        self.result = None;
    }

    fn class(&self) -> &'static str {
        "Doctrine\\DBAL\\Driver\\SQLite3\\Result"
    }
}
