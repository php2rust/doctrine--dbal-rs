//! `Doctrine\DBAL\Driver\SQLite3\Connection`.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/SQLite3/Connection.php

use std::sync::{Arc, Mutex};

use php2rs_compatibility_tools::value::{PhpString, Value};

use super::result::Result as Sqlite3Result;
use super::statement::Statement;
use super::{Sqlite3, assertion_error, exception, lock, prepare, step_once};
use crate::Exception;
use crate::driver::blocking::blocking;
use crate::driver::pdo_sqlite::changes;
use crate::driver::{
    BoxFuture, Connection as DriverConnection, NativeConnection, Result as DriverResult,
    Statement as DriverStatement,
};

/// `Doctrine\DBAL\Driver\SQLite3\Connection`.
pub(super) struct Connection {
    connection: Arc<Mutex<Sqlite3>>,
}

impl Connection {
    /// The connection can be only instantiated by its driver.
    pub(super) fn new(connection: Arc<Mutex<Sqlite3>>) -> Self {
        Self { connection }
    }

    /// `exec($sql)` without the async wrapper.
    fn exec_now(&self, sql: &str) -> Result<i64, Exception> {
        let native = lock(&self.connection);
        native
            .connection
            .execute_batch(sql)
            .map_err(|e| exception::new(exception::failed(None, &e)))?;

        Ok(changes(&native.connection))
    }
}

impl DriverConnection for Connection {
    fn prepare<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverStatement>, Exception>> {
        blocking(move || {
            let statement =
                prepare(&lock(&self.connection).connection, sql).map_err(exception::new)?;

            let Some(statement) = statement else {
                return Err(assertion_error("$statement !== false"));
            };

            Ok(
                Box::new(Statement::new(Arc::clone(&self.connection), statement))
                    as Box<dyn DriverStatement>,
            )
        })
    }

    fn query<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverResult>, Exception>> {
        blocking(move || {
            let native = lock(&self.connection);
            let result = prepare(&native.connection, sql).map_err(exception::new)?;

            let Some(prepared) = result else {
                return Err(assertion_error("$result !== false"));
            };
            step_once(&native.connection, &prepared, &[]).map_err(|e| {
                exception::new(exception::failed(Some("Unable to execute statement"), &e))
            })?;
            let changes = changes(&native.connection);

            Ok(Box::new(Sqlite3Result::new(
                Arc::clone(&self.connection),
                prepared,
                Vec::new(),
                changes,
            )) as Box<dyn DriverResult>)
        })
    }

    fn quote(&self, value: &[u8]) -> Result<PhpString, Exception> {
        // sprintf('\'%s\'', SQLite3::escapeString($value)): sqlite3_mprintf("%q"),
        // which ends the text at the first NUL byte.
        let end = value.iter().position(|&b| b == 0).unwrap_or(value.len());
        let mut quoted = vec![b'\''];
        for &byte in &value[..end] {
            if byte == b'\'' {
                quoted.push(b'\'');
            }
            quoted.push(byte);
        }
        quoted.push(b'\'');
        Ok(PhpString::from(quoted))
    }

    fn exec<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<i64, Exception>> {
        blocking(move || self.exec_now(sql))
    }

    fn last_insert_id(&self) -> BoxFuture<'_, Result<Value, Exception>> {
        blocking(move || {
            let value = lock(&self.connection).connection.last_insert_rowid();

            if value == 0 {
                return Err(Exception::no_identity_value(None));
            }

            Ok(Value::Int(value))
        })
    }

    fn begin_transaction(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || self.exec_now("BEGIN").map(|_| ()))
    }

    fn commit(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || self.exec_now("COMMIT").map(|_| ()))
    }

    fn roll_back(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || self.exec_now("ROLLBACK").map(|_| ()))
    }

    fn get_native_connection(&self) -> NativeConnection {
        Arc::clone(&self.connection) as NativeConnection
    }

    fn get_server_version(&self) -> BoxFuture<'_, Result<String, Exception>> {
        // SQLite3::version()['versionString'].
        Box::pin(async move { Ok(rusqlite::version().to_owned()) })
    }
}
