//! Port of tests/Functional/Connection/ErrorHandlingTest.php at
//! doctrine/dbal c435cd7ea33e17d2a89288caf994cf3d4549b879. The tests run
//! on the functional tests' connection (`tests/test_util`): on
//! `pdo_mysql` (`DBAL_TEST_MYSQL_URL`) a second connection kills the
//! first, on `pdo_sqlite` they are skipped, as upstream. With the
//! `pdo_pgsql` feature and `DBAL_TEST_PGSQL_URL` each test also runs on
//! `PostgreSQL` (`pg_terminate_backend()`), upstream's `pdo_pgsql` branch.
//! Each test opens a connection of its own, so `markConnectionNotReusable()`
//! has nothing to do.
//!
//! Upstream: doctrine/dbal tests/Functional/Connection/ErrorHandlingTest.php

use php_value::PhpArray;
use php2rust_doctrine_dbal::{Connection, DriverManager, Exception, ParameterTypes};

use crate::test_util;

/// `breakConnection()`: `false` when the test is skipped.
async fn break_connection(connection: &Connection, driver: &str, test: &str) -> bool {
    match driver {
        "pdo_mysql" => terminate_connection(connection, "SELECT CONNECTION_ID()", "KILL ").await,
        "pdo_pgsql" => {
            terminate_connection(
                connection,
                "SELECT pg_backend_pid()",
                "SELECT pg_terminate_backend(",
            )
            .await;
        }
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

/// The drivers a test runs on, one after the other (each connection
/// holds the servers' lock): the functional tests' one, and `pdo_pgsql`
/// when the feature is on.
fn drivers() -> Vec<&'static str> {
    let mut drivers = vec![if test_util::is_driver_one_of(&["pdo_mysql"]) {
        "pdo_mysql"
    } else {
        "pdo_sqlite"
    }];
    if cfg!(feature = "pdo_pgsql") {
        drivers.push("pdo_pgsql");
    }
    drivers
}

/// The connection of a driver of `drivers()`, or `None` when
/// `PostgreSQL` is not named.
async fn connection(driver: &str, test: &str) -> Option<test_util::TestConnection> {
    if driver != "pdo_pgsql" {
        return Some(test_util::connection().await);
    }
    #[cfg(feature = "pdo_pgsql")]
    return crate::pgsql_support::pgsql(test).await;
    #[cfg(not(feature = "pdo_pgsql"))]
    {
        let _ = test;
        None
    }
}

fn assert_driver_exception(result: Result<impl std::fmt::Debug, Exception>) {
    match result {
        Err(e) => assert!(e.is_instance_of(Exception::DRIVER_EXCEPTION), "{e:?}"),
        Ok(value) => panic!("expected a DriverException, got {value:?}"),
    }
}

#[tokio::test]
async fn testQueryFailsOnBrokenConnection() {
    for driver in drivers() {
        let Some(connection) = connection(driver, "testQueryFailsOnBrokenConnection").await else {
            continue;
        };
        if !break_connection(&connection, driver, "testQueryFailsOnBrokenConnection").await {
            continue;
        }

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
    }
}

#[tokio::test]
async fn testPreparedStatementFailsOnBrokenConnection() {
    for driver in drivers() {
        let Some(connection) =
            connection(driver, "testPreparedStatementFailsOnBrokenConnection").await
        else {
            continue;
        };
        if !break_connection(
            &connection,
            driver,
            "testPreparedStatementFailsOnBrokenConnection",
        )
        .await
        {
            continue;
        }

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
    }
}
