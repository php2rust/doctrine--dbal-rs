//! `Doctrine\DBAL\Driver\PDO\SQLSrv\Connection`: `PDO\Connection` on a
//! `pdo_sqlsrv` `PDO`.
//!
//! `exec()` gives the row count of the SQL's last statement (`0` for a
//! result set or a statement without one); `query()` and `prepare()` run
//! through `sp_prepexec`, as `pdo_sqlsrv` prepares every statement.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PDO/SQLSrv/Connection.php

use std::sync::Arc;

use php2rs_compatibility_tools::value::{PhpString, Value};

use super::statement::Statement;
use super::{Pdo, pdo_exception};
use crate::Exception;
use crate::driver::blocking::blocking;
use crate::driver::{
    BoxFuture, Connection as DriverConnection, NativeConnection, Result as DriverResult,
    Statement as DriverStatement,
};

/// PDO's `ValueError` for an empty statement.
fn empty_statement(method: &str, parameter: &str) -> Exception {
    Exception::new(
        Exception::VALUE_ERROR,
        format!("PDO::{method}(): Argument #1 (${parameter}) must not be empty"),
    )
}

/// `Doctrine\DBAL\Driver\PDO\SQLSrv\Connection`.
pub(super) struct Connection {
    pdo: Arc<Pdo>,
}

impl Connection {
    pub(super) fn new(pdo: Arc<Pdo>) -> Self {
        Self { pdo }
    }
}

impl DriverConnection for Connection {
    fn prepare<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverStatement>, Exception>> {
        blocking(move || {
            if sql.is_empty() {
                return Err(empty_statement("prepare", "query"));
            }
            Ok(Box::new(Statement::new(Arc::clone(&self.pdo), sql)) as Box<dyn DriverStatement>)
        })
    }

    fn query<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverResult>, Exception>> {
        blocking(move || {
            if sql.is_empty() {
                return Err(empty_statement("query", "query"));
            }
            let statement = Statement::new(Arc::clone(&self.pdo), sql);
            Ok(Box::new(statement.execute_now()?) as Box<dyn DriverResult>)
        })
    }

    /// `PDO::quote()`: `'` doubled, in quotes.
    fn quote(&self, value: &[u8]) -> PhpString {
        crate::driver::sqlsrv::connection::quote(value)
    }

    /// `PDO::exec()`: the row count of the last statement.
    fn exec<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<i64, Exception>> {
        blocking(move || {
            if sql.is_empty() {
                return Err(empty_statement("exec", "statement"));
            }
            let execution = self
                .pdo
                .lock()
                .exec_direct(sql)
                .map_err(|diags| pdo_exception(&diags))?;
            // pdo_sqlsrv moves through every result.
            if let Some(diags) = execution.later_error() {
                return Err(pdo_exception(diags));
            }
            Ok(match execution.counts.last() {
                Some(Some(count)) => i64::try_from(*count).unwrap_or(i64::MAX),
                _ => 0,
            })
        })
    }

    /// `PDO::lastInsertId()`: `SELECT @@IDENTITY`.
    fn last_insert_id(&self) -> BoxFuture<'_, Result<Value, Exception>> {
        blocking(move || {
            let mut result =
                Statement::new(Arc::clone(&self.pdo), "SELECT @@IDENTITY").execute_now()?;
            match DriverResult::fetch_one(&mut result)? {
                None | Some(Value::Null) => Err(Exception::no_identity_value(None)),
                Some(value) => Ok(value),
            }
        })
    }

    fn begin_transaction(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            self.pdo
                .lock()
                .begin()
                .map_err(|diags| pdo_exception(&diags))
        })
    }

    fn commit(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            self.pdo
                .lock()
                .commit()
                .map_err(|diags| pdo_exception(&diags))
        })
    }

    fn roll_back(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            self.pdo
                .lock()
                .rollback()
                .map_err(|diags| pdo_exception(&diags))
        })
    }

    /// `PDO::ATTR_SERVER_VERSION`.
    fn get_server_version(&self) -> BoxFuture<'_, Result<String, Exception>> {
        blocking(move || {
            self.pdo
                .lock()
                .server_version()
                .map_err(|diags| pdo_exception(&diags))
        })
    }

    /// The `PDO` object.
    fn get_native_connection(&self) -> NativeConnection {
        Arc::clone(&self.pdo) as NativeConnection
    }
}
