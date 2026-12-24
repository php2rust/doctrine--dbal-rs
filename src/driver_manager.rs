//! Port of Doctrine\DBAL\DriverManager.php: builds a `Connection` from
//! connection parameters.
//!
//! PHP instantiates the class names it is given. Here a driver class is a
//! [`DriverClass`]: the name and how to build it. A driver of the
//! map is built when its cargo feature (named as the driver) is on;
//! `pdo_sqlite` and `sqlite3` are on by default. Without it the driver is
//! known by name: its connection can be built, as PHP builds it without
//! connecting, and refuses to connect. A program's own driver class is given to
//! [`DriverManager::get_connection_with`]. A wrapper class is
//! `Doctrine\DBAL\Connection`, `PrimaryReadReplicaConnection`, or a
//! program's own class that extends `Connection`, registered with
//! [`register_wrapper_class`] (a [`WrapperClass`]: its name and its
//! constructor, which builds a `Connection`, with its
//! [`ConnectionOverrides`](crate::connection::ConnectionOverrides) for
//! the methods it overrides); any other class is refused. The
//! configuration's middlewares wrap the driver, in their order.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/DriverManager.php

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};

use crate::connections::PrimaryReadReplicaConnection;
use crate::driver::api::ExceptionConverter;
use crate::driver::{BoxFuture, Connection as DriverConnection, Driver, PlatformBox};
use crate::{Configuration, Connection, Exception, Query, ServerVersionProvider};

/// A driver class name and how `new $driverClass()` builds it.
#[derive(Clone, Copy)]
pub struct DriverClass {
    pub name: &'static str,
    pub construct: fn() -> Arc<dyn Driver>,
}

impl std::fmt::Debug for DriverClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("DriverClass").field(&self.name).finish()
    }
}

/// `new $wrapperClass($params, $driver, $config)`: builds the
/// [`Connection`] of a wrapper class.
pub type WrapperConstructor =
    fn(PhpArray, Arc<dyn Driver>, Option<Configuration>) -> Result<Connection, Exception>;

/// A class that extends `Doctrine\DBAL\Connection`.
///
/// Its constructor builds the [`Connection`] (`Connection::new()` or
/// `Connection::with_overrides()`); the connection's class is then
/// [`Self::name`].
#[derive(Clone, Copy)]
pub struct WrapperClass {
    pub name: &'static str,
    pub construct: WrapperConstructor,
}

impl std::fmt::Debug for WrapperClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("WrapperClass").field(&self.name).finish()
    }
}

/// The registered wrapper classes, by PHP's class lookup key.
fn wrapper_classes() -> &'static RwLock<HashMap<String, WrapperClass>> {
    static CLASSES: OnceLock<RwLock<HashMap<String, WrapperClass>>> = OnceLock::new();
    CLASSES.get_or_init(Default::default)
}

/// PHP's class lookup: case-insensitive, without a leading `\`.
fn class_key(class_name: &[u8]) -> String {
    String::from_utf8_lossy(class_name.strip_prefix(b"\\").unwrap_or(class_name))
        .to_ascii_lowercase()
}

/// Declares a class that extends `Doctrine\DBAL\Connection`, which the
/// `wrapperClass` parameter can name (PHP's class table is global, as
/// this registry is).
#[expect(
    clippy::disallowed_methods,
    reason = "keeps the registry of a lock poisoned by a panic elsewhere: PHP has no locks to poison"
)]
pub fn register_wrapper_class(class: WrapperClass) {
    wrapper_classes()
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(class_key(class.name.as_bytes()), class);
}

/// The registered wrapper class `class_name` names.
#[expect(
    clippy::disallowed_methods,
    reason = "keeps the registry of a lock poisoned by a panic elsewhere: PHP has no locks to poison"
)]
fn registered_wrapper_class(class_name: &[u8]) -> Option<WrapperClass> {
    wrapper_classes()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&class_key(class_name))
        .copied()
}

/// `is_a($className, Connection::class, true)`: `Connection`,
/// `PrimaryReadReplicaConnection` or a registered wrapper class.
pub fn is_connection_class(class_name: &[u8]) -> bool {
    let key = class_key(class_name);
    key == class_key(Connection::CLASS.as_bytes())
        || key == class_key(PrimaryReadReplicaConnection::CLASS.as_bytes())
        || registered_wrapper_class(class_name).is_some()
}

/// `new $className($params, $driver, $config)`.
///
/// A connection of `Connection`, `PrimaryReadReplicaConnection` or a
/// registered wrapper class, over a driver the caller already has
/// (`DoctrineBundle`'s `ConnectionFactory` builds its wrapper class this
/// way).
///
/// # Errors
///
/// What the class's constructor throws, and `InvalidWrapperClass` for a
/// class that is not `Connection` and does not extend it.
pub fn new_connection(
    class_name: &[u8],
    params: PhpArray,
    driver: Arc<dyn Driver>,
    config: Option<Configuration>,
) -> Result<Connection, Exception> {
    let key = class_key(class_name);
    if key == class_key(Connection::CLASS.as_bytes()) {
        return Ok(Connection::new(params, driver, config));
    }
    if key == class_key(PrimaryReadReplicaConnection::CLASS.as_bytes()) {
        return PrimaryReadReplicaConnection::new(params, driver, config);
    }
    let Some(registered) = registered_wrapper_class(class_name) else {
        return Err(Exception::invalid_wrapper_class(class_name));
    };
    let connection = (registered.construct)(params, driver, config)?;
    Ok(connection.with_class(registered.name))
}

/// The class of the `SQLite` driver.
pub const PDO_SQLITE_DRIVER: &str = "Doctrine\\DBAL\\Driver\\PDO\\SQLite\\Driver";

/// The class of the mysqli driver.
pub const MYSQLI_DRIVER: &str = "Doctrine\\DBAL\\Driver\\Mysqli\\Driver";
/// The class of the pgsql driver.
pub const PGSQL_DRIVER: &str = "Doctrine\\DBAL\\Driver\\PgSQL\\Driver";
/// The class of the sqlite3 driver.
pub const SQLITE3_DRIVER: &str = "Doctrine\\DBAL\\Driver\\SQLite3\\Driver";

/// The class of the `MySQL` driver.
pub const PDO_MYSQL_DRIVER: &str = "Doctrine\\DBAL\\Driver\\PDO\\MySQL\\Driver";
/// The class of the `PostgreSQL` driver.
pub const PDO_PGSQL_DRIVER: &str = "Doctrine\\DBAL\\Driver\\PDO\\PgSQL\\Driver";

/// The class of the sqlsrv driver.
pub const SQLSRV_DRIVER: &str = "Doctrine\\DBAL\\Driver\\SQLSrv\\Driver";
/// The class of the `pdo_sqlsrv` driver.
pub const PDO_SQLSRV_DRIVER: &str = "Doctrine\\DBAL\\Driver\\PDO\\SQLSrv\\Driver";

/// The class of the oci8 driver.
pub const OCI8_DRIVER: &str = "Doctrine\\DBAL\\Driver\\OCI8\\Driver";
/// The class of the `pdo_oci` driver.
pub const PDO_OCI_DRIVER: &str = "Doctrine\\DBAL\\Driver\\PDO\\OCI\\Driver";

/// The class of the `ibm_db2` driver.
pub const IBM_DB2_DRIVER: &str = "Doctrine\\DBAL\\Driver\\IBMDB2\\Driver";

/// List of supported drivers and their mappings to the driver classes.
const DRIVER_MAP: [(&str, &str); 11] = [
    ("pdo_mysql", PDO_MYSQL_DRIVER),
    ("pdo_sqlite", PDO_SQLITE_DRIVER),
    ("pdo_pgsql", PDO_PGSQL_DRIVER),
    ("pdo_oci", PDO_OCI_DRIVER),
    ("oci8", OCI8_DRIVER),
    ("ibm_db2", IBM_DB2_DRIVER),
    ("pdo_sqlsrv", PDO_SQLSRV_DRIVER),
    ("mysqli", MYSQLI_DRIVER),
    ("pgsql", PGSQL_DRIVER),
    ("sqlsrv", SQLSRV_DRIVER),
    ("sqlite3", SQLITE3_DRIVER),
];

/// Whether the class is one of the drivers DBAL ships.
pub(crate) fn is_dbal_driver_class(class: &[u8]) -> bool {
    DRIVER_MAP
        .iter()
        .any(|(_, driver_class)| driver_class.as_bytes() == class)
}

/// `$params[$key] ?? null` as a `?string` argument: a value of another
/// type is PHP's `TypeError` under `strict_types`.
fn optional_string(
    params: &PhpArray,
    key: &str,
    position: usize,
    parameter: &str,
) -> Result<Option<PhpString>, Exception> {
    match params.get(&Key::from(key)) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(other) => Err(Exception::new(
            Exception::TYPE_ERROR,
            format!(
                "Doctrine\\DBAL\\DriverManager::createDriver(): Argument #{position} (${parameter}) \
                 must be of type ?string, {} given",
                other.debug_type()
            ),
        )),
    }
}

/// Factory for creating `Doctrine\DBAL\Connection` instances.
#[derive(Debug)]
pub struct DriverManager;

impl DriverManager {
    /// Creates a connection object based on the specified parameters: a
    /// `driver` name of the map, or a `driverClass`.
    pub fn get_connection(
        params: PhpArray,
        config: Option<Configuration>,
    ) -> Result<Connection, Exception> {
        Self::get_connection_with(params, config, &[])
    }

    /// `getConnection()` where the program defines more driver classes
    /// that `driverClass` may name.
    pub fn get_connection_with(
        params: PhpArray,
        config: Option<Configuration>,
        driver_classes: &[DriverClass],
    ) -> Result<Connection, Exception> {
        let config = config.unwrap_or_default();
        let mut driver = Self::create_driver(
            optional_string(&params, "driver", 1, "driver")?,
            optional_string(&params, "driverClass", 2, "driverClass")?,
            driver_classes,
        )?;
        for middleware in config.get_middlewares() {
            driver = middleware.wrap(driver);
        }
        if let Some(wrapper_class) = params.get(&Key::from("wrapperClass")) {
            // is_a($wrapperClass, Connection::class, true): `Connection`,
            // `PrimaryReadReplicaConnection` or a registered class.
            let Some(class) = wrapper_class
                .as_string()
                .map(PhpString::as_bytes)
                .filter(|class| is_connection_class(class))
            else {
                let name = wrapper_class.to_php_string().unwrap_or_default();
                return Err(Exception::invalid_wrapper_class(name.as_bytes()));
            };
            let class = class.to_vec();
            return new_connection(&class, params, driver, Some(config));
        }
        Ok(Connection::new(params, driver, Some(config)))
    }

    /// Returns the list of supported drivers.
    pub fn get_available_drivers() -> Vec<&'static str> {
        DRIVER_MAP.iter().map(|(name, _)| *name).collect()
    }

    fn create_driver(
        driver: Option<PhpString>,
        driver_class: Option<PhpString>,
        driver_classes: &[DriverClass],
    ) -> Result<Arc<dyn Driver>, Exception> {
        let driver_class = match driver_class {
            None => {
                let Some(driver) = driver else {
                    return Err(Exception::driver_required(None));
                };
                match DRIVER_MAP
                    .iter()
                    .find(|(name, _)| name.as_bytes() == driver.as_bytes())
                {
                    Some((_, class)) => PhpString::from(*class),
                    None => {
                        return Err(Exception::unknown_driver(
                            driver.as_bytes(),
                            &Self::get_available_drivers(),
                        ));
                    }
                }
            }
            Some(driver_class) => driver_class,
        };
        #[cfg(feature = "pdo_sqlite")]
        if driver_class.as_bytes() == PDO_SQLITE_DRIVER.as_bytes() {
            return Ok(Arc::new(crate::driver::pdo_sqlite::Driver::new()));
        }
        #[cfg(feature = "sqlite3")]
        if driver_class.as_bytes() == SQLITE3_DRIVER.as_bytes() {
            return Ok(Arc::new(crate::driver::sqlite3::Driver::new()));
        }
        #[cfg(feature = "pdo_mysql")]
        if driver_class.as_bytes() == PDO_MYSQL_DRIVER.as_bytes() {
            return Ok(Arc::new(crate::driver::pdo_mysql::Driver::new()));
        }
        #[cfg(feature = "mysqli")]
        if driver_class.as_bytes() == MYSQLI_DRIVER.as_bytes() {
            return Ok(Arc::new(crate::driver::mysqli::Driver::new()));
        }
        #[cfg(feature = "pdo_pgsql")]
        if driver_class.as_bytes() == PDO_PGSQL_DRIVER.as_bytes() {
            return Ok(Arc::new(crate::driver::pdo_pgsql::Driver::new()));
        }
        #[cfg(feature = "pgsql")]
        if driver_class.as_bytes() == PGSQL_DRIVER.as_bytes() {
            return Ok(Arc::new(crate::driver::pgsql::Driver::new()));
        }
        #[cfg(feature = "sqlsrv")]
        if driver_class.as_bytes() == SQLSRV_DRIVER.as_bytes() {
            return Ok(Arc::new(crate::driver::sqlsrv::Driver::new()));
        }
        #[cfg(feature = "pdo_sqlsrv")]
        if driver_class.as_bytes() == PDO_SQLSRV_DRIVER.as_bytes() {
            return Ok(Arc::new(crate::driver::pdo_sqlsrv::Driver::new()));
        }
        #[cfg(feature = "oci8")]
        if driver_class.as_bytes() == OCI8_DRIVER.as_bytes() {
            return Ok(Arc::new(crate::driver::oci8::Driver::new()));
        }
        #[cfg(feature = "pdo_oci")]
        if driver_class.as_bytes() == PDO_OCI_DRIVER.as_bytes() {
            return Ok(Arc::new(crate::driver::pdo_oci::Driver::new()));
        }
        #[cfg(feature = "ibm_db2")]
        if driver_class.as_bytes() == IBM_DB2_DRIVER.as_bytes() {
            return Ok(Arc::new(crate::driver::ibm_db2::Driver::new()));
        }
        if let Some(class) = driver_classes
            .iter()
            .find(|class| class.name.as_bytes() == driver_class.as_bytes())
        {
            return Ok((class.construct)());
        }
        if let Some((_, class)) = DRIVER_MAP
            .iter()
            .find(|(_, class)| class.as_bytes() == driver_class.as_bytes())
        {
            return Ok(Arc::new(UnavailableDriver { class }));
        }
        Err(Exception::invalid_driver_class(driver_class.as_bytes()))
    }
}

/// A driver of the map whose cargo feature is off: it has its class, and refuses
/// to connect or to give a platform.
struct UnavailableDriver {
    class: &'static str,
}

impl UnavailableDriver {
    fn refusal(&self) -> Exception {
        let reason = if self.class == PDO_SQLITE_DRIVER {
            "needs the pdo_sqlite cargo feature"
        } else if self.class == SQLITE3_DRIVER {
            "needs the sqlite3 cargo feature"
        } else if self.class == PDO_MYSQL_DRIVER {
            "needs the pdo_mysql cargo feature"
        } else if self.class == MYSQLI_DRIVER {
            "needs the mysqli cargo feature"
        } else if self.class == PDO_PGSQL_DRIVER {
            "needs the pdo_pgsql cargo feature"
        } else if self.class == PGSQL_DRIVER {
            "needs the pgsql cargo feature"
        } else if self.class == SQLSRV_DRIVER {
            "needs the sqlsrv cargo feature"
        } else if self.class == PDO_SQLSRV_DRIVER {
            "needs the pdo_sqlsrv cargo feature"
        } else if self.class == OCI8_DRIVER {
            "needs the oci8 cargo feature"
        } else if self.class == PDO_OCI_DRIVER {
            "needs the pdo_oci cargo feature"
        } else if self.class == IBM_DB2_DRIVER {
            "needs the ibm_db2 cargo feature"
        } else {
            "is not in this build"
        };
        Exception::new(
            Exception::UNSUPPORTED,
            format!("the driver {} {reason}", self.class),
        )
    }
}

/// The converter of a driver whose feature is off: it never has an
/// exception to convert, and keeps one as it is.
struct NoConversion;

impl ExceptionConverter for NoConversion {
    fn convert(&self, exception: Exception, _query: Option<Query>) -> Exception {
        exception
    }
}

impl Driver for UnavailableDriver {
    fn class(&self) -> &str {
        self.class
    }

    fn connect<'a>(
        &'a self,
        _params: &'a PhpArray,
    ) -> BoxFuture<'a, Result<Arc<dyn DriverConnection>, Exception>> {
        Box::pin(async move { Err(self.refusal()) })
    }

    fn get_database_platform<'a>(
        &'a self,
        _version_provider: &'a dyn ServerVersionProvider,
    ) -> BoxFuture<'a, Result<PlatformBox, Exception>> {
        Box::pin(async move { Err(self.refusal()) })
    }

    fn get_exception_converter(&self) -> Arc<dyn ExceptionConverter> {
        Arc::new(NoConversion)
    }
}
