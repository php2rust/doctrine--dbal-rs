//! Port of Doctrine\DBAL\Schema\SchemaManagerFactory.php and
//! DefaultSchemaManagerFactory.php.
//!
//! The factory hands out a [`SchemaManager`], the enum of the ported
//! managers (the `AbstractSchemaManager` trait is not object-safe), so a
//! custom factory makes one of them, which it may configure as it likes.
//! The factory is a trait object (`Configuration::setSchemaManagerFactory()`
//! keeps an `Arc<dyn SchemaManagerFactory>`), so its method returns a
//! boxed future.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Schema/SchemaManagerFactory.php
//! Upstream: doctrine/dbal src/Schema/DefaultSchemaManagerFactory.php

use super::schema_manager::SchemaManager;
use crate::Connection;
use crate::driver::BoxFuture;
use crate::exception::Exception;

/// Creates a schema manager for the given connection.
///
/// This interface is an extension point for applications that need to
/// override schema managers.
pub trait SchemaManagerFactory: Send + Sync {
    fn create_schema_manager<'c>(
        &'c self,
        connection: &'c Connection,
    ) -> BoxFuture<'c, Result<SchemaManager<'c>, Exception>>;
}

/// A schema manager factory that returns the default schema manager for
/// the given platform.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DefaultSchemaManagerFactory;

impl SchemaManagerFactory for DefaultSchemaManagerFactory {
    /// Fails if the platform does not support creating schema managers
    /// yet.
    fn create_schema_manager<'c>(
        &'c self,
        connection: &'c Connection,
    ) -> BoxFuture<'c, Result<SchemaManager<'c>, Exception>> {
        Box::pin(async move {
            connection
                .get_database_platform()
                .await?
                .create_schema_manager(connection)
        })
    }
}
