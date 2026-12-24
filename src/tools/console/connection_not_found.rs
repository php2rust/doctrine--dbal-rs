//! Port of `Doctrine\DBAL\Tools\Console\ConnectionNotFound`.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Tools/Console/ConnectionNotFound.php

use std::fmt;

use php2rs_compatibility_tools::value::Thrown;

/// `ConnectionNotFound` (extends `OutOfBoundsException`): no connection
/// has the given name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionNotFound {
    message: String,
}

impl ConnectionNotFound {
    /// `ConnectionNotFound::class`.
    pub const CLASS: &'static str = "Doctrine\\DBAL\\Tools\\Console\\ConnectionNotFound";

    /// `new ConnectionNotFound($message)`.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// `getMessage()`.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ConnectionNotFound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ConnectionNotFound {}

impl From<ConnectionNotFound> for Thrown {
    fn from(e: ConnectionNotFound) -> Self {
        Self::new(ConnectionNotFound::CLASS, e.message, 0)
    }
}
