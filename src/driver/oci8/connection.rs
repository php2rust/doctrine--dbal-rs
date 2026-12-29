//! `Doctrine\DBAL\Driver\OCI8\Connection`, over PHP's oci8.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/OCI8/Connection.php

use std::sync::Arc;

use php2rs_compatibility_tools::value::{PhpString, Value};

use super::exception::error;
use super::result::Result as Oci8Result;
use super::statement::Statement;
use super::{Handle, lock};
use crate::Exception;
use crate::driver::blocking::blocking;
use crate::driver::{
    BoxFuture, Connection as DriverConnection, NativeConnection, Result as DriverResult,
    Statement as DriverStatement,
};

/// `Doctrine\DBAL\Driver\OCI8\Connection`.
pub(super) struct Connection {
    handle: Handle,
}

impl Connection {
    pub(super) fn new(handle: Handle) -> Self {
        Self { handle }
    }

    fn query_now(&self, sql: &str) -> Result<Oci8Result, Exception> {
        Statement::new(self.handle.clone(), sql)?.execute_now()
    }
}

/// `"'" . addcslashes(str_replace("'", "''", $value), "\000\n\r\\\032") . "'"`.
pub(crate) fn quote(value: &[u8]) -> PhpString {
    let mut quoted = Vec::with_capacity(value.len() + 2);
    quoted.push(b'\'');
    for &byte in value {
        match byte {
            b'\'' => quoted.extend_from_slice(b"''"),
            b'\n' => quoted.extend_from_slice(b"\\n"),
            b'\r' => quoted.extend_from_slice(b"\\r"),
            b'\\' => quoted.extend_from_slice(b"\\\\"),
            0 => quoted.extend_from_slice(b"\\000"),
            0x1a => quoted.extend_from_slice(b"\\032"),
            other => quoted.push(other),
        }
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
            Ok(Box::new(Statement::new(self.handle.clone(), sql)?) as Box<dyn DriverStatement>)
        })
    }

    fn query<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverResult>, Exception>> {
        blocking(move || Ok(Box::new(self.query_now(sql)?) as Box<dyn DriverResult>))
    }

    fn quote(&self, value: &[u8]) -> Result<PhpString, Exception> {
        Ok(quote(value))
    }

    fn exec<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<i64, Exception>> {
        blocking(move || DriverResult::row_count(&self.query_now(sql)?))
    }

    fn last_insert_id(&self) -> BoxFuture<'_, Result<Value, Exception>> {
        blocking(move || Err(Exception::identity_columns_not_supported(None)))
    }

    fn begin_transaction(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            self.handle.mode().disable_auto_commit();
            Ok(())
        })
    }

    fn commit(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            let committed = lock(&self.handle.resource)
                .client
                .commit()
                .map_err(|e| error(&e));
            self.handle.mode().enable_auto_commit();
            committed
        })
    }

    fn roll_back(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            lock(&self.handle.resource)
                .client
                .rollback()
                .map_err(|e| error(&e))?;
            self.handle.mode().enable_auto_commit();
            Ok(())
        })
    }

    /// The release of `oci_server_version()`'s banner.
    fn get_server_version(&self) -> BoxFuture<'_, Result<String, Exception>> {
        blocking(move || {
            lock(&self.handle.resource)
                .client
                .server_version()
                .map_err(|e| error(&e))
        })
    }

    /// The oci8 connection resource: the mutex that holds the connection.
    fn get_native_connection(&self) -> NativeConnection {
        Arc::clone(&self.handle.resource) as NativeConnection
    }
}
