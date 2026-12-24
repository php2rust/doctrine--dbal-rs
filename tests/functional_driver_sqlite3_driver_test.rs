//! Port of tests/Functional/Driver/SQLite3/DriverTest.php and the tests it
//! inherits from tests/Functional/Driver/AbstractDriverTestCase.php at
//! doctrine/dbal 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the
//! functional tests' connection (`tests/test_util`): the tests run on the
//! sqlite3 driver (`DBAL_TEST_SQLITE_DRIVER=sqlite3`) and are skipped on
//! another driver, as upstream skips them.
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/SQLite3/DriverTest.php

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{Key, Value};
use php2rs_doctrine_dbal::Connection;
use php2rs_doctrine_dbal::driver::Driver as _;
use php2rs_doctrine_dbal::driver::sqlite3::{self, Driver};

use crate::connection_support::{no_types, none};
use crate::test_util::{self, TestConnection};

/// `setUp()`: the connection, or `None` (skipped) off sqlite3.
async fn set_up(test: &str) -> Option<TestConnection> {
    let connection = test_util::connection().await;
    if test_util::is_driver_one_of(&["sqlite3"]) {
        return Some(connection);
    }
    test_util::mark_test_skipped(test, "This test requires the sqlite3 driver.");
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

    // An object: the driver's connection (PHP's SQLite3).
    assert!(sqlite3::is_sqlite3(&native_connection));
}

/// `new Connection($params, ...)->fetchOne('SELECT 1')` fails with a
/// `DriverException` of this message.
async fn assert_connect_fails(live: &TestConnection, params: php_value::PhpArray, message: &str) {
    let connection = Connection::new(
        params,
        live.get_driver().clone(),
        Some(live.get_configuration().clone()),
    );

    let e = connection
        .fetch_one("SELECT 1", &none(), &no_types())
        .await
        .unwrap_err();
    assert!(
        e.is_instance_of(php2rs_doctrine_dbal::Exception::DRIVER_EXCEPTION),
        "{e}"
    );
    assert!(e.message().to_string_lossy().contains(message), "{e}");
}

#[tokio::test]
async fn testMissingMandatoryParams() {
    let Some(live) = set_up("testMissingMandatoryParams").await else {
        return;
    };
    let mut params = live.get_params().clone();
    params.remove(&Key::from("path"));
    params.remove(&Key::from("memory"));

    assert_connect_fails(
        &live,
        params,
        "An exception occurred in the driver: \
         Invalid connection settings: specify either the \"path\" or the \"memory\" parameter for SQLite3.",
    )
    .await;
}

#[tokio::test]
async fn testAmbiguousParams() {
    let Some(live) = set_up("testAmbiguousParams").await else {
        return;
    };
    let mut params = live.get_params().clone();
    params.insert(
        "path",
        Value::string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/dont-create-me.db"
        )),
    );
    params.insert("memory", Value::Bool(true));

    assert_connect_fails(
        &live,
        params,
        "An exception occurred in the driver: \
         Invalid connection settings: specifying both parameters \"path\" and \"memory\" is ambiguous.",
    )
    .await;
}
