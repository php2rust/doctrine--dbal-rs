//! Helpers of the tests that need a live Oracle Database: what
//! tests/TestUtil.php gives them when `phpunit.xml` names an oci8 or
//! `pdo_oci` database. The server URL is read from `DBAL_TEST_OCI_URL`
//! (for example `oci8://doctrine:oracle@127.0.0.1:1521/FREEPDB1`, or
//! `pdo-oci://...` for the `pdo_oci` driver; the `pdo_oci` feature builds
//! both); its path is the service name (`servicename`) and the charset is
//! upstream CI's, `AL32UTF8`. Without the variable each test returns early
//! and passes, with a note on stderr. Connections run the
//! `InitializeSession` middleware, as upstream's `TestUtil` sets it.
//!
//! Upstream: none
#![allow(dead_code)]

use std::sync::Arc;

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::Configuration;
use php2rs_doctrine_dbal::driver::oci8::InitializeSession;

use crate::test_util::{self, Server, TestConnection};

/// The variable that names the server.
pub const ENV: &str = "DBAL_TEST_OCI_URL";

/// The Oracle Database.
pub const SERVER: Server = Server {
    env: ENV,
    schemes: &[
        ("oci8", "oci8"),
        ("oracle", "oci8"),
        ("pdo-oci", "pdo_oci"),
        ("pdo_oci", "pdo_oci"),
    ],
    feature: "pdo_oci",
    enabled: cfg!(feature = "pdo_oci"),
};

/// The connection parameters of `DBAL_TEST_OCI_URL`, or `None` (with a
/// note) when it is not set: the URL's path as the service name, and the
/// `AL32UTF8` charset.
pub fn params(test: &str) -> Option<PhpArray> {
    let Some(mut params) = test_util::server_params(&SERVER) else {
        eprintln!("{test}: skipped, {ENV} is not set (needs a live Oracle Database)");
        return None;
    };
    if let Some(dbname) = params.remove(&Key::from("dbname")) {
        params.insert("servicename", dbname);
    }
    params.insert("charset", Value::string("AL32UTF8"));
    Some(params)
}

/// The configuration of upstream's `TestUtil` for Oracle: the
/// `InitializeSession` middleware.
pub fn configuration() -> Configuration {
    let mut configuration = Configuration::new();
    configuration.set_middlewares(vec![Arc::new(InitializeSession)]);
    configuration
}

/// A connection to the server for the vector tests (they make their own
/// tables), holding the test lock, or `None` without the variable.
pub async fn oci(test: &str) -> Option<TestConnection> {
    Some(test_util::connect_locked(params(test)?, Some(configuration())).await)
}

/// `TestUtil::getConnection()` with a configuration (the
/// `InitializeSession` middleware without one), after the test user's
/// initialization.
pub async fn oci_with(test: &str, configuration: Option<Configuration>) -> Option<TestConnection> {
    Some(
        test_util::connect(
            params(test)?,
            Some(configuration.unwrap_or_else(self::configuration)),
        )
        .await,
    )
}

/// `TestUtil::getConnection()`: the functional tests' connection, or
/// `None` when no server is named.
pub async fn oci_connection(test: &str) -> Option<TestConnection> {
    oci_with(test, None).await
}

/// `TestUtil::getConnection()` for a test that upstream runs only on the
/// driver: `None` (with a note) on another driver.
pub async fn on_driver(test: &str, driver: &str) -> Option<TestConnection> {
    let params = params(test)?;
    let is = params
        .get(&Key::from("driver"))
        .is_some_and(|value| value.identical(&Value::string(driver)));
    if !is {
        eprintln!("{test}: skipped, This test requires the {driver} driver.");
        return None;
    }
    Some(test_util::connect(params, Some(configuration())).await)
}
