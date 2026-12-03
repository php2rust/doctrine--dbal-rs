//! Port of tests/Functional/Schema/Db2SchemaManagerTest.php and of the
//! tests it inherits from
//! tests/Functional/Schema/SchemaManagerFunctionalTestCase.php, on a live
//! Db2: the `ibm_db2` cargo feature and `DBAL_TEST_DB2_URL` (without the
//! variable each test passes with a note; the tests run in the `db2-tests`
//! container, see README.md).
//!
//! Names and assertions are PHPUnit's. The inherited tests are the shared
//! port in `tests/schema_manager_functional_support`, called on `Case`.
//! Upstream skips on Db2 the tests of sequences and schemas (the platform
//! supports neither), `testGenerateAnIndexWithPartialColumnLength`, and
//! marks `testQuotedIdentifiers` and `testSwitchPrimaryKeyOrder`
//! incomplete on Db2.
//!
//! Upstream: doctrine/dbal tests/Functional/Schema/Db2SchemaManagerTest.php
//! Upstream: doctrine/dbal tests/Functional/Schema/SchemaManagerFunctionalTestCase.php
#![cfg(feature = "ibm_db2")]

use php2rust_doctrine_dbal::schema::AbstractSchemaManager;
use php2rust_doctrine_dbal::{Configuration, Exception};
use schema_manager_functional_support::SchemaManagerFunctionalTestCase;
use schema_manager_support::schema_manager;
use test_util::TestConnection;

use crate::{db2_support, schema_manager_functional_support, schema_manager_support, test_util};

/// `Db2SchemaManagerTest`.
struct Case;

impl SchemaManagerFunctionalTestCase for Case {
    async fn connection(
        test: &str,
        configuration: Option<Configuration>,
    ) -> Option<TestConnection> {
        db2_support::db2_with(test, configuration).await
    }

    fn get_expected_default_schema_name() -> Option<&'static str> {
        None
    }
}

#[tokio::test]
async fn testIntrospectDatabaseNames() {
    let Some(connection) = Case::connection("testIntrospectDatabaseNames", None).await else {
        return;
    };
    let schema_manager = schema_manager(&connection).await;

    // $this->expectException(Exception::class);
    let error: Exception = schema_manager
        .introspect_database_names()
        .await
        .expect_err("expectException(Exception::class)");
    assert!(error.is_instance_of(r"Doctrine\DBAL\Exception"));
}

/// `getExpectedDefaultSchemaName()` is `null` on Db2.
#[tokio::test]
async fn testDefaultSchemaName() {
    schema_manager_functional_support::testDefaultSchemaName::<Case>().await;
}

// The other tests Db2SchemaManagerTest inherits from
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

#[tokio::test]
async fn testDropAndCreateUniqueConstraint() {
    schema_manager_functional_support::testDropAndCreateUniqueConstraint::<Case>().await;
}

#[tokio::test]
async fn testPrimaryKeyAutoIncrement() {
    schema_manager_functional_support::testPrimaryKeyAutoIncrement::<Case>().await;
}
