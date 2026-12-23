//! Port of tests/Functional/Driver/PgSQL/StatementTest.php, on a live
//! `PostgreSQL` server with the pgsql driver (the `pgsql` cargo feature
//! and a `pgsql://` URL in `DBAL_TEST_PGSQL_URL`; otherwise the test
//! passes with a note, as upstream skips it).
//!
//! PHP reads the statement's private `$name` through reflection; here the
//! server gives it (`pg_prepared_statements` lists the session's prepared
//! statements).
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/PgSQL/StatementTest.php
#![cfg(feature = "pgsql")]

use php2rust_doctrine_dbal::Connection;

use crate::connection_support::{no_types, none};
use crate::pgsql_support;

/// The names of the session's prepared statements of `SELECT 1`.
async fn names(connection: &Connection) -> Vec<String> {
    connection
        .fetch_first_column(
            "SELECT name FROM pg_prepared_statements WHERE statement = 'SELECT 1'",
            &none(),
            &no_types(),
        )
        .await
        .unwrap()
        .iter()
        .map(|name| name.as_string().unwrap().to_string_lossy().into_owned())
        .collect()
}

#[tokio::test]
async fn testStatementsAreDeallocatedProperly() {
    let test = "testStatementsAreDeallocatedProperly";
    let Some(connection) = pgsql_support::pgsql(test).await else {
        return;
    };
    if !pgsql_support::is_pgsql_driver(test, connection.get_params()) {
        return;
    }

    let statement = connection.prepare("SELECT 1").await.unwrap();
    let names = names(&connection).await;
    let [name] = names.as_slice() else {
        panic!("one prepared statement expected: {names:?}");
    };

    drop(statement);

    let e = connection
        .execute_query(&format!("EXECUTE \"{name}\""), &none(), &no_types())
        .await
        .map(drop)
        .unwrap_err();
    assert!(e.is_instance_of("Doctrine\\DBAL\\Exception\\DriverException"));
    let message = e.message().to_string_lossy();
    let (_, rest) = message.split_once("prepared statement ").unwrap();
    assert!(rest.contains(" does not exist"), "{message}");
}
