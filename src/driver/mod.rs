//! Port of Doctrine\DBAL\Driver.php: the interface that all DBAL drivers
//! implement, and the `Driver` namespace (the driver-level connection,
//! statement, result and exceptions).
//!
//! The interfaces are object-safe traits, so a connection holds its driver
//! as `Arc<dyn Driver>` as PHP holds an object of any class. What can wait
//! on the database returns a [`BoxFuture`]: the DBAL API is asynchronous
//! (PLAN.md, the async decision). Results are read into memory when the
//! statement executes, so fetching does not wait.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver.php

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::PhpArray;

use crate::platforms::AbstractPlatform;
use crate::{Exception, ServerVersionProvider};

pub mod abstract_db2_driver;
pub mod abstract_mysql_driver;
pub mod abstract_oracle_driver;
pub mod abstract_postgresql_driver;
mod abstract_sqlite_driver;
pub mod abstract_sqlserver_driver;
pub mod api;
#[cfg(feature = "blocking")]
mod blocking;
mod connection;
pub mod enable_foreign_keys;
mod fetch_utils;
pub mod ibm_db2;
pub mod middleware;
#[cfg(any(
    feature = "pdo_pgsql",
    feature = "pdo_mysql",
    feature = "mysqli",
    feature = "sqlsrv"
))]
mod mode;
#[cfg(any(feature = "pdo_mysql", feature = "mysqli"))]
mod mysql_charset;
#[cfg(any(feature = "pdo_mysql", feature = "mysqli"))]
mod mysql_tls;
#[cfg(feature = "mysqli")]
pub mod mysqli;
pub mod oci8;
#[cfg(any(
    feature = "pdo_sqlite",
    feature = "pdo_mysql",
    feature = "mysqli",
    feature = "pdo_pgsql"
))]
mod pdo_attributes;
#[cfg(any(feature = "pdo_mysql", feature = "mysqli"))]
pub mod pdo_mysql;
#[cfg(feature = "pdo_oci")]
pub mod pdo_oci;
#[cfg(feature = "pdo_pgsql")]
pub mod pdo_pgsql;
#[cfg(feature = "pdo_sqlite")]
pub mod pdo_sqlite;
#[cfg(feature = "pdo_sqlsrv")]
pub mod pdo_sqlsrv;
#[cfg(any(feature = "oci8", feature = "ibm_db2"))]
mod persistent;
#[cfg(feature = "pgsql")]
pub mod pgsql;
mod poll_now;
mod result;
#[cfg(feature = "sqlite3")]
pub mod sqlite3;
#[cfg(feature = "sqlsrv")]
pub mod sqlsrv;
mod statement;

pub use abstract_db2_driver::AbstractDB2Driver;
pub use abstract_mysql_driver::AbstractMySQLDriver;
pub use abstract_postgresql_driver::AbstractPostgreSQLDriver;
pub use abstract_sqlite_driver::AbstractSQLiteDriver;
pub use abstract_sqlserver_driver::AbstractSQLServerDriver;
pub use connection::{Connection, NativeConnection};
pub use enable_foreign_keys::EnableForeignKeys;
pub use fetch_utils::FetchUtils;
pub use poll_now::poll_now;
pub use result::Result;
pub use statement::Statement;

/// A future that a driver or connection method returns.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A database platform as a driver gives it.
pub type PlatformBox = Box<dyn AbstractPlatform + Send + Sync>;

/// Driver interface. Interface that all DBAL drivers must implement.
pub trait Driver: Send + Sync {
    /// `get_debug_type($driver)`: the class name.
    fn class(&self) -> &str;

    /// Attempts to create a connection with the database.
    fn connect<'a>(
        &'a self,
        params: &'a PhpArray,
    ) -> BoxFuture<'a, std::result::Result<Arc<dyn Connection>, Exception>>;

    /// Gets the `DatabasePlatform` instance that provides all the metadata
    /// about the platform this driver connects to.
    fn get_database_platform<'a>(
        &'a self,
        version_provider: &'a dyn ServerVersionProvider,
    ) -> BoxFuture<'a, std::result::Result<PlatformBox, Exception>>;

    /// Gets the `ExceptionConverter` that can be used to convert driver-level
    /// exceptions into DBAL exceptions.
    fn get_exception_converter(&self) -> Arc<dyn api::ExceptionConverter>;
}

/// The `PDO_PARAM_LOB` part of the PDO drivers' parameter hooks
/// (`pdo_sqlite`, `pdo_mysql`, `pdo_pgsql`): a stream resource binds as
/// what is left of it (`php_stream_copy_to_mem()`), and a closed one
/// fails with `HY105`. Other values give `None` and bind as before.
#[cfg(any(
    feature = "mysqli",
    feature = "pdo_mysql",
    feature = "pdo_oci",
    feature = "pdo_pgsql",
    feature = "pdo_sqlite",
    feature = "pdo_sqlsrv"
))]
pub(crate) fn pdo_lob_stream(
    value: &php_value::Value,
) -> std::result::Result<Option<Vec<u8>>, Exception> {
    let php_value::Value::Resource(stream) = value else {
        return Ok(None);
    };
    if !stream.is_open() {
        // `pdo_raise_impl_error($dbh, $stmt, "HY105", "Expected a stream resource")`.
        return Err(Exception::driver(
            Exception::PDO_EXCEPTION,
            "SQLSTATE[HY105]: Invalid parameter type: Expected a stream resource",
            Some("HY105".to_owned()),
            0,
        ));
    }
    Ok(Some(
        php_value::stream::stream_get_contents(stream, None, -1)?
            .map_or_else(Vec::new, |s| s.as_bytes().to_vec()),
    ))
}
