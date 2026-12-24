//! Port of tests/Driver/PDO/MySQL/DriverTest.php (the `pdo_mysql` cargo
//! feature). The parameters are refused before the driver connects.
//!
//! Upstream: doctrine/dbal tests/Driver/PDO/MySQL/DriverTest.php
#![cfg(feature = "pdo_mysql")]

use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::Exception;
use php2rs_doctrine_dbal::driver::Driver as _;
use php2rs_doctrine_dbal::driver::pdo_mysql::Driver;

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
