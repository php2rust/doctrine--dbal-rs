//! Port of tests/Functional/Driver/IBMDB2/DriverTest.php and the test it
//! inherits from tests/Functional/Driver/AbstractDriverTestCase.php, on a
//! live Db2 (the `ibm_db2` cargo feature and `DBAL_TEST_DB2_URL`;
//! otherwise the test passes with a note). Upstream skips
//! testConnectsWithoutDatabaseNameParameter and
//! testReturnsDatabaseNameWithoutDatabaseNameParameter on Db2.
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/IBMDB2/DriverTest.php
//! Upstream: doctrine/dbal tests/Functional/Driver/AbstractDriverTestCase.php
#![cfg(feature = "ibm_db2")]

use php2rust_doctrine_dbal::driver::ibm_db2;

use crate::db2_support;

#[tokio::test]
async fn testProvidesAccessToTheNativeConnection() {
    let Some(connection) =
        db2_support::db2_connection("testProvidesAccessToTheNativeConnection").await
    else {
        return;
    };
    let native_connection = connection.get_native_connection().await.unwrap();

    // An object or a resource.
    assert!(!native_connection.is::<()>());
    assert!(ibm_db2::is_ibm_db2(&native_connection));
}
