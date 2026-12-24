//! `Doctrine\DBAL\Driver\IBMDB2\Result`: `db2_fetch_array()` and
//! `db2_fetch_assoc()` on the statement resource, which reads the rows
//! from the server as it goes.
//!
//! Values come back as `ibm_db2` gives them: `SMALLINT` and `INTEGER` as
//! `int`, `REAL`, `FLOAT` and `DOUBLE` as `float`, `BOOLEAN` as `bool`,
//! anything else as a string (`BIGINT` and decimals as text), up to its
//! first NUL byte; `NULL` as `null`. A fetch error leaves an empty
//! `SQLSTATE`; a fetch on a statement without a result set fails with an
//! empty message.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/IBMDB2/Result.php

use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};

use super::cli::{Cell, SharedStatement, lock};
use super::exception::statement_error;
use crate::Exception;
use crate::driver::{FetchUtils, Result as DriverResult};

/// A fetched row: the column names and the values.
type NamedRow = (Vec<String>, Vec<Cell>);

/// A value as `db2_fetch_array()` gives it.
fn value(cell: Cell) -> Value {
    match cell {
        Cell::Null => Value::Null,
        Cell::Int(int) => Value::Int(int),
        Cell::Float(float) => Value::Float(float),
        Cell::Bool(bool) => Value::Bool(bool),
        Cell::Bytes(bytes) => Value::String(PhpString::from(bytes)),
    }
}

/// `Doctrine\DBAL\Driver\IBMDB2\Result`.
pub(super) struct Result {
    statement: SharedStatement,
}

impl Result {
    pub(super) fn new(statement: SharedStatement) -> Self {
        Self { statement }
    }

    /// The next row, with the column names; `false` past the last row
    /// (`SQLSTATE` `02000`), `StatementError` otherwise.
    fn next_row(&self) -> std::result::Result<Option<NamedRow>, Exception> {
        let mut statement = lock(&self.statement);
        if statement.no_result_set() {
            return Err(statement_error(String::new(), String::new()));
        }
        match statement.fetch() {
            Ok(Some(cells)) => {
                let names = statement
                    .columns()
                    .iter()
                    .map(|column| column.name.clone())
                    .collect();
                Ok(Some((names, cells)))
            }
            Ok(None) => Ok(None),
            Err(error) => Err(statement_error(error.message, String::new())),
        }
    }
}

impl DriverResult for Result {
    fn fetch_numeric(&mut self) -> std::result::Result<Option<PhpArray>, Exception> {
        Ok(self
            .next_row()?
            .map(|(_, cells)| PhpArray::list(cells.into_iter().map(value))))
    }

    fn fetch_associative(&mut self) -> std::result::Result<Option<PhpArray>, Exception> {
        Ok(self.next_row()?.map(|(names, cells)| {
            let mut array = PhpArray::new();
            for (name, cell) in names.into_iter().zip(cells) {
                array.insert(Key::from(PhpString::from(name)), value(cell));
            }
            array
        }))
    }

    fn fetch_one(&mut self) -> std::result::Result<Option<Value>, Exception> {
        FetchUtils::fetch_one(self)
    }

    fn fetch_all_numeric(&mut self) -> std::result::Result<Vec<PhpArray>, Exception> {
        FetchUtils::fetch_all_numeric(self)
    }

    fn fetch_all_associative(&mut self) -> std::result::Result<Vec<PhpArray>, Exception> {
        FetchUtils::fetch_all_associative(self)
    }

    fn fetch_first_column(&mut self) -> std::result::Result<Vec<Value>, Exception> {
        FetchUtils::fetch_first_column(self)
    }

    /// `db2_num_rows()`: `-1` for a query.
    fn row_count(&self) -> std::result::Result<i64, Exception> {
        Ok(lock(&self.statement).row_count())
    }

    /// `db2_num_fields()`.
    fn column_count(&self) -> std::result::Result<usize, Exception> {
        Ok(lock(&self.statement).columns().len())
    }

    /// `db2_field_name()`.
    fn get_column_name(&self, index: i64) -> Option<std::result::Result<PhpString, Exception>> {
        let statement = lock(&self.statement);
        let column = usize::try_from(index)
            .ok()
            .and_then(|index| statement.columns().get(index));
        Some(
            column
                .map(|column| PhpString::from(column.name.as_str()))
                .ok_or_else(|| Exception::invalid_column_index(index, None)),
        )
    }

    /// `db2_free_result()`.
    fn free(&mut self) {
        lock(&self.statement).free();
    }

    fn class(&self) -> &'static str {
        "Doctrine\\DBAL\\Driver\\IBMDB2\\Result"
    }
}
