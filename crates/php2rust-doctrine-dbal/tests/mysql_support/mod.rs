//! Helpers of the tests that need a live `MySQL` server: what
//! tests/TestUtil.php gives them when `phpunit.xml` names a `pdo_mysql`
//! database. The server URL is read from `DBAL_TEST_MYSQL_URL` (for
//! example `mysql://root:root@127.0.0.1:3306/doctrine_tests`); without it
//! each test returns early and passes, with a note on stderr. The lock
//! and the database's initialization are `test_util`'s, which the test
//! file declares next to this module.
//!
//! Upstream: none
#![allow(dead_code)]

use php_value::PhpArray;
use php2rust_doctrine_dbal::Configuration;

use crate::test_util::{self, SERVERS, Server, TestConnection};

/// The variable that names the server.
pub const ENV: &str = "DBAL_TEST_MYSQL_URL";

/// A connection to the test database, and the lock the test holds.
pub type Live = TestConnection;

fn server() -> &'static Server {
    SERVERS.iter().find(|server| server.env == ENV).unwrap()
}

/// The connection parameters of `DBAL_TEST_MYSQL_URL`, or `None` (with a
/// note) when it is not set.
pub fn params(test: &str) -> Option<PhpArray> {
    let params = test_util::server_params(server());
    if params.is_none() {
        eprintln!("{test}: skipped, {ENV} is not set (needs a live MySQL server)");
    }
    params
}

/// `TestUtil::getConnection()` with a configuration.
pub async fn mysql_with(test: &str, configuration: Option<Configuration>) -> Option<Live> {
    Some(test_util::connect(params(test)?, configuration).await)
}

/// `TestUtil::getConnection()`: the functional tests' connection, or
/// `None` when no server is named.
pub async fn mysql(test: &str) -> Option<Live> {
    mysql_with(test, None).await
}
