//! Port of tests/Functional/Driver/PgSQL/ResultTest.php, on a live
//! `PostgreSQL` server with the pgsql driver (the `pgsql` cargo feature
//! and a `pgsql://` URL in `DBAL_TEST_PGSQL_URL`; otherwise each test
//! passes with a note, as upstream skips it). The cases of
//! `typedValueProvider()` run in one test, each with its own table.
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/PgSQL/ResultTest.php
#![cfg(feature = "pgsql")]

use php2rs_compatibility_tools::value::{PhpArray, PhpString, Value};
use php2rs_doctrine_dbal::Connection;
use php2rs_doctrine_dbal::types::Types;

use crate::connection_support::{array, i, list, named_types, no_types, none, s};
use crate::pgsql_support::{self, Live};

/// `setUp()`: the connection, when the tests run on the pgsql driver.
async fn set_up(test: &str) -> Option<Live> {
    let live = pgsql_support::pgsql(test).await?;
    if !pgsql_support::is_pgsql_driver(test, live.get_params()) {
        return None;
    }
    tear_down(&live).await;
    Some(live)
}

/// `tearDown()`.
async fn tear_down(connection: &Connection) {
    for table in ["types_test", "types_test2"] {
        connection
            .execute_statement(
                &format!("DROP TABLE IF EXISTS {table}"),
                &none(),
                &no_types(),
            )
            .await
            .unwrap();
    }
}

/// `typedValueProvider()`.
fn typed_value_provider() -> Vec<(&'static str, &'static str, Value, &'static str)> {
    vec![
        ("integer", "INTEGER", i(4711), Types::INTEGER),
        ("negative integer", "INTEGER", i(-4711), Types::INTEGER),
        ("bigint", "BIGINT", i(4711), Types::BIGINT),
        ("smallint", "SMALLINT", i(4711), Types::SMALLINT),
        (
            "string",
            "CHARACTER VARYING (100)",
            s("some value"),
            Types::STRING,
        ),
        (
            "numeric string",
            "CHARACTER VARYING (100)",
            s("4711"),
            Types::STRING,
        ),
        ("text", "TEXT", s("some value"), Types::STRING),
        ("boolean true", "BOOLEAN", Value::Bool(true), Types::BOOLEAN),
        (
            "boolean false",
            "BOOLEAN",
            Value::Bool(false),
            Types::BOOLEAN,
        ),
        (
            "float",
            "DOUBLE PRECISION",
            Value::Float(47.11),
            Types::FLOAT,
        ),
        ("real", "REAL", Value::Float(47.11), Types::SMALLFLOAT),
        (
            "negative float with exponent",
            "DOUBLE PRECISION",
            Value::Float(-8.15e10),
            Types::FLOAT,
        ),
        (
            "negative real with exponent",
            "REAL",
            Value::Float(-8.15e5),
            Types::SMALLFLOAT,
        ),
        (
            "double",
            "DOUBLE PRECISION",
            Value::Float(47.11),
            Types::FLOAT,
        ),
        ("decimal", "NUMERIC (6, 2)", s("47.11"), Types::DECIMAL),
        (
            "binary",
            "BYTEA",
            Value::String(PhpString::from(vec![0x8b])),
            Types::BINARY,
        ),
    ]
}

/// `prepareTypesTestTable()`: the id of the row.
async fn prepare_types_test_table(
    connection: &Connection,
    postgres_type: &str,
    expected_value: &Value,
    dbal_type: &str,
) -> Value {
    let sql = format!(
        "CREATE TABLE types_test (\n    id BIGSERIAL PRIMARY KEY,\n    my_value {postgres_type} NOT NULL,\n    my_null {postgres_type} DEFAULT NULL\n)"
    );
    connection
        .execute_statement(&sql, &none(), &no_types())
        .await
        .unwrap();

    connection
        .insert(
            "types_test",
            &array([("my_value", expected_value.clone())]),
            &named_types([("my_value", dbal_type.into())]),
        )
        .await
        .unwrap();

    let id = connection.last_insert_id().await.unwrap();
    assert!(matches!(id, Value::Int(_)), "{id:?}");
    id
}

const SELECT_BOTH: &str = "SELECT my_value, my_null FROM types_test WHERE id = ?";
const SELECT_VALUE: &str = "SELECT my_value FROM types_test WHERE id = ?";

fn assert_same_array(expected: &PhpArray, actual: &PhpArray, case: &str) {
    assert!(
        Value::Array(expected.clone()).identical(&Value::Array(actual.clone())),
        "{case}: {expected:?} != {actual:?}"
    );
}

/// Runs `check` on each case of `typedValueProvider()`.
async fn each_typed_value<F>(test: &str, check: F)
where
    F: AsyncFn(&Connection, &Value, &Value, &str),
{
    let Some(live) = set_up(test).await else {
        return;
    };
    for (case, postgres_type, expected_value, dbal_type) in typed_value_provider() {
        let id = prepare_types_test_table(&live, postgres_type, &expected_value, dbal_type).await;
        check(&live, &id, &expected_value, case).await;
        tear_down(&live).await;
    }
}

#[tokio::test]
async fn testTypeConversionFetchAssociative() {
    each_typed_value(
        "testTypeConversionFetchAssociative",
        async |connection, id, expected_value, case| {
            let result = connection
                .fetch_associative(SELECT_BOTH, &list([id.clone()]), &no_types())
                .await
                .unwrap()
                .unwrap();
            assert_same_array(
                &array([
                    ("my_value", expected_value.clone()),
                    ("my_null", Value::Null),
                ]),
                &result,
                case,
            );
        },
    )
    .await;
}

#[tokio::test]
async fn testTypeConversionFetchAllAssociative() {
    each_typed_value(
        "testTypeConversionFetchAllAssociative",
        async |connection, id, expected_value, case| {
            let result = connection
                .fetch_all_associative(SELECT_BOTH, &list([id.clone()]), &no_types())
                .await
                .unwrap();
            assert_eq!(result.len(), 1, "{case}");
            assert_same_array(
                &array([
                    ("my_value", expected_value.clone()),
                    ("my_null", Value::Null),
                ]),
                &result[0],
                case,
            );
        },
    )
    .await;
}

#[tokio::test]
async fn testTypeConversionFetchNumeric() {
    each_typed_value(
        "testTypeConversionFetchNumeric",
        async |connection, id, expected_value, case| {
            let result = connection
                .fetch_numeric(SELECT_BOTH, &list([id.clone()]), &no_types())
                .await
                .unwrap()
                .unwrap();
            assert_same_array(&list([expected_value.clone(), Value::Null]), &result, case);
        },
    )
    .await;
}

#[tokio::test]
async fn testTypeConversionFetchAllNumeric() {
    each_typed_value(
        "testTypeConversionFetchAllNumeric",
        async |connection, id, expected_value, case| {
            let result = connection
                .fetch_all_numeric(SELECT_BOTH, &list([id.clone()]), &no_types())
                .await
                .unwrap();
            assert_eq!(result.len(), 1, "{case}");
            assert_same_array(
                &list([expected_value.clone(), Value::Null]),
                &result[0],
                case,
            );
        },
    )
    .await;
}

#[tokio::test]
async fn testTypeConversionFetchOne() {
    each_typed_value(
        "testTypeConversionFetchOne",
        async |connection, id, expected_value, case| {
            let result = connection
                .fetch_one(SELECT_VALUE, &list([id.clone()]), &no_types())
                .await
                .unwrap()
                .unwrap();
            assert!(result.identical(expected_value), "{case}: {result:?}");
        },
    )
    .await;
}

#[tokio::test]
async fn testTypeConversionFetchFirstColumn() {
    each_typed_value(
        "testTypeConversionFetchFirstColumn",
        async |connection, id, expected_value, case| {
            let result = connection
                .fetch_first_column(SELECT_VALUE, &list([id.clone()]), &no_types())
                .await
                .unwrap();
            assert_same_array(
                &list([expected_value.clone()]),
                &PhpArray::list(result),
                case,
            );
        },
    )
    .await;
}

#[tokio::test]
async fn testTypeConversionWithDuplicateFieldNames() {
    let Some(connection) = set_up("testTypeConversionWithDuplicateFieldNames").await else {
        return;
    };
    for sql in [
        "CREATE TABLE types_test (\n    id INT PRIMARY KEY,\n    my_value VARCHAR (20) NOT NULL\n)",
        "CREATE TABLE types_test2 (\n    id INT PRIMARY KEY,\n    my_other_value VARCHAR (20) NOT NULL\n)",
    ] {
        connection
            .execute_statement(sql, &none(), &no_types())
            .await
            .unwrap();
    }

    connection
        .insert(
            "types_test",
            &array([("id", i(4711)), ("my_value", s("some value"))]),
            &no_types(),
        )
        .await
        .unwrap();
    connection
        .insert(
            "types_test2",
            &array([("id", i(42)), ("my_other_value", s("another value"))]),
            &no_types(),
        )
        .await
        .unwrap();

    let sql = "SELECT a.*, b.* FROM types_test a, types_test2 b";
    let associative = array([
        ("id", i(42)),
        ("my_value", s("some value")),
        ("my_other_value", s("another value")),
    ]);
    let numeric = list([i(4711), s("some value"), i(42), s("another value")]);

    assert_same_array(
        &associative,
        &connection
            .fetch_associative(sql, &none(), &no_types())
            .await
            .unwrap()
            .unwrap(),
        "fetchAssociative",
    );
    let all = connection
        .fetch_all_associative(sql, &none(), &no_types())
        .await
        .unwrap();
    assert_eq!(all.len(), 1);
    assert_same_array(&associative, &all[0], "fetchAllAssociative");
    assert_same_array(
        &numeric,
        &connection
            .fetch_numeric(sql, &none(), &no_types())
            .await
            .unwrap()
            .unwrap(),
        "fetchNumeric",
    );
    let all = connection
        .fetch_all_numeric(sql, &none(), &no_types())
        .await
        .unwrap();
    assert_eq!(all.len(), 1);
    assert_same_array(&numeric, &all[0], "fetchAllNumeric");
    assert!(
        connection
            .fetch_one(sql, &none(), &no_types())
            .await
            .unwrap()
            .unwrap()
            .identical(&i(4711))
    );
    assert_same_array(
        &list([i(4711)]),
        &PhpArray::list(
            connection
                .fetch_first_column(sql, &none(), &no_types())
                .await
                .unwrap(),
        ),
        "fetchFirstColumn",
    );

    tear_down(&connection).await;
}
