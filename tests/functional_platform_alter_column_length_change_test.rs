//! Port of tests/Functional/Platform/AlterColumnLengthChangeTest.php at
//! doctrine/dbal 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server). Names and assertions are PHPUnit's.
//!
//! Upstream: doctrine/dbal tests/Functional/Platform/AlterColumnLengthChangeTest.php

use php2rust_doctrine_dbal::schema::{AbstractSchemaManager, Table};
use php2rust_doctrine_dbal::types::Types;
use schema_manager_support::{column, drop_and_create_table, schema_manager};

use crate::{schema_manager_support, test_util};

#[tokio::test]
async fn testColumnLengthIsChanged() {
    let connection = test_util::connection().await;
    let table = Table::editor()
        .set_unquoted_name("test_alter_length", None)
        .set_columns(vec![
            column("c1", Types::STRING)
                .set_length(Some(50))
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let sm = schema_manager(&connection).await;
    let table = sm
        .introspect_table_by_unquoted_name("test_alter_length", None)
        .await
        .unwrap();
    let columns = table.get_columns();
    assert_eq!(1, columns.len());
    assert_eq!(Some(50), columns[0].get_length());

    let table = table
        .edit()
        .unwrap()
        .modify_column_by_unquoted_name("c1", |editor| editor.set_length(Some(100)))
        .create()
        .unwrap();

    let diff = sm
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(
            &sm.introspect_table_by_unquoted_name("test_alter_length", None)
                .await
                .unwrap(),
            &table,
        )
        .unwrap();

    sm.alter_table(&diff).await.unwrap();

    let table = sm
        .introspect_table_by_unquoted_name("test_alter_length", None)
        .await
        .unwrap();
    let columns = table.get_columns();

    assert_eq!(1, columns.len());
    assert_eq!(Some(100), columns[0].get_length());
}
