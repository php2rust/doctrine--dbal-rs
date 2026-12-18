//! Port of the doctrine/dbal database abstraction layer. See docs/port.md for
//! the contract.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: none

#![deny(unsafe_code)]

#[cfg(doctest)]
#[doc = include_str!("../docs/port.md")]
struct ReadmeExample;

mod array_parameter_type;
pub mod cache;
mod column_case;
mod configuration;
mod connection;
mod connection_stand_in;
/// Doctrine\DBAL\Connections.
pub mod connections {
    pub use crate::connection::PrimaryReadReplicaConnection;
}
pub mod driver;
mod driver_manager;
pub mod exception;
mod expand_array_parameters;
pub mod logging;
mod parameter_type;
pub mod platforms;
pub mod portability;
pub mod query;
mod result;
mod server_version_provider;
pub mod sql;
mod sql_query;
mod statement;
pub mod tools;
mod transaction_isolation_level;
pub mod types;

// Slice SQLite platform.
pub mod deprecations;
pub mod schema;

pub use array_parameter_type::ArrayParameterType;
pub use column_case::ColumnCase;
pub use configuration::{Configuration, SchemaAssetsFilter};
pub use connection::{Connection, ConnectionOverrides};
pub use connection_stand_in::ConnectionStandIn;
pub use driver_manager::{
    DriverClass, DriverManager, PDO_MYSQL_DRIVER, PDO_SQLITE_DRIVER, WrapperClass,
    WrapperConstructor, is_connection_class, new_connection, register_wrapper_class,
};
pub use exception::{Exception, InvalidArgumentException};
pub use expand_array_parameters::{ArrayParametersException, ExpandArrayParameters};
pub use parameter_type::{ParameterType, WrapperParameterType};
pub use result::Result;
pub use server_version_provider::{ServerVersionProvider, StaticServerVersionProvider};
pub use sql_query::{ParameterTypes, Query};
pub use statement::Statement;
pub use transaction_isolation_level::{LockMode, TransactionIsolationLevel};
