//! Port of tests/Functional/Driver/Mysqli/ConnectionTest.php at
//! doctrine/dbal 1b56fbfb22704712786fea81ff4bb156fcc6427e, on a live
//! server with the mysqli driver (the `mysqli` cargo feature and a
//! `mysqli://` `DBAL_TEST_MYSQL_URL`); otherwise each test is skipped, as
//! upstream's `setUp()` skips it.
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/Mysqli/ConnectionTest.php
#![cfg(feature = "mysqli")]

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::Exception;
use php2rs_doctrine_dbal::driver::Driver as _;
use php2rs_doctrine_dbal::driver::mysqli::Driver;

use crate::test_util;

/// `setUp()`: the connection parameters, or `None` (skipped) unless the
/// tests run on mysqli.
fn set_up(test: &str) -> Option<PhpArray> {
    if test_util::is_driver_one_of(&["mysqli"]) {
        return Some(test_util::get_connection_params());
    }
    test_util::mark_test_skipped(test, "This test requires the mysqli driver.");
    None
}

/// `getConnection($driverOptions)`: the options in union with those of
/// the parameters.
async fn get_connection(
    params: &PhpArray,
    driver_options: PhpArray,
) -> Result<std::sync::Arc<dyn php2rs_doctrine_dbal::driver::Connection>, Exception> {
    let mut driver_options = driver_options;
    if let Some(Value::Array(own)) = params.get(&Key::from("driverOptions")) {
        for (key, value) in own {
            if driver_options.get(key).is_none() {
                driver_options.insert(key.clone(), value.clone());
            }
        }
    }
    let mut params = params.clone();
    params.insert("driverOptions", Value::Array(driver_options));
    Driver::new().connect(&params).await
}

#[tokio::test]
async fn testSupportedDriverOptions() {
    let Some(params) = set_up("testSupportedDriverOptions") else {
        return;
    };
    let mut options = PhpArray::new();
    // `MYSQLI_OPT_CONNECT_TIMEOUT`.
    options.insert(Key::Int(0), Value::Int(1));
    get_connection(&params, options).await.unwrap();
}

#[tokio::test]
async fn testUnsupportedDriverOption() {
    let Some(params) = set_up("testUnsupportedDriverOption") else {
        return;
    };
    let mut options = PhpArray::new();
    options.insert(Key::Int(12345), Value::string("world"));
    let Err(e) = get_connection(&params, options).await else {
        panic!("expected an exception");
    };
    assert!(
        e.is_instance_of(Exception::DRIVER_EXCEPTION_INTERFACE),
        "{e}"
    );
}

#[tokio::test]
async fn testInvalidCharset() {
    let Some(mut params) = set_up("testInvalidCharset") else {
        return;
    };
    params.insert("charset", Value::string("invalid"));
    let Err(e) = Driver::new().connect(&params).await else {
        panic!("expected an exception");
    };
    assert!(
        e.is_instance_of(Exception::DRIVER_EXCEPTION_INTERFACE),
        "{e}"
    );
}
