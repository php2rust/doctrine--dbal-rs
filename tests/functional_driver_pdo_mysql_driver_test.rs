//! Port of tests/Functional/Driver/PDO/MySQL/DriverTest.php and the tests
//! it inherits from tests/Functional/Driver/AbstractDriverTestCase.php, on
//! a live `MySQL` server (the `pdo_mysql` cargo feature and
//! `DBAL_TEST_MYSQL_URL`; without the variable each test passes with a
//! note).
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/PDO/MySQL/DriverTest.php
//! Upstream: doctrine/dbal tests/Functional/Driver/AbstractDriverTestCase.php
#![cfg(feature = "pdo_mysql")]

use php2rs_compatibility_tools::value::Key;
use php2rs_doctrine_dbal::Connection;
use php2rs_doctrine_dbal::driver::Driver as _;
use php2rs_doctrine_dbal::driver::pdo_mysql::Driver;

use crate::{mysql_support, test_util};

/// `setUp()`: the live connection, or `None` (skipped) unless the tests
/// run on `pdo_mysql`.
async fn set_up(test: &str) -> Option<mysql_support::Live> {
    let live = mysql_support::mysql(test).await?;
    if test_util::is_driver_one_of(&["pdo_mysql"]) {
        return Some(live);
    }
    test_util::mark_test_skipped(test, "This test requires the pdo_mysql driver.");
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

    // getDatabaseNameForConnectionWithoutDatabaseNameParameter(): null.
    assert_eq!(
        None,
        connection
            .get_database()
            .await
            .unwrap()
            .filter(|v| !v.is_null())
    );
}

#[tokio::test]
async fn testProvidesAccessToTheNativeConnection() {
    let Some(connection) = set_up("testProvidesAccessToTheNativeConnection").await else {
        return;
    };
    let native_connection = connection.get_native_connection().await.unwrap();

    // An object: the driver's connection (PHP's PDO).
    assert!(
        native_connection
            .downcast_ref::<std::sync::Mutex<php2rs_doctrine_dbal::driver::pdo_mysql::Inner>>()
            .is_some()
    );
}
