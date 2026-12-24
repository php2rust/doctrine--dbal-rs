//! Port of tests/Functional/AutoIncrementColumnTest.php on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server). The table is what the platform builds (recorded,
//! tests/data/connection.json).
//!
//! Upstream: doctrine/dbal tests/Functional/AutoIncrementColumnTest.php

use connection_support::{array, drop_and_create_table, i, no_types, none};
use php2rs_compatibility_tools::value::Value;
use php2rs_compatibility_tools::value::vectors::phpunit_equals;
use php2rs_doctrine_dbal::Connection;
use test_util::TestConnection;

use crate::{connection_support, test_util};

async fn set_up() -> TestConnection {
    let connection = test_util::connection().await;
    drop_and_create_table(&connection, "auto_increment_table").await;
    connection
}

async fn max_id(connection: &Connection) -> Value {
    connection
        .fetch_one(
            "SELECT MAX(id) FROM auto_increment_table",
            &none(),
            &no_types(),
        )
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn testInsertAutoGeneratesValue() {
    let connection = set_up().await;
    connection
        .insert("auto_increment_table", &array([("val", i(0))]), &no_types())
        .await
        .unwrap();
    assert!(phpunit_equals(&i(1), &max_id(&connection).await));
}

/// `setIdentityInsert($value)`.
async fn set_identity_insert(connection: &Connection, value: &str) {
    connection
        .execute_statement(
            &format!("SET IDENTITY_INSERT auto_increment_table {value}"),
            &none(),
            &no_types(),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn testInsertIdentityValue() {
    let connection = set_up().await;
    let is_sql_server = test_util::instance_of(&connection, "SQLServerPlatform").await;
    if is_sql_server {
        set_identity_insert(&connection, "ON").await;
    }
    connection
        .insert(
            "auto_increment_table",
            &array([("id", i(2)), ("val", i(0))]),
            &no_types(),
        )
        .await
        .unwrap();
    assert!(phpunit_equals(&i(2), &max_id(&connection).await));

    if is_sql_server {
        set_identity_insert(&connection, "OFF").await;
    }

    // using an explicit value for an autoincrement column does not affect
    // the next value on the following platforms
    for platform in ["PostgreSQLPlatform", "DB2Platform"] {
        if test_util::instance_of(&connection, platform).await {
            return;
        }
    }

    connection
        .insert("auto_increment_table", &array([("val", i(0))]), &no_types())
        .await
        .unwrap();
    assert!(phpunit_equals(&i(3), &max_id(&connection).await));
}
