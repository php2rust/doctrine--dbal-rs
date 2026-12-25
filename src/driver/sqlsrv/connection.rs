//! `Doctrine\DBAL\Driver\SQLSrv\Connection`, over PHP's sqlsrv.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/SQLSrv/Connection.php

use std::sync::{Arc, Mutex};

use php2rs_compatibility_tools::value::{PhpString, Value};

use super::exception::error;
use super::lock;
use super::result::Result as SqlSrvResult;
use super::statement::Statement;
use crate::Exception;
use crate::driver::abstract_sqlserver_driver::odbc::{OdbcConnection, Outcome};
use crate::driver::blocking::blocking;
use crate::driver::{
    BoxFuture, Connection as DriverConnection, NativeConnection, Result as DriverResult,
    Statement as DriverStatement,
};

/// `Doctrine\DBAL\Driver\SQLSrv\Connection`.
pub(super) struct Connection {
    connection: Arc<Mutex<OdbcConnection>>,
}

impl Connection {
    pub(super) fn new(connection: Arc<Mutex<OdbcConnection>>) -> Self {
        Self { connection }
    }

    fn query_now(&self, sql: &str) -> Result<SqlSrvResult, Exception> {
        Statement::new(Arc::clone(&self.connection), sql)?.execute_now()
    }
}

/// `"'" . str_replace("'", "''", $value) . "'"`.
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
        blocking(move || {
            Ok(Box::new(Statement::new(Arc::clone(&self.connection), sql)?)
                as Box<dyn DriverStatement>)
        })
    }

    fn query<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverResult>, Exception>> {
        blocking(move || Ok(Box::new(self.query_now(sql)?) as Box<dyn DriverResult>))
    }

    fn quote(&self, value: &[u8]) -> PhpString {
        quote(value)
    }

    /// `sqlsrv_query()` and `sqlsrv_rows_affected()` of its first result:
    /// `-1` for a result set or a statement without a row count.
    fn exec<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<i64, Exception>> {
        blocking(move || {
            let execution = lock(&self.connection)
                .exec_direct(sql)
                .map_err(|diags| error(&diags))?;
            Ok(match execution.outcome {
                Outcome::Count(count) => i64::try_from(count).unwrap_or(i64::MAX),
                Outcome::Rows(_) | Outcome::Nothing => -1,
            })
        })
    }

    fn last_insert_id(&self) -> BoxFuture<'_, Result<Value, Exception>> {
        blocking(move || {
            let mut result = self.query_now("SELECT @@IDENTITY")?;
            match DriverResult::fetch_one(&mut result)? {
                None | Some(Value::Null) => Err(Exception::no_identity_value(None)),
                Some(value) => Ok(value),
            }
        })
    }

    fn begin_transaction(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            lock(&self.connection)
                .begin()
                .map_err(|diags| error(&diags))
        })
    }

    fn commit(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            lock(&self.connection)
                .commit()
                .map_err(|diags| error(&diags))
        })
    }

    fn roll_back(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            lock(&self.connection)
                .rollback()
                .map_err(|diags| error(&diags))
        })
    }

    /// `sqlsrv_server_info()['SQLServerVersion']`.
    fn get_server_version(&self) -> BoxFuture<'_, Result<String, Exception>> {
        blocking(move || {
            lock(&self.connection)
                .server_version()
                .map_err(|diags| error(&diags))
        })
    }

    /// The sqlsrv connection resource: the mutex that holds the connection.
    fn get_native_connection(&self) -> NativeConnection {
        Arc::clone(&self.connection) as NativeConnection
    }
}
