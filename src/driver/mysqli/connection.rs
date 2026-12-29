//! `Doctrine\DBAL\Driver\Mysqli\Connection`, over PHP's `mysqli`.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/Mysqli/Connection.php

use std::sync::{Arc, Mutex};

use mysql::prelude::Queryable as _;
use php2rs_compatibility_tools::value::{PhpString, Value};

use super::exception::{self, SqlException};
use super::statement::Statement;
use super::{Mysqli, lock};
use crate::Exception;
use crate::driver::blocking::blocking;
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
        if has_named_parameter(sql.as_bytes()) {
            // The server refuses `:name`; the `mysql` crate would rewrite
            // it as `?`. Its own prepare gives the server's error.
            native.insert_id = 0;
            let mut text = b"PREPARE dbal_mysqli_check FROM '".to_vec();
            text.extend(native.charset.escape(sql.as_bytes()));
            text.push(b'\'');
            // Escaped for a character set such as `gbk`, the SQL can stop
            // being UTF-8. It cannot be sent as it is then, and the server
            // is not asked.
            if let Ok(text) = String::from_utf8(text) {
                if let Err(e) = native.connection.query_drop(text) {
                    return Err(exception::connection_error(SqlException::from_mysql(
                        &e, 2006,
                    )));
                }
                let _ = native
                    .connection
                    .query_drop("DEALLOCATE PREPARE dbal_mysqli_check");
            }
            return Err(Exception::new(
                Exception::UNSUPPORTED,
                "SQL with a `:name` outside quotes, which the mysql crate reads as a named parameter",
            ));
        }
        let statement = native.connection.prep(sql).map_err(|e| {
            native.insert_id = 0;
            exception::connection_error(SqlException::from_mysql(&e, 2006))
        })?;
        drop(native);
        Ok(Statement::new(Arc::clone(&self.connection), statement))
    }
}

/// Whether the `mysql` crate reads a named parameter in the SQL (its
/// `ParsedNamedParams` rule): a `:` and a lowercase letter or `_`, outside
/// quotes and comments.
fn has_named_parameter(sql: &[u8]) -> bool {
    let mut i = 0;
    while i < sql.len() {
        match sql[i] {
            b':' if matches!(sql.get(i + 1), Some(b'a'..=b'z' | b'_')) => return true,
            quote @ (b'\'' | b'"') => {
                i += 1;
                while i < sql.len() && sql[i] != quote {
                    if sql[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'`' => {
                i += 1;
                while i < sql.len() && sql[i] != b'`' {
                    i += 1;
                }
            }
            b'#' => {
                while i < sql.len() && sql[i] != b'\n' {
                    i += 1;
                }
            }
            b'-' if sql.get(i + 1) == Some(&b'-')
                && sql
                    .get(i + 2)
                    .is_some_and(|c| c.is_ascii_whitespace() && *c != b'\n') =>
            {
                while i < sql.len() && sql[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if sql.get(i + 1) == Some(&b'*')
                && !matches!(sql.get(i + 2), Some(b'!' | b'+')) =>
            {
                i += 2;
                while i + 1 < sql.len() && !(sql[i] == b'*' && sql[i + 1] == b'/') {
                    i += 1;
                }
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    false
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
        blocking(move || Ok(Box::new(self.prepare_now(sql)?) as Box<dyn DriverStatement>))
    }

    fn query<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverResult>, Exception>> {
        blocking(move || self.prepare_now(sql)?.execute_now())
    }

    fn quote(&self, value: &[u8]) -> Result<PhpString, Exception> {
        let native = lock(&self.connection);
        Ok(PhpString::from(
            native
                .charset
                .quote(value, native.connection.no_backslash_escape()),
        ))
    }

    fn exec<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<i64, Exception>> {
        blocking(move || {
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
        blocking(move || {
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
        blocking(move || {
            query(&mut lock(&self.connection), "START TRANSACTION")
                .map(drop)
                .map_err(exception::connection_error)
        })
    }

    fn commit(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            query(&mut lock(&self.connection), "COMMIT")
                .map(drop)
                .map_err(exception::connection_error)
        })
    }

    fn roll_back(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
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
    use super::{has_inner_semicolon, has_named_parameter};

    #[test]
    fn finds_named_parameters() {
        assert!(has_named_parameter(b"SELECT :foo"));
        assert!(has_named_parameter(b"SELECT ?, :_a"));
        assert!(!has_named_parameter(b"SELECT ':foo', ?"));
        assert!(!has_named_parameter(b"SET @a := 1"));
        assert!(!has_named_parameter(b"SELECT 1 -- :foo\n"));
        assert!(!has_named_parameter(b"SELECT /* :foo */ 1"));
        assert!(!has_named_parameter(b"SELECT `:foo`"));
        assert!(!has_named_parameter(b"SELECT :Foo"));
    }

    #[test]
    fn finds_several_statements() {
        assert!(!has_inner_semicolon("SELECT 1"));
        assert!(!has_inner_semicolon("SELECT 1;"));
        assert!(!has_inner_semicolon("SELECT 1; "));
        assert!(has_inner_semicolon("SELECT 1; SELECT 2"));
        assert!(has_inner_semicolon("SELECT ';'"));
    }
}
