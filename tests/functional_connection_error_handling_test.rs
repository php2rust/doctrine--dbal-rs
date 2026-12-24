//! Port of tests/Functional/Connection/ErrorHandlingTest.php at
//! doctrine/dbal 1b56fbfb22704712786fea81ff4bb156fcc6427e. The tests run
//! on the functional tests' connection (`tests/test_util`) and on each
//! other server that is named: on `MySQL` and `pdo_pgsql` a second
//! connection ends the first, on `pgsql` a command stays in progress, on
//! `oci8` a second connection disconnects the session. The other drivers
//! are skipped, as upstream.
//! Each test opens a connection of its own, so `markConnectionNotReusable()`
//! has nothing to do.
//!
//! Upstream: doctrine/dbal tests/Functional/Connection/ErrorHandlingTest.php

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::{Connection, DriverManager, Exception, ParameterTypes};

use crate::servers_support::{self, On};
use crate::test_util::{self, TestConnection};

/// `breakConnection()`: `false` when the test is skipped.
async fn break_connection(connection: &Connection, test: &str) -> bool {
    let driver = match connection.get_params().get(&Key::from("driver")) {
        Some(Value::String(driver)) => driver.to_string_lossy().into_owned(),
        _ => String::new(),
    };
    match driver.as_str() {
        #[cfg(feature = "pgsql")]
        "pgsql" => leave_pgsql_command_in_progress(connection).await,
        "mysqli" | "pdo_mysql" => {
            terminate_connection(connection, "SELECT CONNECTION_ID()", "KILL ").await;
        }
        "pdo_pgsql" => {
            terminate_connection(
                connection,
                "SELECT pg_backend_pid()",
                "SELECT pg_terminate_backend(",
            )
            .await;
        }
        "oci8" => terminate_oracle_session(connection).await,
        _ => {
            test_util::mark_test_skipped(
                test,
                "Breaking the connection is not implemented for this driver.",
            );
            return false;
        }
    }
    true
}

/// `leavePgSqlCommandInProgress()`: the pgsql connection cannot send the
/// next command.
#[cfg(feature = "pgsql")]
async fn leave_pgsql_command_in_progress(connection: &Connection) {
    use std::sync::Mutex;

    use php2rs_doctrine_dbal::driver::pgsql::PgSql;

    let native_connection = connection
        .get_native_connection()
        .await
        .unwrap()
        .downcast::<Mutex<PgSql>>()
        .unwrap();
    assert!(
        native_connection
            .lock()
            .unwrap()
            .send_query("SELECT 1")
            .unwrap()
    );
}

/// `terminateOracleSession()`.
async fn terminate_oracle_session(connection: &Connection) {
    let none = PhpArray::new();
    let no_types = ParameterTypes::new();
    let row = connection
        .fetch_numeric(
            "SELECT SID, SERIAL#\nFROM V$SESSION\nWHERE AUDSID = USERENV('SESSIONID')",
            &none,
            &no_types,
        )
        .await
        .unwrap()
        .unwrap();
    let id = |index: i64| php_value::ops::to_int(row.get(&Key::Int(index)).unwrap());

    // Oracle does not allow a session to disconnect itself, so use a
    // second connection.
    let mut params = connection.get_params().clone();
    let mut options = PhpArray::new();
    options.insert("exclusive", Value::Bool(true));
    params.insert("driverOptions", Value::Array(options));
    let other = DriverManager::get_connection(params, None).unwrap();

    let session = connection
        .quote(format!("{}, {}", id(0), id(1)).as_bytes())
        .await
        .unwrap();
    other
        .execute_statement(
            &format!(
                "ALTER SYSTEM DISCONNECT SESSION {} IMMEDIATE",
                String::from_utf8_lossy(session.as_ref())
            ),
            &none,
            &no_types,
        )
        .await
        .unwrap();

    // Ensure the driver notices the session is gone.
    let _ = connection
        .execute_statement("SELECT 1 FROM DUAL", &none, &no_types)
        .await;
}

/// `terminateConnection($idQuery, $terminationStatement)`: the statement
/// is `sprintf()`'s, the id between the prefix and a closing parenthesis
/// when the prefix opens one.
async fn terminate_connection(connection: &Connection, id_query: &str, prefix: &str) {
    let id = connection
        .fetch_one(id_query, &PhpArray::new(), &ParameterTypes::new())
        .await
        .unwrap()
        .map_or(0, |value| php_value::ops::to_int(&value));

    let close = if prefix.ends_with('(') { ")" } else { "" };
    let other = DriverManager::get_connection(connection.get_params().clone(), None).unwrap();
    other
        .execute_statement(
            &format!("{prefix}{id}{close}"),
            &PhpArray::new(),
            &ParameterTypes::new(),
        )
        .await
        .unwrap();
}

/// Runs the test on the functional tests' connection and on each server
/// that is named, one after the other, each connection broken first.
async fn on_broken_connections<F: AsyncFn(TestConnection)>(test: &str, body: F) {
    let connection = test_util::connection().await;
    if break_connection(&connection, test).await {
        body(connection).await;
    } else {
        // The next connection takes the servers' lock.
        drop(connection);
    }
    servers_support::for_each(test, &[On::PgSql, On::Oracle], async |connection| {
        if break_connection(&connection, test).await {
            body(connection).await;
        }
    })
    .await;
}

fn assert_driver_exception(result: Result<impl std::fmt::Debug, Exception>) {
    match result {
        Err(e) => assert!(e.is_instance_of(Exception::DRIVER_EXCEPTION), "{e:?}"),
        Ok(value) => panic!("expected a DriverException, got {value:?}"),
    }
}

#[tokio::test]
async fn testQueryFailsOnBrokenConnection() {
    on_broken_connections("testQueryFailsOnBrokenConnection", async |connection| {
        let sql = connection
            .get_database_platform()
            .await
            .unwrap()
            .get_dummy_select_sql("1");

        assert_driver_exception(
            connection
                .execute_query(&sql, &PhpArray::new(), &ParameterTypes::new())
                .await
                .map(|_| ()),
        );
    })
    .await;
}

#[tokio::test]
async fn testPreparedStatementFailsOnBrokenConnection() {
    on_broken_connections(
        "testPreparedStatementFailsOnBrokenConnection",
        async |connection| {
            let sql = connection
                .get_database_platform()
                .await
                .unwrap()
                .get_dummy_select_sql("1");

            // pdo_pgsql issues the server-side prepare only on execution.
            let result = match connection.prepare(&sql).await {
                Ok(mut statement) => statement.execute_query().await.map(|_| ()),
                Err(e) => Err(e),
            };
            assert_driver_exception(result);
        },
    )
    .await;
}
