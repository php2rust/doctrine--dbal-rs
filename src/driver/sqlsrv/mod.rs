//! The sqlsrv driver (`Doctrine\DBAL\Driver\SQLSrv\Driver`, the `sqlsrv`
//! cargo feature), on what Microsoft's ODBC driver gives PHP's sqlsrv
//! extension (`abstract_sqlserver_driver::odbc`, over tiberius).
//!
//! `connect()` passes the server (`host` or `host,port`) and the
//! `driverOptions` to `sqlsrv_connect()`, which reads `Database`, `UID`,
//! `PWD`, `APP`, `Encrypt` (yes by default: TLS, which needs
//! `TrustServerCertificate` for a self-signed certificate) and
//! `TrustServerCertificate`. The options in [`WITHOUT_EFFECT`] change
//! nothing, and the others are refused.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/SQLSrv/Driver.php

pub(crate) mod connection;
pub(crate) mod exception;
mod result;
pub(crate) mod statement;

use std::sync::Arc;

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};

use super::abstract_sqlserver_driver::odbc::{
    ConnectOptions, Handle, OdbcConnection, truthy_option,
};
use super::abstract_sqlserver_driver::{AbstractSQLServerDriver, port_without_host};
use super::api::ExceptionConverter;
use super::{
    BoxFuture, Connection as DriverConnection, Driver as DriverInterface, NativeConnection,
    PlatformBox,
};
use crate::driver::mode::Mode;
use crate::{Exception, ServerVersionProvider};

/// `$nativeConnection` is a sqlsrv connection resource.
pub fn is_sqlsrv(native_connection: &NativeConnection) -> bool {
    native_connection.is::<Handle>()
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

/// The options that change nothing here: dates are always read as strings,
/// texts are always UTF-8, a statement always reads its whole result, and
/// there is no pool, no second try to connect and no limit of its time.
const WITHOUT_EFFECT: [&str; 7] = [
    "characterset",
    "connectionpooling",
    "connectretrycount",
    "connectretryinterval",
    "logintimeout",
    "multipleactiveresultsets",
    "returndatesasstrings",
];

/// The connection options of the ODBC keys of an option list.
///
/// # Errors
///
/// An exception for an option that the port does not have.
pub(crate) fn connect_options(
    server: String,
    options: &[(String, String)],
) -> Result<ConnectOptions, Exception> {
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
            name if WITHOUT_EFFECT.contains(&name) => {}
            _ => {
                return Err(Exception::new(
                    Exception::UNSUPPORTED,
                    format!("the connection option {key} of SQL Server"),
                ));
            }
        }
    }
    Ok(connect)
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
        let mode = match Mode::of(params) {
            Ok(mode) => mode,
            Err(error) => return Box::pin(async { Err(error) }),
        };
        mode.run(async move {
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
                OdbcConnection::connect(&connect_options(server_name, &driver_options)?, mode)
                    .await
                    .map_err(|diags| exception::error(&diags))?;
            Ok(Arc::new(connection::Connection::new(Arc::new(Handle::new(
                connection, mode,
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
