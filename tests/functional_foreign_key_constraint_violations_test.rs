//! Port of tests/Functional/ForeignKeyConstraintViolationsTest.php at
//! doctrine/dbal 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server). Names and assertions are PHPUnit's. The tests on deferred
//! constraints, which upstream skips on `SQLite` and `MySQL`, run on
//! `PostgreSQL` and Oracle (`tests/servers_support`). The connection has the `EnableForeignKeys`
//! middleware on `SQLite` (`tests/test_util`), as tests/TestUtil.php
//! gives it.
//! `tearDown()`'s drops run before each test.
//!
//! Upstream: doctrine/dbal tests/Functional/ForeignKeyConstraintViolationsTest.php

use php2rs_compatibility_tools::value::vectors::phpunit_equals;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::schema::{AbstractSchemaManager, ForeignKeyConstraint, Table};
use php2rs_doctrine_dbal::types::Types;
use php2rs_doctrine_dbal::{Connection, DriverManager, Exception, ParameterTypes};
use schema_manager_support::{column, drop_table_if_exists, exec, primary_key, schema_manager};
use servers_support::{On, for_each};
use test_util::TestConnection;

use crate::{schema_manager_support, servers_support, test_util};

/// `$this->constraintName` of the platform.
async fn constraint_name(connection: &Connection) -> &'static str {
    if test_util::instance_of(connection, "OraclePlatform").await {
        "FK1"
    } else {
        "fk1"
    }
}

/// Runs the test on the functional tests' connection and on each server
/// that is named: upstream's CI runs it on every platform.
async fn on_every_platform<F: AsyncFn(TestConnection)>(test: &str, body: F) {
    let connection = test_util::connection().await;
    set_up_on(&connection).await;
    body(connection).await;
    for_each(
        test,
        &[On::PgSql, On::SqlSrv, On::Oracle, On::Db2],
        async |connection| {
            set_up_on(&connection).await;
            body(connection).await;
        },
    )
    .await;
}

/// `setUp()` on the connection.
async fn set_up_on(connection: &Connection) {
    let constraint_name = constraint_name(connection).await;

    // `tearDown()`'s drops, before the test: a server keeps the tables of
    // a failed test.
    drop_table_if_exists(connection, "test_t1").await;
    drop_table_if_exists(connection, "test_t2").await;

    let schema_manager = schema_manager(connection).await;

    let table = Table::editor()
        .set_unquoted_name("test_t1", None)
        .set_columns(vec![column("ref_id", Types::INTEGER).create().unwrap()])
        .create()
        .unwrap();

    schema_manager.create_table(&table).await.unwrap();

    let table2 = Table::editor()
        .set_unquoted_name("test_t2", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    schema_manager.create_table(&table2).await.unwrap();

    if test_util::instance_of(connection, "OraclePlatform").await {
        let sql = format!(
            "ALTER TABLE test_t1 ADD CONSTRAINT {constraint_name} \
             FOREIGN KEY (ref_id) REFERENCES test_t2 (id) \
             DEFERRABLE INITIALLY IMMEDIATE"
        );
        exec(connection, &sql).await;
        return;
    }

    let create_constraint = ForeignKeyConstraint::new(
        ["ref_id"],
        "test_t2",
        ["id"],
        constraint_name,
        PhpArray::new(),
    )
    .unwrap();

    schema_manager
        .create_foreign_key(&create_constraint, "test_t1")
        .await
        .unwrap();

    if test_util::instance_of(connection, "PostgreSQLPlatform").await {
        let sql = format!("ALTER TABLE test_t1 ALTER CONSTRAINT {constraint_name} DEFERRABLE");
        exec(connection, &sql).await;
    }
}

async fn insert(connection: &Connection) -> Result<i64, Exception> {
    connection
        .execute_statement(
            "INSERT INTO test_t1 VALUES (1)",
            &PhpArray::new(),
            &ParameterTypes::new(),
        )
        .await
}

/// `expectConstraintViolation(false)`: a non-deferred violation.
async fn expect_constraint_violation<T: std::fmt::Debug>(
    connection: &Connection,
    result: Result<T, Exception>,
) {
    let e = result.unwrap_err();
    if test_util::instance_of(connection, "SQLServerPlatform").await {
        assert!(
            e.message()
                .to_string_lossy()
                .contains("conflicted with the FOREIGN KEY constraint \"fk1\""),
            "{e}"
        );
        return;
    }
    if test_util::instance_of(connection, "DB2Platform").await {
        // No concrete message is provided
        assert!(e.is_instance_of(Exception::DRIVER_EXCEPTION), "{e}");
        return;
    }
    assert!(
        e.is_instance_of(Exception::FOREIGN_KEY_CONSTRAINT_VIOLATION_EXCEPTION),
        "{e}"
    );
}

#[tokio::test]
async fn testTransactionalViolatesConstraint() {
    on_every_platform("testTransactionalViolatesConstraint", async |connection| {
        expect_constraint_violation(
            &connection,
            connection
                .transactional(async |connection: &Connection| insert(connection).await)
                .await,
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn testTransactionalViolatesConstraintWhileUsingTransactionNesting() {
    on_every_platform(
        "testTransactionalViolatesConstraintWhileUsingTransactionNesting",
        async |connection| {
            assert!(platform_supports_savepoints(&connection).await);

            expect_constraint_violation(
                &connection,
                connection
                    .transactional(async |connection: &Connection| {
                        connection.begin_transaction().await?;

                        match insert(connection).await {
                            Ok(n) => Ok(n),
                            Err(t) => {
                                connection.roll_back().await?;
                                Err(t)
                            }
                        }
                    })
                    .await,
            )
            .await;
        },
    )
    .await;
}

#[tokio::test]
async fn testAutoCommitIsRestoredAfterCommitViolatesDeferredConstraint() {
    let test = "testAutoCommitIsRestoredAfterCommitViolatesDeferredConstraint";
    if std::env::var("DBAL_TEST_OCI_URL").is_ok_and(|url| url.starts_with("pdo")) {
        test_util::mark_test_skipped(
            test,
            "PDO_OCI does not restore auto-commit mode after a failed commit",
        );
        return;
    }
    for_each(test, DEFERRABLE, async |connection| {
        set_up_on(&connection).await;

        connection.begin_transaction().await.unwrap();
        defer_constraint(&connection).await.unwrap();
        insert(&connection).await.unwrap();

        // The violation itself is the other tests' subject.
        let _ = connection.commit().await;

        exec(&connection, "INSERT INTO test_t2 VALUES (1)").await;

        let mut params = connection.get_params().clone();

        if params.get(&Key::from("driver")) == Some(&Value::string("oci8")) {
            let mut driver_options = match params.get(&Key::from("driverOptions")) {
                Some(Value::Array(options)) => options.clone(),
                _ => PhpArray::new(),
            };
            driver_options.insert("exclusive", Value::Bool(true));
            params.insert("driverOptions", Value::Array(driver_options));
        }

        let connection = DriverManager::get_connection(params, None).unwrap();
        let count = connection
            .fetch_one(
                "SELECT COUNT(*) FROM test_t2",
                &PhpArray::new(),
                &ParameterTypes::new(),
            )
            .await;
        connection.close();
        assert!(phpunit_equals(&Value::Int(1), &count.unwrap().unwrap()));
    })
    .await;
}

#[tokio::test]
async fn testInsertViolatesConstraint() {
    on_every_platform("testInsertViolatesConstraint", async |connection| {
        connection.begin_transaction().await.unwrap();

        let result = match insert(&connection).await {
            Ok(n) => Ok(n),
            Err(t) => {
                connection.roll_back().await.unwrap();
                Err(t)
            }
        };
        expect_constraint_violation(&connection, result).await;
    })
    .await;
}

async fn platform_supports_savepoints(connection: &Connection) -> bool {
    schema_manager_support::platform(connection)
        .await
        .supports_savepoints()
}

/// The platforms of `supportsDeferrableConstraints()`.
const DEFERRABLE: &[On] = &[On::PgSql, On::Oracle];

/// `SET CONSTRAINTS "$constraintName" DEFERRED`.
async fn defer_constraint(connection: &Connection) -> Result<i64, Exception> {
    let name = constraint_name(connection).await;
    connection
        .execute_statement(
            &format!("SET CONSTRAINTS \"{name}\" DEFERRED"),
            &PhpArray::new(),
            &ParameterTypes::new(),
        )
        .await
}

/// `expectConstraintViolation(true)`.
async fn expect_deferred_constraint_violation<T: std::fmt::Debug>(
    connection: &Connection,
    result: Result<T, Exception>,
) {
    let e = result.unwrap_err();
    let message = e.message().to_string_lossy();
    if test_util::instance_of(connection, "OraclePlatform").await {
        assert!(
            message.contains("integrity constraint (") && message.contains(".FK1) violated"),
            "{e}"
        );
        return;
    }

    assert!(
        message.contains("violates foreign key constraint \"fk1\""),
        "{e}"
    );
    assert!(
        e.is_instance_of(Exception::FOREIGN_KEY_CONSTRAINT_VIOLATION_EXCEPTION),
        "{e}"
    );
}

#[tokio::test]
async fn testTransactionalViolatesDeferredConstraint() {
    let test = "testTransactionalViolatesDeferredConstraint";
    for_each(test, DEFERRABLE, async |connection| {
        set_up_on(&connection).await;

        let result = connection
            .transactional(async |connection: &Connection| {
                defer_constraint(connection).await?;
                insert(connection).await
            })
            .await;
        expect_deferred_constraint_violation(&connection, result).await;
    })
    .await;
}

#[tokio::test]
async fn testTransactionalViolatesDeferredConstraintWhileUsingTransactionNesting() {
    let test = "testTransactionalViolatesDeferredConstraintWhileUsingTransactionNesting";
    for_each(test, DEFERRABLE, async |connection| {
        set_up_on(&connection).await;
        assert!(platform_supports_savepoints(&connection).await);

        let result = connection
            .transactional(async |connection: &Connection| {
                defer_constraint(connection).await?;
                connection.begin_transaction().await?;
                insert(connection).await?;
                // The nested commit does not check the constraint.
                connection.commit().await.unwrap();
                Ok(())
            })
            .await;
        expect_deferred_constraint_violation(&connection, result).await;
    })
    .await;
}

#[tokio::test]
async fn testCommitViolatesDeferredConstraint() {
    let test = "testCommitViolatesDeferredConstraint";
    for_each(test, DEFERRABLE, async |connection| {
        set_up_on(&connection).await;

        connection.begin_transaction().await.unwrap();
        defer_constraint(&connection).await.unwrap();
        insert(&connection).await.unwrap();

        let result = connection.commit().await;
        expect_deferred_constraint_violation(&connection, result).await;
    })
    .await;
}

#[tokio::test]
async fn testCommitViolatesDeferredConstraintWhileUsingTransactionNesting() {
    let test = "testCommitViolatesDeferredConstraintWhileUsingTransactionNesting";
    for_each(test, DEFERRABLE, async |connection| {
        set_up_on(&connection).await;
        assert!(platform_supports_savepoints(&connection).await);

        connection.begin_transaction().await.unwrap();
        defer_constraint(&connection).await.unwrap();
        connection.begin_transaction().await.unwrap();
        insert(&connection).await.unwrap();
        connection.commit().await.unwrap();

        let result = connection.commit().await;
        expect_deferred_constraint_violation(&connection, result).await;
    })
    .await;
}

#[tokio::test]
async fn testCommitViolatesConstraintWhileUsingTransactionNesting() {
    let test = "testCommitViolatesConstraintWhileUsingTransactionNesting";
    for_each(test, DEFERRABLE, async |connection| {
        set_up_on(&connection).await;
        assert!(platform_supports_savepoints(&connection).await);

        connection.begin_transaction().await.unwrap();
        connection.begin_transaction().await.unwrap();

        let result = insert(&connection).await;
        connection.roll_back().await.unwrap();
        expect_constraint_violation(&connection, result).await;
    })
    .await;
}
