//! Port of tests/Functional/Schema/PostgreSQL/ComparatorTest.php at
//! doctrine/dbal c435cd7ea33e17d2a89288caf994cf3d4549b879, on a live
//! `PostgreSQL` server: the `pdo_pgsql` cargo feature and
//! `DBAL_TEST_PGSQL_URL` (without the variable each test passes with a
//! note). Names and assertions are PHPUnit's. PHP's
//! `getChangedColumns()` keys are the lowercased old column names; the
//! port's list is searched by them.
//!
//! Upstream: doctrine/dbal tests/Functional/Schema/PostgreSQL/ComparatorTest.php
#![cfg(feature = "pdo_pgsql")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers; a panic is a test failure"
)]
#![allow(non_snake_case)]

mod comparator_test_utils;
mod pgsql_support;
mod schema_manager_support;
mod test_util;

use comparator_test_utils::{diff_from_actual_to_desired_table, diff_from_desired_to_actual_table};
use php_value::Value;
use php2rust_doctrine_dbal::schema::{Column, ColumnEditor, Table};
use php2rust_doctrine_dbal::types::Types;
use schema_manager_support::{drop_and_create_table, schema_manager};

/// `testColumnModification($initializeColumn, $modifyColumn)`.
async fn test_column_modification(
    test: &str,
    initialize_column: impl FnOnce(ColumnEditor) -> ColumnEditor,
    modify_column: impl FnOnce(ColumnEditor) -> ColumnEditor,
) {
    let Some(connection) = pgsql_support::pgsql(test).await else {
        return;
    };
    let schema_manager = schema_manager(&connection).await;
    let comparator = schema_manager.create_comparator().await.unwrap();

    let editor = Column::editor().set_unquoted_name("id");

    let editor = initialize_column(editor);

    let table = Table::editor()
        .set_unquoted_name("comparator_test", None)
        .set_columns(vec![editor.create().unwrap()])
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let table = table
        .edit()
        .unwrap()
        .modify_column_by_unquoted_name("id", modify_column)
        .create()
        .unwrap();

    assert!(
        diff_from_actual_to_desired_table(&schema_manager, &comparator, &table)
            .await
            .unwrap()
            .is_empty()
    );

    assert!(
        diff_from_desired_to_actual_table(&schema_manager, &comparator, &table)
            .await
            .unwrap()
            .is_empty()
    );
}

/// The `PostgreSQL` platform maps both BLOB and BINARY columns to the
/// BYTEA column type.
#[tokio::test]
async fn testCompareBinaryAndBlob() {
    test_column_modification(
        "testCompareBinaryAndBlob",
        |editor| editor.set_type_name(Types::BINARY),
        |editor| editor.set_type_name(Types::BLOB),
    )
    .await;
}

/// The `PostgreSQL` platform maps both BINARY and VARBINARY columns to the
/// BYTEA column type.
#[tokio::test]
async fn testCompareBinaryAndVarbinary() {
    test_column_modification(
        "testCompareBinaryAndVarbinary",
        |editor| editor.set_type_name(Types::BINARY),
        |editor| editor.set_fixed(true),
    )
    .await;
}

/// The `PostgreSQL` platform disregards the "length" attribute of BINARY
/// and VARBINARY columns.
#[tokio::test]
async fn testCompareBinariesOfDifferentLength() {
    test_column_modification(
        "testCompareBinariesOfDifferentLength",
        |editor| editor.set_type_name(Types::BINARY).set_length(Some(16)),
        |editor| editor.set_length(Some(32)),
    )
    .await;
}

#[tokio::test]
async fn testPlatformOptionsChangedColumnComparison() {
    let Some(connection) = pgsql_support::pgsql("testPlatformOptionsChangedColumnComparison").await
    else {
        return;
    };
    let schema_manager = schema_manager(&connection).await;
    let comparator = schema_manager.create_comparator().await.unwrap();

    let mut table = Table::editor()
        .set_unquoted_name("update_json_to_jsonb_table", None)
        .set_columns(vec![
            Column::editor()
                .set_unquoted_name("test")
                .set_type_name(Types::JSON)
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    let online_table = table.clone();
    table
        .get_column_mut("test")
        .unwrap()
        .set_platform_option("jsonb", Value::Bool(true));

    let compare_result = comparator.compare_tables(&online_table, &table).unwrap();
    assert_eq!(1, compare_result.get_changed_columns().len());
    assert_eq!(1, compare_result.get_modified_columns().len());

    let changed_column = compare_result
        .get_changed_columns()
        .iter()
        .find(|d| d.get_old_column().get_name().eq_ignore_ascii_case("test"))
        .expect("array has key");

    assert!(changed_column.has_platform_options_changed());
    assert_eq!(1, changed_column.count_changed_properties());
}
