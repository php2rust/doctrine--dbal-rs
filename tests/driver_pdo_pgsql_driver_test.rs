//! Port of tests/Driver/PDO/PgSQL/DriverTest.php (the `pdo_pgsql` cargo
//! feature). A user or password that is not a string is refused before the
//! driver connects; the tests of `ATTR_DISABLE_PREPARES` need a live server
//! (`DBAL_TEST_PGSQL_URL`; without it they pass with a note).
//!
//! Upstream: doctrine/dbal tests/Driver/PDO/PgSQL/DriverTest.php
#![cfg(feature = "pdo_pgsql")]

use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::Exception;
use php2rs_doctrine_dbal::driver::Driver as _;
use php2rs_doctrine_dbal::driver::pdo_pgsql::{Driver, Pdo};

use crate::pgsql_support;

/// `$this->connect($driverOptions)->getNativeConnection()
/// ->getAttribute(\PDO::PGSQL_ATTR_DISABLE_PREPARES)`, or `None` without a
/// server.
async fn disable_prepares(test: &str, driver_options: PhpArray) -> Option<Value> {
    let live = pgsql_support::pdo_pgsql(test).await?;
    let mut params = live.get_params().clone();
    params.insert("driverOptions", Value::Array(driver_options));
    let connection = Driver::new().connect(&params).await.unwrap();
    let native_connection = connection.get_native_connection();
    let pdo = native_connection.downcast_ref::<Pdo>().unwrap();
    pdo.get_attribute(Pdo::ATTR_DISABLE_PREPARES)
}

fn option(value: bool) -> PhpArray {
    let mut options = PhpArray::new();
    options.insert(Pdo::ATTR_DISABLE_PREPARES, Value::Bool(value));
    options
}

#[tokio::test]
async fn testConnectionDisablesPrepares() {
    let test = "testConnectionDisablesPrepares";
    if let Some(attribute) = disable_prepares(test, PhpArray::new()).await {
        assert!(attribute.identical(&Value::Bool(true)));
    }
}

#[tokio::test]
async fn testConnectionDoesNotDisablePreparesWhenAttributeDefined() {
    let test = "testConnectionDoesNotDisablePreparesWhenAttributeDefined";
    if let Some(attribute) = disable_prepares(test, option(false)).await {
        assert!(!attribute.identical(&Value::Bool(true)));
    }
}

#[tokio::test]
async fn testConnectionDisablePreparesWhenDisablePreparesIsExplicitlyDefined() {
    let test = "testConnectionDisablePreparesWhenDisablePreparesIsExplicitlyDefined";
    if let Some(attribute) = disable_prepares(test, option(true)).await {
        assert!(attribute.identical(&Value::Bool(true)));
    }
}

async fn connect_error(key: &str) -> Exception {
    let mut params = PhpArray::new();
    params.insert(key, Value::Bool(false));
    Driver::new().connect(&params).await.err().unwrap()
}

#[tokio::test]
async fn testUserIsFalse() {
    let e = connect_error("user").await;
    assert!(
        e.is_instance_of(Exception::PDO_INVALID_CONFIGURATION),
        "{e}"
    );
    assert_eq!(
        "The user configuration parameter is expected to be either a string or null, got bool.",
        e.message().to_string_lossy()
    );
}

#[tokio::test]
async fn testPasswordIsFalse() {
    let e = connect_error("password").await;
    assert!(
        e.is_instance_of(Exception::PDO_INVALID_CONFIGURATION),
        "{e}"
    );
    assert_eq!(
        "The password configuration parameter is expected to be either a string or null, got bool.",
        e.message().to_string_lossy()
    );
}
