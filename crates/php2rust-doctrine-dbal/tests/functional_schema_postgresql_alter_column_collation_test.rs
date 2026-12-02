//! Port of tests/Functional/Schema/PostgreSQL/AlterColumnCollationTest.php
//! and the test it inherits from
//! tests/Functional/Schema/AlterColumnCollationTestCase.php, at
//! doctrine/dbal c435cd7ea33e17d2a89288caf994cf3d4549b879, on a live
//! `PostgreSQL` server: the `pdo_pgsql` cargo feature and
//! `DBAL_TEST_PGSQL_URL` (without the variable the test passes with a
//! note). Names and assertions are PHPUnit's; the data provider's cases
//! run in one test, in order.
//!
//! Upstream: doctrine/dbal tests/Functional/Schema/PostgreSQL/AlterColumnCollationTest.php
//! Upstream: doctrine/dbal tests/Functional/Schema/AlterColumnCollationTestCase.php
#![cfg(feature = "pdo_pgsql")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers; a panic is a test failure"
)]
#![allow(non_snake_case)]

mod pgsql_support;
mod schema_manager_support;
mod test_util;

use php2rust_doctrine_dbal::schema::{AbstractSchemaManager, Column, ColumnEditor, Table};
use php2rust_doctrine_dbal::types::Types;
use schema_manager_support::{drop_and_create_table, schema_manager};

type Case = (
    &'static str,
    Option<&'static str>,
    fn(ColumnEditor) -> ColumnEditor,
    bool,
    Option<&'static str>,
);

/// `provideAlterColumnCollationCases()`.
fn provide_alter_column_collation_cases() -> Vec<Case> {
    vec![
        (
            "implicit default to implicit default",
            None,
            |editor| editor,
            true,
            None,
        ),
        (
            "implicit default to explicit default",
            None,
            |editor| editor.set_collation(Some("default")),
            true,
            None,
        ),
        (
            "implicit default to C",
            None,
            |editor| editor.set_collation(Some("C")),
            false,
            Some("C"),
        ),
        (
            "C to implicit default",
            Some("C"),
            |editor| editor.set_collation(None),
            false,
            None,
        ),
        (
            "C to explicit default",
            Some("C"),
            |editor| editor.set_collation(Some("default")),
            false,
            None,
        ),
        (
            "C to C",
            Some("C"),
            |editor| editor.set_collation(Some("C")),
            true,
            Some("C"),
        ),
        (
            "length change preserves non-default collation",
            Some("C"),
            |editor| editor.set_length(Some(100)),
            false,
            Some("C"),
        ),
    ]
}

#[tokio::test]
async fn testAlterColumnCollation() {
    for (case, old_collation, modify_column, expect_empty_diff, expected_collation) in
        provide_alter_column_collation_cases()
    {
        let Some(connection) = pgsql_support::pgsql("testAlterColumnCollation").await else {
            return;
        };

        let table = Table::editor()
            .set_unquoted_name("test_column_collation", None)
            .set_columns(vec![
                Column::editor()
                    .set_unquoted_name("value")
                    .set_type_name(Types::STRING)
                    .set_length(Some(50))
                    .set_collation(old_collation)
                    .create()
                    .unwrap(),
            ])
            .create()
            .unwrap();

        drop_and_create_table(&connection, &table).await;

        let schema_manager = schema_manager(&connection).await;
        let table_from = schema_manager
            .introspect_table_by_unquoted_name("test_column_collation", None)
            .await
            .unwrap();
        let column = table_from.get_column("value").unwrap();

        assert_eq!(
            old_collation.map(str::to_owned),
            column.get_collation(),
            "{case}"
        );

        let table_to = table_from
            .edit()
            .unwrap()
            .modify_column_by_unquoted_name("value", modify_column)
            .create()
            .unwrap();

        let diff = schema_manager
            .create_comparator()
            .await
            .unwrap()
            .compare_tables(&table_from, &table_to)
            .unwrap();
        assert_eq!(expect_empty_diff, diff.is_empty(), "{case}");

        schema_manager.alter_table(&diff).await.unwrap();

        let table = schema_manager
            .introspect_table_by_unquoted_name("test_column_collation", None)
            .await
            .unwrap();
        let column = table.get_column("value").unwrap();

        assert_eq!(
            expected_collation.map(str::to_owned),
            column.get_collation(),
            "{case}"
        );
    }
}
