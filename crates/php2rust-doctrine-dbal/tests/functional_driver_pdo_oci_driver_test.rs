//! Port of tests/Functional/Driver/PDO/OCI/DriverTest.php and the test it
//! inherits from tests/Functional/Driver/AbstractDriverTestCase.php, on a
//! live Oracle Database (`DBAL_TEST_OCI_URL` naming the `pdo_oci` driver;
//! otherwise each test passes with a note). Upstream skips
//! testConnectsWithoutDatabaseNameParameter and
//! testReturnsDatabaseNameWithoutDatabaseNameParameter on Oracle.
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/PDO/OCI/DriverTest.php
//! Upstream: doctrine/dbal tests/Functional/Driver/AbstractDriverTestCase.php
#![cfg(feature = "pdo_oci")]

use crate::oci_support;

#[tokio::test]
async fn testProvidesAccessToTheNativeConnection() {
    // setUp(): the `pdo_oci` driver only.
    let Some(connection) =
        oci_support::on_driver("testProvidesAccessToTheNativeConnection", "pdo_oci").await
    else {
        return;
    };
    let native_connection = connection.get_native_connection().await.unwrap();

    // An object or a resource.
    assert!(!native_connection.is::<()>());
}
