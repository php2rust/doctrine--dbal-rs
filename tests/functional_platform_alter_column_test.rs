//! Port of tests/Functional/Platform/AlterColumnTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server).
//! Names and assertions are PHPUnit's. `assertUnqualifiedNameListEquals()`
//! compares the identifiers' values: `SQLite` does not fold unquoted
//! names, so both lists quote to the same names. The two collation tests
//! run on `PostgreSQL` only (`tests/servers_support`).
//!
//! Upstream: doctrine/dbal tests/Functional/Platform/AlterColumnTest.php

use php_value::PhpArray;
use php2rust_doctrine_dbal::schema::{AbstractSchemaManager, Table};
use php2rust_doctrine_dbal::types::Types;
use php2rust_doctrine_dbal::{Connection, ParameterTypes};
use schema_manager_support::{column, drop_and_create_table, schema_manager};
use servers_support::{On, for_each};

use crate::{schema_manager_support, servers_support, test_util};

#[tokio::test]
async fn testColumnPositionRetainedAfterAltering() {
    let connection = test_util::connection().await;
    let table = Table::editor()
        .set_unquoted_name("test_alter", None)
        .set_columns(vec![
            column("c1", Types::INTEGER).create().unwrap(),
            column("c2", Types::INTEGER).create().unwrap(),
        ])
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let table = table
        .edit()
        .unwrap()
        .modify_column_by_unquoted_name("c1", |editor| {
            editor.set_type_name(Types::STRING).set_length(Some(16))
        })
        .create()
        .unwrap();

    let sm = schema_manager(&connection).await;
    let diff = sm
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(
            &sm.introspect_table_by_unquoted_name("test_alter", None)
                .await
                .unwrap(),
            &table,
        )
        .unwrap();

    sm.alter_table(&diff).await.unwrap();

    let table = sm
        .introspect_table_by_unquoted_name("test_alter", None)
        .await
        .unwrap();

    let names: Vec<String> = table
        .get_columns()
        .iter()
        .map(|column| {
            column
                .get_object_name()
                .unwrap()
                .get_identifier()
                .get_value()
                .to_owned()
        })
        .collect();
    assert_eq!(vec!["c1", "c2"], names);
}

/// The table is created, and no difference is found to the database's.
async fn assert_no_diff_after_creating(connection: &Connection, table: &Table) {
    drop_and_create_table(connection, table).await;

    let sm = schema_manager(connection).await;
    let diff = sm
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(
            &sm.introspect_table_by_unquoted_name("test_alter", None)
                .await
                .unwrap(),
            table,
        )
        .unwrap();

    assert!(diff.is_empty());
}

#[tokio::test]
async fn testSupportsCollations() {
    let test = "testSupportsCollations";
    for_each(test, &[On::PgSql], async |connection| {
        let table = Table::editor()
            .set_unquoted_name("test_alter", None)
            .set_columns(vec![
                column("c1", Types::STRING)
                    .set_collation(Some("en_US.utf8"))
                    .create()
                    .unwrap(),
                column("c2", Types::STRING).create().unwrap(),
            ])
            .create()
            .unwrap();

        assert_no_diff_after_creating(&connection, &table).await;
    })
    .await;
}

#[tokio::test]
async fn testSupportsIcuCollationProviders() {
    let test = "testSupportsIcuCollationProviders";
    for_each(test, &[On::PgSql], async |connection| {
        let has_icu_collations = connection
            .fetch_one(
                "SELECT 1 FROM pg_collation WHERE collprovider = 'icu'",
                &PhpArray::new(),
                &ParameterTypes::new(),
            )
            .await
            .unwrap()
            .is_some();

        if !has_icu_collations {
            test_util::mark_test_skipped(
                test,
                "This test requires ICU collations to be available.",
            );
            return;
        }

        let table = Table::editor()
            .set_unquoted_name("test_alter", None)
            .set_columns(vec![
                column("c1", Types::STRING)
                    .set_collation(Some("en-US-x-icu"))
                    .create()
                    .unwrap(),
            ])
            .create()
            .unwrap();

        assert_no_diff_after_creating(&connection, &table).await;
    })
    .await;
}
