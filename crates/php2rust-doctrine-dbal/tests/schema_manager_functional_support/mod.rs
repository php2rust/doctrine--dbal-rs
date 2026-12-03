//! Port of the tests of
//! tests/Functional/Schema/SchemaManagerFunctionalTestCase.php, for each
//! schema manager test that extends it. A test class implements
//! [`SchemaManagerFunctionalTestCase`] (its connection and the methods it
//! overrides); each test is a generic function here that a test file
//! calls from a `#[tokio::test]` of the same name. Names and assertions
//! are PHPUnit's; a data provider's cases run in one test, in order. A
//! test that upstream skips on a platform is not called by that
//! platform's file (parity marks it n/a there).
//!
//! `tearDown()` drops the schema and the views the tests create; here it
//! runs before each test (on a server a failed test leaves them behind).
//!
//! Upstream: doctrine/dbal tests/Functional/Schema/SchemaManagerFunctionalTestCase.php
#![allow(
    dead_code,
    non_snake_case,
    async_fn_in_trait,
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers; a panic is a test failure"
)]
#![allow(clippy::similar_names, reason = "the names are upstream's")]

use std::sync::Arc;

use php_value::vectors::phpunit_equals;
use php_value::{PhpArray, Value};
use php2rust_doctrine_dbal::schema::name::UnqualifiedName;
use php2rust_doctrine_dbal::schema::{
    AbstractSchemaManager, ComparatorConfig, ForeignKeyConstraint, Index, IndexType, Schema, Table,
    UniqueConstraint, View,
};
use php2rust_doctrine_dbal::types::Types;
use php2rust_doctrine_dbal::{Configuration, Connection, Exception, ParameterTypes};

use crate::schema_manager_support::{
    assert_foreign_key_constraint_list_equals, assert_index_equals, assert_index_list_equals,
    assert_unqualified_name_equals, column, create_test_table, drop_and_create_table,
    drop_table_if_exists, exec, find_table_by_shortest_name, foreign_key, get_test_composite_table,
    get_test_table, index, lower, platform, primary_key, schema_manager,
};
use crate::test_util::TestConnection;

/// A test class that extends `SchemaManagerFunctionalTestCase`.
pub trait SchemaManagerFunctionalTestCase {
    /// The test's connection, after the class's `setUpBeforeClass()`, or
    /// `None` (the test passes) when its server is not named.
    async fn connection(test: &str, configuration: Option<Configuration>)
    -> Option<TestConnection>;

    /// `createListTableColumns()`.
    fn create_list_table_columns() -> Table {
        create_list_table_columns()
    }

    /// `assertBinaryColumnIsValid()`.
    fn assert_binary_column_is_valid(table: &Table, column_name: &str, expected_length: i64) {
        let column = table.get_column(column_name).unwrap();
        assert_eq!(Types::BINARY, column.get_type_name());
        assert_eq!(Some(expected_length), column.get_length());
        assert!(column.get_fixed());
    }

    /// `assertVarBinaryColumnIsValid()`.
    fn assert_var_binary_column_is_valid(table: &Table, column_name: &str, expected_length: i64) {
        let column = table.get_column(column_name).unwrap();
        assert_eq!(Types::BINARY, column.get_type_name());
        assert_eq!(Some(expected_length), column.get_length());
        assert!(!column.get_fixed());
    }

    /// `getExpectedDefaultSchemaName()`.
    fn get_expected_default_schema_name() -> Option<&'static str>;
}

/// `setUp()`, with the drops of `tearDown()`.
async fn set_up<C: SchemaManagerFunctionalTestCase>(test: &str) -> Option<TestConnection> {
    let connection = C::connection(test, None).await?;
    tear_down(&connection).await;
    Some(connection)
}

/// `tearDown()`: the drops, whose errors it ignores.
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

/// `assertUnqualifiedNameListContainsUnquotedName()` (`contains`) and
/// `assertUnqualifiedNameListNotContainsUnquotedName()`: the names quoted
/// as the platform folds them.
fn assert_unqualified_name_list_contains_unquoted_name(
    name: &str,
    list: &[UnqualifiedName],
    contains: bool,
) {
    let quoted = |name: &UnqualifiedName| {
        crate::schema_manager_support::to_quoted_unqualified_name(name)
            .get_identifier()
            .get_value()
            .to_owned()
    };
    let needle = quoted(&UnqualifiedName::unquoted(name).unwrap());
    let found = list.iter().any(|n| quoted(n) == needle);
    assert_eq!(contains, found, "{name} in {list:?}");
}

pub async fn testListTables<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testListTables").await else {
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

pub async fn testListTablesDoesNotIncludeViews<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testListTablesDoesNotIncludeViews").await else {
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
pub async fn testListTablesWithFilter<C: SchemaManagerFunctionalTestCase>() {
    // tableFilterProvider()
    for (case, prefix, expected_count) in [
        ("One table", "filter_test_1", 1),
        ("Two tables", "filter_test_", 2),
    ] {
        let configuration = Configuration::new();
        let prefix_owned = prefix.to_owned();
        configuration.set_schema_assets_filter(Arc::new(move |name: &str| {
            name.to_lowercase().starts_with(&prefix_owned)
        }));
        let Some(connection) = C::connection("testListTablesWithFilter", Some(configuration)).await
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

pub async fn testRenameTable<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testRenameTable").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    create_test_table(&connection, "old_name").await;
    sm.rename_table("old_name", "new_name").await.unwrap();

    assert!(!sm.tables_exist(&["old_name"]).await.unwrap());
    assert!(sm.tables_exist(&["new_name"]).await.unwrap());
}

/// `createListTableColumns()`.
pub fn create_list_table_columns() -> Table {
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

pub async fn testListTableColumns<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testListTableColumns").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let table = C::create_list_table_columns();

    drop_and_create_table(&connection, &table).await;

    let columns = sm
        .introspect_table_columns_by_unquoted_name("list_table_columns", None)
        .await
        .unwrap();

    assert_eq!(7, columns.len());

    let [id, test, foo_column, bar, baz1, baz2, baz3] = &columns[..] else {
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

    assert_unqualified_name_equals("foo", &foo_column.get_object_name().unwrap());
    assert_eq!(Types::TEXT, foo_column.get_type_name());
    assert!(!foo_column.get_unsigned());
    assert!(!foo_column.get_fixed());
    assert!(foo_column.get_notnull());
    assert!(foo_column.get_default().is_null());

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

pub async fn testListTableColumnsWithFixedStringColumn<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testListTableColumnsWithFixedStringColumn").await else {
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

pub async fn testDiffListTableColumns<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testDiffListTableColumns").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let offline_table = C::create_list_table_columns();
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

pub async fn testListTableIndexes<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testListTableIndexes").await else {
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

pub async fn testDropAndCreateIndex<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testDropAndCreateIndex").await else {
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

pub async fn testSchemaIntrospection<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testSchemaIntrospection").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    create_test_table(&connection, "test_table").await;

    let schema = sm.introspect_schema().await.unwrap();
    assert!(schema.has_table("test_table"));
}

/// `SchemaEditor::modifyTableByUnquotedName()` is not ported: the table is
/// edited and put back in place of the old one.
pub async fn testMigrateSchema<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testMigrateSchema").await else {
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

#[allow(clippy::too_many_lines)]
pub async fn testAlterTableScenario<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testAlterTableScenario").await else {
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

pub async fn testAlterIntrospectedTablePreservesIndexesAndForeignKeys<
    C: SchemaManagerFunctionalTestCase,
>() {
    let Some(connection) =
        set_up::<C>("testAlterIntrospectedTablePreservesIndexesAndForeignKeys").await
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

pub async fn testCreateAndListViews<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testCreateAndListViews").await else {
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

pub async fn testUpdateSchemaWithForeignKeyRenaming<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testUpdateSchemaWithForeignKeyRenaming").await else {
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

pub async fn testRenameIndexUsedInForeignKeyConstraint<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testRenameIndexUsedInForeignKeyConstraint").await else {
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

pub async fn testChangeColumnsTypeWithDefaultValue<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testChangeColumnsTypeWithDefaultValue").await else {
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

pub async fn testListTableWithBlob<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testListTableWithBlob").await else {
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

pub async fn testListTableFloatTypeColumns<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testListTableFloatTypeColumns").await else {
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

pub async fn testColumnDefaultLifecycle<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testColumnDefaultLifecycle").await else {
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

pub async fn testListTableWithBinary<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testListTableWithBinary").await else {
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
    C::assert_binary_column_is_valid(&table, "column_binary", 16);
    C::assert_var_binary_column_is_valid(&table, "column_varbinary", 32);
}

pub async fn testGetNonExistingTable<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testGetNonExistingTable").await else {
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

pub async fn testDoesNotListIndexesImplicitlyCreatedByForeignKeys<
    C: SchemaManagerFunctionalTestCase,
>() {
    let Some(connection) =
        set_up::<C>("testDoesNotListIndexesImplicitlyCreatedByForeignKeys").await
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

pub async fn testCommentInTable<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testCommentInTable").await else {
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

pub async fn testIntrospectReservedKeywordTableViaListTableDetails<
    C: SchemaManagerFunctionalTestCase,
>() {
    let Some(connection) =
        set_up::<C>("testIntrospectReservedKeywordTableViaListTableDetails").await
    else {
        return;
    };
    let sm = schema_manager(&connection).await;
    create_reserved_keyword_tables(&connection).await;

    let user = sm
        .introspect_table_by_quoted_name("user", None)
        .await
        .unwrap();
    assert_eq!(2, user.get_columns().len());
    assert_eq!(2, user.get_indexes().len());
    assert_eq!(1, user.get_foreign_keys().len());
}

pub async fn testIntrospectReservedKeywordTableViaListTables<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testIntrospectReservedKeywordTableViaListTables").await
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

pub async fn testChangeIndexWithForeignKeys<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testChangeIndexWithForeignKeys").await else {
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

pub async fn testSwitchPrimaryKeyOrder<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testSwitchPrimaryKeyOrder").await else {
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

pub async fn testDropColumnWithDefault<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testDropColumnWithDefault").await else {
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

pub async fn testIntrospectDatabaseNames<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testIntrospectDatabaseNames").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    match sm.drop_database("test_create_database").await {
        Ok(()) => {}
        Err(e) if e.is_instance_of(Exception::DATABASE_OBJECT_NOT_FOUND_EXCEPTION) => {}
        Err(e) => panic!("{e}"),
    }

    assert_unqualified_name_list_contains_unquoted_name(
        "test_create_database",
        &sm.introspect_database_names().await.unwrap(),
        false,
    );

    sm.create_database("test_create_database").await.unwrap();

    assert_unqualified_name_list_contains_unquoted_name(
        "test_create_database",
        &sm.introspect_database_names().await.unwrap(),
        true,
    );
}

pub async fn testDropAndCreateUniqueConstraint<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testDropAndCreateUniqueConstraint").await else {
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
    let table_sql = table.get_object_name().unwrap().to_sql(platform);

    sm.create_unique_constraint(&unique_constraint, &table_sql)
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

    assert_eq!("uniq_id", index.get_name().to_lowercase());
    assert!(index.is_unique());

    sm.drop_unique_constraint(&constraint_name.to_sql(platform), &table_sql)
        .await
        .unwrap();

    let indexes = sm
        .introspect_table_indexes_by_unquoted_name("test_unique_constraint", None)
        .await
        .unwrap();
    assert_eq!(indexes.len(), 0);
}

pub async fn testPrimaryKeyAutoIncrement<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testPrimaryKeyAutoIncrement").await else {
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
        let mut data = PhpArray::new();
        data.insert("text", Value::string(text));
        data
    };
    let id = async |text: &str| {
        connection
            .fetch_one(
                &format!("SELECT id FROM test_pk_auto_increment WHERE text = '{text}'"),
                &PhpArray::new(),
                &ParameterTypes::new(),
            )
            .await
            .unwrap()
            .unwrap()
    };
    // `(int) $value`: an integer, or the digits of a string.
    let int = |value: Value| match value {
        Value::Int(i) => i,
        other => other
            .to_php_string()
            .unwrap()
            .to_string_lossy()
            .parse()
            .unwrap(),
    };

    connection
        .insert(
            "test_pk_auto_increment",
            &insert("1"),
            &ParameterTypes::new(),
        )
        .await
        .unwrap();

    let last_used_id_before_delete = int(id("1").await);

    exec(&connection, "DELETE FROM test_pk_auto_increment").await;

    connection
        .insert(
            "test_pk_auto_increment",
            &insert("2"),
            &ParameterTypes::new(),
        )
        .await
        .unwrap();

    let last_used_id_after_delete = int(id("2").await);

    assert!(last_used_id_after_delete > last_used_id_before_delete);
}

pub async fn testGenerateAnIndexWithPartialColumnLength<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testGenerateAnIndexWithPartialColumnLength").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let table = Table::editor()
        .set_unquoted_name("test_partial_column_index", None)
        .set_columns(vec![
            column("long_column", Types::STRING)
                .set_length(Some(40))
                .create()
                .unwrap(),
            column("standard_column", Types::INTEGER).create().unwrap(),
        ])
        .set_indexes(vec![
            Index::editor()
                .set_unquoted_name("partial_long_column_idx")
                .add_unquoted_column_name("long_column", Some(4))
                .create()
                .unwrap(),
            Index::editor()
                .set_unquoted_name("standard_and_partial_idx")
                .add_unquoted_column_name("standard_column", None)
                .add_unquoted_column_name("long_column", Some(2))
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    let expected: Vec<Index> = table.get_indexes().values().cloned().collect();

    drop_and_create_table(&connection, &table).await;

    let online_table = sm
        .introspect_table_by_unquoted_name("test_partial_column_index", None)
        .await
        .unwrap();
    assert_index_list_equals(
        &expected,
        &online_table
            .get_indexes()
            .values()
            .cloned()
            .collect::<Vec<_>>(),
    );
}

pub async fn testDefaultSchemaName<C: SchemaManagerFunctionalTestCase>() {
    let Some(connection) = set_up::<C>("testDefaultSchemaName").await else {
        return;
    };
    let sm = schema_manager(&connection).await;

    assert_eq!(
        C::get_expected_default_schema_name(),
        sm.create_schema_config().await.unwrap().get_name()
    );
}
