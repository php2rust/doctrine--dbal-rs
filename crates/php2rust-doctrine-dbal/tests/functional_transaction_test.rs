//! Port of tests/Functional/TransactionTest.php on the functional tests'
//! connection (`tests/test_util`: `pdo_sqlite` in memory, or a server).
//! The connection-loss tests kill the session from a privileged
//! connection, which upstream does on `MySQL` and `PostgreSQL` only
//! ("Unsupported test platform" elsewhere): they return early on `SQLite`.
//!
//! Upstream: doctrine/dbal tests/Functional/TransactionTest.php
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers; a panic is a test failure"
)]
#![allow(non_snake_case)]

mod connection_support;
mod test_util;

use connection_support::{array, drop_and_create_table, i, no_types, none};
use php_value::Value;
use php2rust_doctrine_dbal::{Connection, Exception};

/// `(string) $value` of a count.
fn string(value: Option<Value>) -> String {
    match value {
        Some(Value::Int(i)) => i.to_string(),
        Some(Value::String(s)) => s.to_string_lossy().into_owned(),
        other => panic!("not a count: {other:?}"),
    }
}

#[tokio::test]
async fn testNestedTransactionWalkthrough() {
    let connection = test_util::connection().await;
    assert!(
        connection
            .get_database_platform()
            .await
            .unwrap()
            .supports_savepoints()
    );
    drop_and_create_table(&connection, "storage").await;
    let query = "SELECT count(test_int) FROM storage";
    assert_eq!(
        string(
            connection
                .fetch_one(query, &none(), &no_types())
                .await
                .unwrap()
        ),
        "0"
    );
    let result = connection
        .transactional(async |connection: &Connection| {
            connection
                .transactional(async |connection: &Connection| {
                    connection
                        .insert("storage", &array([("test_int", i(1))]), &no_types())
                        .await?;
                    connection.fetch_one(query, &none(), &no_types()).await
                })
                .await
        })
        .await
        .unwrap();
    assert_eq!(string(result), "1");
    assert_eq!(
        string(
            connection
                .fetch_one(query, &none(), &no_types())
                .await
                .unwrap()
        ),
        "1"
    );
}

/// `killCurrentSession()`: `false` (the test returns early) on a platform
/// upstream does not kill sessions on.
async fn kill_current_session(test: &str, connection: &Connection) -> bool {
    let (current_process_query, kill_process_statement) = if test_util::is_mysql(connection).await {
        ("SELECT CONNECTION_ID()", "KILL")
    } else if test_util::instance_of(connection, "PostgreSQLPlatform").await {
        ("SELECT pg_backend_pid()", "SELECT pg_terminate_backend")
    } else {
        test_util::mark_test_skipped(test, "Unsupported test platform.");
        return false;
    };
    let id = string(
        connection
            .fetch_one(current_process_query, &none(), &no_types())
            .await
            .unwrap(),
    );
    let kill = if kill_process_statement == "KILL" {
        format!("KILL {id}")
    } else {
        format!("{kill_process_statement}({id})")
    };
    let privileged_connection = test_util::get_privileged_connection();
    privileged_connection
        .execute_statement(&kill, &none(), &no_types())
        .await
        .unwrap();
    privileged_connection.close();
    true
}

/// `expectConnectionLoss()`'s exception.
fn expect_connection_lost<T: std::fmt::Debug>(result: Result<T, Exception>) {
    let e = result.unwrap_err();
    assert!(e.is_instance_of(Exception::CONNECTION_LOST), "{e}");
}

#[tokio::test]
async fn testBeginTransactionFailure() {
    let connection = test_util::connection().await;
    if !kill_current_session("testBeginTransactionFailure", &connection).await {
        return;
    }
    expect_connection_lost(connection.begin_transaction().await);
}

#[tokio::test]
async fn testCommitFailure() {
    let connection = test_util::connection().await;
    connection.begin_transaction().await.unwrap();
    if !kill_current_session("testCommitFailure", &connection).await {
        return;
    }
    expect_connection_lost(connection.commit().await);
}

#[tokio::test]
async fn testRollbackFailure() {
    let connection = test_util::connection().await;
    connection.begin_transaction().await.unwrap();
    if !kill_current_session("testRollbackFailure", &connection).await {
        return;
    }
    expect_connection_lost(connection.roll_back().await);
}

#[tokio::test]
async fn testTransactionalFailureDuringCallback() {
    let test = "testTransactionalFailureDuringCallback";
    let connection = test_util::connection().await;
    if !test_util::is_mysql(&connection).await
        && !test_util::instance_of(&connection, "PostgreSQLPlatform").await
    {
        test_util::mark_test_skipped(test, "Unsupported test platform.");
        return;
    }
    let result = connection
        .transactional(async |connection: &Connection| {
            assert!(kill_current_session(test, connection).await);
            let dummy = connection
                .get_database_platform()
                .await?
                .get_dummy_select_sql("1");
            connection
                .execute_query(&dummy, &none(), &no_types())
                .await?;
            Ok(())
        })
        .await;
    expect_connection_lost(result);
}

#[tokio::test]
async fn testTransactionalFailureDuringCommit() {
    let test = "testTransactionalFailureDuringCommit";
    let connection = test_util::connection().await;
    if !test_util::is_mysql(&connection).await
        && !test_util::instance_of(&connection, "PostgreSQLPlatform").await
    {
        test_util::mark_test_skipped(test, "Unsupported test platform.");
        return;
    }
    let result = connection
        .transactional(async |connection: &Connection| {
            assert!(kill_current_session(test, connection).await);
            Ok(())
        })
        .await;
    expect_connection_lost(result);
}
