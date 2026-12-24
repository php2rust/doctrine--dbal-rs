//! Port of Doctrine\DBAL\Driver\AbstractOracleDriver.php: the base of the
//! Oracle drivers, and (the `oci8` cargo feature) what the Oracle Call
//! Interface gives PHP's oci8 and `pdo_oci` extensions (`oci`).
//!
//! The platform is always `OraclePlatform` (the server version is not
//! read). As with the other abstract drivers, the class is a trait whose
//! provided methods are its methods.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/AbstractOracleDriver.php

use std::sync::Arc;

use php2rs_compatibility_tools::value::{PhpArray, PhpString};

use super::api::{ExceptionConverter, oci};
use super::{BoxFuture, PlatformBox};
use crate::Exception;
use crate::platforms::OraclePlatform;

mod easy_connect_string;
#[cfg(feature = "oci8")]
pub(crate) mod oci_client;

pub use easy_connect_string::EasyConnectString;

/// Abstract base implementation of the `Driver` interface for Oracle based
/// drivers.
pub trait AbstractOracleDriver {
    /// `getDatabasePlatform($versionProvider)`.
    fn oracle_database_platform(&self) -> BoxFuture<'_, Result<PlatformBox, Exception>> {
        Box::pin(async { Ok(Box::new(OraclePlatform::new()) as PlatformBox) })
    }

    /// `getExceptionConverter()`.
    fn oracle_exception_converter(&self) -> Arc<dyn ExceptionConverter> {
        Arc::new(oci::ExceptionConverter)
    }

    /// `getEasyConnectString($params)`.
    fn get_easy_connect_string(&self, params: &PhpArray) -> Result<PhpString, Exception> {
        Ok(EasyConnectString::from_connection_parameters(params)?
            .to_php_string()
            .clone())
    }
}
