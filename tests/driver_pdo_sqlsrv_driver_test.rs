//! Port of tests/Driver/PDO/SQLSrv/DriverTest.php and the test it inherits
//! from tests/Driver/AbstractSQLServerDriverTestCase.php (the `pdo_sqlsrv`
//! cargo feature). The parameters are refused before the driver connects.
//!
//! Upstream: doctrine/dbal tests/Driver/PDO/SQLSrv/DriverTest.php
//! Upstream: doctrine/dbal tests/Driver/AbstractSQLServerDriverTestCase.php
#![cfg(feature = "pdo_sqlsrv")]

use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::Exception;
use php2rs_doctrine_dbal::driver::Driver as _;
use php2rs_doctrine_dbal::driver::pdo_sqlsrv::Driver;

async fn connect_error(key: &str, value: Value) -> Exception {
    let mut params = PhpArray::new();
    params.insert(key, value);
    Driver::new().connect(&params).await.err().unwrap()
}

#[tokio::test]
async fn testUserIsFalse() {
    let e = connect_error("user", Value::Bool(false)).await;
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
    let e = connect_error("password", Value::Bool(false)).await;
    assert!(
        e.is_instance_of(Exception::PDO_INVALID_CONFIGURATION),
        "{e}"
    );
    assert_eq!(
        "The password configuration parameter is expected to be either a string or null, got bool.",
        e.message().to_string_lossy()
    );
}

#[tokio::test]
async fn testPortWithoutHost() {
    let e = connect_error("port", Value::Int(1433)).await;
    assert!(e.is_instance_of(Exception::SQLSRV_PORT_WITHOUT_HOST), "{e}");
}
