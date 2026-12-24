//! Port of tests/Functional/Driver/DBAL6024Test.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e, on a live `PostgreSQL`
//! server: the `pdo_pgsql` cargo feature and `DBAL_TEST_PGSQL_URL`
//! (without the variable the test passes with a note, as upstream skips
//! it off `pdo_pgsql`).
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/DBAL6024Test.php
#![cfg(feature = "pdo_pgsql")]

use php2rs_compatibility_tools::value::PhpArray;
use php2rs_doctrine_dbal::ParameterTypes;
use php2rs_doctrine_dbal::schema::{AbstractSchemaManager, Table};
use php2rs_doctrine_dbal::types::Types;
use schema_manager_support::{
    column, drop_and_create_table, platform, primary_key, schema_manager,
};

use crate::{pgsql_support, schema_manager_support};

#[tokio::test]
async fn testDropPrimaryKey() {
    let Some(connection) = pgsql_support::pgsql("testDropPrimaryKey").await else {
        return;
    };

    let table = Table::editor()
        .set_unquoted_name("mytable", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();
    drop_and_create_table(&connection, &table).await;

    let new_table = table
        .edit()
        .unwrap()
        .drop_primary_key_constraint()
        .create()
        .unwrap();

    let schema_manager = schema_manager(&connection).await;
    let diff = schema_manager
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(&table, &new_table)
        .unwrap();

    let statements = platform(&connection)
        .await
        .get_alter_table_sql(&diff)
        .unwrap();
    for statement in statements {
        connection
            .execute_statement(&statement, &PhpArray::new(), &ParameterTypes::new())
            .await
            .unwrap();
    }

    let validation_schema = schema_manager.introspect_schema().await.unwrap();
    let validation_table = validation_schema
        .get_table(&table.get_object_name().unwrap().to_string())
        .unwrap();
    assert!(validation_table.get_primary_key().is_none());
}
