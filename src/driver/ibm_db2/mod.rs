//! The `ibm_db2` driver (`Doctrine\DBAL\Driver\IBMDB2\Driver`, the
//! `ibm_db2` cargo feature), and its helpers.
//!
//! It works on what IBM's CLI driver gives PHP's `ibm_db2` extension
//! (`cli`, over odbc-api: the CLI is the ODBC driver, see README.md).
//!
//! `connect()` passes the data source name of the parameters, `user` and
//! `password` to `db2_connect()` (`db2_pconnect()` when `persistent`: the
//! process's open connection of the same arguments). The driver options
//! are not read.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/IBMDB2/Driver.php

#[cfg(feature = "ibm_db2")]
mod cli;
#[cfg(feature = "ibm_db2")]
mod connection;
mod data_source_name;
#[cfg(feature = "ibm_db2")]
mod exception;
#[cfg(feature = "ibm_db2")]
mod result;
#[cfg(feature = "ibm_db2")]
mod statement;

pub use data_source_name::DataSourceName;
#[cfg(feature = "ibm_db2")]
pub use driver::*;

#[cfg(feature = "ibm_db2")]
mod driver {
    use std::sync::Arc;

    use php2rs_compatibility_tools::value::{Key, PhpArray, Value};

    use super::cli::CliConnection;
    use super::exception::connection_failed;
    use super::{DataSourceName, connection};
    use crate::driver::abstract_db2_driver::AbstractDB2Driver;
    use crate::driver::api::ExceptionConverter;
    use crate::driver::blocking::blocking;
    use crate::driver::persistent::PersistentConnections;
    use crate::driver::{
        BoxFuture, Connection as DriverConnection, Driver as DriverInterface, NativeConnection,
        PlatformBox,
    };
    use crate::{Exception, ServerVersionProvider};

    /// `$nativeConnection` is an `ibm_db2` connection resource.
    pub fn is_ibm_db2(native_connection: &NativeConnection) -> bool {
        native_connection.is::<super::cli::CliConnection>()
    }

    /// `$params[$key] ?? ''` as the text PHP passes.
    fn param_text(params: &PhpArray, key: &str) -> String {
        params
            .get(&Key::from(key))
            .and_then(Value::to_php_string)
            .map_or_default(|text| text.to_string_lossy().into_owned())
    }

    /// The arguments of `db2_pconnect()`: database, user and password.
    type ConnectKey = [String; 3];

    /// The connections of `db2_pconnect()`: open for the process.
    static PERSISTENT: PersistentConnections<ConnectKey, CliConnection> =
        PersistentConnections::new();

    /// `db2_connect()`.
    fn open(key: &ConnectKey) -> Result<Arc<CliConnection>, Exception> {
        let [database, user, password] = key;
        CliConnection::connect(database, user, password)
            .map(Arc::new)
            .map_err(|error| connection_failed(&error))
    }

    /// `Doctrine\DBAL\Driver\IBMDB2\Driver`.
    #[derive(Debug, Clone, Copy, Default)]
    pub struct Driver;

    impl Driver {
        pub const CLASS: &'static str = "Doctrine\\DBAL\\Driver\\IBMDB2\\Driver";

        pub fn new() -> Self {
            Self
        }
    }

    impl AbstractDB2Driver for Driver {}

    /// The `driverOptions` that `db2_connect()` reads. Only the values that
    /// are its defaults are accepted.
    pub(super) fn check_driver_options(params: &PhpArray) -> Result<(), Exception> {
        let Some(Value::Array(options)) = params.get(&Key::from("driverOptions")) else {
            return Ok(());
        };
        for (key, value) in options {
            let name = key.to_value().to_php_string().unwrap_or_default();
            let name = name.to_string_lossy();
            let default = match name.to_ascii_lowercase().as_str() {
                // `DB2_AUTOCOMMIT_ON`.
                "autocommit" => 1,
                // `DB2_CASE_NATURAL`, `DB2_FORWARD_ONLY`.
                "db2_attr_case" | "cursor" => 0,
                _ => {
                    return Err(Exception::new(
                        Exception::UNSUPPORTED,
                        format!("the driver option {name} of ibm_db2"),
                    ));
                }
            };
            if php2rs_compatibility_tools::value::numeric::int_cast(value) != default {
                return Err(Exception::new(
                    Exception::UNSUPPORTED,
                    format!(
                        "the driver option {name} of ibm_db2 with another value than {default}"
                    ),
                ));
            }
        }
        Ok(())
    }

    impl DriverInterface for Driver {
        fn class(&self) -> &str {
            Self::CLASS
        }

        fn connect<'a>(
            &'a self,
            params: &'a PhpArray,
        ) -> BoxFuture<'a, Result<Arc<dyn DriverConnection>, Exception>> {
            blocking(move || {
                check_driver_options(params)?;
                let data_source_name = DataSourceName::from_connection_parameters(params)?;
                let key: ConnectKey = [
                    data_source_name
                        .to_php_string()
                        .to_string_lossy()
                        .into_owned(),
                    param_text(params, "user"),
                    param_text(params, "password"),
                ];
                let persistent = params
                    .get(&Key::from("persistent"))
                    .is_some_and(Value::is_truthy);
                let connection = if persistent {
                    PERSISTENT.get(&key, open)?
                } else {
                    open(&key)?
                };
                Ok(Arc::new(connection::Connection::new(connection)) as Arc<dyn DriverConnection>)
            })
        }

        fn get_database_platform<'a>(
            &'a self,
            _version_provider: &'a dyn ServerVersionProvider,
        ) -> BoxFuture<'a, Result<PlatformBox, Exception>> {
            self.db2_database_platform()
        }

        fn get_exception_converter(&self) -> Arc<dyn ExceptionConverter> {
            self.db2_exception_converter()
        }
    }
}
