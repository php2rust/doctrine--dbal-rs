//! Port of tests/Functional/Schema/AlterTableTest.php on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server). A test that upstream skips on the connection's platform
//! returns early; the two that upstream marks incomplete on `MySQL` and
//! skips on `SQLite` run on `PostgreSQL` (`tests/servers_support`).
//!
//! Upstream: doctrine/dbal tests/Functional/Schema/AlterTableTest.php

use php2rust_doctrine_dbal::Connection;
use php2rust_doctrine_dbal::schema::{
    AbstractSchemaManager, ComparatorConfig, Table, TableEditor, UniqueConstraint,
};
use php2rust_doctrine_dbal::types::Types;
use schema_manager_support::{
    assert_unique_constraint_list_equals, column, drop_and_create_table, drop_table_if_exists,
    foreign_key, primary_key, schema_manager,
};
use servers_support::{On, for_each};

use crate::{schema_manager_support, servers_support, test_util};

/// `testMigration($oldTable, $migration, $config)`.
async fn test_migration(
    connection: &Connection,
    old_table: &Table,
    migration: impl FnOnce(TableEditor) -> TableEditor,
    config: Option<ComparatorConfig>,
) {
    drop_and_create_table(connection, old_table).await;

    let editor = old_table.edit().unwrap();
    let new_table = migration(editor).create().unwrap();

    let schema_manager = schema_manager(connection).await;
    let diff = schema_manager
        .create_comparator_with(config.unwrap_or_default())
        .await
        .unwrap()
        .compare_tables(old_table, &new_table)
        .unwrap();

    assert!(!diff.is_empty());

    schema_manager.alter_table(&diff).await.unwrap();

    let introspected_table = schema_manager
        .introspect_table(&new_table.get_object_name().unwrap().to_string())
        .await
        .unwrap();

    let diff = schema_manager
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(&new_table, &introspected_table)
        .unwrap();

    assert!(diff.is_empty());
}

#[tokio::test]
async fn testAddPrimaryKeyOnNewAutoIncrementColumn() {
    let connection = test_util::connection().await;
    let table = Table::editor()
        .set_unquoted_name("alter_pk", None)
        .set_columns(vec![column("val", Types::INTEGER).create().unwrap()])
        .create()
        .unwrap();

    test_migration(
        &connection,
        &table,
        |editor| {
            editor
                .add_column(
                    column("id", Types::INTEGER)
                        .set_autoincrement(true)
                        .create()
                        .unwrap(),
                )
                .set_primary_key_constraint(primary_key(&["id"]))
        },
        None,
    )
    .await;
}

#[tokio::test]
async fn testAddNewColumnToPrimaryKey() {
    let connection = test_util::connection().await;
    if ensure_dropping_primary_key_constraint_is_unsupported(
        &connection,
        "testAddNewColumnToPrimaryKey",
    )
    .await
    {
        return;
    }
    let table = Table::editor()
        .set_unquoted_name("alter_pk", None)
        .set_columns(vec![column("id1", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id1"]))
        .create()
        .unwrap();

    test_migration(
        &connection,
        &table,
        |editor| {
            editor
                .add_column(column("id2", Types::INTEGER).create().unwrap())
                .drop_primary_key_constraint()
                .add_primary_key_constraint(primary_key(&["id1", "id2"]).unwrap())
        },
        None,
    )
    .await;
}

#[tokio::test]
async fn testReplaceForeignKeyConstraint() {
    let connection = test_util::connection().await;
    let articles = Table::editor()
        .set_unquoted_name("articles", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("sku", Types::INTEGER).create().unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .set_unique_constraints(vec![
            UniqueConstraint::editor()
                .set_unquoted_column_names(&["sku"])
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    let orders = Table::editor()
        .set_unquoted_name("orders", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("article_id", Types::INTEGER).create().unwrap(),
            column("article_sku", Types::INTEGER).create().unwrap(),
        ])
        .set_foreign_key_constraints(vec![foreign_key(
            Some("articles_fk"),
            &["article_id"],
            "articles",
            &["id"],
        )])
        .create()
        .unwrap();

    drop_table_if_exists(&connection, "orders").await;
    drop_table_if_exists(&connection, "articles").await;

    schema_manager(&connection)
        .await
        .create_table(&articles)
        .await
        .unwrap();

    test_migration(
        &connection,
        &orders,
        |editor| {
            editor
                .drop_foreign_key_constraint_by_unquoted_name("articles_fk")
                .add_foreign_key_constraint(foreign_key(
                    Some("articles_fk"),
                    &["article_sku"],
                    "articles",
                    &["sku"],
                ))
        },
        None,
    )
    .await;
}

/// The skip of the tests that `SQLite`'s auto-increment rules exclude:
/// `true` when the test returns early.
async fn skip_on_sqlite(connection: &Connection, test: &str, reason: &str) -> bool {
    if test_util::is_sqlite(connection).await {
        test_util::mark_test_skipped(test, reason);
        return true;
    }
    false
}

/// `ensureDroppingPrimaryKeyConstraintIsSupported()`: `true` when the
/// test returns early.
async fn ensure_dropping_primary_key_constraint_is_unsupported(
    connection: &Connection,
    test: &str,
) -> bool {
    for platform in ["DB2Platform", "OraclePlatform", "SQLServerPlatform"] {
        if test_util::instance_of(connection, platform).await {
            test_util::mark_test_skipped(
                test,
                "Dropping primary key constraint on the currently used database platform is not implemented.",
            );
            return true;
        }
    }
    false
}

/// The `alter_pk` table of the composite key tests: `id1` (auto-increment)
/// and `id2`, with the primary key on `primary`.
fn alter_pk_with_autoincrement(primary: &[&str]) -> Table {
    Table::editor()
        .set_unquoted_name("alter_pk", None)
        .set_columns(vec![
            column("id1", Types::INTEGER)
                .set_autoincrement(true)
                .create()
                .unwrap(),
            column("id2", Types::INTEGER).create().unwrap(),
        ])
        .set_primary_key_constraint(primary_key(primary))
        .create()
        .unwrap()
}

#[tokio::test]
async fn testAddPrimaryKeyOnExistingColumn() {
    let connection = test_util::connection().await;
    if skip_on_sqlite(
        &connection,
        "testAddPrimaryKeyOnExistingColumn",
        "SQLite will automatically set up auto-increment behavior on the primary key column, which this test does not expect.",
    )
    .await
    {
        return;
    }

    let table = Table::editor()
        .set_unquoted_name("alter_pk", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("val", Types::INTEGER).create().unwrap(),
        ])
        .create()
        .unwrap();

    test_migration(
        &connection,
        &table,
        |editor| editor.add_primary_key_constraint(primary_key(&["id"]).unwrap()),
        None,
    )
    .await;
}

#[tokio::test]
async fn testDropNonAutoincrementColumnFromCompositePrimaryKeyWithAutoincrementColumn() {
    let test = "testDropNonAutoincrementColumnFromCompositePrimaryKeyWithAutoincrementColumn";
    let connection = test_util::connection().await;
    if skip_on_sqlite(
        &connection,
        test,
        "SQLite does not support auto-increment columns as part of composite primary key constraint",
    )
    .await
        || ensure_dropping_primary_key_constraint_is_unsupported(&connection, test).await
    {
        return;
    }

    let table = alter_pk_with_autoincrement(&["id1", "id2"]);

    test_migration(
        &connection,
        &table,
        |editor| {
            editor
                .drop_primary_key_constraint()
                .add_primary_key_constraint(primary_key(&["id1"]).unwrap())
        },
        Some(ComparatorConfig::default().with_report_modified_indexes(false)),
    )
    .await;
}

#[tokio::test]
async fn testAddNonAutoincrementColumnToPrimaryKeyWithAutoincrementColumn() {
    let test = "testAddNonAutoincrementColumnToPrimaryKeyWithAutoincrementColumn";
    let connection = test_util::connection().await;
    if skip_on_sqlite(
        &connection,
        test,
        "SQLite does not support auto-increment columns as part of composite primary key constraint",
    )
    .await
        || ensure_dropping_primary_key_constraint_is_unsupported(&connection, test).await
    {
        return;
    }

    let table = alter_pk_with_autoincrement(&["id1"]);

    test_migration(
        &connection,
        &table,
        |editor| {
            editor
                .drop_primary_key_constraint()
                .add_primary_key_constraint(primary_key(&["id1", "id2"]).unwrap())
        },
        Some(ComparatorConfig::default().with_report_modified_indexes(false)),
    )
    .await;
}

/// The platforms on which upstream runs the two tests below: `MySQL` needs
/// an auto-increment column in the primary key, `SQLite` has none outside
/// it, and on the others dropping the constraint is not implemented.
const DROPS_PRIMARY_KEY: &[On] = &[On::PgSql];

#[tokio::test]
async fn testAlterPrimaryKeyFromAutoincrementToNonAutoincrementColumn() {
    let test = "testAlterPrimaryKeyFromAutoincrementToNonAutoincrementColumn";
    for_each(test, DROPS_PRIMARY_KEY, async |connection| {
        test_migration(
            &connection,
            &alter_pk_with_autoincrement(&["id1"]),
            |editor| {
                editor
                    .drop_primary_key_constraint()
                    .add_primary_key_constraint(primary_key(&["id2"]).unwrap())
            },
            None,
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn testDropPrimaryKeyWithAutoincrementColumn() {
    let test = "testDropPrimaryKeyWithAutoincrementColumn";
    for_each(test, DROPS_PRIMARY_KEY, async |connection| {
        test_migration(
            &connection,
            &alter_pk_with_autoincrement(&["id1", "id2"]),
            TableEditor::drop_primary_key_constraint,
            None,
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn testAlterTableKeepsUniqueConstraint() {
    let connection = test_util::connection().await;
    drop_table_if_exists(&connection, "users").await;

    let schema_manager = schema_manager(&connection).await;
    let table = Table::editor()
        .set_unquoted_name("users", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("email", Types::STRING)
                .set_length(Some(64))
                .create()
                .unwrap(),
            column("name", Types::STRING)
                .set_length(Some(32))
                .create()
                .unwrap(),
        ])
        .set_unique_constraints(vec![
            UniqueConstraint::editor()
                .set_unquoted_name("users_email_uq")
                .set_unquoted_column_names(&["email"])
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();
    schema_manager.create_table(&table).await.unwrap();

    let old_table = schema_manager
        .introspect_table_by_unquoted_name("users", None)
        .await
        .unwrap();

    let new_table = old_table
        .edit()
        .unwrap()
        .modify_column_by_unquoted_name("name", |editor| editor.set_length(Some(64)))
        .create()
        .unwrap();

    let diff = schema_manager
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(&old_table, &new_table)
        .unwrap();
    schema_manager.alter_table(&diff).await.unwrap();

    let actual = schema_manager
        .introspect_table_unique_constraints_by_unquoted_name("users", None)
        .await
        .unwrap();
    assert_unique_constraint_list_equals(
        &old_table
            .get_unique_constraints()
            .values()
            .collect::<Vec<_>>(),
        &actual.iter().collect::<Vec<_>>(),
    );
}
