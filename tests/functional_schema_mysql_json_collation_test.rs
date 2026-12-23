//! Port of tests/Functional/Schema/MySQL/JsonCollationTest.php, which
//! upstream runs on `MariaDB` only (`DBAL_TEST_MYSQL_URL` naming one;
//! without it the test passes with a note). The data provider's tables run
//! in one test, in order.
//!
//! Upstream: doctrine/dbal tests/Functional/Schema/MySQL/JsonCollationTest.php

use connection_support::{array, s};
use php2rust_doctrine_dbal::schema::{AbstractSchemaManager, Table};
use php2rust_doctrine_dbal::types::Types;
use schema_manager_support::{column, drop_and_create_table, schema_manager};
use servers_support::{On, for_each};

use crate::{connection_support, schema_manager_support, servers_support, test_util};

const TABLE: &str = "mariadb_json_column_comparator_test";

/// A character set and a collation.
type Collation = Option<(&'static str, &'static str)>;

/// `setUpTable($name, $columns, $charset, $collation)`: the columns
/// `json_1`, `json_2` and `json_3`.
fn set_up_table(columns: [Collation; 3], table: Collation) -> Table {
    let options = table.map_or_else(Default::default, |(charset, collation)| {
        array([("charset", s(charset)), ("collation", s(collation))])
    });
    let columns = ["json_1", "json_2", "json_3"]
        .into_iter()
        .zip(columns)
        .map(|(name, collation)| {
            column(name, Types::JSON)
                .set_charset(collation.map(|(charset, _)| charset))
                .set_collation(collation.map(|(_, collation)| collation))
                .create()
                .unwrap()
        })
        .collect();
    Table::editor()
        .set_unquoted_name(TABLE, None)
        .set_options(options)
        .set_columns(columns)
        .create()
        .unwrap()
}

/// `tableProvider()`: tables of JSON columns, identical but for character
/// set and collation.
fn tables() -> [Table; 4] {
    let latin1 = Some(("latin1", "latin1_swedish_ci"));
    let utf8 = Some(("utf8", "utf8_general_ci"));
    let bin = Some(("utf8mb4", "utf8mb4_bin"));
    let general = Some(("utf8mb4", "utf8mb4_general_ci"));
    [
        set_up_table([latin1, utf8, None], latin1),
        set_up_table([latin1, utf8, None], None),
        set_up_table([bin, bin, general], None),
        set_up_table([None, None, None], None),
    ]
}

#[tokio::test]
async fn testJsonColumnComparison() {
    let test = "testJsonColumnComparison";
    for_each(test, &[On::MySql], async |connection| {
        if !test_util::instance_of(&connection, "MariaDBPlatform").await {
            test_util::mark_test_skipped(test, "");
            return;
        }

        for original_table in tables() {
            drop_and_create_table(&connection, &original_table).await;

            let schema_manager = schema_manager(&connection).await;
            let comparator = schema_manager.create_comparator().await.unwrap();
            let online_table = schema_manager
                .introspect_table_by_unquoted_name(TABLE, None)
                .await
                .unwrap();
            let diff = comparator
                .compare_tables(&online_table, &original_table)
                .unwrap();
            assert!(diff.is_empty(), "Tables should be identical.");

            let table = original_table
                .edit()
                .unwrap()
                .modify_column_by_unquoted_name("json_1", |editor| {
                    editor
                        .set_charset(Some("utf8"))
                        .set_collation(Some("utf8_general_ci"))
                })
                .create()
                .unwrap();

            let diff = comparator.compare_tables(&online_table, &table).unwrap();
            assert!(
                diff.is_empty(),
                "Tables should be unchanged after attempted collation change."
            );

            let diff = comparator.compare_tables(&table, &original_table).unwrap();
            assert!(
                diff.is_empty(),
                "Tables should be unchanged after attempted collation change."
            );
        }
    })
    .await;
}
