//! `Doctrine\DBAL\Driver\OCI8\Middleware\InitializeSession`: a middleware
//! that sets the session's NLS formats to the ones DBAL's types read and
//! write on each new connection.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/OCI8/Middleware/InitializeSession.php

use std::sync::Arc;

use php2rs_compatibility_tools::value::PhpArray;

use crate::driver::api::ExceptionConverter;
use crate::driver::middleware::{AbstractDriverMiddleware, Middleware};
use crate::driver::{BoxFuture, Connection, Driver, PlatformBox};
use crate::{Exception, ServerVersionProvider};

/// `InitializeSession`.
#[derive(Debug, Clone, Copy, Default)]
pub struct InitializeSession;

impl InitializeSession {
    pub const CLASS: &'static str = "Doctrine\\DBAL\\Driver\\OCI8\\Middleware\\InitializeSession";
}

/// The `new class ($driver) extends AbstractDriverMiddleware` of `wrap()`.
struct InitializeSessionDriver(AbstractDriverMiddleware);

impl Driver for InitializeSessionDriver {
    fn class(&self) -> &'static str {
        "Doctrine\\DBAL\\Driver\\Middleware\\AbstractDriverMiddleware@anonymous"
    }

    fn connect<'a>(
        &'a self,
        params: &'a PhpArray,
    ) -> BoxFuture<'a, Result<Arc<dyn Connection>, Exception>> {
        Box::pin(async move {
            let connection = self.0.connect(params).await?;

            connection
                .exec(concat!(
                    "ALTER SESSION SET",
                    " NLS_DATE_FORMAT = 'YYYY-MM-DD HH24:MI:SS'",
                    " NLS_TIME_FORMAT = 'HH24:MI:SS'",
                    " NLS_TIMESTAMP_FORMAT = 'YYYY-MM-DD HH24:MI:SS'",
                    " NLS_TIMESTAMP_TZ_FORMAT = 'YYYY-MM-DD HH24:MI:SS TZH:TZM'",
                    " NLS_NUMERIC_CHARACTERS = '.,'",
                ))
                .await?;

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

impl Middleware for InitializeSession {
    fn wrap(&self, driver: Arc<dyn Driver>) -> Arc<dyn Driver> {
        Arc::new(InitializeSessionDriver(AbstractDriverMiddleware::new(
            driver,
        )))
    }
}
