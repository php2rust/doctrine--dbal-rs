//! Port of `testPgSQLSubclass` of
//! tests/Functional/Driver/PDO/PDOSubclassTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e, on a live `PostgreSQL`
//! server: the `pdo_pgsql` cargo feature and `DBAL_TEST_PGSQL_URL`
//! (without the variable the test passes with a note). The class's other
//! tests need other drivers. `assertInstanceOf(Pgsql::class, ...)` is
//! `pdo_pgsql::is_pgsql()`.
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/PDO/PDOSubclassTest.php
#![cfg(feature = "pdo_pgsql")]

use php2rust_doctrine_dbal::driver::pdo_pgsql;

use crate::pgsql_support;

#[tokio::test]
async fn testPgSQLSubclass() {
    let Some(connection) = pgsql_support::pdo_pgsql("testPgSQLSubclass").await else {
        return;
    };

    assert!(pdo_pgsql::is_pgsql(
        &connection.get_native_connection().await.unwrap()
    ));
}
