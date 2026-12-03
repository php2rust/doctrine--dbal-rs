//! Port of Doctrine\DBAL\Driver\AbstractSQLServerDriver.php and its
//! `Exception\PortWithoutHost`.
//!
//! The base of the SQL Server drivers: the platform is always
//! `SQLServerPlatform` (the server version is not read). As with the other
//! abstract drivers, the class is a trait whose provided methods are its
//! methods. The `odbc` module (the `sqlsrv` cargo feature) is what both
//! drivers' extensions get from Microsoft's ODBC driver.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/AbstractSQLServerDriver.php src/Driver/AbstractSQLServerDriver/Exception/PortWithoutHost.php

use std::sync::Arc;

use super::api::{ExceptionConverter, sqlsrv};
use super::{BoxFuture, PlatformBox};
use crate::Exception;
use crate::platforms::SQLServerPlatform;

#[cfg(feature = "sqlsrv")]
pub mod odbc;
#[cfg(feature = "sqlsrv")]
pub(crate) mod placeholders;

/// Abstract base implementation of the `Driver` interface for SQL Server
/// based drivers.
pub trait AbstractSQLServerDriver {
    /// `getDatabasePlatform($versionProvider)`.
    fn sqlserver_database_platform(&self) -> BoxFuture<'_, Result<PlatformBox, Exception>> {
        Box::pin(async { Ok(Box::new(SQLServerPlatform::new()) as PlatformBox) })
    }

    /// `getExceptionConverter()`.
    fn sqlserver_exception_converter(&self) -> Arc<dyn ExceptionConverter> {
        Arc::new(sqlsrv::ExceptionConverter)
    }
}

/// `PortWithoutHost::new()`.
pub fn port_without_host() -> Exception {
    Exception::driver(
        Exception::SQLSRV_PORT_WITHOUT_HOST,
        "Connection port specified without the host",
        None,
        0,
    )
}
