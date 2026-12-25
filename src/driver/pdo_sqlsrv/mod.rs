//! The `pdo_sqlsrv` driver (`Doctrine\DBAL\Driver\PDO\SQLSrv\Driver`, the
//! `pdo_sqlsrv` cargo feature).
//!
//! It runs on what Microsoft's ODBC driver gives
//! PHP's `pdo_sqlsrv` extension (`abstract_sqlserver_driver::odbc`, over
//! tiberius).
//!
//! `connect()` builds the DSN `sqlsrv:server=<host>[,<port>]` with the
//! string keys of `driverOptions` (`APP`, `Encrypt`,
//! `TrustServerCertificate`...), `Database` and `MultipleActiveResultSets`;
//! the int keys are PDO attributes (`PDO::getAttribute()`; `PDO::ATTR_CASE`
//! changes the case of fetched column names); `persistent` changes nothing.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PDO/SQLSrv/Driver.php

mod connection;
mod result;
mod statement;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};

use super::abstract_sqlserver_driver::AbstractSQLServerDriver;
use super::abstract_sqlserver_driver::odbc::{Diag, OdbcConnection};
use super::api::ExceptionConverter;
use super::sqlsrv::{connect_options, isset, server_name, text};
use super::{
    BoxFuture, Connection as DriverConnection, Driver as DriverInterface, NativeConnection,
    PlatformBox,
};
use crate::driver::blocking::blocking;
use crate::{Exception, ServerVersionProvider};

/// PHP's `PDO` object on a SQL Server connection.
#[derive(Debug)]
pub struct Pdo {
    connection: Mutex<OdbcConnection>,
    /// The attributes set by the int keys of `driverOptions`.
    attributes: BTreeMap<i64, Value>,
}

impl Pdo {
    /// `PDO::ATTR_CASE`.
    pub const ATTR_CASE: i64 = 8;
    /// `PDO::CASE_NATURAL`.
    pub const CASE_NATURAL: i64 = 0;
    /// `PDO::CASE_UPPER`.
    pub const CASE_UPPER: i64 = 1;
    /// `PDO::CASE_LOWER`.
    pub const CASE_LOWER: i64 = 2;

    /// `PDO::getAttribute($attribute)` of an attribute set at connect
    /// (`PDO::ATTR_CASE` is `PDO::CASE_NATURAL` when not set), or `None`
    /// (`false`).
    pub fn get_attribute(&self, attribute: i64) -> Option<Value> {
        match self.attributes.get(&attribute) {
            Some(value) => Some(value.clone()),
            None if attribute == Self::ATTR_CASE => Some(Value::Int(Self::CASE_NATURAL)),
            None => None,
        }
    }

    /// The case `PDO::ATTR_CASE` gives fetched column names.
    pub(crate) fn case(&self) -> i64 {
        self.get_attribute(Self::ATTR_CASE)
            .map_or(Self::CASE_NATURAL, |value| php_value::ops::to_int(&value))
    }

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

/// `$nativeConnection` is a `PDO` connected by `pdo_sqlsrv`.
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

/// An error `pdo_sqlsrv` raises itself (`IMSSP`), with its code.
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
        blocking(move || {
            // The int keys are PDO attributes; the string keys go to the DSN.
            let mut dsn_options: Vec<(String, String)> = Vec::new();
            let mut attributes = BTreeMap::new();
            if let Some(Value::Array(options)) = params.get(&Key::from("driverOptions")) {
                for (key, value) in options.iter() {
                    match key {
                        Key::Str(name) => {
                            dsn_options.push((name.to_string_lossy().into_owned(), text(value)));
                        }
                        Key::Int(attribute) => {
                            attributes.insert(*attribute, value.clone());
                        }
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
            options.user = Some(isset(params, "user").map_or_default(text));
            options.password = Some(isset(params, "password").map_or_default(text));

            let connection =
                OdbcConnection::connect(&options).map_err(|diags| pdo_exception(&diags))?;
            Ok(Arc::new(connection::Connection::new(Arc::new(Pdo {
                connection: Mutex::new(connection),
                attributes,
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
