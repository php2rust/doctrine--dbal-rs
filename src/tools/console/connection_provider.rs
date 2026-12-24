//! Port of `Doctrine\DBAL\Tools\Console\ConnectionProvider`.
//!
//! Both methods can throw what the provider's own source throws: an
//! implementation over a manager registry lets the registry's exceptions
//! pass, so the error is any PHP exception.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Tools/Console/ConnectionProvider.php

pub mod single_connection_provider;

use std::sync::Arc;

use php2rs_compatibility_tools::value::Thrown;

use crate::Connection;

/// `ConnectionProvider`: where a command gets its connection.
pub trait ConnectionProvider: Send + Sync {
    /// `getDefaultConnection()`.
    fn get_default_connection(&self) -> Result<Arc<Connection>, Thrown>;

    /// `getConnection($name)`; a
    /// [`ConnectionNotFound`](super::ConnectionNotFound) when no connection
    /// has that name.
    fn get_connection(&self, name: &str) -> Result<Arc<Connection>, Thrown>;
}
