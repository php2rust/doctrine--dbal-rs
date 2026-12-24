//! Port of tests/Functional/ConnectionTest.php on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server)
//! (the functional suite's default connection). The table comes from the
//! DDL the schema manager creates for it (tests/data/connection.json). The
//! tests that upstream skips on `SQLite` and `MySQL` run on the servers of
//! `tests/servers_support`.
//!
//! Upstream: doctrine/dbal tests/Functional/ConnectionTest.php

use connection_support::{array, drop_and_create_table, i, no_types, none, platform_sql, s};
use php2rs_compatibility_tools::value::vectors::phpunit_equals;
use php2rs_compatibility_tools::value::{Key, Value};
use php2rs_doctrine_dbal::driver::NativeConnection;
#[cfg(feature = "pdo_mysql")]
use php2rs_doctrine_dbal::driver::pdo_mysql;
#[cfg(feature = "pdo_oci")]
use php2rs_doctrine_dbal::driver::pdo_oci;
#[cfg(feature = "pdo_pgsql")]
use php2rs_doctrine_dbal::driver::pdo_pgsql;
use php2rs_doctrine_dbal::{Connection, DriverManager, Exception};
use servers_support::{On, for_each};

use crate::{connection_support, servers_support, test_util};

const TABLE: &str = "connection_test";

async fn create_test_table(connection: &Connection) {
    drop_and_create_table(connection, TABLE).await;
    connection
        .insert(TABLE, &array([("id", i(1))]), &no_types())
        .await
        .unwrap();
}

#[tokio::test]
async fn testServerVersion() {
    let connection = test_util::connection().await;
    assert_ne!(connection.get_server_version().await.unwrap(), "");
}

#[tokio::test]
async fn testCommitWithRollbackOnlyThrowsException() {
    let connection = test_util::connection().await;
    connection.begin_transaction().await.unwrap();
    connection.set_rollback_only().unwrap();
    let e = connection.commit().await.unwrap_err();
    assert!(e.is_instance_of(Exception::CONNECTION_EXCEPTION));
}

#[tokio::test]
async fn testTransactionNestingBehavior() {
    let connection = test_util::connection().await;
    assert!(
        connection
            .get_database_platform()
            .await
            .unwrap()
            .supports_savepoints()
    );
    create_test_table(&connection).await;
    connection.begin_transaction().await.unwrap();
    assert_eq!(connection.get_transaction_nesting_level(), 1);
    connection.begin_transaction().await.unwrap();
    assert_eq!(connection.get_transaction_nesting_level(), 2);
    let e = connection
        .insert(TABLE, &array([("id", i(1))]), &no_types())
        .await
        .expect_err("Expected exception to be thrown because of the unique constraint.");
    assert!(e.is_instance_of(Exception::UNIQUE_CONSTRAINT_VIOLATION_EXCEPTION));
    connection.roll_back().await.unwrap();
    assert_eq!(connection.get_transaction_nesting_level(), 1);
    connection.commit().await.unwrap();
    connection.begin_transaction().await.unwrap();
    connection.close();
    connection.begin_transaction().await.unwrap();
    assert_eq!(connection.get_transaction_nesting_level(), 1);
}

/// The PHP test uses `/tmp/test_nesting.sqlite`; here a file of the
/// system's temporary directory named for the process.
#[tokio::test]
async fn testTransactionNestingLevelIsResetOnReconnect() {
    let this = test_util::connection().await;
    let sqlite = test_util::is_sqlite(&this).await;
    let path = std::env::temp_dir().join(format!(
        "doctrine_dbal_test_nesting_{}.sqlite",
        std::process::id()
    ));
    let own;
    let connection: &Connection = if sqlite {
        let _ = std::fs::remove_file(&path);
        let mut params = this.get_params().clone();
        params.insert("memory", Value::Bool(false));
        params.insert("path", s(path.to_str().unwrap()));
        own = DriverManager::get_connection(params, None).unwrap();
        &own
    } else {
        &this
    };
    this.execute_statement("DROP TABLE IF EXISTS test_nesting", &none(), &no_types())
        .await
        .unwrap();
    connection
        .execute_query(
            "CREATE TABLE test_nesting(test int not null)",
            &none(),
            &no_types(),
        )
        .await
        .unwrap();
    this.begin_transaction().await.unwrap();
    this.begin_transaction().await.unwrap();
    // connection closed in runtime (for example if lost or another
    // application logic)
    connection.close();
    connection.begin_transaction().await.unwrap();
    connection
        .execute_query("insert into test_nesting values (33)", &none(), &no_types())
        .await
        .unwrap();
    connection.roll_back().await.unwrap();
    let count = connection
        .fetch_one("select count(*) from test_nesting", &none(), &no_types())
        .await
        .unwrap();
    assert!(phpunit_equals(&i(0), &count.unwrap()));
    if sqlite {
        connection.close();
        let _ = std::fs::remove_file(&path);
    }
}

#[tokio::test]
async fn testTransactionNestingBehaviorWithSavepoints() {
    let connection = test_util::connection().await;
    create_test_table(&connection).await;
    connection.begin_transaction().await.unwrap();
    assert_eq!(connection.get_transaction_nesting_level(), 1);
    connection.begin_transaction().await.unwrap();
    assert_eq!(connection.get_transaction_nesting_level(), 2);
    connection.begin_transaction().await.unwrap();
    assert_eq!(connection.get_transaction_nesting_level(), 3);
    connection.commit().await.unwrap();
    assert_eq!(connection.get_transaction_nesting_level(), 2);
    let e = connection
        .insert(TABLE, &array([("id", i(1))]), &no_types())
        .await
        .expect_err("Expected exception to be thrown because of the unique constraint.");
    assert!(e.is_instance_of(Exception::UNIQUE_CONSTRAINT_VIOLATION_EXCEPTION));
    connection.roll_back().await.unwrap();
    assert_eq!(connection.get_transaction_nesting_level(), 1);
    assert!(!connection.is_rollback_only().unwrap());
    connection.commit().await.expect(
        "Transaction commit after failed nested transaction should not fail when using savepoints.",
    );
}

#[tokio::test]
async fn testTransactionIsInactiveAfterConnectionClose() {
    let connection = test_util::connection().await;
    connection.begin_transaction().await.unwrap();
    connection.close();
    assert!(!connection.is_transaction_active());
}

#[tokio::test]
async fn testTransactionBehaviorWithRollback() {
    let connection = test_util::connection().await;
    create_test_table(&connection).await;
    connection.begin_transaction().await.unwrap();
    assert_eq!(connection.get_transaction_nesting_level(), 1);
    let e = connection
        .insert(TABLE, &array([("id", i(1))]), &no_types())
        .await
        .expect_err("Expected exception to be thrown because of the unique constraint.");
    assert!(e.is_instance_of(Exception::UNIQUE_CONSTRAINT_VIOLATION_EXCEPTION));
    assert_eq!(connection.get_transaction_nesting_level(), 1);
    connection.roll_back().await.unwrap();
    assert_eq!(connection.get_transaction_nesting_level(), 0);
}

#[tokio::test]
async fn testTransactionBehaviour() {
    let connection = test_util::connection().await;
    create_test_table(&connection).await;
    connection.begin_transaction().await.unwrap();
    assert_eq!(connection.get_transaction_nesting_level(), 1);
    connection
        .insert(TABLE, &array([("id", i(2))]), &no_types())
        .await
        .unwrap();
    connection.commit().await.unwrap();
    assert_eq!(connection.get_transaction_nesting_level(), 0);
}

#[tokio::test]
async fn testTransactionalWithException() {
    let connection = test_util::connection().await;
    create_test_table(&connection).await;
    let e = connection
        .transactional(async |connection: &Connection| {
            connection
                .insert(TABLE, &array([("id", i(1))]), &no_types())
                .await
                .map(drop)
        })
        .await
        .expect_err("Expected exception to be thrown because of the unique constraint.");
    assert!(e.is_instance_of(Exception::UNIQUE_CONSTRAINT_VIOLATION_EXCEPTION));
    assert_eq!(connection.get_transaction_nesting_level(), 0);
}

#[tokio::test]
async fn testTransactionalWithThrowable() {
    let connection = test_util::connection().await;
    let e = connection
        .transactional(async |conn: &Connection| -> Result<(), Exception> {
            let dummy = conn
                .get_database_platform()
                .await?
                .get_dummy_select_sql("1");
            conn.execute_query(&dummy, &none(), &no_types()).await?;
            Err(Exception::new(Exception::ERROR, "Ooops!"))
        })
        .await
        .unwrap_err();
    assert_eq!(e.class(), Exception::ERROR);
    assert_eq!(connection.get_transaction_nesting_level(), 0);
}

#[tokio::test]
async fn testTransactional() {
    let connection = test_util::connection().await;
    create_test_table(&connection).await;
    let res = connection
        .transactional(async |connection: &Connection| {
            connection
                .insert(TABLE, &array([("id", i(2))]), &no_types())
                .await
        })
        .await
        .unwrap();
    assert_eq!(res, 1);
    assert_eq!(connection.get_transaction_nesting_level(), 0);
}

#[tokio::test]
async fn testTransactionalReturnValue() {
    let connection = test_util::connection().await;
    let res = connection
        .transactional(async |_connection: &Connection| Ok(42))
        .await
        .unwrap();
    assert_eq!(res, 42);
}

#[tokio::test]
async fn testConnectWithoutExplicitDatabaseName() {
    let this = test_util::connection().await;
    if test_util::skip_on(
        &this,
        "testConnectWithoutExplicitDatabaseName",
        &["OraclePlatform", "DB2Platform"],
        "Platform does not support connecting without database name.",
    )
    .await
    {
        return;
    }
    let mut params = this.get_params().clone();
    params.remove(&Key::from("dbname"));
    let connection = DriverManager::get_connection(params, None).unwrap();
    let one = connection
        .fetch_one(
            &platform_sql(&connection, "dummy_select").await,
            &none(),
            &no_types(),
        )
        .await
        .unwrap()
        .unwrap();
    // pdo_sqlsrv gives the string "1"
    assert!(phpunit_equals(&i(1), &one), "{one:?}");
}

#[tokio::test]
async fn testDeterminesDatabasePlatformWhenConnectingToNonExistentDatabase() {
    let this = test_util::connection().await;
    let mut params = this.get_params().clone();
    params.insert("dbname", s("foo_bar"));
    let connection = DriverManager::get_connection(params.clone(), None).unwrap();
    assert!(!connection.is_connected());
    assert!(Value::Array(params).identical(&Value::Array(connection.get_params().clone())));
    connection.close();
}

#[tokio::test]
async fn testExceptionOnExecuteStatement() {
    let connection = test_util::connection().await;
    let e = connection
        .execute_statement("foo", &none(), &no_types())
        .await
        .unwrap_err();
    assert!(e.is_instance_of(Exception::DRIVER_EXCEPTION));
}

#[tokio::test]
async fn testExceptionOnExecuteQuery() {
    let connection = test_util::connection().await;
    let e = connection
        .execute_query("foo", &none(), &no_types())
        .await
        .unwrap_err();
    assert!(e.is_instance_of(Exception::DRIVER_EXCEPTION));
}

#[tokio::test]
async fn testExceptionOnPrepareAndExecute() {
    let connection = test_util::connection().await;
    let e = async { connection.prepare("foo").await?.execute_statement().await }
        .await
        .unwrap_err();
    assert!(e.is_instance_of(Exception::DRIVER_EXCEPTION));
}

/// Db2, the one platform without savepoints: upstream skips the tests on
/// the others.
const WITHOUT_SAVEPOINTS: &[On] = &[On::Db2];

fn assert_savepoints_not_supported(result: Result<(), Exception>) {
    let e = result.unwrap_err();
    assert!(e.is_instance_of(Exception::CONNECTION_EXCEPTION), "{e}");
    assert_eq!(
        "Savepoints are not supported by this driver.",
        e.message().to_string_lossy()
    );
}

#[tokio::test]
async fn testCreateSavepointsNotSupportedThrowsException() {
    let test = "testCreateSavepointsNotSupportedThrowsException";
    for_each(test, WITHOUT_SAVEPOINTS, async |connection| {
        assert_savepoints_not_supported(connection.create_savepoint("foo").await);
    })
    .await;
}

#[tokio::test]
async fn testReleaseSavepointsNotSupportedThrowsException() {
    let test = "testReleaseSavepointsNotSupportedThrowsException";
    for_each(test, WITHOUT_SAVEPOINTS, async |connection| {
        assert_savepoints_not_supported(connection.release_savepoint("foo").await);
    })
    .await;
}

#[tokio::test]
async fn testRollbackSavepointsNotSupportedThrowsException() {
    let test = "testRollbackSavepointsNotSupportedThrowsException";
    for_each(test, WITHOUT_SAVEPOINTS, async |connection| {
        assert_savepoints_not_supported(connection.rollback_savepoint("foo").await);
    })
    .await;
}

/// `$nativeConnection->getAttribute(PDO::ATTR_PERSISTENT)`, or `None` when
/// the native connection is not a `PDO`.
#[allow(
    unused_variables,
    reason = "a build without the PDO drivers of the servers"
)]
fn persistent_attribute(native_connection: &NativeConnection) -> Option<Value> {
    #[cfg(feature = "pdo_mysql")]
    if let Some(pdo) = native_connection.downcast_ref::<std::sync::Mutex<pdo_mysql::Inner>>() {
        return pdo
            .lock()
            .unwrap()
            .get_attribute(pdo_mysql::Inner::ATTR_PERSISTENT);
    }
    #[cfg(feature = "pdo_pgsql")]
    if let Some(pdo) = native_connection.downcast_ref::<pdo_pgsql::Pdo>() {
        return pdo.get_attribute(pdo_pgsql::Pdo::ATTR_PERSISTENT);
    }
    #[cfg(feature = "pdo_oci")]
    if let Some(pdo) = native_connection.downcast_ref::<pdo_oci::Pdo>() {
        return pdo.get_attribute(pdo_oci::Pdo::ATTR_PERSISTENT);
    }
    None
}

#[tokio::test]
async fn testPersistentConnection() {
    let test = "testPersistentConnection";
    let servers = [On::MySql, On::PgSql, On::Oracle, On::Db2];
    for_each(test, &servers, async |this| {
        let mut params = this.get_params().clone();
        params.insert("persistent", Value::Bool(true));

        let connection = DriverManager::get_connection(params, None).unwrap();
        let native_connection = connection.get_native_connection().await.unwrap();

        let Some(attribute) = persistent_attribute(&native_connection) else {
            test_util::mark_test_skipped(test, "Unable to test if the connection is persistent");
            return;
        };

        assert!(attribute.identical(&Value::Bool(true)));
    })
    .await;
}
