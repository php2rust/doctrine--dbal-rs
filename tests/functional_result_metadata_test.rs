//! Port of tests/Functional/ResultMetadataTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server)
//! under the oracle's PHP 8.4.27. Names and assertions are PHPUnit's.
//! `testColumnCountAfterFree`, which upstream skips on `pdo_sqlite`, runs
//! on the sqlite3 driver, and on the pgsql driver when
//! `DBAL_TEST_PGSQL_URL` names it.
//!
//! Upstream: doctrine/dbal tests/Functional/ResultMetadataTest.php

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::schema::Table;
use php2rs_doctrine_dbal::types::Types;
use php2rs_doctrine_dbal::{Connection, DriverManager, Exception, ParameterTypes, Result};
use schema_manager_support::{column, drop_and_create_table, platform, primary_key};
use test_util::TestConnection;

use crate::{pgsql_support, schema_manager_support, test_util};

async fn set_up() -> TestConnection {
    let connection = test_util::connection().await;
    set_up_on(&connection).await;
    connection
}

/// `setUp()` on the connection.
async fn set_up_on(connection: &Connection) {
    let table = Table::editor()
        .set_unquoted_name("result_metadata_table", None)
        .set_columns(vec![column("test_int", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["test_int"]))
        .create()
        .unwrap();

    drop_and_create_table(connection, &table).await;

    let mut data = PhpArray::new();
    data.insert("test_int", Value::Int(1));
    connection
        .insert("result_metadata_table", &data, &ParameterTypes::new())
        .await
        .unwrap();
}

async fn execute_query<'c>(connection: &'c Connection, sql: &str) -> Result<'c> {
    connection
        .execute_query(sql, &PhpArray::new(), &ParameterTypes::new())
        .await
        .unwrap()
}

/// `strtolower($result->getColumnName($index))`.
fn column_name(result: &Result<'_>, index: i64) -> String {
    result
        .get_column_name(index)
        .unwrap()
        .to_string_lossy()
        .to_lowercase()
}

fn expect_invalid_column_index(result: std::result::Result<php_value::PhpString, Exception>) {
    let e = result.unwrap_err();
    assert!(e.is_instance_of(Exception::INVALID_COLUMN_INDEX), "{e}");
}

#[tokio::test]
async fn testColumnNameWithResults() {
    let connection = set_up().await;
    let sql = "SELECT test_int, test_int AS alternate_name FROM result_metadata_table";

    let result = execute_query(&connection, sql).await;

    assert_eq!(2, result.column_count().unwrap());

    // Depending on the platform, field names might have different case than in the SQL
    // query (for instance, Oracle turns unquoted identifiers into upper case).
    assert_eq!("test_int", column_name(&result, 0));
    assert_eq!("alternate_name", column_name(&result, 1));
}

/// `#[TestWith([2])]`, `#[TestWith([-1])]`.
#[tokio::test]
async fn testColumnNameWithInvalidIndex() {
    for index in [2, -1] {
        let connection = set_up().await;
        let sql = "SELECT test_int, test_int AS alternate_name FROM result_metadata_table";

        let mut result = execute_query(&connection, sql).await;

        // Consume the result set to avoid issues with unprocessed buffer between tests
        result.fetch_all_associative().unwrap();

        expect_invalid_column_index(result.get_column_name(index));
    }
}

/// `pdo_sqlite` on PHP 8.4.27 (8.4.5 on reports the failure).
#[tokio::test]
async fn testColumnNameAfterFree() {
    // Whether a freed result reports an invalid column index is
    // driver-specific.
    if !test_util::is_driver_one_of(&["sqlite3", "pdo_sqlite", "pgsql", "pdo_mysql"]) {
        test_util::mark_test_skipped(
            "testColumnNameAfterFree",
            "This driver does not report an invalid column index for a freed result.",
        );
        return;
    }
    let connection = set_up().await;
    let mut result = execute_query(
        &connection,
        &platform(&connection).await.get_dummy_select_sql("1"),
    )
    .await;
    result.free();

    expect_invalid_column_index(result.get_column_name(0));
}

#[tokio::test]
async fn testColumnNameWithoutResults() {
    let connection = set_up().await;
    let sql = "SELECT test_int, test_int AS alternate_name FROM result_metadata_table WHERE 1 = 0";

    let result = execute_query(&connection, sql).await;

    assert_eq!(2, result.column_count().unwrap());

    assert_eq!("test_int", column_name(&result, 0));
    assert_eq!("alternate_name", column_name(&result, 1));
}

/// `getFreedResult()` and the assertion.
async fn assert_no_columns_after_free(connection: &Connection) {
    set_up_on(connection).await;
    let sql = platform(connection).await.get_dummy_select_sql("1");
    let mut result = execute_query(connection, &sql).await;
    result.free();

    assert_eq!(0, result.column_count().unwrap());
}

/// Whether a freed result reports zero columns is driver-specific: the
/// sqlite3 and pgsql drivers do.
#[tokio::test]
async fn testColumnCountAfterFree() {
    let test = "testColumnCountAfterFree";
    let mut params = PhpArray::new();
    params.insert("driver", Value::string("sqlite3"));
    params.insert("memory", Value::Bool(true));
    let connection = DriverManager::get_connection(params, None).unwrap();
    assert_no_columns_after_free(&connection).await;

    if let Some(params) = pgsql_support::params(test)
        && pgsql_support::is_pgsql_driver(test, &params)
    {
        let connection = test_util::connect(params, None).await;
        assert_no_columns_after_free(&connection).await;
    }
}
