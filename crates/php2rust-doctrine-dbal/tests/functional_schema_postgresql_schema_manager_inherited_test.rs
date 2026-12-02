//! Port of the rest of tests/Functional/Schema/PostgreSQLSchemaManagerTest.php
//! and of the tests it inherits from
//! tests/Functional/Schema/SchemaManagerFunctionalTestCase.php, on a live
//! `PostgreSQL` server: the `pdo_pgsql` cargo feature and
//! `DBAL_TEST_PGSQL_URL` (without the variable each test passes with a
//! note). The class's other tests are in
//! `functional_schema_postgresql_schema_manager_test.rs`.
//!
//! Names and assertions are PHPUnit's; a data provider's cases run in one
//! test, in order. Each test starts with the `tearDown()` of the test
//! before it (PHPUnit's order is not kept: Rust runs the tests of a file
//! in any order, one at a time). The inherited tests that also run on
//! `SQLite` or `MySQL` are the shared port in
//! `tests/schema_manager_functional_support`, called on `Case` (with
//! `PostgreSQL`'s `getExpectedDefaultSchemaName()` and binary column
//! assertions); the ones those platforms skip (sequences, schemas, quoted
//! identifiers) are ported here from the PHP.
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
mod schema_manager_functional_support;
mod schema_manager_support;
mod test_util;

use std::cmp::Ordering;
use std::sync::Arc;

use php_value::vectors::phpunit_equals;
use php_value::{PhpArray, PhpString, Value};
use php2rust_doctrine_dbal::driver::abstract_mysql_driver::version_compare;
use php2rust_doctrine_dbal::platforms::AbstractPlatform;
use php2rust_doctrine_dbal::schema::name::{OptionallyQualifiedName, UnqualifiedName};
use php2rust_doctrine_dbal::schema::{
    AbstractSchemaManager, Column, ForeignKeyConstraint, Index, PrimaryKeyConstraint, Schema,
    SchemaDiff, SchemaDiffParts, Sequence, Table,
};
use php2rust_doctrine_dbal::types::{self, Type, TypeArgument, Types};
use php2rust_doctrine_dbal::{Configuration, Connection, Exception, ParameterTypes};
use schema_manager_functional_support::SchemaManagerFunctionalTestCase;
use schema_manager_support::{
    assert_foreign_key_constraint_list_equals, assert_index_list_equals,
    assert_unqualified_name_equals, column, create_test_table, drop_and_create_table,
    drop_table_if_exists, exec, foreign_key, platform, primary_key, schema_manager,
};
use test_util::TestConnection;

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

/// `PostgreSQLSchemaManagerTest`.
struct Case;

impl SchemaManagerFunctionalTestCase for Case {
    async fn connection(
        test: &str,
        configuration: Option<Configuration>,
    ) -> Option<TestConnection> {
        pgsql_support::pgsql_with(test, configuration).await
    }

    /// `PostgreSQL` stores BINARY columns as BLOB.
    fn assert_binary_column_is_valid(table: &Table, column_name: &str, _expected_length: i64) {
        assert_eq!(
            Types::BLOB,
            table.get_column(column_name).unwrap().get_type_name()
        );
    }

    /// `PostgreSQL` stores VARBINARY columns as BLOB.
    fn assert_var_binary_column_is_valid(table: &Table, column_name: &str, _expected_length: i64) {
        assert_eq!(
            Types::BLOB,
            table.get_column(column_name).unwrap().get_type_name()
        );
    }

    fn get_expected_default_schema_name() -> Option<&'static str> {
        Some("public")
    }
}

/// The test's connection (`setUp()`), after the previous test's
/// `tearDown()`.
async fn connection(test: &str) -> Option<pgsql_support::Live> {
    let live = Case::connection(test, None).await?;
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
    schema_manager_functional_support::testDefaultSchemaName::<Case>().await;
}

// The other tests PostgreSQLSchemaManagerTest inherits from
// SchemaManagerFunctionalTestCase.

#[tokio::test]
async fn testListTables() {
    schema_manager_functional_support::testListTables::<Case>().await;
}

#[tokio::test]
async fn testListTablesDoesNotIncludeViews() {
    schema_manager_functional_support::testListTablesDoesNotIncludeViews::<Case>().await;
}

/// The configuration's filter is set before the connection is made (a
/// Rust `Configuration` is the connection's, read-only).
#[tokio::test]
async fn testListTablesWithFilter() {
    schema_manager_functional_support::testListTablesWithFilter::<Case>().await;
}

#[tokio::test]
async fn testRenameTable() {
    schema_manager_functional_support::testRenameTable::<Case>().await;
}

#[tokio::test]
async fn testListTableColumns() {
    schema_manager_functional_support::testListTableColumns::<Case>().await;
}

#[tokio::test]
async fn testListTableColumnsWithFixedStringColumn() {
    schema_manager_functional_support::testListTableColumnsWithFixedStringColumn::<Case>().await;
}

#[tokio::test]
async fn testDiffListTableColumns() {
    schema_manager_functional_support::testDiffListTableColumns::<Case>().await;
}

#[tokio::test]
async fn testListTableIndexes() {
    schema_manager_functional_support::testListTableIndexes::<Case>().await;
}

#[tokio::test]
async fn testDropAndCreateIndex() {
    schema_manager_functional_support::testDropAndCreateIndex::<Case>().await;
}

#[tokio::test]
async fn testSchemaIntrospection() {
    schema_manager_functional_support::testSchemaIntrospection::<Case>().await;
}

/// `SchemaEditor::modifyTableByUnquotedName()` is not ported: the table is
/// edited and put back in place of the old one.
#[tokio::test]
async fn testMigrateSchema() {
    schema_manager_functional_support::testMigrateSchema::<Case>().await;
}

#[tokio::test]
async fn testAlterTableScenario() {
    schema_manager_functional_support::testAlterTableScenario::<Case>().await;
}

#[tokio::test]
async fn testAlterIntrospectedTablePreservesIndexesAndForeignKeys() {
    schema_manager_functional_support::testAlterIntrospectedTablePreservesIndexesAndForeignKeys::<
        Case,
    >()
    .await;
}

#[tokio::test]
async fn testCreateAndListViews() {
    schema_manager_functional_support::testCreateAndListViews::<Case>().await;
}

#[tokio::test]
async fn testUpdateSchemaWithForeignKeyRenaming() {
    schema_manager_functional_support::testUpdateSchemaWithForeignKeyRenaming::<Case>().await;
}

#[tokio::test]
async fn testRenameIndexUsedInForeignKeyConstraint() {
    schema_manager_functional_support::testRenameIndexUsedInForeignKeyConstraint::<Case>().await;
}

#[tokio::test]
async fn testChangeColumnsTypeWithDefaultValue() {
    schema_manager_functional_support::testChangeColumnsTypeWithDefaultValue::<Case>().await;
}

#[tokio::test]
async fn testListTableWithBlob() {
    schema_manager_functional_support::testListTableWithBlob::<Case>().await;
}

#[tokio::test]
async fn testListTableFloatTypeColumns() {
    schema_manager_functional_support::testListTableFloatTypeColumns::<Case>().await;
}

#[tokio::test]
async fn testColumnDefaultLifecycle() {
    schema_manager_functional_support::testColumnDefaultLifecycle::<Case>().await;
}

/// `PostgreSQL` stores BINARY and VARBINARY columns as BLOB (the test's
/// `assertBinaryColumnIsValid()` and `assertVarBinaryColumnIsValid()`
/// overrides).
#[tokio::test]
async fn testListTableWithBinary() {
    schema_manager_functional_support::testListTableWithBinary::<Case>().await;
}

#[tokio::test]
async fn testGetNonExistingTable() {
    schema_manager_functional_support::testGetNonExistingTable::<Case>().await;
}

#[tokio::test]
async fn testDoesNotListIndexesImplicitlyCreatedByForeignKeys() {
    schema_manager_functional_support::testDoesNotListIndexesImplicitlyCreatedByForeignKeys::<Case>().await;
}

#[tokio::test]
async fn testCommentInTable() {
    schema_manager_functional_support::testCommentInTable::<Case>().await;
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
    schema_manager_functional_support::testIntrospectReservedKeywordTableViaListTableDetails::<Case>().await;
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
    schema_manager_functional_support::testIntrospectReservedKeywordTableViaListTables::<Case>()
        .await;
}

#[tokio::test]
async fn testChangeIndexWithForeignKeys() {
    schema_manager_functional_support::testChangeIndexWithForeignKeys::<Case>().await;
}

#[tokio::test]
async fn testSwitchPrimaryKeyOrder() {
    schema_manager_functional_support::testSwitchPrimaryKeyOrder::<Case>().await;
}

#[tokio::test]
async fn testDropColumnWithDefault() {
    schema_manager_functional_support::testDropColumnWithDefault::<Case>().await;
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
    schema_manager_functional_support::testIntrospectDatabaseNames::<Case>().await;
}

#[tokio::test]
async fn testDropAndCreateUniqueConstraint() {
    schema_manager_functional_support::testDropAndCreateUniqueConstraint::<Case>().await;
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
    schema_manager_functional_support::testPrimaryKeyAutoIncrement::<Case>().await;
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
