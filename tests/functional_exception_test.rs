//! Port of tests/Functional/ExceptionTest.php on the functional tests'
//! connection (`tests/test_util`: `pdo_sqlite` in memory, or a server).
//! On `SQLite` the tables are created from the DDL the schema manager
//! creates for them (tests/data/connection.json). The connection tests of
//! a network driver (invalid user name, password, host) are skipped
//! upstream on `SQLite`: they run on a server, and their parity rows stay
//! pending until they have.
//!
//! Upstream: doctrine/dbal tests/Functional/ExceptionTest.php

use connection_support::{
    array, create_table_sql, ddl, drop_and_create_table, i, no_types, none, s,
};
use php2rs_compatibility_tools::value::Value;
use php2rs_doctrine_dbal::schema::Table;
use php2rs_doctrine_dbal::types::Types;
use php2rs_doctrine_dbal::{DriverManager, Exception, TransactionIsolationLevel};
use schema_manager_support::{column, exec, primary_key};
use servers_support::On;

use crate::{connection_support, schema_manager_support, servers_support, test_util};

#[tokio::test]
async fn testPrimaryConstraintViolationException() {
    let connection = test_util::connection().await;
    drop_and_create_table(&connection, "duplicatekey_table").await;
    connection
        .insert("duplicatekey_table", &array([("id", i(1))]), &no_types())
        .await
        .unwrap();
    let e = connection
        .insert("duplicatekey_table", &array([("id", i(1))]), &no_types())
        .await
        .unwrap_err();
    assert!(e.is_instance_of(Exception::UNIQUE_CONSTRAINT_VIOLATION_EXCEPTION));
}

#[tokio::test]
async fn testTableNotFoundException() {
    let sql = "SELECT * FROM unknown_table";
    let connection = test_util::connection().await;
    let e = connection
        .execute_query(sql, &none(), &no_types())
        .await
        .unwrap_err();
    assert!(e.is_instance_of(Exception::TABLE_NOT_FOUND_EXCEPTION));
}

/// `$schemaManager->createTable($table)` twice: the table's DDL twice.
#[tokio::test]
async fn testTableExistsException() {
    let connection = test_util::connection().await;
    let create = async || {
        for sql in create_table_sql(&connection, "alreadyexist_table").await {
            connection
                .execute_statement(&sql, &none(), &no_types())
                .await?;
        }
        Ok::<(), Exception>(())
    };
    create().await.unwrap();
    let e = create().await.unwrap_err();
    assert!(e.is_instance_of(Exception::TABLE_EXISTS_EXCEPTION));
}

#[tokio::test]
async fn testNotNullConstraintViolationException() {
    let connection = test_util::connection().await;
    drop_and_create_table(&connection, "notnull_table").await;
    let e = connection
        .insert(
            "notnull_table",
            &array([("id", i(1)), ("val", Value::Null)]),
            &no_types(),
        )
        .await
        .unwrap_err();
    assert!(e.is_instance_of(Exception::NOT_NULL_CONSTRAINT_VIOLATION_EXCEPTION));
}

#[tokio::test]
async fn testInvalidFieldNameException() {
    let connection = test_util::connection().await;
    drop_and_create_table(&connection, "bad_columnname_table").await;
    let e = connection
        .insert(
            "bad_columnname_table",
            &array([("name", i(5))]),
            &no_types(),
        )
        .await
        .unwrap_err();
    assert!(e.is_instance_of(Exception::INVALID_FIELD_NAME_EXCEPTION));
}

#[tokio::test]
async fn testNonUniqueFieldNameException() {
    let connection = test_util::connection().await;
    drop_and_create_table(&connection, "ambiguous_list_table_1").await;
    drop_and_create_table(&connection, "ambiguous_list_table_2").await;
    let sql = "SELECT id FROM ambiguous_list_table_1, ambiguous_list_table_2";
    let e = connection
        .execute_query(sql, &none(), &no_types())
        .await
        .unwrap_err();
    assert!(e.is_instance_of(Exception::NON_UNIQUE_FIELD_NAME_EXCEPTION));
}

#[tokio::test]
async fn testUniqueConstraintViolationException() {
    let connection = test_util::connection().await;
    drop_and_create_table(&connection, "unique_column_table").await;
    connection
        .insert("unique_column_table", &array([("id", i(5))]), &no_types())
        .await
        .unwrap();
    let e = connection
        .insert("unique_column_table", &array([("id", i(5))]), &no_types())
        .await
        .unwrap_err();
    assert!(e.is_instance_of(Exception::UNIQUE_CONSTRAINT_VIOLATION_EXCEPTION));
}

#[tokio::test]
async fn testSyntaxErrorException() {
    let connection = test_util::connection().await;
    drop_and_create_table(&connection, "syntax_error_table").await;
    let sql = "SELECT id FRO syntax_error_table";
    let e = connection
        .execute_query(sql, &none(), &no_types())
        .await
        .unwrap_err();
    assert!(e.is_instance_of(Exception::SYNTAX_ERROR_EXCEPTION));
}

/// `isPosixSuperUser()`.
fn is_posix_super_user() -> bool {
    std::process::Command::new("id")
        .arg("-u")
        .output()
        .is_ok_and(|output| output.stdout.trim_ascii() == b"0")
}

fn cleanup_read_only_file(filename: &std::path::Path) {
    if is_posix_super_user() {
        let _ = std::process::Command::new("chattr")
            .arg("-i")
            .arg(filename)
            .status();
    }
    // Windows does not remove a read-only file.
    if let Ok(metadata) = std::fs::metadata(filename) {
        let mut permissions = metadata.permissions();
        #[allow(
            clippy::permissions_set_readonly_false,
            reason = "the test's own file, made writable to remove it"
        )]
        permissions.set_readonly(false);
        let _ = std::fs::set_permissions(filename, permissions);
    }
    let _ = std::fs::remove_file(filename);
}

/// The schema manager's `createTable()` is the table's DDL.
#[tokio::test]
async fn testConnectionExceptionSqLite() {
    if !test_util::is_sqlite(&*test_util::connection().await).await {
        test_util::mark_test_skipped(
            "testConnectionExceptionSqLite",
            "Only fails this way on sqlite",
        );
        return;
    }
    // Upstream's chmod 0444, written portably (read-only for everyone on
    // Unix; the read-only attribute on Windows).
    let mode = 0o444;
    let filename = std::env::temp_dir().join(format!(
        "doctrine_failed_connection_{mode}_{}.db",
        std::process::id()
    ));
    if filename.exists() {
        cleanup_read_only_file(&filename);
    }
    std::fs::File::create(&filename).unwrap();
    let mut permissions = std::fs::metadata(&filename).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&filename, permissions).unwrap();
    if is_posix_super_user()
        && !std::process::Command::new("chattr")
            .arg("+i")
            .arg(&filename)
            .status()
            .is_ok_and(|status| status.success())
    {
        // Root writes to a 0444 file; upstream relies on `chattr +i`, which
        // a container without CAP_LINUX_IMMUTABLE refuses. PHP's test fails
        // there the same way: the precondition, not the port, is missing.
        cleanup_read_only_file(&filename);
        test_util::mark_test_skipped(
            "testConnectionExceptionSqLite",
            "chattr +i is not permitted here, so root can write the read-only file",
        );
        return;
    }
    let conn = DriverManager::get_connection(
        array([
            ("driver", s("pdo_sqlite")),
            ("path", s(filename.to_str().unwrap())),
        ]),
        None,
    )
    .unwrap();
    let result = async {
        for sql in ddl("no_connection") {
            conn.execute_statement(&sql, &none(), &no_types()).await?;
        }
        Ok::<(), Exception>(())
    }
    .await;
    conn.close();
    cleanup_read_only_file(&filename);
    let e = result.unwrap_err();
    assert!(e.is_instance_of(Exception::READ_ONLY_EXCEPTION), "{e}");
    assert!(
        e.message().to_string_lossy().contains(
            "An exception occurred while executing a query: SQLSTATE[HY000]: General error: 8 attempt to write a readonly database"
        ),
        "{e}"
    );
}

#[tokio::test]
async fn testDeadlockExceptionOnSnapshotIsolationConflict() {
    let test = "testDeadlockExceptionOnSnapshotIsolationConflict";
    let Some(connection) = servers_support::connection(test, On::MySql).await else {
        return;
    };
    if !test_util::instance_of(&connection, "MariaDBPlatform").await {
        test_util::mark_test_skipped(test, "Restricted to MariaDB.");
        return;
    }
    let variable = connection
        .fetch_one(
            "SHOW VARIABLES LIKE 'innodb_snapshot_isolation'",
            &none(),
            &no_types(),
        )
        .await
        .unwrap();
    if variable.is_none() {
        test_util::mark_test_skipped(
            test,
            "Requires a MariaDB version with innodb_snapshot_isolation.",
        );
        return;
    }

    let table = Table::editor()
        .set_unquoted_name("snapshot_isolation_table", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("val", Types::INTEGER).create().unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();
    schema_manager_support::drop_and_create_table(&connection, &table).await;

    let id = array([("id", i(1))]);
    connection
        .insert(
            "snapshot_isolation_table",
            &array([("id", i(1)), ("val", i(1))]),
            &no_types(),
        )
        .await
        .unwrap();

    exec(&connection, "SET SESSION innodb_snapshot_isolation = ON").await;
    connection
        .set_transaction_isolation(TransactionIsolationLevel::RepeatableRead)
        .await
        .unwrap();

    connection.begin_transaction().await.unwrap();
    connection
        .fetch_one(
            "SELECT val FROM snapshot_isolation_table WHERE id = 1",
            &none(),
            &no_types(),
        )
        .await
        .unwrap();

    let other = DriverManager::get_connection(connection.get_params().clone(), None).unwrap();
    other
        .update(
            "snapshot_isolation_table",
            &array([("val", i(2))]),
            &id,
            &no_types(),
        )
        .await
        .unwrap();
    other.close();

    let e = connection
        .update(
            "snapshot_isolation_table",
            &array([("val", i(3))]),
            &id,
            &no_types(),
        )
        .await
        .unwrap_err();
    assert!(e.is_instance_of(Exception::DEADLOCK_EXCEPTION), "{e}");
    assert_eq!(1020, e.code());
}

#[tokio::test]
async fn testInvalidUserName() {
    test_connection_exception("testInvalidUserName", "user", "not_existing").await;
}

#[tokio::test]
async fn testInvalidPassword() {
    test_connection_exception("testInvalidPassword", "password", "really_not").await;
}

#[tokio::test]
async fn testInvalidHost() {
    if test_util::is_driver_one_of(&["pdo_sqlsrv", "sqlsrv"]) {
        test_util::mark_test_skipped(
            "testInvalidHost",
            "Some sqlsrv and pdo_sqlsrv versions do not provide the exception code or SQLSTATE for login timeout",
        );
        return;
    }
    test_connection_exception("testInvalidHost", "host", "localnope").await;
}

/// `testConnectionException($params)`: the test's parameters with one
/// changed.
async fn test_connection_exception(test: &str, param: &str, value: &str) {
    let connection = test_util::connection().await;
    let platform = connection.get_database_platform().await.unwrap();

    if test_util::is_sqlite(&connection).await {
        test_util::mark_test_skipped(test, "The SQLite driver does not use a network connection");
        return;
    }

    let mut params = test_util::get_connection_params();
    params.insert(param, s(value));
    let conn = DriverManager::get_connection(params, None).unwrap();

    let e = conn
        .execute_query(&platform.get_dummy_select_sql("1"), &none(), &no_types())
        .await
        .unwrap_err();
    assert!(
        e.is_instance_of(Exception::CONNECTION_EXCEPTION_DRIVER),
        "{e}"
    );
}
