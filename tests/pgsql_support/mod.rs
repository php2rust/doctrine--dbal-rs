//! Helpers of the tests that need a live `PostgreSQL` server: what
//! tests/TestUtil.php gives them when `phpunit.xml` names a `pdo_pgsql`
//! database. The server URL is read from `DBAL_TEST_PGSQL_URL` (for
//! example `postgres://postgres:postgres@127.0.0.1:5432/doctrine_tests`;
//! a `pgsql://` URL runs on the pgsql driver, with the `pgsql` feature);
//! without it each test returns early and passes, with a note on stderr.
//! The lock and the database's initialization (dropped and created again
//! by the first connection to it in the run) are `test_util`'s. The general
//! functional tests run on it too, when no `MySQL` server is named.
//!
//! Upstream: none
#![allow(dead_code)]

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::PhpArray;
use php2rs_doctrine_dbal::Configuration;

use crate::test_util::{self, Server, TestConnection};

/// The variable that names the server.
pub const ENV: &str = "DBAL_TEST_PGSQL_URL";

/// The `PostgreSQL` server.
pub const SERVER: Server = Server {
    env: ENV,
    schemes: &[
        ("postgres", "pdo_pgsql"),
        ("postgresql", "pdo_pgsql"),
        ("pgsql", "pgsql"),
    ],
    feature: "pdo_pgsql",
    enabled: cfg!(feature = "pdo_pgsql"),
};

/// A connection to the test database, and the lock the test holds.
pub type Live = TestConnection;

/// The connection parameters of `DBAL_TEST_PGSQL_URL`, or `None` (with a
/// note) when it is not set.
pub fn params(test: &str) -> Option<PhpArray> {
    let params = test_util::server_params(&SERVER);
    if params.is_none() {
        eprintln!("{test}: skipped, {ENV} is not set (needs a live PostgreSQL server)");
    }
    params
}

/// `TestUtil::getConnection()` with a configuration.
pub async fn pgsql_with(test: &str, configuration: Option<Configuration>) -> Option<Live> {
    Some(test_util::connect(params(test)?, configuration).await)
}

/// Whether the server's connection is on the driver
/// (`TestUtil::isDriverOneOf($driver)`): a note when it is not.
pub fn is_driver(test: &str, params: &PhpArray, driver: &str) -> bool {
    let is = params
        .get(&php_value::Key::from("driver"))
        .is_some_and(|value| value.identical(&php_value::Value::string(driver)));
    if !is {
        eprintln!("{test}: skipped, This test requires the {driver} driver.");
    }
    is
}

/// Whether the server's connection is on the pgsql driver.
pub fn is_pgsql_driver(test: &str, params: &PhpArray) -> bool {
    is_driver(test, params, "pgsql")
}

/// `TestUtil::getConnection()` for a test that upstream runs only on
/// `pdo_pgsql`: `None` (with a note) on another driver.
pub async fn pdo_pgsql(test: &str) -> Option<Live> {
    let params = params(test)?;
    if !is_driver(test, &params, "pdo_pgsql") {
        return None;
    }
    Some(test_util::connect(params, None).await)
}

/// `TestUtil::getConnection()`: the functional tests' connection, or
/// `None` when no server is named.
pub async fn pgsql(test: &str) -> Option<Live> {
    pgsql_with(test, None).await
}
