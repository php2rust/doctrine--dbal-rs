//! The connection parameter `async`: a query gives its thread back while
//! it waits for the server (`src/driver/mode.rs`). PHP has no such test:
//! each of its processes waits for one query at a time. The tests need
//! `DBAL_TEST_PGSQL_URL`; without it they pass with a note.
//!
//! Upstream: none
#![cfg(feature = "pdo_pgsql")]

use std::time::{Duration, Instant};

use futures_util::future;
use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::{Connection, DriverManager, Exception, ParameterTypes};

use crate::pgsql_support;

/// The parameters of an async connection to the test server, or `None`
/// (with a note) without a server for the `pdo_pgsql` driver.
fn async_params(test: &str) -> Option<PhpArray> {
    let mut params = pgsql_support::params(test)?;
    if !pgsql_support::is_driver(test, &params, "pdo_pgsql") {
        return None;
    }
    // The other tests create the database of the URL again.
    params.insert("dbname", Value::from("postgres"));
    params.insert("async", Value::Bool(true));
    Some(params)
}

async fn fetch_one(connection: &Connection, sql: &str) -> Result<Option<Value>, Exception> {
    connection
        .fetch_one(sql, &PhpArray::new(), &ParameterTypes::new())
        .await
}

#[tokio::test(flavor = "current_thread")]
async fn one_thread_waits_for_many_queries() {
    let Some(params) = async_params("one_thread_waits_for_many_queries") else {
        return;
    };
    let query = async || {
        let connection = DriverManager::get_connection(params.clone(), None).unwrap();
        fetch_one(&connection, "SELECT pg_sleep(0.5)").await
    };

    let start = Instant::now();
    let results = future::join_all((0..10).map(|_| query())).await;
    let elapsed = start.elapsed();

    assert!(results.iter().all(Result::is_ok), "{results:?}");
    // One after the other they take 5 seconds.
    assert!(elapsed < Duration::from_millis(2500), "{elapsed:?}");
}

#[tokio::test]
async fn a_dropped_query_leaves_the_connection_usable() {
    let Some(params) = async_params("a_dropped_query_leaves_the_connection_usable") else {
        return;
    };
    let connection = DriverManager::get_connection(params, None).unwrap();
    connection.connect().await.unwrap();

    let slow = fetch_one(&connection, "SELECT 1 FROM pg_sleep(0.3)");
    let dropped = tokio::time::timeout(Duration::from_millis(50), slow).await;
    assert!(dropped.is_err());

    let next = fetch_one(&connection, "SELECT 2").await.unwrap();
    assert!(
        next.as_ref()
            .is_some_and(|value| value.identical(&Value::Int(2))),
        "{next:?}"
    );
}

#[test]
fn an_async_connection_needs_a_runtime() {
    let mut params = PhpArray::new();
    params.insert("driver", Value::from("pdo_pgsql"));
    params.insert("async", Value::Bool(true));
    let connection = DriverManager::get_connection(params, None).unwrap();
    let error = futures_executor::block_on(fetch_one(&connection, "SELECT 1")).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("The connection parameter \"async\" needs a Tokio runtime."),
        "{error}"
    );
}
