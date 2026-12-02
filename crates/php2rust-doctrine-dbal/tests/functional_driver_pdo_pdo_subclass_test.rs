//! Port of `testMySQLSubclass` and `testSQLiteSubclass` of
//! tests/Functional/Driver/PDO/PDOSubclassTest.php at doctrine/dbal
//! c435cd7ea33e17d2a89288caf994cf3d4549b879, on the functional tests'
//! connection (`tests/test_util`: `pdo_sqlite` in memory, or
//! `pdo_mysql` with `DBAL_TEST_MYSQL_URL`); each test is skipped off its
//! driver, as upstream. `assertInstanceOf(Mysql::class, ...)` is
//! `pdo_mysql::is_mysql()`, `Sqlite::class` is `pdo_sqlite::is_sqlite()`.
//! `testPgSQLSubclass` is `functional_driver_pdo_pdo_subclass_pgsql_test.rs`.
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/PDO/PDOSubclassTest.php

use php2rust_doctrine_dbal::driver::pdo_sqlite;

use crate::test_util;

#[tokio::test]
async fn testMySQLSubclass() {
    let connection = test_util::connection().await;
    if !test_util::is_driver_one_of(&["pdo_mysql"]) {
        test_util::mark_test_skipped(
            "testMySQLSubclass",
            "This test requires the pdo_mysql driver.",
        );
        return;
    }

    let native_connection = connection.get_native_connection().await.unwrap();
    #[cfg(feature = "pdo_mysql")]
    assert!(php2rust_doctrine_dbal::driver::pdo_mysql::is_mysql(
        &native_connection
    ));
    #[cfg(not(feature = "pdo_mysql"))]
    unreachable!("{native_connection:?}: pdo_mysql needs its feature");
}

#[tokio::test]
async fn testSQLiteSubclass() {
    let connection = test_util::connection().await;
    if !test_util::is_driver_one_of(&["pdo_sqlite"]) {
        test_util::mark_test_skipped(
            "testSQLiteSubclass",
            "This test requires the pdo_sqlite driver.",
        );
        return;
    }

    assert!(pdo_sqlite::is_sqlite(
        &connection.get_native_connection().await.unwrap()
    ));
}
