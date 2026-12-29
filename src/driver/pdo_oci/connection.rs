//! `Doctrine\DBAL\Driver\PDO\Connection` on a `pdo_oci` `PDO`.
//!
//! `exec()` refuses a query (`pdo_oci` does not run it, and DBAL's
//! `assert($result !== false)` fails); other statements give the rows they
//! changed. A statement commits when it succeeds outside a transaction.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PDO/Connection.php

use std::sync::Arc;

use php2rs_compatibility_tools::value::{PhpString, Value};

use super::statement::Statement;
use super::{Pdo, pdo_error};
use crate::Exception;
use crate::driver::abstract_oracle_driver::oci_client::OciCall;
use crate::driver::blocking::blocking;
use crate::driver::{
    BoxFuture, Connection as DriverConnection, NativeConnection, Result as DriverResult,
    Statement as DriverStatement,
};

/// PHP's `AssertionError`.
const ASSERTION_ERROR: &str = "AssertionError";

/// PDO's `ValueError` for an empty statement.
fn empty_statement(method: &str, parameter: &str) -> Exception {
    Exception::new(
        Exception::VALUE_ERROR,
        format!("PDO::{method}(): Argument #1 (${parameter}) must not be empty"),
    )
}

/// `PDO::quote()` of `pdo_oci`: `'` doubled up to the first NUL byte, then
/// NUL bytes to the length of the value and its doubled quotes.
pub(super) fn quote(value: &[u8]) -> PhpString {
    let text = value
        .iter()
        .position(|&byte| byte == 0)
        .map_or(value, |end| &value[..end]);
    let quotes = text.split(|&byte| byte == b'\'').count() - 1;
    let mut out = Vec::with_capacity(value.len() + quotes + 2);
    out.push(b'\'');
    for &byte in text {
        if byte == b'\'' {
            out.push(b'\'');
        }
        out.push(byte);
    }
    out.resize(value.len() + quotes + 1, 0);
    out.push(b'\'');
    PhpString::from(out)
}

/// `Doctrine\DBAL\Driver\PDO\Connection`.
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
            Ok(Box::new(Statement::new(Arc::clone(&self.pdo), sql)?) as Box<dyn DriverStatement>)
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
            let statement = Statement::new(Arc::clone(&self.pdo), sql)?;
            Ok(Box::new(statement.execute_now()?) as Box<dyn DriverResult>)
        })
    }

    fn quote(&self, value: &[u8]) -> Result<PhpString, Exception> {
        Ok(quote(value))
    }

    /// `PDO::exec()`: the rows the statement changed; a query is refused.
    fn exec<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<i64, Exception>> {
        blocking(move || {
            if sql.is_empty() {
                return Err(empty_statement("exec", "statement"));
            }
            let mut state = self.pdo.lock();
            let prepared = state
                .client
                .prepare(sql)
                .map_err(|e| pdo_error(&e, "OCIStmtPrepare", "oci_driver.c:317"))?;
            if prepared.is_query {
                return Err(
                    Exception::new(ASSERTION_ERROR, "assert($result !== false)").with_code(1)
                );
            }
            let commit = !state.in_transaction;
            let executed = state.client.execute(sql, &[], commit).map_err(|e| {
                if e.call == OciCall::Prepare {
                    pdo_error(&e, "OCIStmtPrepare", "oci_driver.c:317")
                } else {
                    pdo_error(&e, "OCIStmtExecute", "oci_driver.c:338")
                }
            })?;
            Ok(i64::try_from(executed.rows_affected).unwrap_or(i64::MAX))
        })
    }

    fn last_insert_id(&self) -> BoxFuture<'_, Result<Value, Exception>> {
        blocking(move || Err(Exception::identity_columns_not_supported(None)))
    }

    fn begin_transaction(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            self.pdo.lock().in_transaction = true;
            Ok(())
        })
    }

    fn commit(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            let mut state = self.pdo.lock();
            state
                .client
                .commit()
                .map_err(|e| pdo_error(&e, "OCITransCommit", "oci_driver.c"))?;
            state.in_transaction = false;
            Ok(())
        })
    }

    fn roll_back(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            let mut state = self.pdo.lock();
            state
                .client
                .rollback()
                .map_err(|e| pdo_error(&e, "OCITransRollback", "oci_driver.c"))?;
            state.in_transaction = false;
            Ok(())
        })
    }

    /// `PDO::ATTR_SERVER_VERSION`: the major release (`23.0.0.0.0`).
    fn get_server_version(&self) -> BoxFuture<'_, Result<String, Exception>> {
        blocking(move || {
            let version = self
                .pdo
                .lock()
                .client
                .server_version()
                .map_err(|e| pdo_error(&e, "OCIServerRelease", "oci_driver.c"))?;
            let major = version.split('.').next().unwrap_or_default();
            Ok(format!("{major}.0.0.0.0"))
        })
    }

    /// The `PDO` object.
    fn get_native_connection(&self) -> NativeConnection {
        Arc::clone(&self.pdo) as NativeConnection
    }
}

#[cfg(test)]
mod tests {
    use super::quote;

    #[test]
    fn quote_doubles_quotes_and_pads_after_a_nul_byte() {
        assert_eq!(quote(b"a'b").as_bytes(), b"'a''b'");
        assert_eq!(quote(b"a\\b").as_bytes(), b"'a\\b'");
        assert_eq!(quote(b"a\0b'\n\r\x1a").as_bytes(), b"'a\0\0\0\0\0\0'");
        assert_eq!(quote(b"").as_bytes(), b"''");
    }
}
