//! Doctrine\DBAL\Schema: the schema value objects the platforms' SQL
//! takes.
//!
//! Upstream: none

mod abstract_asset;
// Slice SchemaManager.
mod abstract_schema_manager;
mod array_map;
mod collections;
mod column;
mod column_diff;
mod column_editor;
mod db2_schema_manager;
pub mod introspection;
pub mod metadata;
mod mysql_schema_manager;
mod oracle_schema_manager;
mod postgresql_schema_manager;
mod schema_manager;
mod schema_manager_factory;
mod sqlite_schema_manager;
mod sqlserver_schema_manager;
// Slice Comparator.
mod comparator;
mod comparator_config;
mod default_expression;
pub mod exception;
mod foreign_key_constraint;
mod foreign_key_constraint_editor;
mod identifier;
mod index;
mod index_editor;
pub mod name;
mod primary_key_constraint;
#[allow(clippy::module_inception, reason = "Schema.php is a file of Schema\\")]
mod schema;
mod schema_config;
mod schema_diff;
mod schema_editor;
mod sequence;
mod sequence_editor;
mod table;
mod table_diff;
mod table_editor;
mod unique_constraint;
mod unique_constraint_editor;
mod view;
mod view_editor;

pub use abstract_asset::{AbstractAsset, AssetKind, NameParser};
// Slice SchemaManager.
pub use abstract_schema_manager::{AbstractSchemaManager, Row};
pub use array_map::ArrayMap;
pub use collections::{
    CollectionError, NamedObject, OptionallyNamedObject, OptionallyUnqualifiedNamedObjectSet,
    UnqualifiedNamedObjectSet,
};
pub(crate) use column::array_merge_into as column_array_merge;
pub use column::{Column, ColumnType, TypeObject};
pub use column_diff::ColumnDiff;
pub use column_editor::ColumnEditor;
// Slice Comparator.
pub use comparator::Comparator;
pub use comparator_config::ComparatorConfig;
pub use db2_schema_manager::DB2SchemaManager;
pub use default_expression::{
    CurrentDate, CurrentTime, CurrentTimestamp, DefaultExpression, DefaultExpressionObject,
};
pub use foreign_key_constraint::{
    Deferrability, ForeignKeyConstraint, MatchType, ReferentialAction,
};
pub use foreign_key_constraint_editor::ForeignKeyConstraintEditor;
pub use identifier::Identifier;
pub use index::{Index, IndexType, IndexedColumn};
pub use index_editor::IndexEditor;
pub use mysql_schema_manager::MySQLSchemaManager;
pub use oracle_schema_manager::OracleSchemaManager;
pub use postgresql_schema_manager::PostgreSQLSchemaManager;
pub use primary_key_constraint::{PrimaryKeyConstraint, PrimaryKeyConstraintEditor};
pub use schema::Schema;
pub use schema_config::{SchemaConfig, TableConfiguration};
pub use schema_diff::{SchemaDiff, SchemaDiffParts};
pub use schema_editor::SchemaEditor;
pub use schema_manager::{SchemaComparator, SchemaManager, SchemaMetadataProvider};
pub use schema_manager_factory::{DefaultSchemaManagerFactory, SchemaManagerFactory};
pub use sequence::Sequence;
pub use sequence_editor::SequenceEditor;
pub use sqlite_schema_manager::SQLiteSchemaManager;
pub use sqlserver_schema_manager::SQLServerSchemaManager;
pub use table::{Table, TableParts};
pub use table_diff::{IndexRename, TableDiff, TableDiffParts};
pub use table_editor::{TableEditor, TableIndex};
pub use unique_constraint::UniqueConstraint;
pub use unique_constraint_editor::UniqueConstraintEditor;
pub use view::View;
pub use view_editor::ViewEditor;
