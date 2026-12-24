//! Port of tests/Functional/Driver/PgSQL/DriverTest.php and the tests it
//! inherits from tests/Functional/Driver/AbstractPostgreSQLDriverTestCase.php
//! and AbstractDriverTestCase.php, on a live `PostgreSQL` server with the
//! pgsql driver (the `pgsql` cargo feature and a `pgsql://` URL in
//! `DBAL_TEST_PGSQL_URL`; otherwise each test passes with a note, as
//! upstream skips it).
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/PgSQL/DriverTest.php
//! Upstream: doctrine/dbal tests/Functional/Driver/AbstractPostgreSQLDriverTestCase.php
//! Upstream: doctrine/dbal tests/Functional/Driver/AbstractDriverTestCase.php
#![cfg(feature = "pgsql")]

use php2rs_compatibility_tools::value::{Key, Value};
use php2rs_doctrine_dbal::Connection;
use php2rs_doctrine_dbal::driver::Driver as _;
use php2rs_doctrine_dbal::driver::pgsql::Driver;

use crate::pgsql_support;

/// `createDriver()`.
fn create_driver() -> Driver {
    Driver::new()
}

#[tokio::test]
async fn testConnectsWithApplicationNameParameter() {
    let Some(live) = pgsql_support::pgsql("testConnectsWithApplicationNameParameter").await else {
        return;
    };
    if !pgsql_support::is_pgsql_driver(
        "testConnectsWithApplicationNameParameter",
        live.get_params(),
    ) {
        return;
    }
    let mut parameters = live.get_params().clone();
    parameters.insert("application_name", Value::string("doctrine"));

    let connection = create_driver().connect(&parameters).await.unwrap();

    // required to identify the record in the results uniquely
    let hash = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let sql = format!("SELECT * FROM pg_stat_activity WHERE {hash} = {hash}");
    let records = connection
        .query(&sql)
        .await
        .unwrap()
        .fetch_all_associative()
        .unwrap();

    for record in &records {
        // The query column is named "current_query" on PostgreSQL < 9.2
        let query_column_name = if record.contains_key(&Key::from("current_query")) {
            "current_query"
        } else {
            "query"
        };

        if record
            .get(&Key::from(query_column_name))
            .is_some_and(|query| query.identical(&Value::string(sql.as_str())))
        {
            assert!(
                record
                    .get(&Key::from("application_name"))
                    .is_some_and(|name| name.identical(&Value::string("doctrine")))
            );
            return;
        }
    }

    panic!("Query result does not contain a record where column \"query\" equals \"{sql}\".");
}

#[tokio::test]
async fn testConnectsWithoutDatabaseNameParameter() {
    let Some(connection) = pgsql_support::pgsql("testConnectsWithoutDatabaseNameParameter").await
    else {
        return;
    };
    if !pgsql_support::is_pgsql_driver(
        "testConnectsWithoutDatabaseNameParameter",
        connection.get_params(),
    ) {
        return;
    }
    let mut params = connection.get_params().clone();
    params.remove(&Key::from("dbname"));

    create_driver().connect(&params).await.unwrap();
}

#[tokio::test]
async fn testReturnsDatabaseNameWithoutDatabaseNameParameter() {
    let Some(live) =
        pgsql_support::pgsql("testReturnsDatabaseNameWithoutDatabaseNameParameter").await
    else {
        return;
    };
    if !pgsql_support::is_pgsql_driver(
        "testReturnsDatabaseNameWithoutDatabaseNameParameter",
        live.get_params(),
    ) {
        return;
    }
    let mut params = live.get_params().clone();
    params.remove(&Key::from("dbname"));

    let connection = Connection::new(
        params,
        live.get_driver().clone(),
        Some(live.get_configuration().clone()),
    );

    // getDatabaseNameForConnectionWithoutDatabaseNameParameter(): 'postgres'.
    assert!(
        connection
            .get_database()
            .await
            .unwrap()
            .is_some_and(|name| name.identical(&Value::string("postgres")))
    );
}

#[tokio::test]
async fn testProvidesAccessToTheNativeConnection() {
    let Some(connection) = pgsql_support::pgsql("testProvidesAccessToTheNativeConnection").await
    else {
        return;
    };
    if !pgsql_support::is_pgsql_driver(
        "testProvidesAccessToTheNativeConnection",
        connection.get_params(),
    ) {
        return;
    }
    let native_connection = connection.get_native_connection().await.unwrap();

    // An object: the driver's connection (PHP's PgSql\Connection), not
    // the unit stand-in of a driver without one.
    assert!(!native_connection.is::<()>());
    assert!(php2rs_doctrine_dbal::driver::pgsql::is_pgsql(
        &native_connection
    ));
}
