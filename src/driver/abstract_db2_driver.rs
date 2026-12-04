//! Port of Doctrine\DBAL\Driver\AbstractDB2Driver.php: the base of the
//! IBM Db2 driver.
//!
//! The platform is always `DB2Platform` (the server version is not read).
//! As with the other abstract drivers, the class is a trait whose provided
//! methods are its methods.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/AbstractDB2Driver.php

use std::sync::Arc;

use super::api::{ExceptionConverter, ibmdb2};
use super::{BoxFuture, PlatformBox};
use crate::Exception;
use crate::platforms::DB2Platform;

/// Abstract base implementation of the `Driver` interface for IBM Db2
/// based drivers.
pub trait AbstractDB2Driver {
    /// `getDatabasePlatform($versionProvider)`.
    fn db2_database_platform(&self) -> BoxFuture<'_, Result<PlatformBox, Exception>> {
        Box::pin(async { Ok(Box::new(DB2Platform::new()) as PlatformBox) })
    }

    /// `getExceptionConverter()`.
    fn db2_exception_converter(&self) -> Arc<dyn ExceptionConverter> {
        Arc::new(ibmdb2::ExceptionConverter)
    }
}
