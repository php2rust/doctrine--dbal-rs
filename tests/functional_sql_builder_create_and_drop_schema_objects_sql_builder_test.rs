//! Port of tests/Functional/SQL/Builder/CreateAndDropSchemaObjectsSQLBuilderTest.php
//! at doctrine/dbal 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the
//! functional tests' connection (`tests/test_util`: `pdo_sqlite` in
//! memory, or a server); with the `pdo_pgsql` feature and
//! `DBAL_TEST_PGSQL_URL` the test also runs on `PostgreSQL`.
//!
//! Upstream: doctrine/dbal tests/Functional/SQL/Builder/CreateAndDropSchemaObjectsSQLBuilderTest.php

use php2rs_compatibility_tools::value::PhpArray;
use php2rs_doctrine_dbal::Connection;
use php2rs_doctrine_dbal::schema::{AbstractSchemaManager, Schema, SchemaManager, Table};
use php2rs_doctrine_dbal::types::Types;
use schema_manager_support::{column, primary_key, schema_manager};

use crate::{schema_manager_support, test_util};

/// `createTable($name, $otherName)`.
fn create_table(name: &str, other_name: &str) -> Table {
    let mut table = Table::editor()
        .set_unquoted_name(name, None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("other_id", Types::INTEGER).create().unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();
    table
        .add_foreign_key_constraint(other_name, &["other_id"], &["id"], PhpArray::new(), None)
        .unwrap();
    table
}

/// `introspectForeignKey($schemaManager, $tableName, $expectedForeignTableName)`.
async fn introspect_foreign_key(
    schema_manager: &SchemaManager<'_>,
    table_name: &str,
    expected_foreign_table_name: &str,
) {
    let foreign_keys = schema_manager
        .list_table_foreign_keys(table_name)
        .await
        .unwrap();
    assert_eq!(1, foreign_keys.len());
    assert_eq!(
        expected_foreign_table_name,
        foreign_keys[0].get_foreign_table_name().to_lowercase()
    );
}

async fn run(connection: &Connection) {
    let table1 = create_table("t1", "t2");
    let table2 = create_table("t2", "t1");

    let schema = Schema::editor()
        .set_tables(vec![table1, table2])
        .create()
        .unwrap();

    let schema_manager = schema_manager(connection).await;
    schema_manager.create_schema_objects(&schema).await.unwrap();

    introspect_foreign_key(&schema_manager, "t1", "t2").await;
    introspect_foreign_key(&schema_manager, "t2", "t1").await;

    schema_manager.drop_schema_objects(&schema).await.unwrap();

    assert!(!schema_manager.tables_exist(&["t1"]).await.unwrap());
    assert!(!schema_manager.tables_exist(&["t2"]).await.unwrap());
}

#[tokio::test]
async fn testCreateAndDropTablesWithCircularForeignKeys() {
    let connection = test_util::connection().await;
    run(&connection).await;
    drop(connection);
    #[cfg(feature = "pdo_pgsql")]
    if let Some(connection) =
        crate::pgsql_support::pgsql("testCreateAndDropTablesWithCircularForeignKeys").await
    {
        run(&connection).await;
    }
}
