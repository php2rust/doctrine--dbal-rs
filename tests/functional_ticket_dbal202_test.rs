//! Port of tests/Functional/Ticket/DBAL202Test.php, which upstream runs on
//! Oracle only (`DBAL_TEST_OCI_URL`; without it the tests pass with a
//! note).
//!
//! Upstream: doctrine/dbal tests/Functional/Ticket/DBAL202Test.php

use connection_support::{i, no_types, none};
use php2rs_compatibility_tools::value::vectors::phpunit_equals;
use php2rs_doctrine_dbal::Connection;
use php2rs_doctrine_dbal::schema::{AbstractSchemaManager, Table};
use php2rs_doctrine_dbal::types::Types;
use schema_manager_support::{column, exec, primary_key, schema_manager};
use servers_support::{On, for_each};

use crate::{connection_support, schema_manager_support, servers_support};

async fn set_up(connection: &Connection) {
    let schema_manager = schema_manager(connection).await;
    if schema_manager.table_exists("DBAL202").await.unwrap() {
        exec(connection, "DELETE FROM DBAL202").await;
        return;
    }

    let table = Table::editor()
        .set_unquoted_name("DBAL202", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    schema_manager.create_table(&table).await.unwrap();
}

/// `assertEquals($expected, $this->connection->fetchOne('SELECT COUNT(1)
/// FROM DBAL202'))`.
async fn assert_count(connection: &Connection, expected: i64) {
    let count = connection
        .fetch_one("SELECT COUNT(1) FROM DBAL202", &none(), &no_types())
        .await
        .unwrap()
        .unwrap();
    assert!(phpunit_equals(&i(expected), &count), "{count:?}");
}

#[tokio::test]
async fn testStatementRollback() {
    for_each("testStatementRollback", &[On::Oracle], async |connection| {
        set_up(&connection).await;

        let mut stmt = connection
            .prepare("INSERT INTO DBAL202 VALUES (8)")
            .await
            .unwrap();
        connection.begin_transaction().await.unwrap();
        stmt.execute_statement().await.unwrap();
        connection.roll_back().await.unwrap();

        assert_count(&connection, 0).await;
    })
    .await;
}

#[tokio::test]
async fn testStatementCommit() {
    for_each("testStatementCommit", &[On::Oracle], async |connection| {
        set_up(&connection).await;

        let mut stmt = connection
            .prepare("INSERT INTO DBAL202 VALUES (8)")
            .await
            .unwrap();
        connection.begin_transaction().await.unwrap();
        stmt.execute_statement().await.unwrap();
        connection.commit().await.unwrap();

        assert_count(&connection, 1).await;
    })
    .await;
}
