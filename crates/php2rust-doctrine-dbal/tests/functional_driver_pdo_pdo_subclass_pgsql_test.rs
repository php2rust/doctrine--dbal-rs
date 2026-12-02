//! Port of `testPgSQLSubclass` of
//! tests/Functional/Driver/PDO/PDOSubclassTest.php at doctrine/dbal
//! c435cd7ea33e17d2a89288caf994cf3d4549b879, on a live `PostgreSQL`
//! server: the `pdo_pgsql` cargo feature and `DBAL_TEST_PGSQL_URL`
//! (without the variable the test passes with a note). The class's other
//! tests need other drivers. `assertInstanceOf(Pgsql::class, ...)` is
//! `pdo_pgsql::is_pgsql()`.
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/PDO/PDOSubclassTest.php
#![cfg(feature = "pdo_pgsql")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers; a panic is a test failure"
)]
#![allow(non_snake_case)]

mod pgsql_support;
mod test_util;

use php2rust_doctrine_dbal::driver::pdo_pgsql;

#[tokio::test]
async fn testPgSQLSubclass() {
    let Some(connection) = pgsql_support::pgsql("testPgSQLSubclass").await else {
        return;
    };

    assert!(pdo_pgsql::is_pgsql(
        &connection.get_native_connection().await.unwrap()
    ));
}
