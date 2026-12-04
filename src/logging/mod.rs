//! Doctrine\DBAL\Logging: the middleware that logs what the driver does to
//! a PSR-3 logger (`psr_log::LoggerInterface`, the psr/log port).
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Logging/Middleware.php
#![allow(
    clippy::literal_string_with_formatting_args,
    reason = "PSR-3 messages hold {placeholder}s that the logger fills"
)]

mod connection;
mod driver;
mod statement;

use std::sync::Arc;

pub use connection::Connection;
pub use driver::Driver;
use psr_log::LoggerInterface;
pub use statement::{Statement, parameter_type_value};

use crate::driver::Driver as DriverInterface;
use crate::driver::middleware::Middleware as MiddlewareInterface;

/// `final class Middleware implements Middleware`.
#[derive(Clone)]
pub struct Middleware {
    logger: Arc<dyn LoggerInterface>,
}

impl Middleware {
    /// `__construct(LoggerInterface $logger)`.
    pub fn new(logger: Arc<dyn LoggerInterface>) -> Self {
        Self { logger }
    }
}

impl MiddlewareInterface for Middleware {
    fn wrap(&self, driver: Arc<dyn DriverInterface>) -> Arc<dyn DriverInterface> {
        Arc::new(Driver::new(driver, Arc::clone(&self.logger)))
    }
}
