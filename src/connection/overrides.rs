//! The methods of `Doctrine\DBAL\Connection` that a subclass overrides: a
//! class that extends `Connection` (or a PHPUnit mock built with
//! `getMockBuilder(Connection::class)->onlyMethods([...])`) replaces some
//! methods and inherits the others. Rust has no subclasses of the
//! `Connection` struct, so a connection built with
//! [`Connection::with_overrides`] asks its [`ConnectionOverrides`] first.
//! A method that gives `None` runs `Connection`'s own body.
//!
//! A replaced method gets the connection as `$this`. The connection calls
//! its overrides also from its own methods, as PHP's `$this->...()` calls
//! dispatch to the subclass: `delete()` runs through an overridden
//! `executeStatement()`.
//!
//! Upstream: none

use php2rs_compatibility_tools::value::{PhpArray, PhpString};

use super::Connection;
use crate::driver::BoxFuture;
use crate::platforms::AbstractPlatform;
use crate::{Exception, ParameterTypes, Result};

type StdResult<T> = std::result::Result<T, Exception>;

/// The overridable methods of `Connection`. Each method gives `None` by
/// default: the connection then runs its own body.
pub trait ConnectionOverrides: Send + Sync {
    /// `executeQuery($sql, $params, $types)`.
    fn execute_query<'c, 'a>(
        &'a self,
        _connection: &'c Connection,
        _sql: &'a str,
        _params: &'a PhpArray,
        _types: &'a ParameterTypes,
    ) -> Option<BoxFuture<'a, StdResult<Result<'c>>>>
    where
        'c: 'a,
    {
        None
    }

    /// `executeStatement($sql, $params, $types)`.
    fn execute_statement<'a>(
        &'a self,
        _connection: &'a Connection,
        _sql: &'a str,
        _params: &'a PhpArray,
        _types: &'a ParameterTypes,
    ) -> Option<BoxFuture<'a, StdResult<i64>>> {
        None
    }

    /// `delete($table, $criteria, $types)`.
    fn delete<'a>(
        &'a self,
        _connection: &'a Connection,
        _table: &'a str,
        _criteria: &'a PhpArray,
        _types: &'a ParameterTypes,
    ) -> Option<BoxFuture<'a, StdResult<i64>>> {
        None
    }

    /// `quote($value)`: synchronous, as in PHP, so that the query
    /// builder's quoting (`ConnectionStandIn::quote()`) asks it too.
    fn quote(&self, _connection: &Connection, _value: &[u8]) -> Option<StdResult<PhpString>> {
        None
    }

    /// `getDatabasePlatform()`: the platform (which the overrides keep), or
    /// the exception it throws.
    fn get_database_platform<'a>(
        &'a self,
        _connection: &'a Connection,
    ) -> Option<BoxFuture<'a, StdResult<&'a (dyn AbstractPlatform + Send + Sync + 'static)>>> {
        None
    }

    /// `getDatabasePlatform()` as a shared handle
    /// ([`Connection::get_shared_database_platform`]).
    fn get_shared_database_platform<'a>(
        &'a self,
        _connection: &'a Connection,
    ) -> Option<BoxFuture<'a, StdResult<crate::platforms::SharedPlatform>>> {
        None
    }

    /// `isTransactionActive()`.
    fn is_transaction_active(&self, _connection: &Connection) -> Option<bool> {
        None
    }

    /// `commit()`.
    fn commit<'a>(&'a self, _connection: &'a Connection) -> Option<BoxFuture<'a, StdResult<()>>> {
        None
    }

    /// `rollBack()`.
    fn roll_back<'a>(
        &'a self,
        _connection: &'a Connection,
    ) -> Option<BoxFuture<'a, StdResult<()>>> {
        None
    }
}
