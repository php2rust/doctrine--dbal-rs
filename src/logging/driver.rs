//! Port of Doctrine\DBAL\Logging\Driver.php.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Logging/Driver.php

use std::sync::Arc;

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use psr_log::{LoggerInterface, context};

use super::Connection;
use crate::driver::api::ExceptionConverter;
use crate::driver::middleware::AbstractDriverMiddleware;
use crate::driver::{
    BoxFuture, Connection as ConnectionInterface, Driver as DriverInterface, PlatformBox,
};
use crate::{Exception, ServerVersionProvider};

/// `final class Driver extends AbstractDriverMiddleware`.
pub struct Driver {
    parent: AbstractDriverMiddleware,
    logger: Arc<dyn LoggerInterface>,
}

impl Driver {
    pub const CLASS: &'static str = "Doctrine\\DBAL\\Logging\\Driver";

    /// `__construct($driver, $logger)` (internal: its middleware makes it).
    pub fn new(driver: Arc<dyn DriverInterface>, logger: Arc<dyn LoggerInterface>) -> Self {
        Self {
            parent: AbstractDriverMiddleware::new(driver),
            logger,
        }
    }
}

/// `maskPassword($params)`.
fn mask_password(params: &PhpArray) -> PhpArray {
    let mut params = params.clone();
    let password = Key::from("password");
    // isset(): a null password is not masked.
    if params.get(&password).is_some_and(|value| !value.is_null()) {
        params.insert(password, Value::string("<redacted>"));
    }
    params
}

impl DriverInterface for Driver {
    fn class(&self) -> &str {
        Self::CLASS
    }

    fn connect<'a>(
        &'a self,
        params: &'a PhpArray,
    ) -> BoxFuture<'a, Result<Arc<dyn ConnectionInterface>, Exception>> {
        Box::pin(async move {
            self.logger.info(
                "Connecting with parameters {params}",
                context([("params", Value::Array(mask_password(params)))]),
            );

            Ok(Arc::new(Connection::new(
                self.parent.connect(params).await?,
                Arc::clone(&self.logger),
            )) as Arc<dyn ConnectionInterface>)
        })
    }

    fn get_database_platform<'a>(
        &'a self,
        version_provider: &'a dyn ServerVersionProvider,
    ) -> BoxFuture<'a, Result<PlatformBox, Exception>> {
        self.parent.get_database_platform(version_provider)
    }

    fn get_exception_converter(&self) -> Arc<dyn ExceptionConverter> {
        self.parent.get_exception_converter()
    }
}
