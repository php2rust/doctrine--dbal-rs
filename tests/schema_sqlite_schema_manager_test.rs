//! Port of tests/Schema/SQLiteSchemaManagerTest.php.
//!
//! The anonymous subclass of `SQLiteSchemaManager` is `Manager`: its own
//! `selectForeignKeyColumns()` keeps the database name and calls the
//! parent's; every other abstract or overridden method that the test
//! reaches is the parent's. The stubbed `Connection::getDatabase()` returns
//! "main", which is what a real `SQLite` connection returns.
//!
//! Upstream: doctrine/dbal tests/Schema/SQLiteSchemaManagerTest.php

use std::cell::RefCell;

use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::platforms::sqlite::SQLiteMetadataProvider;
use php2rs_doctrine_dbal::platforms::{AbstractPlatform, SQLitePlatform};
use php2rs_doctrine_dbal::schema::{
    AbstractSchemaManager, ArrayMap, Column, ForeignKeyConstraint, SQLiteSchemaManager, View,
};
use php2rs_doctrine_dbal::{Connection, Exception, Result as DbalResult};

use crate::connection_support;

struct Manager<'c> {
    parent: SQLiteSchemaManager<'c>,
    passed_database_name: RefCell<Option<String>>,
}

impl<'c> AbstractSchemaManager<'c> for Manager<'c> {
    type MetadataProvider = SQLiteMetadataProvider<'c>;

    async fn select_foreign_key_columns(
        &self,
        database_name: &str,
        table_name: Option<&str>,
    ) -> Result<DbalResult<'c>, Exception> {
        *self.passed_database_name.borrow_mut() = Some(database_name.to_owned());

        self.parent
            .select_foreign_key_columns(database_name, table_name)
            .await
    }

    fn connection(&self) -> &'c Connection {
        self.parent.connection()
    }

    fn platform(&self) -> &'c dyn AbstractPlatform {
        self.parent.platform()
    }

    async fn create_metadata_provider(&self) -> Result<Self::MetadataProvider, Exception> {
        self.parent.create_metadata_provider().await
    }

    async fn select_table_names(&self, database_name: &str) -> Result<DbalResult<'c>, Exception> {
        self.parent.select_table_names(database_name).await
    }

    async fn select_table_columns(
        &self,
        database_name: &str,
        table_name: Option<&str>,
    ) -> Result<DbalResult<'c>, Exception> {
        self.parent
            .select_table_columns(database_name, table_name)
            .await
    }

    async fn select_index_columns(
        &self,
        database_name: &str,
        table_name: Option<&str>,
    ) -> Result<DbalResult<'c>, Exception> {
        self.parent
            .select_index_columns(database_name, table_name)
            .await
    }

    async fn fetch_table_options_by_table(
        &self,
        database_name: &str,
        table_name: Option<&str>,
    ) -> Result<ArrayMap<PhpArray>, Exception> {
        self.parent
            .fetch_table_options_by_table(database_name, table_name)
            .await
    }

    fn get_portable_table_column_definition(
        &self,
        table_column: &PhpArray,
    ) -> Result<Column, Exception> {
        self.parent
            .get_portable_table_column_definition(table_column)
    }

    fn get_portable_table_definition(&self, table: &PhpArray) -> Result<String, Exception> {
        self.parent.get_portable_table_definition(table)
    }

    fn get_portable_view_definition(&self, view: &PhpArray) -> Result<View, Exception> {
        self.parent.get_portable_view_definition(view)
    }

    fn get_portable_table_foreign_key_definition(
        &self,
        table_foreign_key: &PhpArray,
    ) -> Result<ForeignKeyConstraint, Exception> {
        self.parent
            .get_portable_table_foreign_key_definition(table_foreign_key)
    }

    async fn get_portable_table_foreign_keys_list(
        &self,
        rows: &[PhpArray],
    ) -> Result<Vec<ForeignKeyConstraint>, Exception> {
        self.parent.get_portable_table_foreign_keys_list(rows).await
    }
}

#[tokio::test]
async fn testListTableForeignKeysDefaultDatabasePassing() {
    let connection = connection_support::sqlite();
    let platform = SQLitePlatform::new();
    assert!(
        connection
            .get_database()
            .await
            .unwrap()
            .unwrap()
            .identical(&Value::string("main"))
    );

    let manager = Manager {
        parent: SQLiteSchemaManager::new(&connection, &platform),
        passed_database_name: RefCell::new(None),
    };

    manager.list_table_foreign_keys("t").await.unwrap();
    assert_eq!(
        Some("main"),
        manager.passed_database_name.borrow().as_deref()
    );
}
