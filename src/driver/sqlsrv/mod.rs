//! The sqlsrv driver (`Doctrine\DBAL\Driver\SQLSrv\Driver`, the `sqlsrv`
//! cargo feature), on what Microsoft's ODBC driver gives PHP's sqlsrv
//! extension (`abstract_sqlserver_driver::odbc`, over tiberius).
//!
//! `connect()` passes the server (`host` or `host,port`) and the
//! `driverOptions` to `sqlsrv_connect()`, which reads `Database`, `UID`,
//! `PWD`, `APP`, `Encrypt` (yes by default: TLS, which needs
//! `TrustServerCertificate` for a self-signed certificate) and
//! `TrustServerCertificate`; it ignores the other options
//! (`ReturnDatesAsStrings` is always on, `CharacterSet` is always UTF-8).
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/SQLSrv/Driver.php

pub(crate) mod connection;
pub(crate) mod exception;
mod result;
pub(crate) mod statement;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};

use super::abstract_sqlserver_driver::odbc::{ConnectOptions, OdbcConnection, truthy_option};
use super::abstract_sqlserver_driver::{AbstractSQLServerDriver, port_without_host};
use super::api::ExceptionConverter;
use super::{
    BoxFuture, Connection as DriverConnection, Driver as DriverInterface, NativeConnection,
    PlatformBox,
};
use crate::driver::blocking::blocking;
use crate::{Exception, ServerVersionProvider};

/// `$nativeConnection` is a sqlsrv connection resource.
pub fn is_sqlsrv(native_connection: &NativeConnection) -> bool {
    native_connection.is::<Mutex<OdbcConnection>>()
}

/// The connection, for one call. No lock is held across an await.
#[expect(
    clippy::disallowed_methods,
    reason = "keeps the state of a lock poisoned by a panic elsewhere: PHP has no locks to poison"
)]
pub(crate) fn lock(native: &Mutex<OdbcConnection>) -> MutexGuard<'_, OdbcConnection> {
    native.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `isset($params[$key])`.
pub(crate) fn isset<'a>(params: &'a PhpArray, key: &str) -> Option<&'a Value> {
    params.get(&Key::from(key)).filter(|value| !value.is_null())
}

/// A parameter as the text PHP concatenates.
pub(crate) fn text(value: &Value) -> String {
    value
        .to_php_string()
        .map_or_default(|text| text.to_string_lossy().into_owned())
}

/// The server name: `host` or `host,port`.
pub(crate) fn server_name(params: &PhpArray) -> Result<String, Exception> {
    match (isset(params, "host"), isset(params, "port")) {
        (Some(host), Some(port)) => Ok(format!("{},{}", text(host), text(port))),
        (Some(host), None) => Ok(text(host)),
        (None, Some(_)) => Err(port_without_host()),
        (None, None) => Ok(String::new()),
    }
}

/// The connection options of the ODBC keys of an option list.
pub(crate) fn connect_options(server: String, options: &[(String, String)]) -> ConnectOptions {
    let mut connect = ConnectOptions {
        server,
        encrypt: true,
        ..ConnectOptions::default()
    };
    for (key, value) in options {
        match key.to_ascii_lowercase().as_str() {
            "database" => connect.database = Some(value.clone()),
            "uid" => connect.user = Some(value.clone()),
            "pwd" => connect.password = Some(value.clone()),
            "app" => connect.app = Some(value.clone()),
            "encrypt" => connect.encrypt = truthy_option(value),
            "trustservercertificate" => connect.trust_server_certificate = truthy_option(value),
            _ => {}
        }
    }
    connect
}

/// `Doctrine\DBAL\Driver\SQLSrv\Driver`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Driver;

impl Driver {
    pub const CLASS: &'static str = "Doctrine\\DBAL\\Driver\\SQLSrv\\Driver";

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
            let server_name = server_name(params)?;

            let mut driver_options: Vec<(String, String)> = Vec::new();
            if let Some(Value::Array(options)) = params.get(&Key::from("driverOptions")) {
                for (key, value) in options.iter() {
                    driver_options.push((text(&key.to_value()), text(value)));
                }
            }
            for (param, option) in [
                ("dbname", "Database"),
                ("charset", "CharacterSet"),
                ("user", "UID"),
                ("password", "PWD"),
            ] {
                if let Some(value) = isset(params, param) {
                    driver_options.retain(|(key, _)| key != option);
                    driver_options.push((option.to_owned(), text(value)));
                }
            }

            let connection =
                OdbcConnection::connect(&connect_options(server_name, &driver_options))
                    .map_err(|diags| exception::error(&diags))?;
            Ok(Arc::new(connection::Connection::new(Arc::new(Mutex::new(
                connection,
            )))) as Arc<dyn DriverConnection>)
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
