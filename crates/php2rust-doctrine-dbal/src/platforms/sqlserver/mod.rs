//! Doctrine\DBAL\Platforms\SQLServer: the SQL Server platform's helpers.
//!
//! Upstream: none

mod comparator;
pub mod sql;
mod sqlserver_metadata_provider;

pub use comparator::Comparator;
pub use sqlserver_metadata_provider::SQLServerMetadataProvider;
