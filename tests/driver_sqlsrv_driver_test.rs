//! Port of tests/Driver/SQLSrv/DriverTest.php and the test it inherits
//! from tests/Driver/AbstractSQLServerDriverTestCase.php (the `sqlsrv`
//! cargo feature). The parameters are refused before the driver connects.
//!
//! Upstream: doctrine/dbal tests/Driver/SQLSrv/DriverTest.php
//! Upstream: doctrine/dbal tests/Driver/AbstractSQLServerDriverTestCase.php
#![cfg(feature = "sqlsrv")]

use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::Exception;
use php2rs_doctrine_dbal::driver::Driver as _;
use php2rs_doctrine_dbal::driver::sqlsrv::Driver;

#[tokio::test]
async fn testPortWithoutHost() {
    let mut params = PhpArray::new();
    params.insert("port", Value::Int(1433));
    let e = Driver::new().connect(&params).await.err().unwrap();
    assert!(e.is_instance_of(Exception::SQLSRV_PORT_WITHOUT_HOST), "{e}");
}
