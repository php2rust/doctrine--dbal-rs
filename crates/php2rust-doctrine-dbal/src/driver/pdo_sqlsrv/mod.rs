//! The pdo_sqlsrv driver (`Doctrine\DBAL\Driver\PDO\SQLSrv\Driver`, the
//! `pdo_sqlsrv` cargo feature), on what Microsoft's ODBC driver gives
//! PHP's pdo_sqlsrv extension (`abstract_sqlserver_driver::odbc`, over
//! tiberius).
//!
//! `connect()` builds the DSN `sqlsrv:server=<host>[,<port>]` with the
//! string keys of `driverOptions` (`APP`, `Encrypt`,
//! `TrustServerCertificate`...), `Database` and `MultipleActiveResultSets`;
//! the int keys (PDO attributes) and `persistent` change nothing here.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PDO/SQLSrv/Driver.php

mod connection;
mod result;
mod statement;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use php_value::{Key, PhpArray, Value};

use super::abstract_sqlserver_driver::AbstractSQLServerDriver;
use super::abstract_sqlserver_driver::odbc::{Diag, OdbcConnection};
use super::api::ExceptionConverter;
use super::sqlsrv::{connect_options, isset, server_name, text};
use super::{
    BoxFuture, Connection as DriverConnection, Driver as DriverInterface, NativeConnection,
    PlatformBox,
};
use crate::{Exception, ServerVersionProvider};

/// PHP's `PDO` object on a SQL Server connection.
#[derive(Debug)]
pub struct Pdo {
    connection: Mutex<OdbcConnection>,
}

impl Pdo {
    /// The connection, for one call. No lock is held across an await.
    #[expect(
        clippy::disallowed_methods,
        reason = "keeps the state of a lock poisoned by a panic elsewhere: PHP has no locks to poison"
    )]
    pub(crate) fn lock(&self) -> MutexGuard<'_, OdbcConnection> {
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// `$nativeConnection` is a `PDO` connected by pdo_sqlsrv.
pub fn is_pdo_sqlsrv(native_connection: &NativeConnection) -> bool {
    native_connection.is::<Pdo>()
}

/// `PDO\Exception::new($pdoException)` for the records of a failure:
/// `SQLSTATE[<state>]: <message>` of the first record, its native code.
pub(crate) fn pdo_exception(diags: &[Diag]) -> Exception {
    match diags.first() {
        Some(diag) => Exception::driver(
            Exception::PDO_EXCEPTION,
            format!("SQLSTATE[{}]: {}", diag.sql_state, diag.message),
            Some(diag.sql_state.clone()),
            diag.code,
        ),
        None => Exception::driver(
            Exception::PDO_EXCEPTION,
            "SQLSTATE[HY000]: General error",
            Some("HY000".to_owned()),
            0,
        ),
    }
}

/// An error pdo_sqlsrv raises itself (`IMSSP`), with its code.
pub(crate) fn imssp(code: i64, message: &str) -> Exception {
    Exception::driver(
        Exception::PDO_EXCEPTION,
        format!("SQLSTATE[IMSSP]: {message}"),
        Some("IMSSP".to_owned()),
        code,
    )
}

/// `InvalidConfiguration::notAStringOrNull($key, $value)`.
fn not_a_string_or_null(key: &str, value: &Value) -> Exception {
    Exception::driver(
        Exception::PDO_INVALID_CONFIGURATION,
        format!(
            "The {key} configuration parameter is expected to be either a string or null, got {}.",
            value.debug_type()
        ),
        None,
        0,
    )
}

/// `Doctrine\DBAL\Driver\PDO\SQLSrv\Driver`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Driver;

impl Driver {
    pub const CLASS: &'static str = "Doctrine\\DBAL\\Driver\\PDO\\SQLSrv\\Driver";

    pub fn new() -> Self {
        Self
    }
}

impl AbstractSQLServerDriver for Driver {}

impl DriverInterface for Driver {
    fn class(&self) -> &str {
        Self::CLASS
    }

    fn connect<'a>(
        &'a self,
        params: &'a PhpArray,
    ) -> BoxFuture<'a, Result<Arc<dyn DriverConnection>, Exception>> {
        Box::pin(async move {
            // The int keys are PDO attributes; the string keys go to the DSN.
            let mut dsn_options: Vec<(String, String)> = Vec::new();
            if let Some(Value::Array(options)) = params.get(&Key::from("driverOptions")) {
                for (key, value) in options.iter() {
                    if let Key::Str(name) = key {
                        dsn_options.push((name.to_string_lossy().into_owned(), text(value)));
                    }
                }
            }

            for key in ["user", "password"] {
                if let Some(value) = isset(params, key)
                    && !matches!(value, Value::String(_))
                {
                    return Err(not_a_string_or_null(key, value));
                }
            }

            // constructDsn()
            let server = server_name(params)?;
            if let Some(dbname) = isset(params, "dbname") {
                dsn_options.retain(|(key, _)| key != "Database");
                dsn_options.push(("Database".to_owned(), text(dbname)));
            }
            if let Some(mars) = isset(params, "MultipleActiveResultSets") {
                dsn_options.retain(|(key, _)| key != "MultipleActiveResultSets");
                let mars = if mars.is_truthy() { "true" } else { "false" };
                dsn_options.push(("MultipleActiveResultSets".to_owned(), mars.to_owned()));
            }

            let mut options = connect_options(server, &dsn_options);
            options.user = Some(isset(params, "user").map(text).unwrap_or_default());
            options.password = Some(isset(params, "password").map(text).unwrap_or_default());

            let connection =
                OdbcConnection::connect(&options).map_err(|diags| pdo_exception(&diags))?;
            Ok(Arc::new(connection::Connection::new(Arc::new(Pdo {
                connection: Mutex::new(connection),
            }))) as Arc<dyn DriverConnection>)
        })
    }

    fn get_database_platform<'a>(
        &'a self,
        _version_provider: &'a dyn ServerVersionProvider,
    ) -> BoxFuture<'a, Result<PlatformBox, Exception>> {
        self.sqlserver_database_platform()
    }

    fn get_exception_converter(&self) -> Arc<dyn ExceptionConverter> {
        self.sqlserver_exception_converter()
    }
}
