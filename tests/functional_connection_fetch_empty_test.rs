//! Port of tests/Functional/Connection/FetchEmptyTest.php on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server). The query is the SQL `SQLitePlatform` builds (recorded,
//! tests/data/connection.json).
//!
//! Upstream: doctrine/dbal tests/Functional/Connection/FetchEmptyTest.php

use connection_support::{no_types, none, platform_sql};
use php2rs_compatibility_tools::value as php_value;
use php2rs_doctrine_dbal::Connection;

use crate::{connection_support, test_util};

async fn query(connection: &Connection) -> String {
    platform_sql(connection, "fetch_empty_query").await
}

#[tokio::test]
async fn testFetchAssociative() {
    let connection = test_util::connection().await;
    let row = connection
        .fetch_associative(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap();
    assert_eq!(row, None);
}

#[tokio::test]
async fn testFetchNumeric() {
    let connection = test_util::connection().await;
    let row = connection
        .fetch_numeric(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap();
    assert_eq!(row, None);
}

#[tokio::test]
async fn testFetchOne() {
    let connection = test_util::connection().await;
    let value = connection
        .fetch_one(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap();
    assert_eq!(value, None);
}

#[tokio::test]
async fn testFetchAllAssociative() {
    let connection = test_util::connection().await;
    let all = connection
        .fetch_all_associative(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap();
    assert_eq!(all, [] as [php_value::PhpArray; 0]);
}

#[tokio::test]
async fn testFetchAllNumeric() {
    let connection = test_util::connection().await;
    let all = connection
        .fetch_all_numeric(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap();
    assert_eq!(all, [] as [php_value::PhpArray; 0]);
}

#[tokio::test]
async fn testFetchFirstColumn() {
    let connection = test_util::connection().await;
    let all = connection
        .fetch_first_column(&query(&connection).await, &none(), &no_types())
        .await
        .unwrap();
    assert_eq!(all, [] as [php_value::Value; 0]);
}
