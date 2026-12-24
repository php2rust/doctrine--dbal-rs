//! `Doctrine\DBAL\Driver\AbstractSQLiteDriver\Middleware\EnableForeignKeys`:
//! a middleware that runs `PRAGMA foreign_keys=ON` on each new `SQLite`
//! connection.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/AbstractSQLiteDriver/Middleware/EnableForeignKeys.php

use std::sync::Arc;

use php2rs_compatibility_tools::value::PhpArray;

use super::api::ExceptionConverter;
use super::middleware::{AbstractDriverMiddleware, Middleware};
use super::{BoxFuture, Connection, Driver, PlatformBox};
use crate::{Exception, ServerVersionProvider};

/// `EnableForeignKeys`.
#[derive(Debug, Clone, Copy, Default)]
pub struct EnableForeignKeys;

impl EnableForeignKeys {
    pub const CLASS: &'static str =
        "Doctrine\\DBAL\\Driver\\AbstractSQLiteDriver\\Middleware\\EnableForeignKeys";
}

/// The `new class ($driver) extends AbstractDriverMiddleware` of `wrap()`.
struct EnableForeignKeysDriver(AbstractDriverMiddleware);

impl Driver for EnableForeignKeysDriver {
    fn class(&self) -> &'static str {
        "Doctrine\\DBAL\\Driver\\Middleware\\AbstractDriverMiddleware@anonymous"
    }

    fn connect<'a>(
        &'a self,
        params: &'a PhpArray,
    ) -> BoxFuture<'a, Result<Arc<dyn Connection>, Exception>> {
        Box::pin(async move {
            let connection = self.0.connect(params).await?;

            connection.exec("PRAGMA foreign_keys=ON").await?;

            Ok(connection)
        })
    }

    fn get_database_platform<'a>(
        &'a self,
        version_provider: &'a dyn ServerVersionProvider,
    ) -> BoxFuture<'a, Result<PlatformBox, Exception>> {
        self.0.get_database_platform(version_provider)
    }

    fn get_exception_converter(&self) -> Arc<dyn ExceptionConverter> {
        self.0.get_exception_converter()
    }
}

impl Middleware for EnableForeignKeys {
    fn wrap(&self, driver: Arc<dyn Driver>) -> Arc<dyn Driver> {
        Arc::new(EnableForeignKeysDriver(AbstractDriverMiddleware::new(
            driver,
        )))
    }
}
