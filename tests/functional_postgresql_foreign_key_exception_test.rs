//! Port of tests/Functional/PostgreSQLForeignKeyExceptionTest.php, on a
//! live server: `DBAL_TEST_PGSQL_URL` (without it the test passes with a
//! note). Names and assertions are PHPUnit's; the data provider's rows run
//! in order.
//!
//! Upstream: doctrine/dbal tests/Functional/PostgreSQLForeignKeyExceptionTest.php

use php2rs_compatibility_tools::value::PhpArray;
use php2rs_doctrine_dbal::{Exception, ParameterTypes};
use schema_manager_support::exec;
use servers_support::{On, for_each};

use crate::{schema_manager_support, servers_support};

#[tokio::test]
async fn testReferentialActionViolation() {
    for_each(
        "testReferentialActionViolation",
        &[On::PgSql],
        async |connection| {
            for action in ["RESTRICT", "NO ACTION"] {
                for sql in [
                    "DELETE FROM fk_exception_parent WHERE id = 1",
                    "UPDATE fk_exception_parent SET id = 2 WHERE id = 1",
                ] {
                    connection.begin_transaction().await.unwrap();
                    exec(
                        &connection,
                        "CREATE TABLE fk_exception_parent (id INT PRIMARY KEY)",
                    )
                    .await;
                    exec(
                        &connection,
                        &format!(
                            "CREATE TABLE fk_exception_child \
                             (parent_id INT REFERENCES fk_exception_parent (id) \
                             ON DELETE {action} ON UPDATE {action})"
                        ),
                    )
                    .await;
                    exec(&connection, "INSERT INTO fk_exception_parent VALUES (1)").await;
                    exec(&connection, "INSERT INTO fk_exception_child VALUES (1)").await;

                    let result = connection
                        .execute_statement(sql, &PhpArray::new(), &ParameterTypes::new())
                        .await;
                    connection.roll_back().await.unwrap();

                    let e = result.unwrap_err();
                    assert!(
                        e.is_instance_of(Exception::FOREIGN_KEY_CONSTRAINT_VIOLATION_EXCEPTION),
                        "{action}: {sql}: {e}"
                    );
                }
            }
        },
    )
    .await;
}
