//! The `pdo_oci` driver (`Doctrine\DBAL\Driver\PDO\OCI\Driver`, the
//! `pdo_oci` cargo feature).
//!
//! It works on what the Oracle Call Interface gives PHP's `pdo_oci`
//! extension (`abstract_oracle_driver::oci_client`, over Oracle's thin
//! client).
//!
//! `connect()` builds the DSN `oci:dbname=<Easy Connect string>` (and
//! `;charset=` the `charset`; without it the client speaks `US7ASCII`, a
//! character outside ASCII is `?`, and any other is spoken as UTF-8). The int
//! keys of `driverOptions` are PDO attributes (`PDO::getAttribute()`;
//! `PDO::ATTR_CASE` changes the case of fetched column names);
//! `persistent` (`PDO::ATTR_PERSISTENT`) is only what
//! `getAttribute()` gives.
//!
//! An error is `pdo_oci`'s `PDOException`: `SQLSTATE[HY000]: General
//! error: <code> <OCI call>: <message>` and the source line of the
//! extension that raised it, with the Oracle error code as its code.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PDO/OCI/Driver.php

mod connection;
mod result;
mod statement;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};

use super::abstract_oracle_driver::AbstractOracleDriver;
use super::abstract_oracle_driver::oci_client::{ConnectOptions, OciCall, OciConnection, OciError};
use super::api::ExceptionConverter;
use super::{
    BoxFuture, Connection as DriverConnection, Driver as DriverInterface, NativeConnection,
    PlatformBox,
};
use crate::driver::blocking::blocking;
use crate::{Exception, ServerVersionProvider};

/// Where the `pdo_oci` extension of the recordings was built: its error
/// messages name its source files there.
const SOURCE: &str = "/tmp/pear/temp/pdo_oci/";

/// The session and its transaction state.
#[derive(Debug)]
pub(crate) struct PdoState {
    pub(crate) client: OciConnection,
    /// `PDO::beginTransaction()` was called: statements no longer commit
    /// (`OCI_COMMIT_ON_SUCCESS`).
    pub(crate) in_transaction: bool,
}

/// PHP's `PDO` object on an Oracle connection.
#[derive(Debug)]
pub struct Pdo {
    connection: Mutex<PdoState>,
    /// The attributes set by the int keys of `driverOptions`.
    attributes: BTreeMap<i64, Value>,
}

impl Pdo {
    /// `PDO::ATTR_PERSISTENT`.
    pub const ATTR_PERSISTENT: i64 = 12;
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
    pub(crate) fn lock(&self) -> MutexGuard<'_, PdoState> {
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// `$nativeConnection` is a `PDO` connected by `pdo_oci`.
pub fn is_pdo_oci(native_connection: &NativeConnection) -> bool {
    native_connection.is::<Pdo>()
}

/// `PDO\Exception::new($pdoException)` for an error `pdo_oci` raised at
/// `site` (`oci_statement.c:163`), after the OCI call `call` failed.
pub(crate) fn pdo_error(error: &OciError, call: &str, site: &str) -> Exception {
    Exception::driver(
        Exception::PDO_EXCEPTION,
        format!(
            "SQLSTATE[HY000]: General error: {} {call}: {}\n ({SOURCE}{site})",
            error.code, error.message
        ),
        Some("HY000".to_owned()),
        error.code,
    )
}

/// The error of executing a prepared statement (`OCIStmtExecute`), or of
/// fetching its rows (`OCIStmtFetch`).
pub(crate) fn statement_error(error: &OciError) -> Exception {
    match error.call {
        OciCall::Fetch => pdo_error(error, "OCIStmtFetch", "oci_statement.c:505"),
        OciCall::Prepare => pdo_error(error, "OCIStmtPrepare", "oci_driver.c:276"),
        _ => pdo_error(error, "OCIStmtExecute", "oci_statement.c:163"),
    }
}

/// The error of connecting: the listener's (`ORA-12...`) when attaching to
/// the server, else the session's (`OCISessionBegin`).
fn connect_error(error: &OciError) -> Exception {
    let (call, site) = if (12_000..13_000).contains(&error.code) {
        ("pdo_oci_handle_factory", "oci_driver.c:774")
    } else {
        ("OCISessionBegin", "oci_driver.c:833")
    };
    Exception::driver(
        Exception::PDO_EXCEPTION,
        format!(
            "SQLSTATE[HY000]: {call}: {}\n ({SOURCE}{site})",
            error.message
        ),
        None,
        error.code,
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

/// `$params[$key]` when set and not null.
fn isset<'a>(params: &'a PhpArray, key: &str) -> Option<&'a Value> {
    params.get(&Key::from(key)).filter(|value| !value.is_null())
}

/// The text PHP passes for a parameter.
fn text(value: &Value) -> String {
    value
        .to_php_string()
        .map_or_default(|text| text.to_string_lossy().into_owned())
}

/// `Doctrine\DBAL\Driver\PDO\OCI\Driver`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Driver;

impl Driver {
    pub const CLASS: &'static str = "Doctrine\\DBAL\\Driver\\PDO\\OCI\\Driver";

    pub fn new() -> Self {
        Self
    }
}

impl AbstractOracleDriver for Driver {}

impl DriverInterface for Driver {
    fn class(&self) -> &str {
        Self::CLASS
    }

    fn connect<'a>(
        &'a self,
        params: &'a PhpArray,
    ) -> BoxFuture<'a, Result<Arc<dyn DriverConnection>, Exception>> {
        blocking(move || {
            let mut attributes = BTreeMap::new();
            if let Some(Value::Array(options)) = params.get(&Key::from("driverOptions")) {
                for (key, value) in options.iter() {
                    if let Key::Int(attribute) = key {
                        attributes.insert(*attribute, value.clone());
                    }
                }
            }

            if params
                .get(&Key::from("persistent"))
                .is_some_and(Value::is_truthy)
            {
                attributes.insert(Pdo::ATTR_PERSISTENT, Value::Bool(true));
            }

            for key in ["user", "password"] {
                if let Some(value) = isset(params, key)
                    && !matches!(value, Value::String(_))
                {
                    return Err(not_a_string_or_null(key, value));
                }
            }

            // constructPdoDsn(): `oci:dbname=<Easy Connect string>`.
            let connect_string = self.get_easy_connect_string(params)?;
            let client = OciConnection::connect(&ConnectOptions {
                user: isset(params, "user").map_or_default(text),
                password: isset(params, "password").map_or_default(text),
                connect_string: connect_string.to_string_lossy().into_owned(),
                charset: isset(params, "charset").map_or_default(text),
            })
            .map_err(|error| connect_error(&error))?;
            Ok(Arc::new(connection::Connection::new(Arc::new(Pdo {
                connection: Mutex::new(PdoState {
                    client,
                    in_transaction: false,
                }),
                attributes,
            }))) as Arc<dyn DriverConnection>)
        })
    }

    fn get_database_platform<'a>(
        &'a self,
        _version_provider: &'a dyn ServerVersionProvider,
    ) -> BoxFuture<'a, Result<PlatformBox, Exception>> {
        self.oracle_database_platform()
    }

    fn get_exception_converter(&self) -> Arc<dyn ExceptionConverter> {
        self.oracle_exception_converter()
    }
}
