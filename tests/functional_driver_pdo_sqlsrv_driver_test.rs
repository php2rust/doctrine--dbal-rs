//! Port of tests/Functional/Driver/PDO/SQLSrv/DriverTest.php and the tests
//! it inherits from tests/Functional/Driver/AbstractDriverTestCase.php, on
//! a live SQL Server (`DBAL_TEST_SQLSRV_URL` naming the `pdo_sqlsrv` driver;
//! otherwise each test passes with a note).
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/PDO/SQLSrv/DriverTest.php
//! Upstream: doctrine/dbal tests/Functional/Driver/AbstractDriverTestCase.php
#![cfg(feature = "pdo_sqlsrv")]

use std::sync::Arc;

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::Connection;
use php2rs_doctrine_dbal::driver::pdo_sqlsrv::{Driver, Pdo};
use php2rs_doctrine_dbal::driver::{Connection as DriverConnection, Driver as _};

use crate::sqlsrv_support::{self, Live};

/// `setUp()`: the `pdo_sqlsrv` driver only.
async fn set_up(test: &str) -> Option<Live> {
    sqlsrv_support::on_driver(test, "pdo_sqlsrv").await
}

/// `getConnection($driverOptions)`.
async fn get_connection(live: &Live, driver_options: PhpArray) -> Arc<dyn DriverConnection> {
    let mut params = live.get_params().clone();
    let mut options = match params.get(&Key::from("driverOptions")) {
        Some(Value::Array(options)) => options.clone(),
        _ => PhpArray::new(),
    };
    // array_replace()
    for (key, value) in driver_options.iter() {
        options.insert(key.clone(), value.clone());
    }
    params.insert("driverOptions", Value::Array(options));
    Driver::new().connect(&params).await.unwrap()
}

#[tokio::test]
async fn testConnectionOptions() {
    let Some(live) = set_up("testConnectionOptions").await else {
        return;
    };
    let mut options = PhpArray::new();
    options.insert("APP", Value::string("APP_NAME"));
    let connection = get_connection(&live, options).await;
    let result = connection
        .query("SELECT APP_NAME()")
        .await
        .unwrap()
        .fetch_one()
        .unwrap();

    assert!(
        result
            .as_ref()
            .is_some_and(|value| value.identical(&Value::string("APP_NAME"))),
        "{result:?}"
    );
}

#[tokio::test]
async fn testDriverOptions() {
    let Some(live) = set_up("testDriverOptions").await else {
        return;
    };
    let mut options = PhpArray::new();
    options.insert(Pdo::ATTR_CASE, Value::Int(Pdo::CASE_UPPER));
    let connection = get_connection(&live, options).await;

    let native = connection.get_native_connection();
    let pdo = native.downcast_ref::<Pdo>().unwrap();
    assert!(
        pdo.get_attribute(Pdo::ATTR_CASE)
            .is_some_and(|value| value.identical(&Value::Int(Pdo::CASE_UPPER)))
    );
}

#[tokio::test]
async fn testConnectsWithoutDatabaseNameParameter() {
    let Some(connection) = set_up("testConnectsWithoutDatabaseNameParameter").await else {
        return;
    };
    let mut params = connection.get_params().clone();
    params.remove(&Key::from("dbname"));

    Driver::new().connect(&params).await.unwrap();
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

    // getDatabaseNameForConnectionWithoutDatabaseNameParameter(): 'master'.
    assert!(
        connection
            .get_database()
            .await
            .unwrap()
            .is_some_and(|name| name.identical(&Value::string("master")))
    );
}

#[tokio::test]
async fn testProvidesAccessToTheNativeConnection() {
    let Some(connection) = set_up("testProvidesAccessToTheNativeConnection").await else {
        return;
    };
    let native_connection = connection.get_native_connection().await.unwrap();

    // An object: the PDO.
    assert!(native_connection.downcast_ref::<Pdo>().is_some());
}
