//! Port of tests/Functional/Schema/SQLServerSchemaManagerTest.php and of
//! the tests it inherits from
//! tests/Functional/Schema/SchemaManagerFunctionalTestCase.php, on a live
//! SQL Server: the `sqlsrv` cargo feature and `DBAL_TEST_SQLSRV_URL`
//! (without the variable each test passes with a note).
//!
//! Names and assertions are PHPUnit's; a data provider's cases run in one
//! test, in order. Each test starts with the `tearDown()` of the test
//! before it (PHPUnit's order is not kept: Rust runs the tests of a file
//! in any order, one at a time). The inherited tests that also run on
//! `SQLite` or `MySQL` are the shared port in
//! `tests/schema_manager_functional_support`, called on `Case` (with SQL
//! Server's `getExpectedDefaultSchemaName()`); the ones those platforms
//! skip (sequences, schemas, quoted identifiers) are ported here from the
//! PHP, as in `functional_schema_postgresql_schema_manager_inherited_test.rs`.
//! Upstream skips `testQuotedIdentifiers`, `testSwitchPrimaryKeyOrder` and
//! `testGenerateAnIndexWithPartialColumnLength` on SQL Server.
//!
//! Upstream: doctrine/dbal tests/Functional/Schema/SQLServerSchemaManagerTest.php
//! Upstream: doctrine/dbal tests/Functional/Schema/SchemaManagerFunctionalTestCase.php
#![cfg(feature = "sqlsrv")]
#![allow(clippy::similar_names, reason = "the names are upstream's")]
#![allow(clippy::too_many_lines, reason = "upstream's tests")]

use php2rs_compatibility_tools::value::vectors::phpunit_equals;
use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::schema::name::{OptionallyQualifiedName, UnqualifiedName};
use php2rs_doctrine_dbal::schema::{
    AbstractSchemaManager, ForeignKeyConstraint, Index, SchemaDiff, SchemaDiffParts, Sequence,
    Table, UniqueConstraint,
};
use php2rs_doctrine_dbal::types::Types;
use php2rs_doctrine_dbal::{Configuration, Connection, Exception, ParameterTypes};
use schema_manager_functional_support::SchemaManagerFunctionalTestCase;
use schema_manager_support::{
    assert_foreign_key_constraint_list_equals, assert_index_list_equals,
    assert_unique_constraint_list_equals, column, create_test_table, drop_and_create_table, exec,
    foreign_key, platform, primary_key, schema_manager,
};
use test_util::TestConnection;

use crate::{schema_manager_functional_support, schema_manager_support, sqlsrv_support, test_util};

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

/// `SQLServerSchemaManagerTest`.
struct Case;

impl SchemaManagerFunctionalTestCase for Case {
    async fn connection(
        test: &str,
        configuration: Option<Configuration>,
    ) -> Option<TestConnection> {
        sqlsrv_support::sqlsrv_with(test, configuration).await
    }

    fn get_expected_default_schema_name() -> Option<&'static str> {
        Some("dbo")
    }
}

/// The test's connection (`setUp()`), after the previous test's
/// `tearDown()`.
async fn connection(test: &str) -> Option<sqlsrv_support::Live> {
    let live = Case::connection(test, None).await?;
    tear_down(&live).await;
    Some(live)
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
/// `getExpectedDefaultSchemaName()` is `dbo` on SQL Server.
#[tokio::test]
async fn testDefaultSchemaName() {
    schema_manager_functional_support::testDefaultSchemaName::<Case>().await;
}

// The other tests SQLServerSchemaManagerTest inherits from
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

#[tokio::test]
async fn testIntrospectReservedKeywordTableViaListTableDetails() {
    schema_manager_functional_support::testIntrospectReservedKeywordTableViaListTableDetails::<Case>().await;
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

// SQLServerSchemaManagerTest's own tests.

#[tokio::test]
async fn testColumnCollation() {
    let Some(connection) = connection("testColumnCollation").await else {
        return;
    };
    let sm = schema_manager(&connection).await;

    let table = Table::editor()
        .set_unquoted_name("test_collation", None)
        .set_columns(vec![
            column("test", Types::STRING)
                .set_length(Some(32))
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;
    let columns = sm
        .introspect_table_columns_by_unquoted_name("test_collation", None)
        .await
        .unwrap();

    // SQL Server should report a default collation on the column
    assert!(columns[0].get_collation().is_some());

    let table = table
        .edit()
        .unwrap()
        .modify_column_by_unquoted_name("test", |editor| {
            editor.set_collation(Some("Icelandic_CS_AS"))
        })
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;
    let columns = sm
        .introspect_table_columns_by_unquoted_name("test_collation", None)
        .await
        .unwrap();

    assert_eq!(
        Some("Icelandic_CS_AS".to_owned()),
        columns[0].get_collation()
    );
}

#[tokio::test]
async fn testDefaultConstraints() {
    let Some(connection) = connection("testDefaultConstraints").await else {
        return;
    };
    let sm = schema_manager(&connection).await;
    let string = |name: &str, default: Option<&str>| {
        column(name, Types::STRING)
            .set_length(Some(32))
            .set_default_value(default.map_or(Value::Null, Value::string))
            .create()
            .unwrap()
    };

    let old_table = Table::editor()
        .set_unquoted_name("sqlsrv_default_constraints", None)
        .set_columns(vec![
            string("no_default", None),
            column("df_integer", Types::INTEGER)
                .set_default_value(Value::Int(666))
                .create()
                .unwrap(),
            string("df_string_1", Some("foobar")),
            string("df_string_2", Some("Doctrine rocks!!!")),
            string("df_string_3", Some("another default value")),
            string("df_string_4", Some("column to rename")),
            column("df_boolean", Types::BOOLEAN)
                .set_default_value(Value::Bool(true))
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    sm.create_table(&old_table).await.unwrap();
    let columns = sm
        .introspect_table_columns_by_unquoted_name("sqlsrv_default_constraints", None)
        .await
        .unwrap();
    let [
        no_default,
        df_integer,
        df_string1,
        df_string2,
        df_string3,
        df_string4,
        df_boolean,
    ] = columns.as_slice()
    else {
        panic!("{columns:?}");
    };

    assert!(no_default.get_default().is_null());
    assert!(phpunit_equals(&Value::Int(666), df_integer.get_default()));
    assert!(phpunit_equals(
        &Value::string("foobar"),
        df_string1.get_default()
    ));
    assert!(phpunit_equals(
        &Value::string("Doctrine rocks!!!"),
        df_string2.get_default()
    ));
    assert!(phpunit_equals(
        &Value::string("another default value"),
        df_string3.get_default()
    ));
    assert!(phpunit_equals(
        &Value::string("column to rename"),
        df_string4.get_default()
    ));
    assert!(phpunit_equals(&Value::Int(1), df_boolean.get_default()));

    let new_table = old_table
        .edit()
        .unwrap()
        .modify_column_by_unquoted_name("df_integer", |editor| {
            editor.set_default_value(Value::Int(0))
        })
        .modify_column_by_unquoted_name("df_string_2", |editor| {
            editor.set_default_value(Value::Null)
        })
        .modify_column_by_unquoted_name("df_boolean", |editor| {
            editor.set_default_value(Value::Bool(false))
        })
        .drop_column_by_unquoted_name("df_string_1")
        .drop_column_by_unquoted_name("df_string_4")
        .add_column(string("df_string_4_renamed", Some("column to rename")))
        .create()
        .unwrap();

    let diff = sm
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(
            &sm.introspect_table_by_unquoted_name("sqlsrv_default_constraints", None)
                .await
                .unwrap(),
            &new_table,
        )
        .unwrap();

    sm.alter_table(&diff).await.unwrap();
    let columns = sm
        .introspect_table_columns_by_unquoted_name("sqlsrv_default_constraints", None)
        .await
        .unwrap();
    let [
        no_default,
        df_integer,
        df_string2,
        df_string3,
        df_string4_renamed,
        df_boolean,
    ] = columns.as_slice()
    else {
        panic!("{columns:?}");
    };

    assert!(no_default.get_default().is_null());
    assert!(phpunit_equals(&Value::Int(0), df_integer.get_default()));
    assert!(df_string2.get_default().is_null());
    assert!(phpunit_equals(
        &Value::string("another default value"),
        df_string3.get_default()
    ));
    assert!(phpunit_equals(
        &Value::string("column to rename"),
        df_string4_renamed.get_default()
    ));
    assert!(phpunit_equals(&Value::Int(0), df_boolean.get_default()));
}

#[tokio::test]
async fn testPkOrdering() {
    let Some(connection) = connection("testPkOrdering").await else {
        return;
    };
    let sm = schema_manager(&connection).await;

    // SQL Server stores index column information in a system table with two
    // columns that almost always have the same value: index_column_id and key_ordinal.
    // The only situation when the two values doesn't match up is when a clustered index
    // is declared that references columns in a different order from which they are
    // declared in the table. In that case, key_ordinal != index_column_id.
    // key_ordinal holds the index ordering. index_column_id is just a unique identifier
    // for index columns within the given index.
    let table = Table::editor()
        .set_unquoted_name("sqlsrv_pk_ordering", None)
        .set_columns(vec![
            column("colA", Types::INTEGER).create().unwrap(),
            column("colB", Types::INTEGER).create().unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["colB", "colA"]))
        .create()
        .unwrap();

    sm.create_table(&table).await.unwrap();

    let indexes = sm.list_table_indexes("sqlsrv_pk_ordering").await.unwrap();

    assert_eq!(1, indexes.len());
    let first_index = indexes.iter().next().map(|(_, index)| index);
    let first_index = first_index.expect("assertNotNull");

    assert_eq!(
        vec!["colB".to_owned(), "colA".to_owned()],
        first_index.get_columns()
    );
}

#[tokio::test]
async fn testNvarcharMaxIsLengthMinus1() {
    let Some(connection) = connection("testNvarcharMaxIsLengthMinus1").await else {
        return;
    };
    let sm = schema_manager(&connection).await;

    let sql = "CREATE TABLE test_nvarchar_max (
            col_nvarchar_max NVARCHAR(MAX),
            col_nvarchar NVARCHAR(128)
        )";

    exec(&connection, sql).await;

    let table = sm
        .introspect_table_by_unquoted_name("test_nvarchar_max", None)
        .await
        .unwrap();

    assert_eq!(
        Some(-1),
        table.get_column("col_nvarchar_max").unwrap().get_length()
    );
    assert_eq!(
        Some(128),
        table.get_column("col_nvarchar").unwrap().get_length()
    );
}

#[tokio::test]
async fn testClusteredUniqueConstraint() {
    let Some(connection) = connection("testClusteredUniqueConstraint").await else {
        return;
    };
    let sm = schema_manager(&connection).await;

    let unique_constraint = UniqueConstraint::editor()
        .set_unquoted_name("test_clustered_unique_uq")
        .set_unquoted_column_names(&["id"])
        .set_is_clustered(true)
        .create()
        .unwrap();

    let table = Table::editor()
        .set_unquoted_name("test_clustered_unique", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_unique_constraints(vec![unique_constraint.clone()])
        .create()
        .unwrap();
    drop_and_create_table(&connection, &table).await;

    let actual = sm
        .introspect_table_unique_constraints_by_unquoted_name("test_clustered_unique", None)
        .await
        .unwrap();
    assert_unique_constraint_list_equals(&[&unique_constraint], &actual.iter().collect::<Vec<_>>());
}
