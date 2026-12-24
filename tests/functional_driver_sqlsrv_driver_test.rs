//! Port of tests/Functional/Driver/SQLSrv/DriverTest.php and the tests it
//! inherits from tests/Functional/Driver/AbstractDriverTestCase.php, on a
//! live SQL Server (`DBAL_TEST_SQLSRV_URL` naming the sqlsrv driver;
//! otherwise each test passes with a note).
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/SQLSrv/DriverTest.php
//! Upstream: doctrine/dbal tests/Functional/Driver/AbstractDriverTestCase.php
#![cfg(feature = "sqlsrv")]

use php2rs_compatibility_tools::value::{Key, Value};
use php2rs_doctrine_dbal::Connection;
use php2rs_doctrine_dbal::driver::Driver as _;
use php2rs_doctrine_dbal::driver::sqlsrv::Driver;

use crate::sqlsrv_support::{self, Live};

/// `setUp()`: the sqlsrv driver only.
async fn set_up(test: &str) -> Option<Live> {
    sqlsrv_support::on_driver(test, "sqlsrv").await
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

    // A resource: the sqlsrv connection.
    assert!(!native_connection.is::<()>());
}
