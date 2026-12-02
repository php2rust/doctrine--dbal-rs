//! `Doctrine\DBAL\Driver\Mysqli\Connection`, over PHP's `mysqli`.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/Mysqli/Connection.php

use std::sync::{Arc, Mutex};

use mysql::prelude::Queryable as _;
use php_value::{PhpString, Value};

use super::exception::{self, SqlException};
use super::statement::Statement;
use super::{Mysqli, lock};
use crate::Exception;
use crate::driver::pdo_mysql::escape;
use crate::driver::{
    BoxFuture, Connection as DriverConnection, NativeConnection, Result as DriverResult,
    Statement as DriverStatement,
};

/// `Doctrine\DBAL\Driver\Mysqli\Connection`.
pub(super) struct Connection {
    connection: Arc<Mutex<Mysqli>>,
    /// `mysqli::get_server_info()`, read when connecting.
    server_version: String,
}

impl Connection {
    /// The connection can be only instantiated by its driver.
    pub(super) fn new(connection: Arc<Mutex<Mysqli>>, server_version: String) -> Self {
        Self {
            connection,
            server_version,
        }
    }

    /// `mysqli::prepare()`; an error is `ConnectionError`.
    fn prepare_now(&self, sql: &str) -> Result<Statement, Exception> {
        let mut native = lock(&self.connection);
        let statement = native.connection.prep(sql).map_err(|e| {
            native.insert_id = 0;
            exception::connection_error(SqlException::from_mysql(&e, 2006))
        })?;
        drop(native);
        Ok(Statement::new(Arc::clone(&self.connection), statement))
    }
}

/// Whether the SQL has a `;` before its end (trailing `;` and spaces
/// aside): SQL the server reads as several statements, unless the `;` is
/// quoted.
fn has_inner_semicolon(sql: &str) -> bool {
    sql.trim_end_matches(|c: char| c == ';' || c.is_ascii_whitespace())
        .contains(';')
}

/// `mysqli::query()`: the SQL as text; the affected rows, or the number
/// of rows of a result set (mysqli stores it).
fn query(native: &mut Mysqli, sql: &str) -> Result<i64, SqlException> {
    native.insert_id = 0;
    if has_inner_semicolon(sql) {
        // mysqli does not enable several statements: the server refuses
        // them with a syntax error, which its prepare gives too. A
        // statement the server cannot prepare runs as text.
        match native.connection.prep(sql) {
            Ok(statement) => {
                let _ = native.connection.close(statement);
            }
            Err(mysql::Error::MySqlError(error)) if error.code == 1064 => {
                return Err(SqlException::from_mysql(
                    &mysql::Error::MySqlError(error),
                    2006,
                ));
            }
            Err(_) => {}
        }
    }
    let mut result = native
        .connection
        .query_iter(sql)
        .map_err(|e| SqlException::from_mysql(&e, 2006))?;
    let mut affected_rows = 0u64;
    let mut insert_id = 0u64;
    if let Some(set) = result.iter() {
        let returns_rows = !set.columns().as_ref().is_empty();
        affected_rows = set.affected_rows();
        insert_id = set.last_insert_id().unwrap_or(0);
        let mut rows = 0u64;
        for row in set {
            row.map_err(|e| SqlException::from_mysql(&e, 2006))?;
            rows += 1;
        }
        if returns_rows {
            affected_rows = rows;
        }
    }
    drop(result);
    native.insert_id = insert_id;
    Ok(i64::try_from(affected_rows).unwrap_or(i64::MAX))
}

impl DriverConnection for Connection {
    fn prepare<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverStatement>, Exception>> {
        Box::pin(async move { Ok(Box::new(self.prepare_now(sql)?) as Box<dyn DriverStatement>) })
    }

    fn query<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverResult>, Exception>> {
        Box::pin(async move {
            let mut statement = self.prepare_now(sql)?;
            statement.execute_now()
        })
    }

    fn quote(&self, value: &[u8]) -> PhpString {
        let mut quoted = vec![b'\''];
        quoted.extend(escape(value));
        quoted.push(b'\'');
        PhpString::from(quoted)
    }

    fn exec<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<i64, Exception>> {
        Box::pin(async move {
            if sql.is_empty() {
                return Err(Exception::new(
                    Exception::VALUE_ERROR,
                    "mysqli::query(): Argument #1 ($query) must not be empty",
                ));
            }
            query(&mut lock(&self.connection), sql).map_err(exception::connection_error)
        })
    }

    fn last_insert_id(&self) -> BoxFuture<'_, Result<Value, Exception>> {
        Box::pin(async move {
            let insert_id = lock(&self.connection).insert_id;
            if insert_id == 0 {
                return Err(Exception::no_identity_value(None));
            }
            Ok(i64::try_from(insert_id).map_or_else(
                |_| Value::String(PhpString::from(insert_id.to_string())),
                Value::Int,
            ))
        })
    }

    fn begin_transaction(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Box::pin(async move {
            query(&mut lock(&self.connection), "START TRANSACTION")
                .map(drop)
                .map_err(exception::connection_error)
        })
    }

    fn commit(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Box::pin(async move {
            query(&mut lock(&self.connection), "COMMIT")
                .map(drop)
                .map_err(exception::connection_error)
        })
    }

    fn roll_back(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Box::pin(async move {
            query(&mut lock(&self.connection), "ROLLBACK")
                .map(drop)
                .map_err(exception::connection_error)
        })
    }

    fn get_server_version(&self) -> BoxFuture<'_, Result<String, Exception>> {
        Box::pin(async move { Ok(self.server_version.clone()) })
    }

    /// PHP's `mysqli` object: the mutex that holds the `mysql` crate's
    /// connection.
    fn get_native_connection(&self) -> NativeConnection {
        Arc::clone(&self.connection) as NativeConnection
    }
}

#[cfg(test)]
mod tests {
    use super::has_inner_semicolon;

    #[test]
    fn finds_several_statements() {
        assert!(!has_inner_semicolon("SELECT 1"));
        assert!(!has_inner_semicolon("SELECT 1;"));
        assert!(!has_inner_semicolon("SELECT 1; "));
        assert!(has_inner_semicolon("SELECT 1; SELECT 2"));
        assert!(has_inner_semicolon("SELECT ';'"));
    }
}
