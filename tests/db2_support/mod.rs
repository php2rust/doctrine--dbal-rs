//! Helpers of the tests that need a live Db2: what tests/TestUtil.php
//! gives them when `phpunit.xml` names an `ibm_db2` database. The server URL
//! is read from `DBAL_TEST_DB2_URL` (for example
//! `ibm-db2://db2inst1:Doctrine2018@db2:50000/doctrine`; the `ibm_db2`
//! driver needs IBM's CLI, so these tests run in the `db2-tests`
//! container, see README.md). Without the variable each test returns
//! early and passes, with a note on stderr.
//!
//! Upstream: none
#![allow(dead_code)]

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::Configuration;

use crate::test_util::{self, Server, TestConnection};

/// The variable that names the server.
pub const ENV: &str = "DBAL_TEST_DB2_URL";

/// The Db2 server.
pub const SERVER: Server = Server {
    env: ENV,
    schemes: &[
        ("ibm-db2", "ibm_db2"),
        ("ibm_db2", "ibm_db2"),
        ("db2", "ibm_db2"),
    ],
    feature: "ibm_db2",
    enabled: cfg!(feature = "ibm_db2"),
};

/// The connection parameters of `DBAL_TEST_DB2_URL`, or `None` (with a
/// note) when it is not set.
pub fn params(test: &str) -> Option<PhpArray> {
    let Some(params) = test_util::server_params(&SERVER) else {
        eprintln!("{test}: skipped, {ENV} is not set (needs a live Db2)");
        return None;
    };
    Some(params)
}

/// A connection to the server for the vector tests (they make their own
/// tables), holding the test lock, or `None` without the variable.
pub async fn db2(test: &str) -> Option<TestConnection> {
    Some(test_util::connect_locked(params(test)?, None).await)
}

/// `TestUtil::getConnection()` with a configuration: the functional
/// tests' connection, after the schema's objects are dropped (once per
/// run), or `None` when no server is named.
pub async fn db2_with(test: &str, configuration: Option<Configuration>) -> Option<TestConnection> {
    Some(test_util::connect(params(test)?, configuration).await)
}

/// `TestUtil::getConnection()`.
pub async fn db2_connection(test: &str) -> Option<TestConnection> {
    db2_with(test, None).await
}

/// The parameters' user, in capitals (the schema Db2 reports).
pub fn user(params: &PhpArray) -> String {
    match params.get(&Key::from("user")) {
        Some(Value::String(user)) => String::from_utf8_lossy(user.as_bytes()).to_uppercase(),
        _ => String::new(),
    }
}
