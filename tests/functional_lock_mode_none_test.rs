//! Port of tests/Functional/LockMode/NoneTest.php. It needs two
//! connections to one database, so upstream skips it on `SQLite` in
//! memory; here it runs on each server whose variable is set
//! (`tests/servers_support`).
//!
//! Upstream: doctrine/dbal tests/Functional/LockMode/NoneTest.php

use connection_support::{array, i, no_types, none};
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::schema::{AbstractSchemaManager, Table};
use php2rs_doctrine_dbal::types::Types;
use php2rs_doctrine_dbal::{Connection, DriverManager, LockMode, TransactionIsolationLevel};
use schema_manager_support::{
    column, drop_and_create_table, exec, platform, primary_key, schema_manager,
};
use servers_support::{On, for_each};

use crate::{connection_support, schema_manager_support, servers_support, test_util};

/// The parameters of `$this->connection2`: the test's, with the
/// `exclusive` driver option on oci8.
fn second_params(connection: &Connection) -> PhpArray {
    let mut params = connection.get_params().clone();
    if params
        .get(&Key::from("driver"))
        .is_some_and(|driver| driver.identical(&Value::string("oci8")))
    {
        let mut options = match params.get(&Key::from("driverOptions")) {
            Some(Value::Array(options)) => options.clone(),
            _ => PhpArray::new(),
        };
        options.insert("exclusive", Value::Bool(true));
        params.insert("driverOptions", Value::Array(options));
    }
    params
}

/// `$this->connection->getDatabase()`.
async fn database(connection: &Connection) -> String {
    connection
        .get_database()
        .await
        .unwrap()
        .and_then(|name| name.to_php_string())
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

/// `setUp()`: the second connection.
async fn set_up(connection: &Connection) -> Connection {
    if test_util::instance_of(connection, "SQLServerPlatform").await {
        // Use row versioning instead of locking on SQL Server (if we don't, the second
        // connection will block when attempting to read the row created by the first
        // connection, instead of reading the previous version); READ_COMMITTED_SNAPSHOT
        // cannot be set while another connection is active: temporarily forcing to
        // SINGLE_USER does the trick.
        let db = database(connection).await;
        for option in [
            "SINGLE_USER WITH ROLLBACK IMMEDIATE",
            "READ_COMMITTED_SNAPSHOT ON",
            "MULTI_USER",
        ] {
            exec(connection, &format!("ALTER DATABASE {db} SET {option}")).await;
        }
    }

    let table = Table::editor()
        .set_unquoted_name("users", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    drop_and_create_table(connection, &table).await;

    let connection2 = DriverManager::get_connection(second_params(connection), None).unwrap();
    assert!(
        schema_manager(&connection2)
            .await
            .table_exists("users")
            .await
            .unwrap(),
        "Separate connections do not seem to talk to the same database"
    );
    connection2
}

/// `tearDown()`.
async fn tear_down(connection: &Connection, connection2: &Connection) {
    connection2.close();

    schema_manager(connection)
        .await
        .drop_table("users")
        .await
        .unwrap();

    if test_util::instance_of(connection, "SQLServerPlatform").await {
        connection.roll_back().await.unwrap();

        let db = database(connection).await;
        exec(
            connection,
            &format!("ALTER DATABASE {db} SET READ_COMMITTED_SNAPSHOT OFF"),
        )
        .await;
    }

    // Depending on the platform, the DROP TABLE above may or may not commit the
    // transaction: the connection is closed.
    connection.close();
}

#[tokio::test]
async fn testLockModeNoneDoesNotBreakTransactionIsolation() {
    let test = "testLockModeNoneDoesNotBreakTransactionIsolation";
    let servers = [On::MySql, On::PgSql, On::SqlSrv, On::Oracle, On::Db2];
    for_each(test, &servers, async |connection| {
        let connection2 = set_up(&connection).await;

        let level = TransactionIsolationLevel::ReadCommitted;
        if connection.set_transaction_isolation(level).await.is_err()
            || connection2.set_transaction_isolation(level).await.is_err()
        {
            test_util::mark_test_skipped(
                test,
                "This test must be able to set a transaction isolation level",
            );
            return;
        }

        connection.begin_transaction().await.unwrap();
        connection2.begin_transaction().await.unwrap();

        connection
            .insert("users", &array([("id", i(1))]), &no_types())
            .await
            .unwrap();

        let query = platform(&connection2)
            .await
            .append_lock_hint("SELECT id FROM users", LockMode::None);

        let id = connection2.fetch_one(&query, &none(), &no_types()).await;
        assert!(id.unwrap().is_none());

        tear_down(&connection, &connection2).await;
    })
    .await;
}
