//! Port of tests/Driver/PgSQL/DriverTest.php: on a live `PostgreSQL`
//! server with the pgsql driver (the `pgsql` cargo feature and a
//! `pgsql://` URL in `DBAL_TEST_PGSQL_URL`; otherwise the test passes
//! with a note, as upstream skips it without its pgsql `phpunit.xml`).
//!
//! Upstream: doctrine/dbal tests/Driver/PgSQL/DriverTest.php
#![cfg(feature = "pgsql")]

use php2rs_compatibility_tools::value::{Key, Value};
use php2rs_doctrine_dbal::driver::Driver as _;
use php2rs_doctrine_dbal::driver::pgsql::Driver;

use crate::{pgsql_support, test_util};

/// Ensure we can handle URI notation for IPv6 addresses
#[tokio::test]
async fn testConnectionIPv6() {
    let test = "testConnectionIPv6";
    let Some(mut params) = pgsql_support::params(test) else {
        return;
    };
    if !pgsql_support::is_pgsql_driver(test, &params) {
        return;
    }
    let host = params.get(&Key::from("host")).cloned();
    if !["localhost", "127.0.0.1", "[::1]"].iter().any(|local| {
        host.as_ref()
            .is_some_and(|h| h.identical(&Value::string(*local)))
    }) {
        // We cannot assume that every contributor runs the same setup as our CI
        eprintln!(
            "{test}: skipped, This test only works if there is a Postgres server listening on localhost."
        );
        return;
    }

    // The first connection of the run creates the database
    drop(test_util::connection().await);
    params.insert("host", Value::string("[::1]"));

    Driver::new().connect(&params).await.unwrap();
}
