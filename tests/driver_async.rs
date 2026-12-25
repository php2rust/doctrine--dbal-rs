//! The connection parameter `async`: a query gives its thread back while
//! it waits for the server (`src/driver/mode.rs`). PHP has no such test:
//! each of its processes waits for one query at a time. Each test runs on
//! every driver that has the mode and whose server is given
//! (`DBAL_TEST_PGSQL_URL`, `DBAL_TEST_MYSQL_URL`, `DBAL_TEST_SQLSRV_URL`).
//!
//! Upstream: none
#![cfg(any(feature = "pdo_pgsql", feature = "pdo_mysql", feature = "sqlsrv"))]

use std::pin::pin;
use std::time::{Duration, Instant};

use futures_util::future;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::driver::poll_now;
use php2rs_doctrine_dbal::{Connection, DriverManager, Exception, ParameterTypes};

use crate::test_util::{SERVERS, server_params};
use crate::{pgsql_support, sqlsrv_support};

/// The SQL of a driver with an async mode.
struct Sql {
    driver: &'static str,
    /// A database that no other test drops.
    database: &'static str,
    /// Waits for this many seconds.
    sleep: fn(f32) -> String,
}

const DRIVERS: [Sql; 4] = [
    Sql {
        driver: "pdo_pgsql",
        database: "postgres",
        sleep: |seconds| format!("SELECT pg_sleep({seconds})"),
    },
    Sql {
        driver: "pdo_mysql",
        database: "mysql",
        sleep: |seconds| format!("SELECT SLEEP({seconds})"),
    },
    Sql {
        driver: "sqlsrv",
        database: "master",
        sleep: |seconds| format!("WAITFOR DELAY '00:00:0{seconds:.3}'; SELECT 1"),
    },
    Sql {
        driver: "pdo_sqlsrv",
        database: "master",
        sleep: |seconds| format!("WAITFOR DELAY '00:00:0{seconds:.3}'; SELECT 1"),
    },
];

/// An async connection for each driver whose server is given, with a note
/// when there is none.
fn servers(test: &str) -> Vec<(&'static Sql, PhpArray)> {
    let mut found = Vec::new();
    for mut params in SERVERS
        .iter()
        .chain([&pgsql_support::SERVER])
        .filter_map(server_params)
        .chain(sqlsrv_support::params(test))
    {
        let Some(sql) = DRIVERS.iter().find(|sql| {
            params
                .get(&Key::from("driver"))
                .is_some_and(|driver| driver.identical(&Value::from(sql.driver)))
        }) else {
            continue;
        };
        params.insert("dbname", Value::from(sql.database));
        params.insert("async", Value::Bool(true));
        found.push((sql, params));
    }
    if found.is_empty() {
        eprintln!("{test}: skipped, no server for a driver with an async mode");
    }
    found
}

fn connection(params: &PhpArray) -> Connection {
    DriverManager::get_connection(params.clone(), None).unwrap()
}

async fn fetch_one(connection: &Connection, sql: &str) -> Result<Option<Value>, Exception> {
    connection
        .fetch_one(sql, &PhpArray::new(), &ParameterTypes::new())
        .await
}

/// Whether the server has a transaction open for the connection.
async fn is_in_transaction(connection: &Connection, sql: &Sql) -> bool {
    if sql.driver == "pdo_mysql" {
        // Error 1568: not while a transaction is in progress.
        return fetch_one(connection, "SET TRANSACTION ISOLATION LEVEL READ COMMITTED")
            .await
            .is_err_and(|error| error.code() == 1568);
    }
    if sql.driver.ends_with("sqlsrv") {
        let count = fetch_one(connection, "SELECT @@TRANCOUNT").await.unwrap();
        return !matches!(count.unwrap().to_php_string(), Some(count) if count.as_bytes() == b"0");
    }
    // Each statement outside a transaction has a transaction of its own.
    let id = "SELECT pg_current_xact_id()::text";
    let first = fetch_one(connection, id).await.unwrap().unwrap();
    let second = fetch_one(connection, id).await.unwrap().unwrap();
    first.identical(&second)
}

#[tokio::test(flavor = "current_thread")]
async fn one_thread_waits_for_many_queries() {
    for (sql, params) in servers("one_thread_waits_for_many_queries") {
        let query = async || fetch_one(&connection(&params), &(sql.sleep)(0.5)).await;

        let start = Instant::now();
        let results = future::join_all((0..10).map(|_| query())).await;
        let elapsed = start.elapsed();

        assert!(results.iter().all(Result::is_ok), "{results:?}");
        // One after the other they take 5 seconds.
        assert!(elapsed < Duration::from_millis(2500), "{elapsed:?}");
    }
}

/// `pdo_pgsql` skips the rest of the answer. The clients for MySQL and SQL
/// Server cannot, so that connection is lost, and says so.
#[tokio::test]
async fn a_dropped_query_does_not_give_its_answer_to_the_next_one() {
    for (sql, params) in servers("a_dropped_query_does_not_give_its_answer_to_the_next_one") {
        let connection = connection(&params);
        connection.connect().await.unwrap();

        let slow = (sql.sleep)(0.3);
        let slow = fetch_one(&connection, &slow);
        let dropped = tokio::time::timeout(Duration::from_millis(50), slow).await;
        assert!(dropped.is_err());

        let next = fetch_one(&connection, "SELECT 2").await;
        if sql.driver == "pdo_pgsql" {
            assert!(next.unwrap().unwrap().identical(&Value::Int(2)));
        } else if sql.driver == "pdo_mysql" {
            assert_eq!(
                next.unwrap_err().class(),
                "Doctrine\\DBAL\\Exception\\ConnectionLost"
            );
        } else {
            let error = next.unwrap_err().to_string();
            assert!(error.contains("Communication link failure"), "{error}");
        }
    }
}

#[tokio::test]
async fn a_synchronous_call_sends_nothing() {
    for (sql, params) in servers("a_synchronous_call_sends_nothing") {
        let connection = connection(&params);
        connection.connect().await.unwrap();

        assert!(poll_now(connection.begin_transaction()).is_none());

        assert!(!connection.is_transaction_active());
        assert!(!is_in_transaction(&connection, sql).await);
    }
}

#[tokio::test]
async fn a_dropped_begin_leaves_no_transaction() {
    for (sql, params) in servers("a_dropped_begin_leaves_no_transaction") {
        let connection = connection(&params);
        // A quick server can answer before the first poll ends: again.
        loop {
            connection.connect().await.unwrap();
            let mut begin = pin!(connection.begin_transaction());
            if futures_util::poll!(begin.as_mut()).is_pending() {
                break;
            }
            connection.close();
        }

        assert!(!connection.is_transaction_active());
        if sql.driver != "pdo_pgsql" {
            fetch_one(&connection, "SELECT 1").await.unwrap_err();
            connection.close();
        }
        assert!(!is_in_transaction(&connection, sql).await);
    }
}

#[tokio::test]
async fn a_dropped_roll_back_can_be_done_again() {
    for (sql, params) in servers("a_dropped_roll_back_can_be_done_again") {
        let connection = connection(&params);
        connection.begin_transaction().await.unwrap();
        assert!(is_in_transaction(&connection, sql).await);

        assert!(poll_now(connection.roll_back()).is_none());

        assert!(connection.is_transaction_active());
        connection.roll_back().await.unwrap();
        assert!(!is_in_transaction(&connection, sql).await);
    }
}

#[test]
fn an_async_connection_needs_a_runtime() {
    for sql in &DRIVERS {
        let mut params = PhpArray::new();
        params.insert("driver", Value::from(sql.driver));
        params.insert("async", Value::Bool(true));
        let Ok(connection) = DriverManager::get_connection(params, None) else {
            // The driver is not in this build.
            continue;
        };
        let error = futures_executor::block_on(fetch_one(&connection, "SELECT 1")).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("The connection parameter \"async\" needs a Tokio runtime."),
            "{error}"
        );
    }
}
