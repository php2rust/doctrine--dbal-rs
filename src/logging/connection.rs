//! Port of Doctrine\DBAL\Logging\Connection.php. PHP logs `Disconnecting`
//! in `__destruct()`; here it is `Drop`, when the last holder of the
//! connection lets it go.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Logging/Connection.php

use std::sync::Arc;

use php2rs_compatibility_tools::value::{PhpString, Value};
use psr_log::{Context, LoggerInterface, context};

use super::Statement;
use crate::Exception;
use crate::driver::middleware::AbstractConnectionMiddleware;
use crate::driver::{
    BoxFuture, Connection as ConnectionInterface, NativeConnection, Result,
    Statement as DriverStatement,
};

/// `final class Connection extends AbstractConnectionMiddleware`.
pub struct Connection {
    parent: AbstractConnectionMiddleware,
    logger: Arc<dyn LoggerInterface>,
}

impl Connection {
    /// `__construct($connection, $logger)` (internal: its driver makes it).
    pub fn new(connection: Arc<dyn ConnectionInterface>, logger: Arc<dyn LoggerInterface>) -> Self {
        Self {
            parent: AbstractConnectionMiddleware::new(connection),
            logger,
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.logger.info("Disconnecting", Context::new());
    }
}

impl ConnectionInterface for Connection {
    fn prepare<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, std::result::Result<Box<dyn DriverStatement>, Exception>> {
        Box::pin(async move {
            Ok(Box::new(Statement::new(
                self.parent.prepare(sql).await?,
                Arc::clone(&self.logger),
                sql.to_owned(),
            )) as Box<dyn DriverStatement>)
        })
    }

    fn query<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, std::result::Result<Box<dyn Result>, Exception>> {
        self.logger
            .debug("Executing query: {sql}", context([("sql", sql)]));
        self.parent.query(sql)
    }

    fn quote(&self, value: &[u8]) -> std::result::Result<PhpString, Exception> {
        self.parent.quote(value)
    }

    fn exec<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, std::result::Result<i64, Exception>> {
        self.logger
            .debug("Executing statement: {sql}", context([("sql", sql)]));
        self.parent.exec(sql)
    }

    fn last_insert_id(&self) -> BoxFuture<'_, std::result::Result<Value, Exception>> {
        self.parent.last_insert_id()
    }

    fn begin_transaction(&self) -> BoxFuture<'_, std::result::Result<(), Exception>> {
        self.logger.debug("Beginning transaction", Context::new());
        self.parent.begin_transaction()
    }

    fn commit(&self) -> BoxFuture<'_, std::result::Result<(), Exception>> {
        self.logger.debug("Committing transaction", Context::new());
        self.parent.commit()
    }

    fn roll_back(&self) -> BoxFuture<'_, std::result::Result<(), Exception>> {
        self.logger
            .debug("Rolling back transaction", Context::new());
        self.parent.roll_back()
    }

    fn get_server_version(&self) -> BoxFuture<'_, std::result::Result<String, Exception>> {
        self.parent.get_server_version()
    }

    fn get_native_connection(&self) -> NativeConnection {
        self.parent.get_native_connection()
    }
}
