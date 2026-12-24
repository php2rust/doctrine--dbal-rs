//! `Doctrine\DBAL\Driver\IBMDB2\Connection`, over PHP's `ibm_db2`.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/IBMDB2/Connection.php

use std::sync::{Arc, Mutex};

use php2rs_compatibility_tools::value::{PhpString, Value};

use super::cli::CliConnection;
use super::exception::{connection_error, last_statement_error, prepare_failed};
use super::statement::Statement;
use crate::Exception;
use crate::driver::{
    BoxFuture, Connection as DriverConnection, NativeConnection, Result as DriverResult,
    Statement as DriverStatement,
};

/// `Doctrine\DBAL\Driver\IBMDB2\Connection`.
pub(super) struct Connection {
    connection: Arc<CliConnection>,
}

impl Connection {
    pub(super) fn new(connection: Arc<CliConnection>) -> Self {
        Self { connection }
    }

    /// `prepare()`: `db2_prepare()`, whose failure is its warning.
    fn prepare_now(&self, sql: &str) -> Result<Statement, Exception> {
        let statement = self.connection.prepare(sql).map_err(|_| prepare_failed())?;
        Ok(Statement::new(Arc::new(Mutex::new(statement))))
    }
}

/// `"'" . db2_escape_string($value) . "'"`: the extension doubles the
/// single quotes.
pub(crate) fn quote(value: &[u8]) -> PhpString {
    let mut quoted = Vec::with_capacity(value.len() + 2);
    quoted.push(b'\'');
    for &byte in value {
        if byte == b'\'' {
            quoted.push(b'\'');
        }
        quoted.push(byte);
    }
    quoted.push(b'\'');
    PhpString::from(quoted)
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
            Ok(Box::new(statement.execute_now()?) as Box<dyn DriverResult>)
        })
    }

    fn quote(&self, value: &[u8]) -> PhpString {
        quote(value)
    }

    /// `db2_exec()` and `db2_num_rows()`.
    fn exec<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<i64, Exception>> {
        Box::pin(async move {
            self.connection
                .exec(sql)
                .map_err(|error| last_statement_error(&error))
        })
    }

    /// `db2_last_insert_id()`.
    fn last_insert_id(&self) -> BoxFuture<'_, Result<Value, Exception>> {
        Box::pin(async move {
            match self.connection.last_insert_id() {
                Ok(Some(id)) => Ok(Value::String(PhpString::from(id))),
                Ok(None) | Err(_) => Err(Exception::no_identity_value(None)),
            }
        })
    }

    fn begin_transaction(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Box::pin(async move {
            self.connection
                .set_autocommit(false)
                .map_err(|error| connection_error(&error))
        })
    }

    fn commit(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Box::pin(async move {
            self.connection
                .commit()
                .map_err(|error| connection_error(&error))?;
            self.connection
                .set_autocommit(true)
                .map_err(|error| connection_error(&error))
        })
    }

    fn roll_back(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Box::pin(async move {
            self.connection
                .rollback()
                .map_err(|error| connection_error(&error))?;
            self.connection
                .set_autocommit(true)
                .map_err(|error| connection_error(&error))
        })
    }

    /// `db2_server_info()->DBMS_VER`.
    fn get_server_version(&self) -> BoxFuture<'_, Result<String, Exception>> {
        Box::pin(async move {
            self.connection
                .server_version()
                .map_err(|error| connection_error(&error))
        })
    }

    /// The `ibm_db2` connection resource: the connection.
    fn get_native_connection(&self) -> NativeConnection {
        Arc::clone(&self.connection) as NativeConnection
    }
}
