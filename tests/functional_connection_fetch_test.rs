//! Port of tests/Functional/Connection/FetchTest.php on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server). The queries are the SQL that `TestUtil::generateResultSetQuery()`
//! and `SQLitePlatform` build (recorded, tests/data/connection.json).
//!
//! Upstream: doctrine/dbal tests/Functional/Connection/FetchTest.php

use connection_support::{array, i, list, no_types, none, platform_sql, s};
use php2rs_compatibility_tools::value::vectors::phpunit_equals;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::{Connection, Exception};

use crate::{connection_support, test_util};

async fn query(connection: &Connection) -> String {
    platform_sql(connection, "fetch_query").await
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "the values are built at the call"
)]
fn assert_equals(expected: Value, actual: Value) {
    assert!(
        phpunit_equals(&expected, &actual),
        "expected {expected:?}, got {actual:?}"
    );
}

fn rows(rows: Vec<PhpArray>) -> Value {
    Value::Array(list(rows.into_iter().map(Value::Array)))
}

fn ab(a: &str, b: i64) -> PhpArray {
    array([("a", s(a)), ("b", i(b))])
}

fn keyed(pairs: impl IntoIterator<Item = (Value, Value)>) -> Value {
    let mut array = PhpArray::new();
    for (key, value) in pairs {
        array.insert(Key::from_value(&key).unwrap(), value);
    }
    Value::Array(array)
}

#[tokio::test]
async fn testFetchNumeric() {
    let connection = test_util::connection().await;
    let row = connection
        .fetch_numeric(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap();
    assert_equals(
        Value::Array(list([s("foo"), i(1)])),
        Value::Array(row.unwrap()),
    );
}

#[tokio::test]
async fn testFetchOne() {
    let connection = test_util::connection().await;
    let value = connection
        .fetch_one(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap();
    assert_equals(s("foo"), value.unwrap());
}

#[tokio::test]
async fn testFetchAssociative() {
    let connection = test_util::connection().await;
    let row = connection
        .fetch_associative(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap();
    assert_equals(Value::Array(ab("foo", 1)), Value::Array(row.unwrap()));
}

#[tokio::test]
async fn testFetchAllNumeric() {
    let connection = test_util::connection().await;
    let all = connection
        .fetch_all_numeric(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap();
    assert_equals(
        rows(vec![
            list([s("foo"), i(1)]),
            list([s("bar"), i(2)]),
            list([s("baz"), i(3)]),
        ]),
        rows(all),
    );
}

#[tokio::test]
async fn testFetchAllAssociative() {
    let connection = test_util::connection().await;
    let all = connection
        .fetch_all_associative(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap();
    assert_equals(
        rows(vec![ab("foo", 1), ab("bar", 2), ab("baz", 3)]),
        rows(all),
    );
}

fn key_values() -> Value {
    Value::Array(array([("foo", i(1)), ("bar", i(2)), ("baz", i(3))]))
}

fn indexed() -> Value {
    Value::Array(array([
        ("foo", Value::Array(array([("b", i(1))]))),
        ("bar", Value::Array(array([("b", i(2))]))),
        ("baz", Value::Array(array([("b", i(3))]))),
    ]))
}

#[tokio::test]
async fn testFetchAllKeyValue() {
    let connection = test_util::connection().await;
    let all = connection
        .fetch_all_key_value(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap();
    assert_equals(key_values(), Value::Array(all));
}

#[tokio::test]
async fn testFetchAllKeyValueWithLimit() {
    let connection = test_util::connection().await;
    if test_util::skip_on(
        &connection,
        "testFetchAllKeyValueWithLimit",
        &["SQLServerPlatform"],
        "See https://github.com/doctrine/dbal/issues/2374",
    )
    .await
    {
        return;
    }
    let all = connection
        .fetch_all_key_value(
            &platform_sql(&connection, "fetch_query_limit").await,
            &none(),
            &no_types(),
        )
        .await
        .unwrap();
    assert_equals(Value::Array(array([("bar", i(2))])), Value::Array(all));
}

#[tokio::test]
async fn testFetchAllKeyValueOneColumn() {
    let connection = test_util::connection().await;
    let e = connection
        .fetch_all_key_value(
            &platform_sql(&connection, "dummy_select").await,
            &none(),
            &no_types(),
        )
        .await
        .unwrap_err();
    assert!(e.is_instance_of(Exception::NO_KEY_VALUE));
}

#[tokio::test]
async fn testFetchAllAssociativeIndexed() {
    let connection = test_util::connection().await;
    let all = connection
        .fetch_all_associative_indexed(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap();
    assert_equals(indexed(), Value::Array(all));
}

#[tokio::test]
async fn testFetchFirstColumn() {
    let connection = test_util::connection().await;
    let column = connection
        .fetch_first_column(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap();
    assert_equals(
        Value::Array(list([s("foo"), s("bar"), s("baz")])),
        Value::Array(list(column)),
    );
}

#[tokio::test]
async fn testIterateNumeric() {
    let connection = test_util::connection().await;
    let all: Vec<PhpArray> = connection
        .iterate_numeric(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_equals(
        rows(vec![
            list([s("foo"), i(1)]),
            list([s("bar"), i(2)]),
            list([s("baz"), i(3)]),
        ]),
        rows(all),
    );
}

#[tokio::test]
async fn testIterateAssociative() {
    let connection = test_util::connection().await;
    let all: Vec<PhpArray> = connection
        .iterate_associative(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_equals(
        rows(vec![ab("foo", 1), ab("bar", 2), ab("baz", 3)]),
        rows(all),
    );
}

#[tokio::test]
async fn testIterateKeyValue() {
    let connection = test_util::connection().await;
    let pairs: Vec<(Value, Value)> = connection
        .iterate_key_value(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    // iterator_to_array()
    assert_equals(key_values(), keyed(pairs));
}

#[tokio::test]
async fn testIterateKeyValueOneColumn() {
    let connection = test_util::connection().await;
    let e = connection
        .iterate_key_value(
            &platform_sql(&connection, "dummy_select").await,
            &none(),
            &no_types(),
        )
        .await
        .map(drop)
        .unwrap_err();
    assert!(e.is_instance_of(Exception::NO_KEY_VALUE));
}

#[tokio::test]
async fn testIterateAssociativeIndexed() {
    let connection = test_util::connection().await;
    let pairs: Vec<(Value, PhpArray)> = connection
        .iterate_associative_indexed(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_equals(
        indexed(),
        keyed(pairs.into_iter().map(|(key, row)| (key, Value::Array(row)))),
    );
}

#[tokio::test]
async fn testIterateColumn() {
    let connection = test_util::connection().await;
    let column: Vec<Value> = connection
        .iterate_column(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_equals(
        Value::Array(list([s("foo"), s("bar"), s("baz")])),
        Value::Array(list(column)),
    );
}
