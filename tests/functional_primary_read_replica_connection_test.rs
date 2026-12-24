//! Port of tests/Functional/PrimaryReadReplicaConnectionTest.php at
//! doctrine/dbal 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the
//! functional tests' connection (`tests/test_util`): the tests run on
//! `MySQL` (`DBAL_TEST_MYSQL_URL`) and are skipped on the others, as
//! upstream. The test's connection is held while the primary/replica
//! connection runs, for the servers' lock. `assertInstanceOf(
//! PrimaryReadReplicaConnection::class, ...)` compares `class()`.
//!
//! Upstream: doctrine/dbal tests/Functional/PrimaryReadReplicaConnectionTest.php

use php2rs_compatibility_tools::value::vectors::phpunit_equals;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::connections::PrimaryReadReplicaConnection;
use php2rs_doctrine_dbal::schema::{AbstractSchemaManager, Table};
use php2rs_doctrine_dbal::types::Types;
use php2rs_doctrine_dbal::{Connection, DriverManager, ParameterTypes};
use schema_manager_support::{column, primary_key, schema_manager};
use test_util::TestConnection;

use crate::{schema_manager_support, test_util};

/// `setUp()`: the test's connection, or `None` (skipped) off `MySQL`.
async fn set_up(test: &str) -> Option<TestConnection> {
    let connection = test_util::connection().await;
    if !test_util::is_mysql(&connection).await {
        test_util::mark_test_skipped(test, "Test works only on MySQL.");
        return None;
    }

    let table = Table::editor()
        .set_unquoted_name("primary_replica_table", None)
        .set_columns(vec![column("test_int", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["test_int"]))
        .create()
        .unwrap();
    // try { $sm->createTable($table); } catch (Throwable) {}
    let _ = schema_manager(&connection).await.create_table(&table).await;

    connection
        .execute_statement(
            "DELETE FROM primary_replica_table",
            &PhpArray::new(),
            &ParameterTypes::new(),
        )
        .await
        .unwrap();
    insert(&connection, 1).await;
    Some(connection)
}

/// `$connection->insert('primary_replica_table', ['test_int' => $value])`.
async fn insert(connection: &Connection, value: i64) {
    let mut data = PhpArray::new();
    data.insert("test_int", Value::Int(value));
    connection
        .insert("primary_replica_table", &data, &ParameterTypes::new())
        .await
        .unwrap();
}

/// `createPrimaryReadReplicaConnectionParams($keepReplica)`.
fn create_primary_read_replica_connection_params(
    connection: &Connection,
    keep_replica: bool,
) -> PhpArray {
    let mut params = connection.get_params().clone();
    let mut instance_params = params.clone();
    for key in ["keepReplica", "primary", "replica"] {
        instance_params.remove(&Key::from(key));
    }
    params.insert("primary", Value::Array(instance_params.clone()));
    params.insert(
        "replica",
        Value::Array(PhpArray::list([
            Value::Array(instance_params.clone()),
            Value::Array(instance_params),
        ])),
    );
    params.insert("keepReplica", Value::Bool(keep_replica));
    params.insert(
        "wrapperClass",
        Value::string(PrimaryReadReplicaConnection::CLASS),
    );
    params
}

/// `createPrimaryReadReplicaConnection($keepReplica)`.
fn create_primary_read_replica_connection(
    connection: &Connection,
    keep_replica: bool,
) -> Connection {
    let connection = DriverManager::get_connection(
        create_primary_read_replica_connection_params(connection, keep_replica),
        None,
    )
    .unwrap();
    assert_eq!(PrimaryReadReplicaConnection::CLASS, connection.class());
    connection
}

/// `count(*) as num` of the table, from `fetchAllAssociative()`.
async fn count(conn: &Connection) -> Value {
    let data = conn
        .fetch_all_associative(
            "SELECT count(*) as num FROM primary_replica_table",
            &PhpArray::new(),
            &ParameterTypes::new(),
        )
        .await
        .unwrap();
    // array_change_key_case($data[0], CASE_LOWER)
    data[0]
        .iter()
        .find(|(key, _)| key.bytes().eq_ignore_ascii_case(b"num"))
        .map_or(Value::Null, |(_, value)| value.clone())
}

#[tokio::test]
async fn testInheritCharsetFromPrimary() {
    let Some(connection) = set_up("testInheritCharsetFromPrimary").await else {
        return;
    };

    for charset in ["utf8mb4", "latin1"] {
        let mut params = create_primary_read_replica_connection_params(&connection, false);
        if let Some(Value::Array(primary)) = params.get_mut(&Key::from("primary")) {
            primary.insert("charset", Value::string(charset));
        }
        let Some(Value::Array(replicas)) = params.get_mut(&Key::from("replica")) else {
            panic!("assertArrayHasKey('replica', $params)");
        };
        for index in 0..2 {
            if let Some(Value::Array(replica)) = replicas.get_mut(&Key::Int(index)) {
                replica.remove(&Key::from("charset"));
            }
        }

        let conn = DriverManager::get_connection(params, None).unwrap();
        assert_eq!(PrimaryReadReplicaConnection::CLASS, conn.class());
        conn.ensure_connected_to_replica().await.unwrap();
        assert!(!conn.is_connected_to_primary());

        let client_charset = conn
            .fetch_one(
                "select @@character_set_client as c",
                &PhpArray::new(),
                &ParameterTypes::new(),
            )
            .await
            .unwrap();
        assert!(
            client_charset
                .as_ref()
                .is_some_and(|value| value.identical(&Value::string(charset))),
            "{charset}: {client_charset:?}"
        );
    }
}

#[tokio::test]
async fn testPrimaryOnConnect() {
    let Some(connection) = set_up("testPrimaryOnConnect").await else {
        return;
    };
    let conn = create_primary_read_replica_connection(&connection, false);

    assert!(!conn.is_connected_to_primary());
    conn.ensure_connected_to_replica().await.unwrap();
    assert!(!conn.is_connected_to_primary());
    conn.ensure_connected_to_primary().await.unwrap();
    assert!(conn.is_connected_to_primary());
}

#[tokio::test]
async fn testNoPrimaryrOnExecuteQuery() {
    let Some(connection) = set_up("testNoPrimaryrOnExecuteQuery").await else {
        return;
    };
    let conn = create_primary_read_replica_connection(&connection, false);

    let num = count(&conn).await;
    assert!(phpunit_equals(&Value::Int(1), &num), "{num:?}");
    assert!(!conn.is_connected_to_primary());
}

#[tokio::test]
async fn testPrimaryOnWriteOperation() {
    let Some(connection) = set_up("testPrimaryOnWriteOperation").await else {
        return;
    };
    let conn = create_primary_read_replica_connection(&connection, false);
    insert(&conn, 30).await;

    assert!(conn.is_connected_to_primary());

    let num = count(&conn).await;
    assert!(phpunit_equals(&Value::Int(2), &num), "{num:?}");
    assert!(conn.is_connected_to_primary());
}

#[tokio::test]
async fn testKeepReplicaBeginTransactionStaysOnPrimary() {
    let Some(connection) = set_up("testKeepReplicaBeginTransactionStaysOnPrimary").await else {
        return;
    };
    let conn = create_primary_read_replica_connection(&connection, true);
    conn.ensure_connected_to_replica().await.unwrap();

    conn.begin_transaction().await.unwrap();
    insert(&conn, 30).await;
    conn.commit().await.unwrap();

    assert!(conn.is_connected_to_primary());

    conn.connect().await.unwrap();
    assert!(conn.is_connected_to_primary());

    conn.ensure_connected_to_replica().await.unwrap();
    assert!(!conn.is_connected_to_primary());
}

#[tokio::test]
async fn testKeepReplicaInsertStaysOnPrimary() {
    let Some(connection) = set_up("testKeepReplicaInsertStaysOnPrimary").await else {
        return;
    };
    let conn = create_primary_read_replica_connection(&connection, true);
    conn.ensure_connected_to_replica().await.unwrap();

    insert(&conn, 30).await;

    assert!(conn.is_connected_to_primary());

    conn.connect().await.unwrap();
    assert!(conn.is_connected_to_primary());

    conn.ensure_connected_to_replica().await.unwrap();
    assert!(!conn.is_connected_to_primary());
}

#[tokio::test]
async fn testPrimaryReadReplicaConnectionCloseAndReconnect() {
    let Some(connection) = set_up("testPrimaryReadReplicaConnectionCloseAndReconnect").await else {
        return;
    };
    let conn = create_primary_read_replica_connection(&connection, false);
    conn.ensure_connected_to_primary().await.unwrap();
    assert!(conn.is_connected_to_primary());

    conn.close();
    assert!(!conn.is_connected_to_primary());

    conn.ensure_connected_to_primary().await.unwrap();
    assert!(conn.is_connected_to_primary());
}
