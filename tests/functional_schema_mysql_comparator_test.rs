//! Port of tests/Functional/Schema/MySQL/ComparatorTest.php, which upstream
//! runs on `MySQL` and `MariaDB` only (`DBAL_TEST_MYSQL_URL`; without it
//! the tests pass with a note). A data provider's cases run in one test,
//! in order.
//!
//! Upstream: doctrine/dbal tests/Functional/Schema/MySQL/ComparatorTest.php

use comparator_test_utils::{
    assert_diff_not_empty, diff_from_actual_to_desired_table, diff_from_desired_to_actual_table,
};
use connection_support::{array, s};
use php2rs_compatibility_tools::value::PhpArray;
use php2rs_doctrine_dbal::Connection;
use php2rs_doctrine_dbal::platforms::{
    LENGTH_LIMIT_BLOB, LENGTH_LIMIT_MEDIUMBLOB, LENGTH_LIMIT_MEDIUMTEXT, LENGTH_LIMIT_TEXT,
    LENGTH_LIMIT_TINYBLOB, LENGTH_LIMIT_TINYTEXT,
};
use php2rs_doctrine_dbal::schema::{ColumnEditor, Table};
use php2rs_doctrine_dbal::types::Types;
use schema_manager_support::{column, drop_and_create_table, exec, schema_manager};
use servers_support::{On, for_each};

use crate::{
    comparator_test_utils, connection_support, schema_manager_support, servers_support, test_util,
};

/// `lobColumnProvider()`.
const LOB_COLUMNS: [(&str, i64); 6] = [
    (Types::BLOB, LENGTH_LIMIT_TINYBLOB),
    (Types::BLOB, LENGTH_LIMIT_BLOB),
    (Types::BLOB, LENGTH_LIMIT_MEDIUMBLOB),
    (Types::TEXT, LENGTH_LIMIT_TINYTEXT),
    (Types::TEXT, LENGTH_LIMIT_TEXT),
    (Types::TEXT, LENGTH_LIMIT_MEDIUMTEXT),
];

/// The two assertions that no difference is found between the table and
/// the database's.
async fn assert_no_diff(connection: &Connection, table: &Table) {
    let schema_manager = schema_manager(connection).await;
    let comparator = schema_manager.create_comparator().await.unwrap();
    assert!(
        diff_from_actual_to_desired_table(&schema_manager, &comparator, table)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        diff_from_desired_to_actual_table(&schema_manager, &comparator, table)
            .await
            .unwrap()
            .is_empty()
    );
}

/// `ComparatorTestUtils::assertDiffNotEmpty($this->connection,
/// $this->comparator, $table)`.
async fn assert_diff(connection: &Connection, table: &Table) {
    let schema_manager = schema_manager(connection).await;
    let comparator = schema_manager.create_comparator().await.unwrap();
    assert_diff_not_empty(connection, &comparator, table).await;
}

/// The table `comparator_test` or another with one column, created.
async fn create_table(
    connection: &Connection,
    name: &str,
    column: ColumnEditor,
    options: PhpArray,
) -> Table {
    let table = Table::editor()
        .set_unquoted_name(name, None)
        .set_columns(vec![column.create().unwrap()])
        .set_options(options)
        .create()
        .unwrap();

    drop_and_create_table(connection, &table).await;

    table
}

/// `createLobTable($typeName, $length)`.
async fn create_lob_table(connection: &Connection, type_name: &str, length: i64) -> Table {
    let lob = column("lob", type_name).set_length(Some(length));
    create_table(connection, "comparator_test", lob, PhpArray::new()).await
}

/// `$table->edit()->modifyColumnByUnquotedName(...)->create()`.
fn modify(
    table: &Table,
    column_name: &str,
    modification: impl FnOnce(ColumnEditor) -> ColumnEditor,
) -> Table {
    table
        .edit()
        .unwrap()
        .modify_column_by_unquoted_name(column_name, modification)
        .create()
        .unwrap()
}

/// `setBlobLength($table, $length)`.
fn set_blob_length(table: &Table, length: i64) -> Table {
    modify(table, "lob", |editor| editor.set_length(Some(length)))
}

/// `createCollationTable()`.
async fn create_collation_table(connection: &Connection) -> Table {
    let id = column("id", Types::STRING).set_length(Some(32));
    let options = array([
        ("charset", s("utf8mb4")),
        ("collation", s("utf8mb4_general_ci")),
    ]);
    create_table(connection, "comparator_test", id, options).await
}

#[tokio::test]
async fn testLobLengthIncrementWithinLimit() {
    let test = "testLobLengthIncrementWithinLimit";
    for_each(test, &[On::MySql], async |connection| {
        for (type_name, length) in LOB_COLUMNS {
            let table = create_lob_table(&connection, type_name, length - 1).await;
            let table = set_blob_length(&table, length);
            assert_no_diff(&connection, &table).await;
        }
    })
    .await;
}

#[tokio::test]
async fn testLobLengthIncrementOverLimit() {
    let test = "testLobLengthIncrementOverLimit";
    for_each(test, &[On::MySql], async |connection| {
        for (type_name, length) in LOB_COLUMNS {
            let table = create_lob_table(&connection, type_name, length).await;
            let table = set_blob_length(&table, length + 1);
            assert_diff(&connection, &table).await;
        }
    })
    .await;
}

#[tokio::test]
async fn testExplicitDefaultCollation() {
    let test = "testExplicitDefaultCollation";
    for_each(test, &[On::MySql], async |connection| {
        let table = create_collation_table(&connection).await;
        let table = modify(&table, "id", |editor| {
            editor.set_collation(Some("utf8mb4_general_ci"))
        });
        assert_no_diff(&connection, &table).await;
    })
    .await;
}

#[tokio::test]
async fn testChangeColumnCharsetAndCollation() {
    let test = "testChangeColumnCharsetAndCollation";
    for_each(test, &[On::MySql], async |connection| {
        let table = create_collation_table(&connection).await;
        let table = modify(&table, "id", |editor| {
            editor
                .set_charset(Some("latin1"))
                .set_collation(Some("latin1_bin"))
        });
        assert_diff(&connection, &table).await;
    })
    .await;
}

#[tokio::test]
async fn testChangeColumnCollation() {
    let test = "testChangeColumnCollation";
    for_each(test, &[On::MySql], async |connection| {
        let table = create_collation_table(&connection).await;
        let table = modify(&table, "id", |editor| {
            editor.set_collation(Some("utf8mb4_bin"))
        });
        assert_diff(&connection, &table).await;
    })
    .await;
}

#[tokio::test]
async fn testTableAndColumnOptions() {
    let test = "testTableAndColumnOptions";
    for_each(test, &[On::MySql], async |connection| {
        // tableAndColumnOptionsProvider()
        let cases = [
            // Column collation explicitly set to its table's default
            (PhpArray::new(), None, Some("utf8mb4_general_ci")),
            // Column charset implicitly set to a value matching its table's charset
            (
                array([("charset", s("utf8mb4"))]),
                None,
                Some("utf8mb4_general_ci"),
            ),
            // Column collation reset to the collation's default matching its table's charset
            (
                array([("collation", s("utf8mb4_unicode_ci"))]),
                Some("utf8mb4"),
                None,
            ),
        ];
        for (table_options, charset, collation) in cases {
            let name = column("name", Types::STRING)
                .set_length(Some(32))
                .set_charset(charset)
                .set_collation(collation);
            let table = create_table(&connection, "comparator_test", name, table_options).await;
            assert_no_diff(&connection, &table).await;
        }
    })
    .await;
}

#[tokio::test]
async fn testSimpleArrayTypeNonChangeNotDetected() {
    let test = "testSimpleArrayTypeNonChangeNotDetected";
    for_each(test, &[On::MySql], async |connection| {
        let simple_array = column("simple_array_col", Types::SIMPLE_ARRAY).set_length(Some(255));
        let name = "comparator_test";
        let table = create_table(&connection, name, simple_array, PhpArray::new()).await;
        assert_no_diff(&connection, &table).await;
    })
    .await;
}

#[tokio::test]
async fn testMariaDb1043NativeJsonUpgradeDetected() {
    let test = "testMariaDb1043NativeJsonUpgradeDetected";
    for_each(test, &[On::MySql], async |connection| {
        if !test_util::instance_of(&connection, "MariaDBPlatform").await
            && !test_util::instance_of(&connection, "MySQL80Platform").await
        {
            test_util::mark_test_skipped(test, "");
            return;
        }

        let json = column("json_col", Types::JSON);
        let name = "mariadb_json_upgrade";
        let table = create_table(&connection, name, json, PhpArray::new()).await;

        // Revert column to old LONGTEXT declaration
        let sql = "ALTER TABLE mariadb_json_upgrade CHANGE json_col json_col LONGTEXT NOT NULL \
                   COMMENT '(DC2Type:json)'";
        exec(&connection, sql).await;

        assert_diff(&connection, &table).await;
    })
    .await;
}
