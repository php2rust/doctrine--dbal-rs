//! `Doctrine\DBAL\Driver\PgSQL\Connection`, over PHP's `pgsql`.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PgSQL/Connection.php

use std::sync::{Arc, Mutex};

use php2rs_compatibility_tools::value::{PhpString, Value};

use super::convert_parameters::ConvertParameters;
use super::result::Result as PgSqlResult;
use super::statement::Statement;
use super::{PgSql, exception, lock, uniqid};
use crate::Exception;
use crate::driver::pdo_pgsql::libpq::{PGRES_EMPTY_QUERY, PgError, PgResult};
use crate::driver::{
    BoxFuture, Connection as DriverConnection, NativeConnection, Result as DriverResult,
    Statement as DriverStatement,
};
use crate::sql::Parser;

/// `PQescapeLiteral()`: the value up to its first NUL byte in single
/// quotes, quotes doubled; with a backslash, the backslashes are doubled
/// too and the literal is ` E'...'`.
pub(super) fn escape_literal(value: &[u8]) -> Vec<u8> {
    escape(value, b'\'')
}

/// `PQescapeIdentifier()`: the name in double quotes, double quotes
/// doubled.
pub(super) fn escape_identifier(value: &[u8]) -> Vec<u8> {
    escape(value, b'"')
}

fn escape(value: &[u8], quote: u8) -> Vec<u8> {
    let end = value.iter().position(|&b| b == 0).unwrap_or(value.len());
    let value = &value[..end];
    let literal = quote == b'\'';
    let mut escaped = Vec::with_capacity(value.len() + 4);
    if literal && value.contains(&b'\\') {
        escaped.extend_from_slice(b" E");
    }
    escaped.push(quote);
    for &byte in value {
        if byte == quote || (literal && byte == b'\\') {
            escaped.push(byte);
        }
        escaped.push(byte);
    }
    escaped.push(quote);
    escaped
}

/// A result as `pg_get_result()` gives it: an empty query is a result
/// without fields, not an error.
pub(super) fn result_of(outcome: Result<PgResult, PgError>) -> Result<PgResult, Exception> {
    match outcome {
        Ok(result) => Ok(result),
        Err(error) if error.status == PGRES_EMPTY_QUERY && error.message.is_empty() => {
            Ok(PgResult::default())
        }
        Err(error) => Err(exception::from_error(&error)),
    }
}

/// `Doctrine\DBAL\Driver\PgSQL\Connection`.
pub(super) struct Connection {
    connection: Arc<Mutex<PgSql>>,
}

impl Connection {
    pub(super) fn new(connection: Arc<Mutex<PgSql>>) -> Self {
        Self { connection }
    }

    /// `query($sql)`: `pg_send_query()` and the first result.
    fn query_now(&self, sql: &str) -> Result<PgSqlResult, Exception> {
        let mut native = lock(&self.connection);
        native.start_send()?;
        let results = native
            .connection
            .exec_all(sql)
            .map_err(|e| exception::last_error(&e.message))?;
        let mut results = results.into_iter();
        let first = results.next().unwrap_or_else(|| Ok(PgResult::default()));
        native.pending = results.collect();
        drop(native);
        Ok(PgSqlResult::new(result_of(first)?))
    }

    /// `exec($sql)`: the row count of `query($sql)`.
    pub(super) fn exec_now(&self, sql: &str) -> Result<i64, Exception> {
        DriverResult::row_count(&self.query_now(sql)?)
    }
}

impl DriverConnection for Connection {
    fn prepare<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverStatement>, Exception>> {
        Box::pin(async move {
            let mut visitor = ConvertParameters::new();
            let Ok(()) = Parser::new(false).parse(sql.as_bytes(), &mut visitor);
            let name = uniqid();
            let converted = String::from_utf8_lossy(&visitor.get_sql()).into_owned();

            let mut native = lock(&self.connection);
            native.start_send()?;
            native
                .connection
                .prepare(&name, &converted)
                .map_err(|e| exception::from_error(&e))?;
            drop(native);

            Ok(Box::new(Statement::new(
                Arc::clone(&self.connection),
                name,
                visitor.get_parameter_map().to_vec(),
            )) as Box<dyn DriverStatement>)
        })
    }

    fn query<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverResult>, Exception>> {
        Box::pin(async move { Ok(Box::new(self.query_now(sql)?) as Box<dyn DriverResult>) })
    }

    fn quote(&self, value: &[u8]) -> PhpString {
        PhpString::from(escape_literal(value))
    }

    fn exec<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<i64, Exception>> {
        Box::pin(async move { self.exec_now(sql) })
    }

    fn last_insert_id(&self) -> BoxFuture<'_, Result<Value, Exception>> {
        Box::pin(async move {
            match self.query_now("SELECT LASTVAL()") {
                Ok(mut result) => {
                    Ok(DriverResult::fetch_one(&mut result)?.unwrap_or(Value::Bool(false)))
                }
                Err(e) if e.sql_state() == Some("55000") => {
                    Err(Exception::no_identity_value(Some(e)))
                }
                Err(e) => Err(e),
            }
        })
    }

    fn begin_transaction(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Box::pin(async move { self.exec_now("BEGIN").map(drop) })
    }

    fn commit(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Box::pin(async move { self.exec_now("COMMIT").map(drop) })
    }

    fn roll_back(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Box::pin(async move { self.exec_now("ROLLBACK").map(drop) })
    }

    fn get_server_version(&self) -> BoxFuture<'_, Result<String, Exception>> {
        Box::pin(async move {
            Ok(lock(&self.connection)
                .connection
                .parameter_status("server_version")
                .unwrap_or_default()
                .to_owned())
        })
    }

    /// PHP's `PgSql\Connection`: the mutex that holds the connection.
    fn get_native_connection(&self) -> NativeConnection {
        Arc::clone(&self.connection) as NativeConnection
    }
}

#[cfg(test)]
mod tests {
    use super::{escape_identifier, escape_literal};

    #[test]
    fn escapes_as_libpq() {
        assert_eq!(escape_literal(b"it's"), b"'it''s'");
        assert_eq!(escape_literal(b"a\\b"), b" E'a\\\\b'");
        assert_eq!(escape_literal(b"a\0b"), b"'a'");
        assert_eq!(escape_identifier(b"dbal\"1"), b"\"dbal\"\"1\"");
    }
}
