//! Port of tests/Functional/UniqueConstraintViolationsTest.php at
//! doctrine/dbal 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server). Names and assertions are PHPUnit's. The tests on deferred
//! constraints and `testCommitViolatesConstraintWhileUsingTransactionNesting`,
//! which upstream skips on `SQLite` and `MySQL`, run on `PostgreSQL` and
//! Oracle (`tests/servers_support`). `tearDown()`'s drop runs before each
//! test.
//!
//! Upstream: doctrine/dbal tests/Functional/UniqueConstraintViolationsTest.php

use php2rs_compatibility_tools::value::PhpArray;
use php2rs_doctrine_dbal::schema::{AbstractSchemaManager, Table, UniqueConstraint};
use php2rs_doctrine_dbal::types::Types;
use php2rs_doctrine_dbal::{Connection, Exception, ParameterTypes};
use schema_manager_support::{column, drop_table_if_exists, exec, schema_manager};
use servers_support::{On, for_each};
use test_util::TestConnection;

use crate::{schema_manager_support, servers_support, test_util};

/// `$this->constraintName` of the platform.
async fn constraint_name(connection: &Connection) -> &'static str {
    if test_util::instance_of(connection, "OraclePlatform").await {
        "C1_UNIQUE"
    } else {
        "c1_unique"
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

    // `tearDown()`'s drop, before the test: a server keeps the table of a
    // failed test.
    drop_table_if_exists(connection, "unique_constraint_violations").await;

    let schema_manager = schema_manager(connection).await;

    let table = Table::editor()
        .set_unquoted_name("unique_constraint_violations", None)
        .set_columns(vec![
            column("unique_field", Types::INTEGER).create().unwrap(),
        ])
        .create()
        .unwrap();

    schema_manager.create_table(&table).await.unwrap();

    if test_util::instance_of(connection, "OraclePlatform").await
        || test_util::instance_of(connection, "PostgreSQLPlatform").await
    {
        let create_constraint = format!(
            "ALTER TABLE unique_constraint_violations \
             ADD CONSTRAINT {constraint_name} UNIQUE (unique_field) DEFERRABLE INITIALLY IMMEDIATE"
        );
        exec(connection, &create_constraint).await;
    } else if test_util::is_sqlite(connection).await {
        let create_constraint = format!(
            "CREATE UNIQUE INDEX {constraint_name} ON unique_constraint_violations(unique_field)"
        );
        exec(connection, &create_constraint).await;
    } else {
        let create_constraint = UniqueConstraint::editor()
            .set_unquoted_name(constraint_name)
            .set_unquoted_column_names(&["unique_field"])
            .create()
            .unwrap();
        schema_manager
            .create_unique_constraint(&create_constraint, "unique_constraint_violations")
            .await
            .unwrap();
    }

    exec(
        connection,
        "INSERT INTO unique_constraint_violations VALUES (1)",
    )
    .await;
}

async fn insert(connection: &Connection) -> Result<i64, Exception> {
    connection
        .execute_statement(
            "INSERT INTO unique_constraint_violations VALUES (1)",
            &PhpArray::new(),
            &ParameterTypes::new(),
        )
        .await
}

/// `expectUniqueConstraintViolation(false)`.
async fn expect_unique_constraint_violation<T: std::fmt::Debug>(
    connection: &Connection,
    result: Result<T, Exception>,
) {
    let e = result.unwrap_err();
    if test_util::instance_of(connection, "SQLServerPlatform").await {
        assert!(
            e.message()
                .to_string_lossy()
                .contains("Violation of UNIQUE KEY constraint 'c1_unique'"),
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
        e.is_instance_of(Exception::UNIQUE_CONSTRAINT_VIOLATION_EXCEPTION),
        "{e}"
    );
}

#[tokio::test]
async fn testTransactionalViolatesConstraint() {
    on_every_platform("testTransactionalViolatesConstraint", async |connection| {
        expect_unique_constraint_violation(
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
            assert!(
                schema_manager_support::platform(&connection)
                    .await
                    .supports_savepoints()
            );

            expect_unique_constraint_violation(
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
        expect_unique_constraint_violation(&connection, result).await;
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

/// `expectUniqueConstraintViolation(true)`.
async fn expect_deferred_unique_constraint_violation<T: std::fmt::Debug>(
    connection: &Connection,
    result: Result<T, Exception>,
) {
    let e = result.unwrap_err();
    let message = e.message().to_string_lossy();
    if test_util::instance_of(connection, "OraclePlatform").await {
        assert!(
            message.contains("unique constraint (") && message.contains(".C1_UNIQUE) violated"),
            "{e}"
        );
        return;
    }

    assert!(
        message.contains("duplicate key value violates unique constraint \"c1_unique\""),
        "{e}"
    );
    assert!(
        e.is_instance_of(Exception::UNIQUE_CONSTRAINT_VIOLATION_EXCEPTION),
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
        expect_deferred_unique_constraint_violation(&connection, result).await;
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
        expect_deferred_unique_constraint_violation(&connection, result).await;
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
        expect_deferred_unique_constraint_violation(&connection, result).await;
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
        expect_deferred_unique_constraint_violation(&connection, result).await;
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
        expect_unique_constraint_violation(&connection, result).await;
    })
    .await;
}
