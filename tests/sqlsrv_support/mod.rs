//! Helpers of the tests that need a live SQL Server: what
//! tests/TestUtil.php gives them when `phpunit.xml` names a sqlsrv or
//! `pdo_sqlsrv` database. The server URL is read from
//! `DBAL_TEST_SQLSRV_URL` (for example
//! `sqlsrv://sa:Doctrine2018@127.0.0.1:1433/doctrine_tests`, or
//! `pdo-sqlsrv://...` for the `pdo_sqlsrv` driver; the `pdo_sqlsrv` feature
//! builds both); without it each test returns early and passes, with a
//! note on stderr. The server's self-signed certificate is trusted
//! (`driverOptions[TrustServerCertificate]`, as the CI of upstream sets
//! it) unless the URL sets the option. The lock and the database's
//! initialization are `test_util`'s.
//!
//! Upstream: none
#![allow(dead_code)]

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::Configuration;

use crate::test_util::{self, Server, TestConnection};

/// The variable that names the server.
pub const ENV: &str = "DBAL_TEST_SQLSRV_URL";

/// The SQL Server.
pub const SERVER: Server = Server {
    env: ENV,
    schemes: &[
        ("sqlsrv", "sqlsrv"),
        ("mssql", "sqlsrv"),
        ("pdo-sqlsrv", "pdo_sqlsrv"),
        ("pdo_sqlsrv", "pdo_sqlsrv"),
    ],
    feature: "pdo_sqlsrv",
    enabled: cfg!(feature = "pdo_sqlsrv"),
};

/// A connection to the test database, and the lock the test holds.
pub type Live = TestConnection;

/// The connection parameters of `DBAL_TEST_SQLSRV_URL`, or `None` (with a
/// note) when it is not set.
pub fn params(test: &str) -> Option<PhpArray> {
    let Some(mut params) = test_util::server_params(&SERVER) else {
        eprintln!("{test}: skipped, {ENV} is not set (needs a live SQL Server)");
        return None;
    };
    let mut options = match params.get(&Key::from("driverOptions")) {
        Some(Value::Array(options)) => options.clone(),
        _ => PhpArray::new(),
    };
    if options.get(&Key::from("TrustServerCertificate")).is_none() {
        options.insert("TrustServerCertificate", Value::Int(1));
    }
    params.insert("driverOptions", Value::Array(options));
    Some(params)
}

/// `TestUtil::getConnection()` with a configuration.
pub async fn sqlsrv_with(test: &str, configuration: Option<Configuration>) -> Option<Live> {
    Some(test_util::connect(params(test)?, configuration).await)
}

/// Whether the server's connection is on the driver
/// (`TestUtil::isDriverOneOf($driver)`): a note when it is not.
pub fn is_driver(test: &str, params: &PhpArray, driver: &str) -> bool {
    let is = params
        .get(&Key::from("driver"))
        .is_some_and(|value| value.identical(&Value::string(driver)));
    if !is {
        eprintln!("{test}: skipped, This test requires the {driver} driver.");
    }
    is
}

/// `TestUtil::getConnection()` for a test that upstream runs only on the
/// driver: `None` (with a note) on another driver.
pub async fn on_driver(test: &str, driver: &str) -> Option<Live> {
    let params = params(test)?;
    if !is_driver(test, &params, driver) {
        return None;
    }
    Some(test_util::connect(params, None).await)
}

/// `TestUtil::getConnection()`: the functional tests' connection, or
/// `None` when no server is named.
pub async fn sqlsrv(test: &str) -> Option<Live> {
    sqlsrv_with(test, None).await
}
