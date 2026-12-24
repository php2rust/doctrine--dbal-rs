//! Port of tests/Driver/OCI8/DriverTest.php (the `oci8` cargo feature).
//! The parameters are refused before the driver connects.
//!
//! Upstream: doctrine/dbal tests/Driver/OCI8/DriverTest.php
#![cfg(feature = "oci8")]

use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::Exception;
use php2rs_doctrine_dbal::driver::Driver as _;
use php2rs_doctrine_dbal::driver::oci8::Driver;

#[tokio::test]
async fn testPersistentAndExclusiveAreMutuallyExclusive() {
    let mut driver_options = PhpArray::new();
    driver_options.insert("exclusive", Value::Bool(true));
    let mut params = PhpArray::new();
    params.insert("persistent", Value::Bool(true));
    params.insert("driverOptions", Value::Array(driver_options));

    let e = Driver::new().connect(&params).await.err().unwrap();
    assert!(
        e.is_instance_of(Exception::OCI8_INVALID_CONFIGURATION),
        "{e}"
    );
}
