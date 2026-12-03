//! Port of tests/Functional/Schema/OracleSchemaManagerTest.php and of the
//! tests it inherits from
//! tests/Functional/Schema/SchemaManagerFunctionalTestCase.php, on a live
//! Oracle Database: the `pdo_oci` cargo feature and `DBAL_TEST_OCI_URL`
//! (without the variable each test passes with a note).
//!
//! Names and assertions are PHPUnit's. Each test starts with the
//! `tearDown()` of the test before it (PHPUnit's order is not kept: Rust
//! runs the tests of a file in any order, one at a time). The inherited
//! tests that also run on `SQLite` or `MySQL` are the shared port in
//! `tests/schema_manager_functional_support`, called on `Case` (with
//! Oracle's `assertVarBinaryColumnIsValid()` and
//! `getExpectedDefaultSchemaName()`); the ones those platforms skip
//! (sequences, quoted identifiers) are ported here from the PHP, as in
//! `functional_schema_sqlserver_schema_manager_test.rs`. Upstream skips the
//! schema tests (Oracle has no schemas), `testSwitchPrimaryKeyOrder`,
//! `testGenerateAnIndexWithPartialColumnLength` and
//! `testCreateAndListSequences` on Oracle.
//!
//! Upstream: doctrine/dbal tests/Functional/Schema/OracleSchemaManagerTest.php
//! Upstream: doctrine/dbal tests/Functional/Schema/SchemaManagerFunctionalTestCase.php
#![cfg(feature = "pdo_oci")]
#![allow(clippy::similar_names, reason = "the names are upstream's")]
#![allow(clippy::too_many_lines, reason = "upstream's tests")]

use php_value::PhpArray;
use php2rust_doctrine_dbal::schema::{
    AbstractSchemaManager, Column, ForeignKeyConstraint, Index, IndexType, PrimaryKeyConstraint,
    Sequence, Table,
};
use php2rust_doctrine_dbal::types::Types;
use php2rust_doctrine_dbal::{Configuration, Connection, Exception, ParameterTypes};
use schema_manager_functional_support::SchemaManagerFunctionalTestCase;
use schema_manager_support::{
    drop_and_create_table, drop_table_if_exists, lower, platform, schema_manager,
};
use test_util::TestConnection;

use crate::{oci_support, schema_manager_functional_support, schema_manager_support, test_util};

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

/// `OracleSchemaManagerTest`.
struct Case;

impl SchemaManagerFunctionalTestCase for Case {
    async fn connection(
        test: &str,
        configuration: Option<Configuration>,
    ) -> Option<TestConnection> {
        oci_support::oci_with(test, configuration).await
    }

    /// Oracle currently stores VARBINARY columns as RAW (fixed-size)
    fn assert_var_binary_column_is_valid(table: &Table, column_name: &str, expected_length: i64) {
        let column = table.get_column(column_name).unwrap();
        assert_eq!(Types::BINARY, column.get_type_name());
        assert_eq!(Some(expected_length), column.get_length());
    }

    fn get_expected_default_schema_name() -> Option<&'static str> {
        None
    }
}

/// The test's connection (`setUp()`), after the previous test's
/// `tearDown()`.
async fn connection(test: &str) -> Option<TestConnection> {
    let live = Case::connection(test, None).await?;
    tear_down(&live).await;
    Some(live)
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

/// `getExpectedDefaultSchemaName()` is `null` on Oracle.
#[tokio::test]
async fn testDefaultSchemaName() {
    schema_manager_functional_support::testDefaultSchemaName::<Case>().await;
}

// The other tests OracleSchemaManagerTest inherits from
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
async fn testIntrospectDatabaseNames() {
    schema_manager_functional_support::testIntrospectDatabaseNames::<Case>().await;
}

#[tokio::test]
async fn testDropAndCreateUniqueConstraint() {
    schema_manager_functional_support::testDropAndCreateUniqueConstraint::<Case>().await;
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

// OracleSchemaManagerTest's own tests.

#[tokio::test]
async fn testAlterTableColumnNotNull() {
    let Some(connection) = connection("testAlterTableColumnNotNull").await else {
        return;
    };
    let sm = schema_manager(&connection).await;

    let table = Table::editor()
        .set_unquoted_name("list_table_column_notnull", None)
        .set_columns(vec![
            Column::editor()
                .set_unquoted_name("id")
                .set_type_name(Types::INTEGER)
                .create()
                .unwrap(),
            Column::editor()
                .set_unquoted_name("foo")
                .set_type_name(Types::INTEGER)
                .create()
                .unwrap(),
            Column::editor()
                .set_unquoted_name("bar")
                .set_type_name(Types::STRING)
                .set_length(Some(32))
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(Some(
            PrimaryKeyConstraint::editor()
                .set_unquoted_column_names(&["id"])
                .create()
                .unwrap(),
        ))
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let columns = sm
        .introspect_table_columns_by_unquoted_name("list_table_column_notnull", None)
        .await
        .unwrap();
    let [id, foo, bar] = &columns[..] else {
        panic!("three columns: {columns:?}");
    };

    assert!(id.get_notnull());
    assert!(foo.get_notnull());
    assert!(bar.get_notnull());

    let diff_table = table
        .edit()
        .unwrap()
        .modify_column_by_unquoted_name("foo", |editor| editor.set_not_null(false))
        .modify_column_by_unquoted_name("bar", |editor| editor.set_length(Some(1024)))
        .create()
        .unwrap();

    let diff = sm
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(&table, &diff_table)
        .unwrap();

    sm.alter_table(&diff).await.unwrap();

    let columns = sm
        .introspect_table_columns_by_unquoted_name("list_table_column_notnull", None)
        .await
        .unwrap();
    let [id, foo, bar] = &columns[..] else {
        panic!("three columns: {columns:?}");
    };

    assert!(id.get_notnull());
    assert!(!foo.get_notnull());
    assert!(bar.get_notnull());
}

#[tokio::test]
async fn testListTableColumnsSameTableNamesInDifferentSchemas() {
    let Some(connection) = connection("testListTableColumnsSameTableNamesInDifferentSchemas").await
    else {
        return;
    };
    let sm = schema_manager(&connection).await;

    let table = Case::create_list_table_columns();
    drop_and_create_table(&connection, &table).await;

    let other_table = Table::editor()
        .set_name(table.get_object_name().unwrap())
        .set_columns(vec![
            Column::editor()
                .set_unquoted_name("id")
                .set_type_name(Types::STRING)
                .set_length(Some(32))
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    let privileged = test_util::get_privileged_connection_for(connection.get_params());
    {
        let schema_manager = privileged.create_schema_manager().await.unwrap();

        match schema_manager
            .drop_table(
                &other_table
                    .get_object_name()
                    .unwrap()
                    .to_sql(privileged.get_database_platform().await.unwrap()),
            )
            .await
        {
            Ok(()) => {}
            Err(e) if e.is_instance_of(Exception::DATABASE_OBJECT_NOT_FOUND_EXCEPTION) => {}
            Err(e) => panic!("{e}"),
        }

        schema_manager.create_table(&other_table).await.unwrap();
    }
    privileged.close();

    let columns = sm
        .introspect_table_columns(&table.get_object_name().unwrap())
        .await
        .unwrap();

    assert_eq!(7, columns.len());
}

#[tokio::test]
async fn testListTableIndexesPrimaryKeyConstraintNameDiffersFromIndexName() {
    let Some(connection) =
        connection("testListTableIndexesPrimaryKeyConstraintNameDiffersFromIndexName").await
    else {
        return;
    };
    let sm = schema_manager(&connection).await;

    let table = Table::editor()
        .set_unquoted_name("list_table_indexes_pk_id_test", None)
        .set_columns(vec![
            Column::editor()
                .set_unquoted_name("id")
                .set_type_name(Types::INTEGER)
                .create()
                .unwrap(),
        ])
        .set_indexes(vec![
            Index::editor()
                .set_unquoted_name("id_unique_index")
                .set_type(IndexType::Unique)
                .set_unquoted_column_names(&["id"])
                .create()
                .unwrap(),
        ])
        .set_configuration(
            sm.create_schema_config()
                .await
                .unwrap()
                .to_table_configuration(),
        )
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    sm.create_index(
        &Index::new(
            Some("id_pk_id_index"),
            ["id"],
            true,
            true,
            Vec::<String>::new(),
            PhpArray::new(),
        )
        .unwrap(),
        "list_table_indexes_pk_id_test",
    )
    .await
    .unwrap();

    let table_indexes = sm
        .list_table_indexes("list_table_indexes_pk_id_test")
        .await
        .unwrap();

    let primary = table_indexes
        .get("primary")
        .expect("listTableIndexes() has to return a \"primary\" array key.");
    assert_eq!(vec!["id"], lower(primary.get_columns()));
    assert!(primary.is_unique());
    assert!(primary.is_primary());
}

#[tokio::test]
async fn testListTableDateTypeColumns() {
    let Some(connection) = connection("testListTableDateTypeColumns").await else {
        return;
    };
    let sm = schema_manager(&connection).await;

    let table = Table::editor()
        .set_unquoted_name("tbl_date", None)
        .set_columns(vec![
            Column::editor()
                .set_unquoted_name("col_date")
                .set_type_name(Types::DATE_MUTABLE)
                .create()
                .unwrap(),
            Column::editor()
                .set_unquoted_name("col_datetime")
                .set_type_name(Types::DATETIME_MUTABLE)
                .create()
                .unwrap(),
            Column::editor()
                .set_unquoted_name("col_datetimetz")
                .set_type_name(Types::DATETIMETZ_MUTABLE)
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let columns = sm
        .introspect_table_columns_by_unquoted_name("tbl_date", None)
        .await
        .unwrap();
    let [col_date, col_date_time, col_date_time_tz] = &columns[..] else {
        panic!("three columns: {columns:?}");
    };

    assert_eq!(Types::DATE_MUTABLE, col_date.get_type_name());
    assert_eq!(Types::DATETIME_MUTABLE, col_date_time.get_type_name());
    assert_eq!(Types::DATETIMETZ_MUTABLE, col_date_time_tz.get_type_name());
}

/// Upstream skips it: "Skipped for uppercase letters are contained in
/// sequences' names. Fix the schema manager in 3.0."
#[tokio::test]
async fn testCreateAndListSequences() {
    test_util::mark_test_skipped(
        "testCreateAndListSequences",
        "Skipped for uppercase letters are contained in sequences' names. Fix the schema manager in 3.0.",
    );
}

#[tokio::test]
async fn testQuotedTableNameRemainsQuotedInSchema() {
    let Some(connection) = connection("testQuotedTableNameRemainsQuotedInSchema").await else {
        return;
    };

    let table = Table::editor()
        .set_quoted_name("tester", None)
        .set_columns(vec![
            Column::editor()
                .set_quoted_name("id")
                .set_type_name(Types::INTEGER)
                .create()
                .unwrap(),
            Column::editor()
                .set_quoted_name("name")
                .set_type_name(Types::STRING)
                .set_length(Some(32))
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let schema_manager = connection.create_schema_manager().await.unwrap();

    let old_schema = schema_manager.introspect_schema().await.unwrap();
    let mut new_schema = old_schema.clone();

    new_schema
        .get_table_mut("\"tester\"")
        .unwrap()
        .drop_column("\"name\"");
    let diff = schema_manager
        .create_comparator()
        .await
        .unwrap()
        .compare_schemas(&old_schema, &new_schema)
        .unwrap();

    schema_manager.alter_schema(&diff).await.unwrap();

    let columns = schema_manager
        .introspect_table_columns_by_quoted_name("tester", None)
        .await
        .unwrap();
    assert_eq!(1, columns.len());
}
