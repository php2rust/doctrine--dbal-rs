//! Port of tests/Functional/Driver/PDO/SQLite/DriverTest.php and the
//! tests it inherits from tests/Functional/Driver/AbstractDriverTestCase.php
//! at doctrine/dbal 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the
//! functional tests' connection (`tests/test_util`): the tests run on
//! `pdo_sqlite` in memory and are skipped on a server, as upstream skips
//! them off `pdo_sqlite`.
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/PDO/SQLite/DriverTest.php
//! Upstream: doctrine/dbal tests/Functional/Driver/AbstractDriverTestCase.php

use php2rs_compatibility_tools::value::{Key, Value};
use php2rs_doctrine_dbal::Connection;
use php2rs_doctrine_dbal::driver::Driver as _;
use php2rs_doctrine_dbal::driver::pdo_sqlite::{self, Driver};

use crate::test_util::{self, TestConnection};

/// `setUp()`: the connection, or `None` (skipped) off `pdo_sqlite`.
async fn set_up(test: &str) -> Option<TestConnection> {
    let connection = test_util::connection().await;
    if test_util::is_driver_one_of(&["pdo_sqlite"]) {
        return Some(connection);
    }
    test_util::mark_test_skipped(test, "This test requires the pdo_sqlite driver.");
    None
}

/// `createDriver()`.
fn create_driver() -> Driver {
    Driver::new()
}

#[tokio::test]
async fn testConnectsWithoutDatabaseNameParameter() {
    let Some(connection) = set_up("testConnectsWithoutDatabaseNameParameter").await else {
        return;
    };
    let mut params = connection.get_params().clone();
    params.remove(&Key::from("dbname"));

    create_driver().connect(&params).await.unwrap();
}

#[tokio::test]
async fn testReturnsDatabaseNameWithoutDatabaseNameParameter() {
    let Some(live) = set_up("testReturnsDatabaseNameWithoutDatabaseNameParameter").await else {
        return;
    };
    let mut params = live.get_params().clone();
    params.remove(&Key::from("dbname"));

    let connection = Connection::new(
        params,
        live.get_driver().clone(),
        Some(live.get_configuration().clone()),
    );

    // getDatabaseNameForConnectionWithoutDatabaseNameParameter(): 'main'.
    let database = connection.get_database().await.unwrap();
    assert!(
        database
            .as_ref()
            .is_some_and(|v| v.identical(&Value::string("main"))),
        "{database:?}"
    );
}

#[tokio::test]
async fn testProvidesAccessToTheNativeConnection() {
    let Some(connection) = set_up("testProvidesAccessToTheNativeConnection").await else {
        return;
    };
    let native_connection = connection.get_native_connection().await.unwrap();

    // An object: the driver's connection (PHP's PDO).
    assert!(pdo_sqlite::is_sqlite(&native_connection));
}
