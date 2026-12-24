//! Port of tests/Functional/PortabilityTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the functional tests'
//! connection (`tests/test_util`: `pdo_sqlite` in memory, or a server),
//! with the portability middleware in the configuration. Names and
//! assertions are PHPUnit's; a data provider's rows run in one test.
//!
//! Upstream: doctrine/dbal tests/Functional/PortabilityTest.php

use std::sync::Arc;

use php2rs_compatibility_tools::value::vectors::phpunit_equals;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::portability::{Connection, Middleware};
use php2rs_doctrine_dbal::schema::Table;
use php2rs_doctrine_dbal::types::Types;
use php2rs_doctrine_dbal::{ColumnCase, ParameterTypes};
use schema_manager_support::{column, drop_and_create_table, primary_key};
use test_util::TestConnection;

use crate::{schema_manager_support, test_util};

/// `connectWithPortability($mode, $case)`: the functional tests'
/// connection, with the middleware added to its configuration.
async fn connect_with_portability(mode: i64, case: Option<ColumnCase>) -> TestConnection {
    let mut configuration = test_util::connection().await.get_configuration().clone();
    let mut middlewares = configuration.get_middlewares().to_vec();
    middlewares.push(Arc::new(Middleware::new(mode, case)));
    configuration.set_middlewares(middlewares);
    test_util::connection_with(Some(configuration)).await
}

/// `createTable()`.
async fn create_table(connection: &TestConnection) {
    let table = Table::editor()
        .set_unquoted_name("portability_table", None)
        .set_columns(vec![
            column("Test_Int", Types::INTEGER).create().unwrap(),
            column("Test_String", Types::STRING)
                .set_fixed(true)
                .set_length(Some(8))
                .create()
                .unwrap(),
            column("Test_Null", Types::STRING)
                .set_length(Some(1))
                .set_not_null(false)
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["Test_Int"]))
        .create()
        .unwrap();
    drop_and_create_table(connection, &table).await;

    for (int, string, null) in [
        (1, Value::string("foo"), Value::string("")),
        (2, Value::string("foo  "), Value::Null),
    ] {
        let mut data = PhpArray::new();
        data.insert("Test_Int", Value::Int(int));
        data.insert("Test_String", string);
        data.insert("Test_Null", null);
        connection
            .insert("portability_table", &data, &ParameterTypes::new())
            .await
            .unwrap();
    }
}

/// `assertFetchResultRows($rows)`.
fn assert_fetch_result_rows(rows: &[PhpArray]) {
    assert_eq!(2, rows.len());
    for row in rows {
        assert_fetch_result_row(row);
    }
}

/// `assertFetchResultRow($row)`.
fn assert_fetch_result_row(row: &PhpArray) {
    let test_int = row
        .get(&Key::from("test_int"))
        .cloned()
        .unwrap_or(Value::Null);
    assert!(
        phpunit_equals(&Value::Int(1), &test_int) || phpunit_equals(&Value::Int(2), &test_int),
        "{test_int:?}"
    );
    let test_string = row.get(&Key::from("test_string"));
    assert!(test_string.is_some(), "Case should be lowered.");
    let length = test_string
        .and_then(Value::to_php_string)
        .map_or(0, |s| s.as_bytes().len());
    assert_eq!(3, length);
    assert!(matches!(
        row.get(&Key::from("test_null")),
        Some(Value::Null)
    ));
    assert!(
        row.get(&Key::Int(0)).is_none(),
        "The row should not contain numerical keys."
    );
}

#[tokio::test]
async fn testFullFetchMode() {
    let connection =
        connect_with_portability(Connection::PORTABILITY_ALL, Some(ColumnCase::Lower)).await;
    create_table(&connection).await;

    let rows = connection
        .fetch_all_associative(
            "SELECT * FROM portability_table",
            &PhpArray::new(),
            &ParameterTypes::new(),
        )
        .await
        .unwrap();
    assert_fetch_result_rows(&rows);

    let mut result = connection
        .execute_query(
            "SELECT * FROM portability_table",
            &PhpArray::new(),
            &ParameterTypes::new(),
        )
        .await
        .unwrap();
    while let Some(row) = result.fetch_associative().unwrap() {
        assert_fetch_result_row(&row);
    }

    let mut result = connection
        .prepare("SELECT * FROM portability_table")
        .await
        .unwrap()
        .execute_query()
        .await
        .unwrap();
    while let Some(row) = result.fetch_associative().unwrap() {
        assert_fetch_result_row(&row);
    }
}

/// `caseProvider()`.
fn case_provider() -> [(&'static str, ColumnCase, [&'static str; 3]); 2] {
    [
        (
            "lower",
            ColumnCase::Lower,
            ["test_int", "test_string", "test_null"],
        ),
        (
            "upper",
            ColumnCase::Upper,
            ["TEST_INT", "TEST_STRING", "TEST_NULL"],
        ),
    ]
}

#[tokio::test]
async fn testCaseConversion() {
    for (name, case, expected) in case_provider() {
        let connection =
            connect_with_portability(Connection::PORTABILITY_FIX_CASE, Some(case)).await;
        create_table(&connection).await;

        let row = connection
            .fetch_associative(
                "SELECT * FROM portability_table",
                &PhpArray::new(),
                &ParameterTypes::new(),
            )
            .await
            .unwrap()
            .expect("assertNotFalse");
        let keys: Vec<Key> = row.keys().cloned().collect();
        assert_eq!(expected.map(Key::from).to_vec(), keys, "{name}");
    }
}

#[tokio::test]
async fn testCaseConversionColumnName() {
    for (name, case, expected) in case_provider() {
        let connection =
            connect_with_portability(Connection::PORTABILITY_FIX_CASE, Some(case)).await;
        create_table(&connection).await;

        let result = connection
            .execute_query(
                "SELECT * FROM portability_table",
                &PhpArray::new(),
                &ParameterTypes::new(),
            )
            .await
            .unwrap();
        let actual: Vec<String> = (0..)
            .zip(expected)
            .map(|(index, _)| {
                result
                    .get_column_name(index)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(expected.to_vec(), actual, "{name}");
    }
}

#[tokio::test]
async fn testFetchColumn() {
    // fetchColumnProvider()
    for (name, column, expected) in [
        ("int", "Test_Int", [Value::Int(1), Value::Int(2)]),
        (
            "string",
            "Test_String",
            [Value::string("foo"), Value::string("foo")],
        ),
    ] {
        let connection = connect_with_portability(Connection::PORTABILITY_RTRIM, None).await;
        create_table(&connection).await;

        let actual = connection
            .execute_query(
                &format!("SELECT {column} FROM portability_table"),
                &PhpArray::new(),
                &ParameterTypes::new(),
            )
            .await
            .unwrap()
            .fetch_first_column()
            .unwrap();
        assert!(
            phpunit_equals(
                &Value::Array(PhpArray::list(expected)),
                &Value::Array(PhpArray::list(actual.clone()))
            ),
            "{name}: {actual:?}"
        );
    }
}

#[tokio::test]
async fn testFetchAllNullColumn() {
    let connection = connect_with_portability(Connection::PORTABILITY_EMPTY_TO_NULL, None).await;
    create_table(&connection).await;

    let column = connection
        .fetch_first_column(
            "SELECT Test_Null FROM portability_table",
            &PhpArray::new(),
            &ParameterTypes::new(),
        )
        .await
        .unwrap();
    assert!(
        matches!(column.as_slice(), [Value::Null, Value::Null]),
        "{column:?}"
    );
}

#[tokio::test]
async fn testGetDatabaseName() {
    let connection = connect_with_portability(
        Connection::PORTABILITY_EMPTY_TO_NULL,
        Some(ColumnCase::Lower),
    )
    .await;
    assert!(
        connection
            .get_database()
            .await
            .unwrap()
            .is_some_and(|database| !database.is_null())
    );
}
