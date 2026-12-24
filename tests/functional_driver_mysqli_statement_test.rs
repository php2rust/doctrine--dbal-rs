//! Port of tests/Functional/Driver/Mysqli/StatementTest.php, on a live
//! server with the mysqli driver (the `mysqli` cargo feature and a
//! `mysqli://` `DBAL_TEST_MYSQL_URL`); otherwise the test is skipped, as
//! upstream's `setUp()` skips it.
//!
//! PHP keeps the driver's `mysqli_stmt` (through reflection), drops the
//! statement and expects "`mysqli_stmt` object is already closed" from
//! `execute()`. In Rust no code can hold the native statement past its
//! owner, so the test checks what the close does: the session's
//! `Com_stmt_close` counter shows that the server got the close of this
//! statement, once, when the statement was dropped.
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/Mysqli/StatementTest.php
#![cfg(feature = "mysqli")]

use php2rs_compatibility_tools::value as php_value;
use php2rs_doctrine_dbal::Connection;

use crate::connection_support::{no_types, none};
use crate::test_util;

/// The statements the session closed.
async fn closed_statements(connection: &Connection) -> i64 {
    let row = connection
        .fetch_numeric(
            "SHOW SESSION STATUS LIKE 'Com_stmt_close'",
            &none(),
            &no_types(),
        )
        .await
        .unwrap()
        .unwrap();
    let count = row.get(&php_value::Key::Int(1)).unwrap();
    php_value::numeric::int_cast(count)
}

#[tokio::test]
async fn testStatementsAreDeallocatedProperly() {
    if !test_util::is_driver_one_of(&["mysqli"]) {
        test_util::mark_test_skipped(
            "testStatementsAreDeallocatedProperly",
            "This test requires the mysqli driver.",
        );
        return;
    }
    let connection = test_util::connection().await;

    let statement = connection.prepare("SELECT 1").await.unwrap();
    // The SHOW query is prepared and closed too, so each reading adds the
    // same number.
    let first = closed_statements(&connection).await;
    let second = closed_statements(&connection).await;
    let reading = second - first;

    drop(statement);

    assert_eq!(second + reading + 1, closed_statements(&connection).await);
}
