//! Port of the rest of tests/Functional/Schema/PostgreSQLSchemaManagerTest.php
//! and of the tests it inherits from
//! tests/Functional/Schema/SchemaManagerFunctionalTestCase.php, on a live
//! `PostgreSQL` server: the `pdo_pgsql` cargo feature and
//! `DBAL_TEST_PGSQL_URL` (without the variable each test passes with a
//! note). The class's other tests are in
//! `functional_schema_postgresql_schema_manager_test.rs`.
//!
//! Names and assertions are PHPUnit's; a data provider's cases run in one
//! test, in order. `assertEquals()` of foreign keys compares their names,
//! columns and options. Each test starts with the `tearDown()` of the
//! test before it (PHPUnit's order is not kept: Rust runs the tests of a
//! file in any order, one at a time). The inherited tests follow the
//! `SQLite` port of `SchemaManagerFunctionalTestCase`, with `PostgreSQL`'s
//! `getExpectedDefaultSchemaName()` and binary column assertions, and the
//! ones upstream skips on `SQLite` added from the PHP.
//!
//! Upstream: doctrine/dbal tests/Functional/Schema/PostgreSQLSchemaManagerTest.php
//! Upstream: doctrine/dbal tests/Functional/Schema/SchemaManagerFunctionalTestCase.php
#![cfg(feature = "pdo_pgsql")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers; a panic is a test failure"
)]
#![allow(non_snake_case)]
#![allow(clippy::similar_names, reason = "the names are upstream's")]
#![allow(clippy::too_many_lines, reason = "upstream's tests")]

mod pgsql_support;
mod schema_manager_support;

use std::cmp::Ordering;
use std::sync::Arc;

use php_value::vectors::phpunit_equals;
use php_value::{PhpArray, PhpString, Value};
use php2rust_doctrine_dbal::driver::abstract_mysql_driver::version_compare;
use php2rust_doctrine_dbal::platforms::AbstractPlatform;
use php2rust_doctrine_dbal::schema::name::{OptionallyQualifiedName, UnqualifiedName};
use php2rust_doctrine_dbal::schema::{
    AbstractSchemaManager, Column, ComparatorConfig, ForeignKeyConstraint, Index, IndexType,
    PrimaryKeyConstraint, Schema, SchemaDiff, SchemaDiffParts, Sequence, Table, UniqueConstraint,
    View,
};
use php2rust_doctrine_dbal::types::{self, Type, TypeArgument, Types};
use php2rust_doctrine_dbal::{Configuration, Connection, Exception, ParameterTypes};
use schema_manager_support::{
    assert_foreign_key_constraint_list_equals, assert_index_equals, assert_index_list_equals,
    assert_unqualified_name_equals, column, create_test_table, drop_and_create_table,
    drop_table_if_exists, exec, find_table_by_shortest_name, foreign_key, get_test_composite_table,
    get_test_table, index, lower, platform, primary_key, schema_manager,
};

/// `tearDown()`: the statements whose failure it ignores.
async fn tear_down(connection: &Connection) {
    for sql in [
        "DROP SCHEMA testschema",
        "DROP VIEW test_view",
        "DROP VIEW doctrine_test_view",
    ] {
        let _ = connection
            .execute_statement(sql, &PhpArray::new(), &ParameterTypes::new())
            .await;
    }
}

/// The test's connection (`setUp()`), after the previous test's
/// `tearDown()`.
async fn connection(test: &str) -> Option<pgsql_support::Live> {
    let live = pgsql_support::pgsql(test).await?;
    tear_down(&live).await;
    Some(live)
}

/// `$this->connection->executeStatement($sql, $params)`.
async fn exec_with(connection: &Connection, sql: &str, params: Vec<Value>) {
    connection
        .execute_statement(sql, &PhpArray::list(params), &ParameterTypes::new())
        .await
        .unwrap();
}

/// `$this->connection->fetchOne($sql, $params)`.
async fn fetch_one(connection: &Connection, sql: &str, params: Vec<Value>) -> Value {
    connection
        .fetch_one(sql, &PhpArray::list(params), &ParameterTypes::new())
        .await
        .unwrap()
        .unwrap_or(Value::Bool(false))
}

/// `(int) $value`.
fn int(value: &Value) -> i64 {
    php_value::ops::to_int(value)
}

/// The name of a column's type (`assertInstanceOf(XType::class, ...)`).
fn type_name(column: &Column) -> String {
    types::lookup_name(&column.get_type().unwrap()).unwrap()
}

/// `UnqualifiedName::unquoted($name)` equals one of the names (with the
/// platform's folding).
async fn name_list_contains(
    connection: &Connection,
    name: &str,
    names: &[UnqualifiedName],
) -> bool {
    let folding = platform(connection).await.get_unquoted_identifier_folding();
    let expected = UnqualifiedName::unquoted(name).unwrap();
    names.iter().any(|n| n.equals(&expected, folding))
}

/// `assertUnqualifiedNameListContainsUnquotedName($name, $names)`.
async fn assert_unqualified_name_list_contains_unquoted_name(
    connection: &Connection,
    name: &str,
    names: &[UnqualifiedName],
) {
    assert!(
        name_list_contains(connection, name, names).await,
        "{name} not in {names:?}"
    );
}

/// `assertUnqualifiedNameListNotContainsUnquotedName($name, $names)`.
async fn assert_unqualified_name_list_not_contains_unquoted_name(
    connection: &Connection,
    name: &str,
    names: &[UnqualifiedName],
) {
    assert!(
        !name_list_contains(connection, name, names).await,
        "{name} in {names:?}"
    );
}

/// `assertOptionallyQualifiedNameListContainsUnquotedName($name,
/// $qualifier, $names)`.
async fn assert_optionally_qualified_name_list_contains_unquoted_name(
    connection: &Connection,
    name: &str,
    qualifier: Option<&str>,
    names: &[OptionallyQualifiedName],
) {
    let folding = platform(connection).await.get_unquoted_identifier_folding();
    let expected = OptionallyQualifiedName::unquoted(name, qualifier).unwrap();
    // Names qualified unlike the needle do not match (they are
    // incomparable to the library).
    assert!(
        names
            .iter()
            .any(|n| n.get_qualifier().is_some() == qualifier.is_some()
                && n.equals(&expected, folding).unwrap()),
        "{name} ({qualifier:?}) not in {names:?}"
    );
}

/// `findObjectByShortestName($sequences, $name)`.
fn find_sequence_by_shortest_name<'s>(
    sequences: &'s [Sequence],
    name: &str,
) -> Option<&'s Sequence> {
    sequences
        .iter()
        .find(|s| s.get_shortest_name(s.get_namespace_name()) == name)
}

/// `findObjectByName($tables, $name)`.
fn find_table_by_name<'t>(tables: &'t [Table], name: &str) -> Option<&'t Table> {
    tables.iter().find(|t| t.get_name().to_lowercase() == name)
}
/// `getExpectedDefaultSchemaName()` is `public` on `PostgreSQL`.
#[tokio::test]
async fn testDefaultSchemaName() {
    let Some(connection) = connection("testDefaultSchemaName").await else {
        return;
    };
    let sm = schema_manager(&connection).await;

    assert_eq!(
        Some("public"),
        sm.create_schema_config().await.unwrap().get_name()
    );
}

// The other tests PostgreSQLSchemaManagerTest inherits from
// SchemaManagerFunctionalTestCase.

#[tokio::test]
async fn testListTables() {
    let Some(connection) = connection("testListTables").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    create_test_table(&connection, "list_tables_test").await;
    let tables = sm.list_tables().await.unwrap();

    let table = find_table_by_shortest_name(&tables, "list_tables_test");
    assert!(table.is_some());
    let table = table.unwrap();

    assert!(table.has_column("id"));
    assert!(table.has_column("test"));
    assert!(table.has_column("foreign_key_test"));
}

#[tokio::test]
async fn testListTablesDoesNotIncludeViews() {
    let Some(connection) = connection("testListTablesDoesNotIncludeViews").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    create_test_table(&connection, "test_table_for_view").await;

    let sql = "SELECT * FROM test_table_for_view";

    let view = View::editor()
        .set_unquoted_name("test_view", None)
        .set_sql(sql)
        .create()
        .unwrap();

    sm.create_view(&view).await.unwrap();

    let tables = sm.list_tables().await.unwrap();
    let view = find_table_by_shortest_name(&tables, "test_view");
    assert!(view.is_none());
}

/// The configuration's filter is set before the connection is made (a
/// Rust `Configuration` is the connection's, read-only).
#[tokio::test]
async fn testListTablesWithFilter() {
    // tableFilterProvider()
    for (case, prefix, expected_count) in [
        ("One table", "filter_test_1", 1),
        ("Two tables", "filter_test_", 2),
    ] {
        let mut configuration = Configuration::new();
        let prefix_owned = prefix.to_owned();
        configuration.set_schema_assets_filter(Arc::new(move |name: &str| {
            name.to_lowercase().starts_with(&prefix_owned)
        }));
        let Some(connection) =
            pgsql_support::pgsql_with("testListTablesWithFilter", Some(configuration)).await
        else {
            return;
        };
        let sm = schema_manager(&connection).await;

        create_test_table(&connection, "filter_test_1").await;
        create_test_table(&connection, "filter_test_2").await;

        assert_eq!(
            expected_count,
            sm.introspect_table_names().await.unwrap().len(),
            "{case}"
        );
        assert_eq!(
            expected_count,
            sm.introspect_tables().await.unwrap().len(),
            "{case}"
        );
    }
}

#[tokio::test]
async fn testRenameTable() {
    let Some(connection) = connection("testRenameTable").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    create_test_table(&connection, "old_name").await;
    sm.rename_table("old_name", "new_name").await.unwrap();

    assert!(!sm.tables_exist(&["old_name"]).await.unwrap());
    assert!(sm.tables_exist(&["new_name"]).await.unwrap());
}

/// `createListTableColumns()`.
fn create_list_table_columns() -> Table {
    Table::editor()
        .set_unquoted_name("list_table_columns", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("test", Types::STRING)
                .set_length(Some(255))
                .set_not_null(false)
                .set_default_value(Value::string("expected default"))
                .create()
                .unwrap(),
            column("foo", Types::TEXT).create().unwrap(),
            column("bar", Types::DECIMAL)
                .set_precision(Some(10))
                .set_scale(4)
                .set_not_null(false)
                .create()
                .unwrap(),
            column("baz1", Types::DATETIME_MUTABLE).create().unwrap(),
            column("baz2", Types::TIME_MUTABLE).create().unwrap(),
            column("baz3", Types::DATE_MUTABLE).create().unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap()
}

#[tokio::test]
async fn testListTableColumns() {
    let Some(connection) = connection("testListTableColumns").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let table = create_list_table_columns();

    drop_and_create_table(&connection, &table).await;

    let columns = sm
        .introspect_table_columns_by_unquoted_name("list_table_columns", None)
        .await
        .unwrap();

    assert_eq!(7, columns.len());

    let [id, test, foo, bar, baz1, baz2, baz3] = &columns[..] else {
        unreachable!()
    };

    let date_types = [
        Types::TIME_MUTABLE,
        Types::DATE_MUTABLE,
        Types::DATETIME_MUTABLE,
    ];

    assert_unqualified_name_equals("id", &id.get_object_name().unwrap());
    assert_eq!(Types::INTEGER, id.get_type_name());
    assert!(!id.get_unsigned());
    assert!(id.get_notnull());
    assert!(id.get_default().is_null());

    assert_unqualified_name_equals("test", &test.get_object_name().unwrap());
    assert_eq!(Types::STRING, test.get_type_name());
    assert_eq!(Some(255), test.get_length());
    assert!(!test.get_fixed());
    assert!(!test.get_notnull());
    assert!(phpunit_equals(
        &Value::string("expected default"),
        test.get_default()
    ));

    assert_unqualified_name_equals("foo", &foo.get_object_name().unwrap());
    assert_eq!(Types::TEXT, foo.get_type_name());
    assert!(!foo.get_unsigned());
    assert!(!foo.get_fixed());
    assert!(foo.get_notnull());
    assert!(foo.get_default().is_null());

    assert_unqualified_name_equals("bar", &bar.get_object_name().unwrap());
    assert_eq!(Types::DECIMAL, bar.get_type_name());
    assert_eq!(None, bar.get_length());
    assert_eq!(Some(10), bar.get_precision());
    assert_eq!(4, bar.get_scale());
    assert!(!bar.get_unsigned());
    assert!(!bar.get_fixed());
    assert!(!bar.get_notnull());
    assert!(bar.get_default().is_null());

    assert_unqualified_name_equals("baz1", &baz1.get_object_name().unwrap());
    assert_eq!(Types::DATETIME_MUTABLE, baz1.get_type_name());
    assert!(baz1.get_notnull());
    assert!(baz1.get_default().is_null());

    assert_unqualified_name_equals("baz2", &baz2.get_object_name().unwrap());
    assert!(date_types.contains(&baz2.get_type_name()));
    assert!(baz2.get_notnull());
    assert!(baz2.get_default().is_null());

    assert_unqualified_name_equals("baz3", &baz3.get_object_name().unwrap());
    assert!(date_types.contains(&baz3.get_type_name()));
    assert!(baz3.get_notnull());
    assert!(baz3.get_default().is_null());
}

#[tokio::test]
async fn testListTableColumnsWithFixedStringColumn() {
    let Some(connection) = connection("testListTableColumnsWithFixedStringColumn").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let table = Table::editor()
        .set_unquoted_name("test_list_table_fixed_string", None)
        .set_columns(vec![
            column("column_char", Types::STRING)
                .set_fixed(true)
                .set_length(Some(2))
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    sm.create_table(&table).await.unwrap();

    let columns = sm
        .introspect_table_columns_by_unquoted_name("test_list_table_fixed_string", None)
        .await
        .unwrap();
    let column = &columns[0];

    assert_eq!(Types::STRING, column.get_type_name());
    assert!(column.get_fixed());
    assert_eq!(Some(2), column.get_length());
}

#[tokio::test]
async fn testDiffListTableColumns() {
    let Some(connection) = connection("testDiffListTableColumns").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let offline_table = create_list_table_columns();
    drop_and_create_table(&connection, &offline_table).await;
    let online_table = sm
        .introspect_table_by_unquoted_name("list_table_columns", None)
        .await
        .unwrap();

    assert!(
        sm.create_comparator()
            .await
            .unwrap()
            .compare_tables(&online_table, &offline_table)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn testListTableIndexes() {
    let Some(connection) = connection("testListTableIndexes").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let table = get_test_composite_table(&sm, "list_table_indexes_test")
        .await
        .edit()
        .unwrap()
        .add_index(
            Index::editor()
                .set_unquoted_name("test_index_name")
                .set_unquoted_column_names(&["test"])
                .set_type(IndexType::Unique)
                .create()
                .unwrap(),
        )
        .add_index(index("test_composite_idx", &["id", "test"]))
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let table_indexes = sm
        .list_table_indexes("list_table_indexes_test")
        .await
        .unwrap();

    assert_eq!(3, table_indexes.len());

    let primary = table_indexes.get("primary");
    assert!(
        primary.is_some(),
        "listTableIndexes() has to return a \"primary\" array key."
    );
    let primary = primary.unwrap();
    assert_eq!(vec!["id", "other_id"], lower(primary.get_columns()));
    assert!(primary.is_unique());
    assert!(primary.is_primary());

    let test_index_name = table_indexes.get("test_index_name").unwrap();
    assert_unqualified_name_equals(
        "test_index_name",
        &test_index_name.get_object_name().unwrap(),
    );
    assert_eq!(vec!["test"], lower(test_index_name.get_columns()));
    assert!(test_index_name.is_unique());
    assert!(!test_index_name.is_primary());

    let test_composite_idx = table_indexes.get("test_composite_idx").unwrap();
    assert_unqualified_name_equals(
        "test_composite_idx",
        &test_composite_idx.get_object_name().unwrap(),
    );
    assert_eq!(vec!["id", "test"], lower(test_composite_idx.get_columns()));
    assert!(!test_composite_idx.is_unique());
    assert!(!test_composite_idx.is_primary());
}

#[tokio::test]
async fn testDropAndCreateIndex() {
    let Some(connection) = connection("testDropAndCreateIndex").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let table = get_test_table(&sm, "test_create_index", PhpArray::new())
        .await
        .edit()
        .unwrap()
        .add_index(
            Index::editor()
                .set_unquoted_name("test")
                .set_unquoted_column_names(&["test"])
                .set_type(IndexType::Unique)
                .create()
                .unwrap(),
        )
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let platform = platform(&connection).await;

    let index = table.get_index("test").unwrap();
    let table_sql = table.get_object_name().unwrap().to_sql(platform);
    sm.drop_index(
        &index.get_object_name().unwrap().to_sql(platform),
        &table_sql,
    )
    .await
    .unwrap();

    sm.create_index(index, &table_sql).await.unwrap();
    let table_indexes = sm.list_table_indexes("test_create_index").await.unwrap();

    let test = table_indexes.get("test").unwrap();
    assert_unqualified_name_equals("test", &test.get_object_name().unwrap());
    assert_eq!(vec!["test"], lower(test.get_columns()));
    assert!(test.is_unique());
    assert!(!test.is_primary());
}

#[tokio::test]
async fn testSchemaIntrospection() {
    let Some(connection) = connection("testSchemaIntrospection").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    create_test_table(&connection, "test_table").await;

    let schema = sm.introspect_schema().await.unwrap();
    assert!(schema.has_table("test_table"));
}

/// `SchemaEditor::modifyTableByUnquotedName()` is not ported: the table is
/// edited and put back in place of the old one.
#[tokio::test]
async fn testMigrateSchema() {
    let Some(connection) = connection("testMigrateSchema").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    create_test_table(&connection, "table_to_alter").await;
    create_test_table(&connection, "table_to_drop").await;

    let schema = sm.introspect_schema().await.unwrap();
    let schema_config = sm.create_schema_config().await.unwrap();

    let table_to_create = Table::editor()
        .set_configuration(schema_config.to_table_configuration())
        .set_unquoted_name("table_to_create", None)
        .set_columns(vec![
            column("id", Types::INTEGER)
                .set_not_null(true)
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .set_options(schema_config.get_default_table_options().clone())
        .create()
        .unwrap();

    let table_to_alter = schema
        .get_table("table_to_alter")
        .unwrap()
        .edit()
        .unwrap()
        .drop_column_by_unquoted_name("foreign_key_test")
        .add_column(column("number", Types::INTEGER).create().unwrap())
        .create()
        .unwrap();

    let schema = schema
        .edit()
        .drop_table_by_unquoted_name("table_to_alter", None)
        .add_table(table_to_alter)
        .drop_table_by_unquoted_name("table_to_drop", None)
        .add_table(table_to_create)
        .create()
        .unwrap();

    sm.migrate_schema(&schema).await.unwrap();

    let schema = sm.introspect_schema().await.unwrap();

    assert!(schema.has_table("table_to_alter"));
    assert!(
        !schema
            .get_table("table_to_alter")
            .unwrap()
            .has_column("foreign_key_test")
    );
    assert!(
        schema
            .get_table("table_to_alter")
            .unwrap()
            .has_column("number")
    );
    assert!(!schema.has_table("table_to_drop"));
    assert!(schema.has_table("table_to_create"));
}

#[tokio::test]
async fn testAlterTableScenario() {
    let Some(connection) = connection("testAlterTableScenario").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    create_test_table(&connection, "alter_table").await;
    create_test_table(&connection, "alter_table_foreign").await;

    let table = sm.introspect_table("alter_table").await.unwrap();
    assert!(table.has_column("id"));
    assert!(table.has_column("test"));
    assert!(table.has_column("foreign_key_test"));
    assert_eq!(0, table.get_foreign_keys().len());
    assert_eq!(1, table.get_indexes().len());

    let new_table = table
        .edit()
        .unwrap()
        .add_column(column("foo", Types::INTEGER).create().unwrap())
        .drop_column_by_unquoted_name("test")
        .create()
        .unwrap();

    let comparator = sm.create_comparator().await.unwrap();

    let diff = comparator.compare_tables(&table, &new_table).unwrap();

    sm.alter_table(&diff).await.unwrap();

    let table = sm.introspect_table("alter_table").await.unwrap();
    assert!(!table.has_column("test"));
    assert!(table.has_column("foo"));

    let new_table = table
        .edit()
        .unwrap()
        .add_index(index("foo_idx", &["foo"]))
        .create()
        .unwrap();

    let diff = comparator.compare_tables(&table, &new_table).unwrap();

    sm.alter_table(&diff).await.unwrap();

    let table = sm.introspect_table("alter_table").await.unwrap();
    assert_eq!(2, table.get_indexes().len());
    assert!(table.has_index("foo_idx"));
    assert_eq!(
        vec!["foo"],
        lower(table.get_index("foo_idx").unwrap().get_columns())
    );
    assert!(!table.get_index("foo_idx").unwrap().is_primary());
    assert!(!table.get_index("foo_idx").unwrap().is_unique());

    let foo_index = index("foo_idx", &["foo", "foreign_key_test"]);

    let new_table = table
        .edit()
        .unwrap()
        .drop_index_by_unquoted_name("foo_idx")
        .add_index(foo_index.clone())
        .create()
        .unwrap();

    let diff = comparator.compare_tables(&table, &new_table).unwrap();

    sm.alter_table(&diff).await.unwrap();

    let table = sm.introspect_table("alter_table").await.unwrap();
    assert_eq!(2, table.get_indexes().len());
    assert!(table.has_index("foo_idx"));

    assert_index_equals(&foo_index, table.get_index("foo_idx").unwrap());

    let bar_index = index("bar_idx", &["foo", "foreign_key_test"]);

    let new_table = table
        .edit()
        .unwrap()
        .drop_index_by_unquoted_name("foo_idx")
        .add_index(bar_index.clone())
        .create()
        .unwrap();

    let diff = comparator.compare_tables(&table, &new_table).unwrap();

    sm.alter_table(&diff).await.unwrap();

    let table = sm.introspect_table("alter_table").await.unwrap();
    assert_eq!(2, table.get_indexes().len());
    assert!(table.has_index("bar_idx"));
    assert!(!table.has_index("foo_idx"));

    assert_index_equals(&bar_index, table.get_index("bar_idx").unwrap());

    let new_table = table
        .edit()
        .unwrap()
        .drop_index_by_unquoted_name("bar_idx")
        .add_foreign_key_constraint(foreign_key(
            None,
            &["foreign_key_test"],
            "alter_table_foreign",
            &["id"],
        ))
        .create()
        .unwrap();

    let diff = comparator.compare_tables(&table, &new_table).unwrap();

    sm.alter_table(&diff).await.unwrap();

    let table = sm.introspect_table("alter_table").await.unwrap();

    // don't check for index size here, some platforms automatically add
    // indexes for foreign keys.
    assert!(!table.has_index("bar_idx"));

    let fks: Vec<&ForeignKeyConstraint> = table.get_foreign_keys().values().collect();
    assert_eq!(1, fks.len());
    let foreign_key = fks[0];

    assert_eq!(
        "alter_table_foreign",
        foreign_key.get_foreign_table_name().to_lowercase()
    );
    assert_eq!(
        vec!["foreign_key_test"],
        lower(foreign_key.get_local_columns())
    );
    assert_eq!(vec!["id"], lower(foreign_key.get_foreign_columns()));
}

#[tokio::test]
async fn testAlterIntrospectedTablePreservesIndexesAndForeignKeys() {
    let Some(connection) =
        connection("testAlterIntrospectedTablePreservesIndexesAndForeignKeys").await
    else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let referenced_table = Table::editor()
        .set_unquoted_name("alter_introspected_ref", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    let indexes = vec![
        Index::editor()
            .set_unquoted_name("idx_intro_name")
            .set_unquoted_column_names(&["name"])
            .set_type(IndexType::Unique)
            .create()
            .unwrap(),
        index("idx_intro_ref", &["ref_id"]),
    ];

    let foreign_key_constraints = vec![foreign_key(
        Some("fk_intro_ref"),
        &["ref_id"],
        "alter_introspected_ref",
        &["id"],
    )];

    let table = Table::editor()
        .set_unquoted_name("alter_introspected", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("ref_id", Types::INTEGER).create().unwrap(),
            column("name", Types::STRING)
                .set_length(Some(32))
                .create()
                .unwrap(),
            column("weight", Types::INTEGER).create().unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .set_indexes(indexes.clone())
        .set_foreign_key_constraints(foreign_key_constraints)
        .create()
        .unwrap();

    let platform = platform(&connection).await;

    drop_table_if_exists(
        &connection,
        &table.get_object_name().unwrap().to_sql(platform),
    )
    .await;
    drop_table_if_exists(
        &connection,
        &referenced_table.get_object_name().unwrap().to_sql(platform),
    )
    .await;

    sm.create_table(&referenced_table).await.unwrap();
    sm.create_table(&table).await.unwrap();

    let old_table = sm
        .introspect_table_by_unquoted_name("alter_introspected", None)
        .await
        .unwrap();

    // Guard against a vacuous comparison of the foreign keys below.
    assert_eq!(1, old_table.get_foreign_keys().len());

    // Modify an unrelated column to force a table alteration that does not
    // touch the indexed or referencing columns.
    let new_table = old_table
        .edit()
        .unwrap()
        .modify_column_by_unquoted_name("weight", |editor| {
            editor.set_type_name(Types::STRING).set_length(Some(32))
        })
        .create()
        .unwrap();

    let diff = sm
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(&old_table, &new_table)
        .unwrap();
    sm.alter_table(&diff).await.unwrap();

    let table = sm
        .introspect_table_by_unquoted_name("alter_introspected", None)
        .await
        .unwrap();

    // The indexes and foreign keys must survive the alteration.
    assert_index_equals(&indexes[0], table.get_index("idx_intro_name").unwrap());
    assert_index_equals(&indexes[1], table.get_index("idx_intro_ref").unwrap());
    assert_foreign_key_constraint_list_equals(
        &old_table.get_foreign_keys().values().collect::<Vec<_>>(),
        &table.get_foreign_keys().values().collect::<Vec<_>>(),
    );
}

#[tokio::test]
async fn testCreateAndListViews() {
    let Some(connection) = connection("testCreateAndListViews").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    create_test_table(&connection, "view_test_table").await;

    let name = "doctrine_test_view";
    let sql = "SELECT * FROM view_test_table";

    let view = View::editor()
        .set_unquoted_name(name, None)
        .set_sql(sql)
        .create()
        .unwrap();

    sm.create_view(&view).await.unwrap();

    let views = sm.list_views().await.unwrap();

    let found = views
        .iter()
        .find(|v| v.get_shortest_name(v.get_namespace_name()) == name);
    assert!(found.is_some());

    assert!(found.unwrap().get_sql().contains("view_test_table"));
}

#[tokio::test]
async fn testUpdateSchemaWithForeignKeyRenaming() {
    let Some(connection) = connection("testUpdateSchemaWithForeignKeyRenaming").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let configuration = sm
        .create_schema_config()
        .await
        .unwrap()
        .to_table_configuration();
    let table = Table::editor()
        .set_unquoted_name("test_fk_base", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    let table_fk = Table::editor()
        .set_unquoted_name("test_fk_rename", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("fk_id", Types::INTEGER).create().unwrap(),
        ])
        .set_indexes(vec![index("fk_idx", &["fk_id"])])
        .set_primary_key_constraint(primary_key(&["id"]))
        .set_foreign_key_constraints(vec![foreign_key(None, &["fk_id"], "test_fk_base", &["id"])])
        .set_configuration(configuration)
        .create()
        .unwrap();

    let platform = platform(&connection).await;

    drop_table_if_exists(
        &connection,
        &table_fk.get_object_name().unwrap().to_sql(platform),
    )
    .await;
    drop_table_if_exists(
        &connection,
        &table.get_object_name().unwrap().to_sql(platform),
    )
    .await;

    sm.create_table(&table).await.unwrap();
    sm.create_table(&table_fk).await.unwrap();

    let table_fk_new = Table::editor()
        .set_unquoted_name("test_fk_rename", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("rename_fk_id", Types::INTEGER).create().unwrap(),
        ])
        .set_indexes(vec![index("fk_idx", &["rename_fk_id"])])
        .set_primary_key_constraint(primary_key(&["id"]))
        .set_foreign_key_constraints(vec![foreign_key(
            None,
            &["rename_fk_id"],
            "test_fk_base",
            &["id"],
        )])
        .set_configuration(configuration)
        .create()
        .unwrap();

    let diff = sm
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(
            &sm.introspect_table(&table_fk.get_object_name().unwrap().to_string())
                .await
                .unwrap(),
            &table_fk_new,
        )
        .unwrap();

    sm.alter_table(&diff).await.unwrap();

    let table = sm.introspect_table("test_fk_rename").await.unwrap();
    assert!(table.has_column("rename_fk_id"));

    let foreign_keys: Vec<&ForeignKeyConstraint> = table.get_foreign_keys().values().collect();
    assert_eq!(1, foreign_keys.len());
    let foreign_key = foreign_keys[0];

    assert_eq!(vec!["rename_fk_id"], lower(foreign_key.get_local_columns()));
}

#[tokio::test]
async fn testRenameIndexUsedInForeignKeyConstraint() {
    let Some(connection) = connection("testRenameIndexUsedInForeignKeyConstraint").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let primary_table = Table::editor()
        .set_unquoted_name("test_rename_index_primary", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    let foreign_table = Table::editor()
        .set_unquoted_name("test_rename_index_foreign", None)
        .set_columns(vec![column("fk", Types::INTEGER).create().unwrap()])
        .set_indexes(vec![index("rename_index_fk_idx", &["fk"])])
        .set_foreign_key_constraints(vec![foreign_key(
            Some("fk_constraint"),
            &["fk"],
            "test_rename_index_primary",
            &["id"],
        )])
        .create()
        .unwrap();

    let platform = platform(&connection).await;

    drop_table_if_exists(
        &connection,
        &foreign_table.get_object_name().unwrap().to_sql(platform),
    )
    .await;
    drop_table_if_exists(
        &connection,
        &primary_table.get_object_name().unwrap().to_sql(platform),
    )
    .await;

    sm.create_table(&primary_table).await.unwrap();
    sm.create_table(&foreign_table).await.unwrap();

    let foreign_table2 = foreign_table
        .edit()
        .unwrap()
        .rename_index_by_unquoted_name("rename_index_fk_idx", "renamed_index_fk_idx")
        .create()
        .unwrap();

    let diff = sm
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(&foreign_table, &foreign_table2)
        .unwrap();

    sm.alter_table(&diff).await.unwrap();

    let foreign_table = sm
        .introspect_table_by_unquoted_name("test_rename_index_foreign", None)
        .await
        .unwrap();

    assert!(!foreign_table.has_index("rename_index_fk_idx"));
    assert!(foreign_table.has_index("renamed_index_fk_idx"));
    assert!(foreign_table.has_foreign_key("fk_constraint"));
}

#[tokio::test]
async fn testChangeColumnsTypeWithDefaultValue() {
    let Some(connection) = connection("testChangeColumnsTypeWithDefaultValue").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let old_table = Table::editor()
        .set_unquoted_name("column_def_change_type", None)
        .set_columns(vec![
            column("col_int", "smallint")
                .set_default_value(Value::Int(666))
                .create()
                .unwrap(),
            column("col_string", "string")
                .set_length(Some(3))
                .set_default_value(Value::string("foo"))
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    drop_and_create_table(&connection, &old_table).await;

    let new_table = old_table
        .edit()
        .unwrap()
        .modify_column_by_unquoted_name("col_int", |editor| editor.set_type_name(Types::INTEGER))
        .modify_column_by_unquoted_name("col_string", |editor| editor.set_fixed(true))
        .create()
        .unwrap();

    let diff = sm
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(
            &sm.introspect_table_by_unquoted_name("column_def_change_type", None)
                .await
                .unwrap(),
            &new_table,
        )
        .unwrap();

    sm.alter_table(&diff).await.unwrap();

    let columns = sm
        .introspect_table_columns_by_unquoted_name("column_def_change_type", None)
        .await
        .unwrap();

    assert_eq!(Types::INTEGER, columns[0].get_type_name());
    assert!(phpunit_equals(&Value::Int(666), columns[0].get_default()));

    assert_eq!(Types::STRING, columns[1].get_type_name());
    assert!(phpunit_equals(
        &Value::string("foo"),
        columns[1].get_default()
    ));
}

#[tokio::test]
async fn testListTableWithBlob() {
    let Some(connection) = connection("testListTableWithBlob").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let table = Table::editor()
        .set_unquoted_name("test_blob_table", None)
        .set_columns(vec![column("binarydata", Types::BLOB).create().unwrap()])
        .create()
        .unwrap();

    sm.create_table(&table).await.unwrap();

    let created = sm
        .introspect_table_by_unquoted_name("test_blob_table", None)
        .await
        .unwrap();

    assert!(created.has_column("binarydata"));
    assert_eq!(
        Types::BLOB,
        created.get_column("binarydata").unwrap().get_type_name()
    );
}

#[tokio::test]
async fn testListTableFloatTypeColumns() {
    let Some(connection) = connection("testListTableFloatTypeColumns").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let table = Table::editor()
        .set_unquoted_name("test_float_columns", None)
        .set_columns(vec![
            column("col_float", Types::FLOAT).create().unwrap(),
            column("col_smallfloat", Types::SMALLFLOAT)
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let columns = sm
        .introspect_table_columns_by_unquoted_name("test_float_columns", None)
        .await
        .unwrap();

    assert_eq!(Types::FLOAT, columns[0].get_type_name());
    assert_eq!(Types::SMALLFLOAT, columns[1].get_type_name());
    assert!(!columns[0].get_unsigned());
    assert!(!columns[1].get_unsigned());
}

#[tokio::test]
async fn testColumnDefaultLifecycle() {
    let Some(connection) = connection("testColumnDefaultLifecycle").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let old_table = Table::editor()
        .set_unquoted_name("col_def_lifecycle", None)
        .set_columns(vec![
            column("id", Types::INTEGER)
                .set_autoincrement(true)
                .create()
                .unwrap(),
            column("column1", Types::STRING)
                .set_length(Some(1))
                .create()
                .unwrap(),
            column("column2", Types::STRING)
                .set_length(Some(1))
                .set_default_value(Value::string(""))
                .create()
                .unwrap(),
            column("column3", Types::STRING)
                .set_length(Some(8))
                .set_default_value(Value::string("default1"))
                .create()
                .unwrap(),
            column("column4", Types::INTEGER)
                .set_default_value(Value::Int(0))
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    drop_and_create_table(&connection, &old_table).await;

    let old_table = sm
        .introspect_table_by_unquoted_name("col_def_lifecycle", None)
        .await
        .unwrap();

    let default = |table: &Table, name: &str| table.get_column(name).unwrap().get_default().clone();
    assert!(default(&old_table, "id").is_null());
    assert!(default(&old_table, "column1").is_null());
    assert!(Value::string("").identical(&default(&old_table, "column2")));
    assert!(Value::string("default1").identical(&default(&old_table, "column3")));
    assert!(Value::string("0").identical(&default(&old_table, "column4")));

    let new_table = old_table
        .edit()
        .unwrap()
        .modify_column_by_unquoted_name("column1", |editor| {
            editor.set_default_value(Value::string(""))
        })
        .modify_column_by_unquoted_name("column2", |editor| editor.set_default_value(Value::Null))
        .modify_column_by_unquoted_name("column3", |editor| {
            editor.set_default_value(Value::string("default2"))
        })
        .modify_column_by_unquoted_name("column4", |editor| editor.set_default_value(Value::Null))
        .create()
        .unwrap();

    let diff = sm
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(
            &sm.introspect_table_by_unquoted_name("col_def_lifecycle", None)
                .await
                .unwrap(),
            &new_table,
        )
        .unwrap();

    sm.alter_table(&diff).await.unwrap();

    let columns = sm
        .introspect_table_columns_by_unquoted_name("col_def_lifecycle", None)
        .await
        .unwrap();

    assert!(Value::string("").identical(columns[1].get_default()));
    assert!(columns[2].get_default().is_null());
    assert!(Value::string("default2").identical(columns[3].get_default()));
    assert!(columns[4].get_default().is_null());
}

/// `PostgreSQL` stores BINARY and VARBINARY columns as BLOB (the test's
/// `assertBinaryColumnIsValid()` and `assertVarBinaryColumnIsValid()`
/// overrides).
#[tokio::test]
async fn testListTableWithBinary() {
    let Some(connection) = connection("testListTableWithBinary").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let table = Table::editor()
        .set_unquoted_name("test_binary_table", None)
        .set_columns(vec![
            column("column_binary", Types::BINARY)
                .set_length(Some(16))
                .set_fixed(true)
                .create()
                .unwrap(),
            column("column_varbinary", Types::BINARY)
                .set_length(Some(32))
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    sm.create_table(&table).await.unwrap();

    let table = sm
        .introspect_table_by_unquoted_name("test_binary_table", None)
        .await
        .unwrap();
    assert_eq!(
        Types::BLOB,
        table.get_column("column_binary").unwrap().get_type_name()
    );
    assert_eq!(
        Types::BLOB,
        table
            .get_column("column_varbinary")
            .unwrap()
            .get_type_name()
    );
}

#[tokio::test]
async fn testGetNonExistingTable() {
    let Some(connection) = connection("testGetNonExistingTable").await else {
        return;
    };
    let sm = schema_manager(&connection).await;

    let e = sm
        .introspect_table_by_unquoted_name("non_existing", None)
        .await
        .unwrap_err();
    assert!(
        e.is_instance_of("Doctrine\\DBAL\\Schema\\SchemaException"),
        "{e}"
    );
}

#[tokio::test]
async fn testDoesNotListIndexesImplicitlyCreatedByForeignKeys() {
    let Some(connection) = connection("testDoesNotListIndexesImplicitlyCreatedByForeignKeys").await
    else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let primary_table = Table::editor()
        .set_unquoted_name("test_list_index_impl_primary", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    let foreign_table = Table::editor()
        .set_unquoted_name("test_list_index_impl_foreign", None)
        .set_columns(vec![
            column("fk1", Types::INTEGER).create().unwrap(),
            column("fk2", Types::INTEGER).create().unwrap(),
        ])
        .set_indexes(vec![index("explicit_fk1_idx", &["fk1"])])
        .set_foreign_key_constraints(vec![
            foreign_key(None, &["fk1"], "test_list_index_impl_primary", &["id"]),
            foreign_key(None, &["fk2"], "test_list_index_impl_primary", &["id"]),
        ])
        .create()
        .unwrap();

    drop_and_create_table(&connection, &primary_table).await;
    drop_and_create_table(&connection, &foreign_table).await;

    assert_index_list_equals(
        &[
            Index::editor()
                .set_name(Some(
                    UnqualifiedName::unquoted("IDX_3D6C147FDC58D6C").unwrap(),
                ))
                .set_column_names(vec![UnqualifiedName::unquoted("fk2").unwrap()])
                .create()
                .unwrap(),
            Index::editor()
                .set_name(Some(UnqualifiedName::unquoted("explicit_fk1_idx").unwrap()))
                .set_column_names(vec![UnqualifiedName::unquoted("fk1").unwrap()])
                .create()
                .unwrap(),
        ],
        &sm.introspect_table_indexes_by_unquoted_name("test_list_index_impl_foreign", None)
            .await
            .unwrap(),
    );
}

#[tokio::test]
async fn testCommentInTable() {
    let Some(connection) = connection("testCommentInTable").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let table = Table::editor()
        .set_unquoted_name("table_with_comment", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_comment("'\\ Foo with control characters '\\")
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let table = sm
        .introspect_table_by_unquoted_name("table_with_comment", None)
        .await
        .unwrap();
    assert_eq!(
        Some("'\\ Foo with control characters '\\".to_owned()),
        table.get_comment()
    );
}

/// `createReservedKeywordTables()`.
async fn create_reserved_keyword_tables(connection: &Connection) {
    let platform = platform(connection).await;
    drop_table_if_exists(connection, &platform.quote_single_identifier("user")).await;
    drop_table_if_exists(connection, &platform.quote_single_identifier("group")).await;

    let user = Table::editor()
        .set_unquoted_name("user", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("group_id", Types::INTEGER).create().unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .set_foreign_key_constraints(vec![foreign_key(None, &["group_id"], "group", &["id"])])
        .create()
        .unwrap();

    let group = Table::editor()
        .set_unquoted_name("group", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    let schema = Schema::editor()
        .set_tables(vec![user, group])
        .create()
        .unwrap();

    let schema_manager = connection.create_schema_manager().await.unwrap();
    schema_manager.create_schema_objects(&schema).await.unwrap();
}

#[tokio::test]
async fn testIntrospectReservedKeywordTableViaListTableDetails() {
    let Some(connection) =
        connection("testIntrospectReservedKeywordTableViaListTableDetails").await
    else {
        return;
    };
    introspect_reserved_keyword_table_via_list_table_details(&connection).await;
}

/// The body of `testIntrospectReservedKeywordTableViaListTableDetails()`,
/// which `testListTableDetailsWhenCurrentSchemaNameQuoted()` calls.
async fn introspect_reserved_keyword_table_via_list_table_details(connection: &Connection) {
    let sm = schema_manager(connection).await;
    create_reserved_keyword_tables(connection).await;

    let user = sm
        .introspect_table_by_quoted_name("user", None)
        .await
        .unwrap();
    assert_eq!(2, user.get_columns().len());
    assert_eq!(2, user.get_indexes().len());
    assert_eq!(1, user.get_foreign_keys().len());
}

#[tokio::test]
async fn testIntrospectReservedKeywordTableViaListTables() {
    let Some(connection) = connection("testIntrospectReservedKeywordTableViaListTables").await
    else {
        return;
    };
    let sm = schema_manager(&connection).await;
    create_reserved_keyword_tables(&connection).await;

    let tables = sm.list_tables().await.unwrap();

    let user = find_table_by_shortest_name(&tables, "user");
    assert!(user.is_some());
    let user = user.unwrap();
    assert_eq!(2, user.get_columns().len());
    assert_eq!(2, user.get_indexes().len());
    assert_eq!(1, user.get_foreign_keys().len());
}

#[tokio::test]
async fn testChangeIndexWithForeignKeys() {
    let Some(connection) = connection("testChangeIndexWithForeignKeys").await else {
        return;
    };
    drop_table_if_exists(&connection, "child").await;
    drop_table_if_exists(&connection, "parent").await;

    let parent = Table::editor()
        .set_unquoted_name("parent", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    let child = Table::editor()
        .set_unquoted_name("child", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("parent_id", Types::INTEGER).create().unwrap(),
        ])
        .set_indexes(vec![index("idx_1", &["parent_id"])])
        .set_foreign_key_constraints(vec![foreign_key(None, &["parent_id"], "parent", &["id"])])
        .create()
        .unwrap();

    let schema = Schema::editor()
        .set_tables(vec![parent, child.clone()])
        .create()
        .unwrap();

    let schema_manager = connection.create_schema_manager().await.unwrap();
    schema_manager.create_schema_objects(&schema).await.unwrap();

    let child = child
        .edit()
        .unwrap()
        .drop_index_by_unquoted_name("idx_1")
        .add_index(index("idx_2", &["parent_id"]))
        .create()
        .unwrap();

    let diff = schema_manager
        .create_comparator_with(ComparatorConfig::default().with_detect_renamed_indexes(false))
        .await
        .unwrap()
        .compare_tables(
            &schema_manager.introspect_table("child").await.unwrap(),
            &child,
        )
        .unwrap();

    schema_manager.alter_table(&diff).await.unwrap();

    let child = schema_manager
        .introspect_table_by_unquoted_name("child", None)
        .await
        .unwrap();
    assert!(!child.has_index("idx_1"));
    assert!(child.has_index("idx_2"));
}

#[tokio::test]
async fn testSwitchPrimaryKeyOrder() {
    let Some(connection) = connection("testSwitchPrimaryKeyOrder").await else {
        return;
    };
    let prototype = Table::editor()
        .set_unquoted_name("test_switch_pk_order", None)
        .set_columns(vec![
            column("foo_id", Types::INTEGER).create().unwrap(),
            column("bar_id", Types::INTEGER).create().unwrap(),
        ])
        .create()
        .unwrap();

    let mut table = prototype.clone();
    table.set_primary_key(&["foo_id", "bar_id"], None).unwrap();
    drop_and_create_table(&connection, &table).await;

    let mut table = prototype.clone();
    table.set_primary_key(&["bar_id", "foo_id"], None).unwrap();

    let schema_manager = connection.create_schema_manager().await.unwrap();
    let diff = schema_manager
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(
            &schema_manager
                .introspect_table("test_switch_pk_order")
                .await
                .unwrap(),
            &table,
        )
        .unwrap();
    assert!(!diff.is_empty());

    schema_manager.alter_table(&diff).await.unwrap();

    let table = schema_manager
        .introspect_table("test_switch_pk_order")
        .await
        .unwrap();
    let primary_key = table.get_primary_key();
    assert!(primary_key.is_some());
    assert_eq!(
        vec!["bar_id", "foo_id"],
        lower(primary_key.unwrap().get_columns())
    );
}

#[tokio::test]
async fn testDropColumnWithDefault() {
    let Some(connection) = connection("testDropColumnWithDefault").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let table = Table::editor()
        .set_unquoted_name("drop_column_with_default", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("todrop", Types::INTEGER)
                .set_default_value(Value::Int(10))
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let table = table
        .edit()
        .unwrap()
        .drop_column_by_unquoted_name("todrop")
        .create()
        .unwrap();

    let diff = sm
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(
            &sm.introspect_table_by_unquoted_name("drop_column_with_default", None)
                .await
                .unwrap(),
            &table,
        )
        .unwrap();

    sm.alter_table(&diff).await.unwrap();

    let columns = sm
        .introspect_table_columns_by_unquoted_name("drop_column_with_default", None)
        .await
        .unwrap();
    assert_eq!(1, columns.len());
}

// The tests of SchemaManagerFunctionalTestCase that upstream skips on
// SQLite (or SQLiteSchemaManagerTest overrides), from the PHP.

#[tokio::test]
async fn testCreateSequence() {
    let Some(connection) = connection("testCreateSequence").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    assert!(platform(&connection).await.supports_sequences());

    let name = "create_sequences_test_seq";

    sm.create_sequence(
        &Sequence::editor()
            .set_unquoted_name(name, None)
            .create()
            .unwrap(),
    )
    .await
    .unwrap();

    assert!(
        find_sequence_by_shortest_name(&sm.introspect_sequences().await.unwrap(), name).is_some()
    );
}

#[tokio::test]
async fn testListSequences() {
    let Some(connection) = connection("testListSequences").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    assert!(platform(&connection).await.supports_sequences());

    sm.create_sequence(
        &Sequence::editor()
            .set_unquoted_name("list_sequences_test_seq", None)
            .set_allocation_size(20)
            .set_initial_value(10)
            .create()
            .unwrap(),
    )
    .await
    .unwrap();

    let sequences = sm.introspect_sequences().await.unwrap();
    let created_sequence = find_sequence_by_shortest_name(&sequences, "list_sequences_test_seq");

    let created_sequence = created_sequence.expect("assertNotNull");
    assert_eq!(20, created_sequence.get_allocation_size());
    assert_eq!(10, created_sequence.get_initial_value());
}

#[tokio::test]
async fn testListSchemaNames() {
    let Some(connection) = connection("testListSchemaNames").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let platform = platform(&connection).await;
    assert!(platform.supports_schemas());

    match sm.drop_schema("test_create_schema").await {
        Ok(()) => {}
        Err(e) if e.is_instance_of(Exception::DATABASE_OBJECT_NOT_FOUND_EXCEPTION) => {}
        Err(e) => panic!("{e}"),
    }

    assert_unqualified_name_list_not_contains_unquoted_name(
        &connection,
        "test_create_schema",
        &sm.introspect_schema_names().await.unwrap(),
    )
    .await;

    exec(
        &connection,
        &platform
            .get_create_schema_sql("test_create_schema")
            .unwrap(),
    )
    .await;

    assert_unqualified_name_list_contains_unquoted_name(
        &connection,
        "test_create_schema",
        &sm.introspect_schema_names().await.unwrap(),
    )
    .await;
}

#[tokio::test]
async fn testIntrospectDatabaseNames() {
    let Some(connection) = connection("testIntrospectDatabaseNames").await else {
        return;
    };
    let sm = schema_manager(&connection).await;

    match sm.drop_database("test_create_database").await {
        Ok(()) => {}
        Err(e) if e.is_instance_of(Exception::DATABASE_OBJECT_NOT_FOUND_EXCEPTION) => {}
        Err(e) => panic!("{e}"),
    }

    assert_unqualified_name_list_not_contains_unquoted_name(
        &connection,
        "test_create_database",
        &sm.introspect_database_names().await.unwrap(),
    )
    .await;

    sm.create_database("test_create_database").await.unwrap();

    assert_unqualified_name_list_contains_unquoted_name(
        &connection,
        "test_create_database",
        &sm.introspect_database_names().await.unwrap(),
    )
    .await;
}

#[tokio::test]
async fn testDropAndCreateUniqueConstraint() {
    let Some(connection) = connection("testDropAndCreateUniqueConstraint").await else {
        return;
    };
    let sm = schema_manager(&connection).await;

    let table = Table::editor()
        .set_unquoted_name("test_unique_constraint", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let constraint_name = UnqualifiedName::quoted("uniq_id").unwrap();

    let unique_constraint = UniqueConstraint::editor()
        .set_name(Some(constraint_name.clone()))
        .set_unquoted_column_names(&["id"])
        .create()
        .unwrap();

    let platform = platform(&connection).await;

    sm.create_unique_constraint(
        &unique_constraint,
        &table.get_object_name().unwrap().to_sql(platform),
    )
    .await
    .unwrap();

    // there's currently no API for introspecting unique constraints,
    // so introspect the underlying indexes instead
    let indexes = sm
        .introspect_table_indexes_by_unquoted_name("test_unique_constraint", None)
        .await
        .unwrap();
    assert_eq!(1, indexes.len());

    let index = &indexes[0];

    // assertEqualsIgnoringCase()
    assert_eq!("uniq_id", index.get_name().to_lowercase());
    assert!(index.is_unique());

    sm.drop_unique_constraint(
        &constraint_name.to_sql(platform),
        &table.get_object_name().unwrap().to_sql(platform),
    )
    .await
    .unwrap();

    let indexes = sm
        .introspect_table_indexes_by_unquoted_name("test_unique_constraint", None)
        .await
        .unwrap();
    assert_eq!(indexes.len(), 0);
}

#[tokio::test]
async fn testTableInNamespace() {
    let Some(connection) = connection("testTableInNamespace").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let platform = platform(&connection).await;
    assert!(platform.supports_schemas());

    let diff = SchemaDiff::new(SchemaDiffParts {
        created_schemas: vec!["testschema".to_owned()],
        ..SchemaDiffParts::default()
    });

    for sql in platform.get_alter_schema_sql(&diff).unwrap() {
        exec(&connection, &sql).await;
    }

    // test table created in a namespace
    create_test_table(&connection, "testschema.my_table_in_namespace").await;
    assert_optionally_qualified_name_list_contains_unquoted_name(
        &connection,
        "my_table_in_namespace",
        Some("testschema"),
        &sm.introspect_table_names().await.unwrap(),
    )
    .await;

    // tables without a namespace should be created in the default namespace
    // the default namespace is omitted from the names during schema introspection
    create_test_table(&connection, "my_table_not_in_namespace").await;
    assert_optionally_qualified_name_list_contains_unquoted_name(
        &connection,
        "my_table_not_in_namespace",
        None,
        &sm.introspect_table_names().await.unwrap(),
    )
    .await;
}

#[tokio::test]
async fn testListTableDetailsWithFullQualifiedTableName() {
    let Some(connection) = connection("testListTableDetailsWithFullQualifiedTableName").await
    else {
        return;
    };
    let sm = schema_manager(&connection).await;
    assert!(platform(&connection).await.supports_schemas());

    let schema_config = sm.create_schema_config().await.unwrap();

    let default_schema_name = schema_config.get_name().map(str::to_owned);

    let default_schema_name = default_schema_name.expect("assertNotNull");

    let primary_table_name = "primary_table";
    let foreign_table_name = "foreign_table";

    let table = Table::editor()
        .set_unquoted_name(foreign_table_name, None)
        .set_columns(vec![
            column("id", Types::INTEGER)
                .set_autoincrement(true)
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let table = Table::editor()
        .set_unquoted_name(primary_table_name, None)
        .set_columns(vec![
            column("id", Types::INTEGER)
                .set_autoincrement(true)
                .create()
                .unwrap(),
            column("foo", Types::INTEGER).create().unwrap(),
            column("bar", Types::STRING)
                .set_length(Some(32))
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .set_foreign_key_constraints(vec![foreign_key(
            None,
            &["foo"],
            foreign_table_name,
            &["id"],
        )])
        .add_index(Index::editor().set_unquoted_column_names(&["bar"]))
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let schema = Some(default_schema_name.as_str());
    assert_eq!(
        sm.introspect_table_columns_by_unquoted_name(primary_table_name, None)
            .await
            .unwrap(),
        sm.introspect_table_columns_by_unquoted_name(primary_table_name, schema)
            .await
            .unwrap(),
    );
    assert_index_list_equals(
        &sm.introspect_table_indexes_by_unquoted_name(primary_table_name, None)
            .await
            .unwrap(),
        &sm.introspect_table_indexes_by_unquoted_name(primary_table_name, schema)
            .await
            .unwrap(),
    );
    let unqualified = sm
        .introspect_table_foreign_key_constraints_by_unquoted_name(primary_table_name, None)
        .await
        .unwrap();
    let qualified = sm
        .introspect_table_foreign_key_constraints_by_unquoted_name(primary_table_name, schema)
        .await
        .unwrap();
    assert_foreign_key_constraint_list_equals(
        &unqualified.iter().collect::<Vec<_>>(),
        &qualified.iter().collect::<Vec<_>>(),
    );
}

#[tokio::test]
async fn testCreateAndListSequences() {
    let Some(connection) = connection("testCreateAndListSequences").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    assert!(platform(&connection).await.supports_sequences());

    let sequence1_name = "sequence_1";
    let sequence1_allocation_size = 1;
    let sequence1_initial_value = 2;
    let sequence2_name = "sequence_2";
    let sequence2_allocation_size = 3;
    let sequence2_initial_value = 4;

    let sequence1 = Sequence::editor()
        .set_unquoted_name(sequence1_name, None)
        .set_allocation_size(sequence1_allocation_size)
        .set_initial_value(sequence1_initial_value)
        .create()
        .unwrap();

    let sequence2 = Sequence::editor()
        .set_unquoted_name(sequence2_name, None)
        .set_allocation_size(sequence2_allocation_size)
        .set_initial_value(sequence2_initial_value)
        .create()
        .unwrap();

    sm.create_sequence(&sequence1).await.unwrap();
    sm.create_sequence(&sequence2).await.unwrap();

    let actual_sequences = sm.introspect_sequences().await.unwrap();
    let actual_sequence1 = find_sequence_by_shortest_name(&actual_sequences, sequence1_name);
    let actual_sequence2 = find_sequence_by_shortest_name(&actual_sequences, sequence2_name);

    let actual_sequence1 = actual_sequence1.expect("assertNotNull");
    assert_eq!(
        sequence1_allocation_size,
        actual_sequence1.get_allocation_size()
    );
    assert_eq!(
        sequence1_initial_value,
        actual_sequence1.get_initial_value()
    );

    let actual_sequence2 = actual_sequence2.expect("assertNotNull");
    assert_eq!(
        sequence2_allocation_size,
        actual_sequence2.get_allocation_size()
    );
    assert_eq!(
        sequence2_initial_value,
        actual_sequence2.get_initial_value()
    );
}

#[tokio::test]
async fn testComparisonWithAutoDetectedSequenceDefinition() {
    let Some(connection) = connection("testComparisonWithAutoDetectedSequenceDefinition").await
    else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let platform = platform(&connection).await;
    assert!(platform.supports_sequences());

    let sequence_name = "sequence_auto_detect_test";
    let sequence_allocation_size = 5;
    let sequence_initial_value = 10;

    let sequence = Sequence::editor()
        .set_unquoted_name(sequence_name, None)
        .set_allocation_size(sequence_allocation_size)
        .set_initial_value(sequence_initial_value)
        .create()
        .unwrap();

    match sm
        .drop_sequence(&sequence.get_object_name().unwrap().to_sql(platform))
        .await
    {
        Ok(()) => {}
        Err(e) if e.is_instance_of(Exception::DATABASE_OBJECT_NOT_FOUND_EXCEPTION) => {}
        Err(e) => panic!("{e}"),
    }

    sm.create_sequence(&sequence).await.unwrap();

    let sequences = sm.introspect_sequences().await.unwrap();
    let created_sequence = find_sequence_by_shortest_name(&sequences, sequence_name);

    let created_sequence = created_sequence.expect("assertNotNull");

    let table_diff = sm
        .create_comparator()
        .await
        .unwrap()
        .diff_sequence(created_sequence, &sequence);

    assert!(!table_diff);
}

#[tokio::test]
async fn testPrimaryKeyAutoIncrement() {
    let Some(connection) = connection("testPrimaryKeyAutoIncrement").await else {
        return;
    };

    let table = Table::editor()
        .set_unquoted_name("test_pk_auto_increment", None)
        .set_columns(vec![
            column("id", Types::INTEGER)
                .set_autoincrement(true)
                .create()
                .unwrap(),
            column("text", Types::STRING)
                .set_length(Some(1))
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let insert = |text: &'static str| {
        let connection = &connection;
        async move {
            let mut data = PhpArray::new();
            data.insert("text", Value::string(text));
            connection
                .insert("test_pk_auto_increment", &data, &ParameterTypes::new())
                .await
                .unwrap();
        }
    };

    insert("1").await;

    let last_used_id_before_delete = int(&fetch_one(
        &connection,
        "SELECT id FROM test_pk_auto_increment WHERE text = '1'",
        vec![],
    )
    .await);

    exec(&connection, "DELETE FROM test_pk_auto_increment").await;

    insert("2").await;

    let last_used_id_after_delete = int(&fetch_one(
        &connection,
        "SELECT id FROM test_pk_auto_increment WHERE text = '2'",
        vec![],
    )
    .await);

    assert!(last_used_id_after_delete > last_used_id_before_delete);
}

#[tokio::test]
async fn testQuotedIdentifiers() {
    let Some(connection) = connection("testQuotedIdentifiers").await else {
        return;
    };
    let sm = schema_manager(&connection).await;

    let artists = Table::editor()
        .set_quoted_name("Artists", None)
        .set_columns(vec![
            Column::editor()
                .set_quoted_name("Id")
                .set_type_name(Types::INTEGER)
                .create()
                .unwrap(),
            Column::editor()
                .set_quoted_name("Name")
                .set_type_name(Types::INTEGER)
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(Some(
            PrimaryKeyConstraint::editor()
                .set_quoted_column_names(&["Id"])
                .create()
                .unwrap(),
        ))
        .set_indexes(vec![
            Index::editor()
                .set_quoted_name("Idx_Name")
                .set_quoted_column_names(&["Name"])
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    let tracks = Table::editor()
        .set_quoted_name("Tracks", None)
        .set_columns(vec![
            Column::editor()
                .set_quoted_name("Id")
                .set_type_name(Types::INTEGER)
                .create()
                .unwrap(),
            Column::editor()
                .set_quoted_name("Artist_Id")
                .set_type_name(Types::INTEGER)
                .create()
                .unwrap(),
        ])
        .set_indexes(vec![
            Index::editor()
                .set_quoted_name("Idx_Artist_Id")
                .set_quoted_column_names(&["Artist_Id"])
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(Some(
            PrimaryKeyConstraint::editor()
                .set_quoted_column_names(&["Id"])
                .create()
                .unwrap(),
        ))
        .set_foreign_key_constraints(vec![
            ForeignKeyConstraint::editor()
                .set_quoted_name("Artists_Fk")
                .set_quoted_referencing_column_names(&["Artist_Id"])
                .set_quoted_referenced_table_name("Artists", None)
                .set_quoted_referenced_column_names(&["Id"])
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    drop_table_if_exists(&connection, "\"Tracks\"").await;
    drop_table_if_exists(&connection, "\"Artists\"").await;

    sm.create_table(&artists).await.unwrap();
    sm.create_table(&tracks).await.unwrap();

    let artists = sm
        .introspect_table_by_quoted_name("Artists", None)
        .await
        .unwrap();
    let tracks = sm
        .introspect_table_by_quoted_name("Tracks", None)
        .await
        .unwrap();

    let platform = platform(&connection).await;

    // Primary table assertions
    assert_eq!("\"Artists\"", artists.get_quoted_name(platform));
    assert_eq!(
        "\"Id\"",
        artists
            .get_column("\"Id\"")
            .unwrap()
            .get_quoted_name(platform)
    );
    assert_eq!(
        "\"Name\"",
        artists
            .get_column("\"Name\"")
            .unwrap()
            .get_quoted_name(platform)
    );
    assert_eq!(
        vec!["\"Name\""],
        artists
            .get_index("\"Idx_Name\"")
            .unwrap()
            .get_quoted_columns(platform)
    );

    let primary_key = artists.get_primary_key().expect("assertNotNull");
    assert_eq!(vec!["\"Id\""], primary_key.get_quoted_columns(platform));

    // Foreign table assertions
    assert!(tracks.has_column("\"Id\""));
    assert_eq!(
        "\"Id\"",
        tracks
            .get_column("\"Id\"")
            .unwrap()
            .get_quoted_name(platform)
    );

    let primary_key = tracks.get_primary_key().expect("assertNotNull");
    assert_eq!(vec!["\"Id\""], primary_key.get_quoted_columns(platform));

    assert!(tracks.has_column("\"Artist_Id\""));
    assert_eq!(
        "\"Artist_Id\"",
        tracks
            .get_column("\"Artist_Id\"")
            .unwrap()
            .get_quoted_name(platform)
    );

    assert!(tracks.has_index("\"Idx_Artist_Id\""));
    assert_eq!(
        vec!["\"Artist_Id\""],
        tracks
            .get_index("\"Idx_Artist_Id\"")
            .unwrap()
            .get_quoted_columns(platform)
    );

    assert!(tracks.has_foreign_key("\"Artists_Fk\""));
    let fk = tracks.get_foreign_key("\"Artists_Fk\"").unwrap();
    assert_eq!("\"Artists\"", fk.get_quoted_foreign_table_name(platform));
    assert_eq!(vec!["\"Artist_Id\""], fk.get_quoted_local_columns(platform));
    assert_eq!(vec!["\"Id\""], fk.get_quoted_foreign_columns(platform));
}

#[tokio::test]
async fn testTableWithSchema() {
    let Some(connection) = connection("testTableWithSchema").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    assert!(platform(&connection).await.supports_schemas());

    exec(&connection, "CREATE SCHEMA nested").await;

    let primary_key_constraint = primary_key(&["id"]);

    let nested_related_table = Table::editor()
        .set_unquoted_name("schemarelated", Some("nested"))
        .set_columns(vec![
            column("id", Types::INTEGER)
                .set_autoincrement(true)
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(primary_key_constraint.clone())
        .create()
        .unwrap();

    let nested_schema_table = Table::editor()
        .set_unquoted_name("schematable", Some("nested"))
        .set_columns(vec![
            column("id", Types::INTEGER)
                .set_autoincrement(true)
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(primary_key_constraint)
        .set_foreign_key_constraints(vec![
            ForeignKeyConstraint::editor()
                .set_unquoted_referencing_column_names(&["id"])
                .set_unquoted_referenced_table_name("schemarelated", Some("nested"))
                .set_unquoted_referenced_column_names(&["id"])
                .create()
                .unwrap(),
        ])
        .set_comment("This is a comment")
        .create()
        .unwrap();

    sm.create_table(&nested_related_table).await.unwrap();
    sm.create_table(&nested_schema_table).await.unwrap();

    let table_names = sm.list_table_names().await.unwrap();
    assert!(table_names.contains(&"nested.schematable".to_owned()));

    let tables = sm.list_tables().await.unwrap();
    assert!(find_table_by_name(&tables, "nested.schematable").is_some());

    let nested_schema_table = sm.introspect_table("nested.schematable").await.unwrap();
    assert!(nested_schema_table.has_column("id"));

    let primary_key = nested_schema_table
        .get_primary_key()
        .expect("assertNotNull");
    assert_eq!(vec!["id".to_owned()], primary_key.get_columns());

    let related_fks: Vec<&ForeignKeyConstraint> =
        nested_schema_table.get_foreign_keys().values().collect();
    assert_eq!(1, related_fks.len());
    let related_fk = related_fks[0];
    assert_eq!("nested.schemarelated", related_fk.get_foreign_table_name());
    assert_eq!(
        Some("This is a comment".to_owned()),
        nested_schema_table.get_comment()
    );
}

// PostgreSQLSchemaManagerTest's own tests.

/// `MoneyType`.
#[derive(Debug)]
struct MoneyType;

impl Type for MoneyType {
    fn class(&self) -> &'static str {
        "Doctrine\\DBAL\\Tests\\Functional\\Schema\\MoneyType"
    }

    fn get_sql_declaration(
        &self,
        _column: &PhpArray,
        _platform: &dyn AbstractPlatform,
    ) -> Result<PhpString, Exception> {
        Ok(PhpString::from("MyMoney"))
    }
}

#[tokio::test]
async fn testSupportDomainTypeFallback() {
    let Some(connection) = connection("testSupportDomainTypeFallback").await else {
        return;
    };

    let create_domain_type_sql = "CREATE DOMAIN MyMoney AS DECIMAL(18,2)";
    exec(&connection, create_domain_type_sql).await;

    let create_table_sql = "CREATE TABLE domain_type_test (id INT PRIMARY KEY, value MyMoney)";
    exec(&connection, create_table_sql).await;

    let table = connection
        .create_schema_manager()
        .await
        .unwrap()
        .introspect_table_by_unquoted_name("domain_type_test", None)
        .await
        .unwrap();
    assert_eq!(
        Types::DECIMAL,
        type_name(table.get_column("value").unwrap())
    );

    if !types::has_type("MyMoney") {
        types::add_type("MyMoney", TypeArgument::Instance(Arc::new(MoneyType))).unwrap();
    }
    platform(&connection)
        .await
        .register_doctrine_type_mapping_dyn("MyMoney", "MyMoney")
        .unwrap();

    let table = connection
        .create_schema_manager()
        .await
        .unwrap()
        .introspect_table_by_unquoted_name("domain_type_test", None)
        .await
        .unwrap();
    assert_eq!(
        "Doctrine\\DBAL\\Tests\\Functional\\Schema\\MoneyType",
        table
            .get_column("value")
            .unwrap()
            .get_type()
            .unwrap()
            .class()
    );
}

#[tokio::test]
async fn testGeneratedColumn() {
    let Some(connection) = connection("testGeneratedColumn").await else {
        return;
    };
    let sm = schema_manager(&connection).await;

    let class = platform(&connection).await.class().to_owned();
    if class != "Doctrine\\DBAL\\Platforms\\PostgreSQL120Platform" {
        eprintln!(
            "testGeneratedColumn: skipped, Generated columns are not supported in Postgres 11 and earlier"
        );
        return;
    }

    let table = Table::editor()
        .set_unquoted_name("ddc6198_generated_always_as", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("idIsOdd", Types::BOOLEAN)
                .set_column_definition(Some("boolean GENERATED ALWAYS AS (id % 2 = 1) STORED"))
                .set_not_null(false)
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let database_table = sm
        .introspect_table(&table.get_object_name().unwrap().to_string())
        .await
        .unwrap();

    assert!(
        sm.create_comparator()
            .await
            .unwrap()
            .compare_tables(&database_table, &table)
            .unwrap()
            .is_empty()
    );
}

/// PHPUnit runs this test before the inherited ones that would leave
/// tables it cannot drop; here the tests before it start with their own
/// `tearDown()`, and the one that makes a quoted schema drops it.
#[tokio::test]
async fn testDropWithAutoincrement() {
    let Some(connection) = connection("testDropWithAutoincrement").await else {
        return;
    };
    drop_table_if_exists(&connection, "test_autoincrement").await;

    let table = Table::editor()
        .set_unquoted_name("test_autoincrement", None)
        .set_columns(vec![
            column("id", Types::INTEGER)
                .set_autoincrement(true)
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    let schema = Schema::editor().add_table(table).create().unwrap();

    let schema_manager = connection.create_schema_manager().await.unwrap();
    schema_manager.create_schema_objects(&schema).await.unwrap();

    let schema = schema_manager.introspect_schema().await.unwrap();
    schema_manager.drop_schema_objects(&schema).await.unwrap();

    assert!(
        !schema_manager
            .tables_exist(&["test_autoincrement"])
            .await
            .unwrap()
    );
}

/// The connection is not reused (`markConnectionNotReusable()`): each
/// test has its own. Rust does not keep PHPUnit's order, so the test drops
/// the quoted schema at the end (see `testDropWithAutoincrement`).
#[tokio::test]
async fn testListTableDetailsWhenCurrentSchemaNameQuoted() {
    let Some(connection) = connection("testListTableDetailsWhenCurrentSchemaNameQuoted").await
    else {
        return;
    };
    exec(&connection, "CREATE SCHEMA \"001_test\"").await;
    exec(&connection, "SET search_path TO \"001_test\"").await;

    introspect_reserved_keyword_table_via_list_table_details(&connection).await;

    exec(&connection, "DROP SCHEMA \"001_test\" CASCADE").await;
}

#[tokio::test]
async fn testListNegativeColumnDefaultValue() {
    let Some(connection) = connection("testListNegativeColumnDefaultValue").await else {
        return;
    };
    let sm = schema_manager(&connection).await;

    let table = Table::editor()
        .set_unquoted_name("test_default_negative", None)
        .set_columns(vec![
            column("col_smallint", Types::SMALLINT)
                .set_default_value(Value::Int(-1))
                .create()
                .unwrap(),
            column("col_integer", Types::INTEGER)
                .set_default_value(Value::Int(-1))
                .create()
                .unwrap(),
            column("col_bigint", Types::BIGINT)
                .set_default_value(Value::Int(-1))
                .create()
                .unwrap(),
            column("col_float", Types::FLOAT)
                .set_default_value(Value::Float(-1.1))
                .create()
                .unwrap(),
            column("col_smallfloat", Types::SMALLFLOAT)
                .set_default_value(Value::Float(-1.1))
                .create()
                .unwrap(),
            column("col_decimal", Types::DECIMAL)
                .set_precision(Some(2))
                .set_scale(1)
                .set_default_value(Value::Float(-1.1))
                .create()
                .unwrap(),
            column("col_string", Types::STRING)
                .set_default_value(Value::string("(-1)"))
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let columns = sm
        .introspect_table_columns_by_unquoted_name("test_default_negative", None)
        .await
        .unwrap();
    let [
        col_small_int,
        col_integer,
        col_big_int,
        col_float,
        col_small_float,
        col_decimal,
        col_string,
    ] = &columns[..]
    else {
        panic!("{columns:?}");
    };

    assert!(phpunit_equals(&Value::Int(-1), col_small_int.get_default()));
    assert!(phpunit_equals(&Value::Int(-1), col_integer.get_default()));
    assert!(phpunit_equals(&Value::Int(-1), col_big_int.get_default()));
    assert!(phpunit_equals(&Value::Float(-1.1), col_float.get_default()));
    assert!(phpunit_equals(
        &Value::Float(-1.1),
        col_small_float.get_default()
    ));
    assert!(phpunit_equals(
        &Value::Float(-1.1),
        col_decimal.get_default()
    ));
    assert!(phpunit_equals(
        &Value::string("(-1)"),
        col_string.get_default()
    ));
}

/// `serialTypes()`.
fn serial_types() -> [&'static str; 2] {
    [Types::INTEGER, Types::BIGINT]
}

#[tokio::test]
async fn testAutoIncrementCreatesSerialDataTypesWithoutADefaultValue() {
    let Some(connection) =
        connection("testAutoIncrementCreatesSerialDataTypesWithoutADefaultValue").await
    else {
        return;
    };
    let sm = schema_manager(&connection).await;

    for type_name in serial_types() {
        let table_name = format!("test_serial_type_{type_name}");

        let table = Table::editor()
            .set_unquoted_name(&table_name, None)
            .set_columns(vec![
                column("id", type_name)
                    .set_autoincrement(true)
                    .set_not_null(false)
                    .create()
                    .unwrap(),
            ])
            .create()
            .unwrap();

        drop_and_create_table(&connection, &table).await;

        let columns = sm
            .introspect_table_columns_by_unquoted_name(&table_name, None)
            .await
            .unwrap();

        assert!(columns[0].get_default().is_null(), "{type_name}");
    }
}

#[tokio::test]
async fn testAutoIncrementCreatesSerialDataTypesWithoutADefaultValueEvenWhenDefaultIsSet() {
    let Some(connection) = connection(
        "testAutoIncrementCreatesSerialDataTypesWithoutADefaultValueEvenWhenDefaultIsSet",
    )
    .await
    else {
        return;
    };
    let sm = schema_manager(&connection).await;

    for type_ in serial_types() {
        let table_name = format!("test_serial_type_with_default_{type_}");

        let table = Table::editor()
            .set_unquoted_name(&table_name, None)
            .set_columns(vec![
                column("id", type_)
                    .set_autoincrement(true)
                    .set_not_null(false)
                    .set_default_value(Value::Int(1))
                    .create()
                    .unwrap(),
            ])
            .create()
            .unwrap();

        drop_and_create_table(&connection, &table).await;

        let columns = sm
            .introspect_table_columns_by_unquoted_name(&table_name, None)
            .await
            .unwrap();

        assert!(columns[0].get_default().is_null(), "{type_}");
    }
}

/// `autoIncrementTypeMigrations()`.
fn auto_increment_type_migrations() -> [(&'static str, &'static str, &'static str, &'static str); 2]
{
    [
        ("int->bigint", "integer", "bigint", "BIGINT"),
        ("bigint->int", "bigint", "integer", "INT"),
    ]
}

#[tokio::test]
async fn testAlterTableAutoIncrementIntToBigInt() {
    let Some(connection) = connection("testAlterTableAutoIncrementIntToBigInt").await else {
        return;
    };
    let sm = schema_manager(&connection).await;

    for (case, from, to, expected) in auto_increment_type_migrations() {
        let table = Table::editor()
            .set_unquoted_name("autoinc_type_modification", None)
            .set_columns(vec![
                column("id", from).set_autoincrement(true).create().unwrap(),
            ])
            .create()
            .unwrap();

        drop_and_create_table(&connection, &table).await;

        let old_table = sm
            .introspect_table_by_unquoted_name("autoinc_type_modification", None)
            .await
            .unwrap();
        assert!(
            old_table.get_column("id").unwrap().get_autoincrement(),
            "{case}"
        );

        let new_table = Table::editor()
            .set_unquoted_name("autoinc_type_modification", None)
            .set_columns(vec![
                column("id", to).set_autoincrement(true).create().unwrap(),
            ])
            .create()
            .unwrap();

        let diff = sm
            .create_comparator()
            .await
            .unwrap()
            .compare_tables(&old_table, &new_table)
            .unwrap();

        assert_eq!(
            vec![format!(
                "ALTER TABLE autoinc_type_modification ALTER id TYPE {expected}"
            )],
            platform(&connection)
                .await
                .get_alter_table_sql(&diff)
                .unwrap(),
            "{case}"
        );

        sm.alter_table(&diff).await.unwrap();
        let table_final = sm
            .introspect_table_by_unquoted_name("autoinc_type_modification", None)
            .await
            .unwrap();
        assert!(
            table_final.get_column("id").unwrap().get_autoincrement(),
            "{case}"
        );
    }
}

#[tokio::test]
async fn testListTableColumnsOidConflictWithNonTableObject() {
    let Some(connection) = connection("testListTableColumnsOidConflictWithNonTableObject").await
    else {
        return;
    };
    let sm = schema_manager(&connection).await;

    if version_compare(&connection.get_server_version().await.unwrap(), "12.0") == Ordering::Less {
        eprintln!(
            "testListTableColumnsOidConflictWithNonTableObject: skipped, Manually setting the Oid is not supported in Postgres 11 and earlier"
        );
        return;
    }

    let table = "test_list_table_columns_oid_conflicts";
    exec(
        &connection,
        &format!("CREATE TABLE IF NOT EXISTS {table}(id INT NOT NULL)"),
    )
    .await;
    let before_columns = sm
        .introspect_table_columns_by_unquoted_name(table, None)
        .await
        .unwrap();
    let before_column = &before_columns[0];
    assert_unqualified_name_equals("id", &before_column.get_object_name().unwrap());

    exec(&connection, "CREATE EXTENSION IF NOT EXISTS pg_prewarm").await;
    let original_table_oid = fetch_one(
        &connection,
        "SELECT oid FROM pg_class WHERE pg_class.relname = ?",
        vec![Value::string(table)],
    )
    .await;

    let get_conflicting_oid_sql = "SELECT objid
FROM pg_depend
JOIN pg_extension as ex on ex.oid = pg_depend.refobjid
WHERE ex.extname = 'pg_prewarm'
ORDER BY objid
LIMIT 1";
    let conflicting_oid = fetch_one(&connection, get_conflicting_oid_sql, vec![]).await;

    let swap = |from: &Value, to: &Value| {
        let connection = &connection;
        let (from, to) = (from.clone(), to.clone());
        async move {
            exec_with(
                connection,
                "UPDATE pg_attribute SET attrelid = ? WHERE attrelid = ?",
                vec![to.clone(), from.clone()],
            )
            .await;
            exec_with(
                connection,
                "UPDATE pg_description SET objoid = ? WHERE objoid = ?",
                vec![to.clone(), from.clone()],
            )
            .await;
            exec_with(
                connection,
                "UPDATE pg_class SET oid = ? WHERE oid = ?",
                vec![to, from],
            )
            .await;
        }
    };

    swap(&original_table_oid, &conflicting_oid).await;

    let after_columns = sm
        .introspect_table_columns_by_unquoted_name(table, None)
        .await
        .unwrap();

    // revert to the database to original state prior to asserting result
    swap(&conflicting_oid, &original_table_oid).await;
    exec(&connection, &format!("DROP TABLE IF EXISTS {table}")).await;
    exec(&connection, "DROP EXTENSION IF EXISTS pg_prewarm").await;

    // Upstream asserts on `$beforeColumn` again; `$afterColumn` is only
    // read (the call must not fail).
    let _ = &after_columns;
    assert_unqualified_name_equals("id", &before_column.get_object_name().unwrap());
}

#[tokio::test]
async fn testPartitionTable() {
    let Some(connection) = connection("testPartitionTable").await else {
        return;
    };
    let sm = schema_manager(&connection).await;

    exec(&connection, "DROP TABLE IF EXISTS partitioned_table").await;
    exec(
        &connection,
        "CREATE TABLE partitioned_table (id INT) PARTITION BY LIST (id);",
    )
    .await;
    exec(
        &connection,
        "CREATE TABLE partition PARTITION OF partitioned_table FOR VALUES IN (1);",
    )
    .await;
    let e = sm
        .introspect_table_by_unquoted_name("partition", None)
        .await
        .err()
        .filter(|e| e.is_instance_of("Doctrine\\DBAL\\Schema\\Exception\\TableDoesNotExist"));

    assert!(e.is_some(), "Partition table should not be introspected");

    let table_from = sm
        .introspect_table_by_unquoted_name("partitioned_table", None)
        .await
        .unwrap();

    let table_to = sm
        .introspect_table_by_unquoted_name("partitioned_table", None)
        .await
        .unwrap();
    let table_to = table_to
        .edit()
        .unwrap()
        .add_column(column("foo", Types::INTEGER).create().unwrap())
        .create()
        .unwrap();

    let platform = platform(&connection).await;
    let diff = sm
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(&table_from, &table_to)
        .unwrap();

    let sql = platform.get_alter_table_sql(&diff).unwrap();
    assert_eq!(
        vec!["ALTER TABLE partitioned_table ADD foo INT NOT NULL"],
        sql
    );

    sm.alter_table(&diff).await.unwrap();

    let table_final = sm
        .introspect_table_by_unquoted_name("partitioned_table", None)
        .await
        .unwrap();
    assert!(table_final.has_column("id"));
    assert!(table_final.has_column("foo"));

    let partitioned_table_count = int(&fetch_one(
        &connection,
        "select count(*) as count from pg_class where relname = 'partitioned_table' and relkind = 'p'",
        vec![],
    )
    .await);
    assert_eq!(1, partitioned_table_count);

    let partitions_count = int(&fetch_one(
        &connection,
        "select count(*) as count
from pg_class parent
inner join pg_inherits on pg_inherits.inhparent = parent.oid
inner join pg_class child on pg_inherits.inhrelid = child.oid 
    and child.relkind = 'r'
    and child.relname = 'partition'
where parent.relname = 'partitioned_table' and parent.relkind = 'p';",
        vec![],
    )
    .await);
    assert_eq!(1, partitions_count);
}
