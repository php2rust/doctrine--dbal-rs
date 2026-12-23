//! The servers of a functional test that upstream skips on the default
//! connection (`pdo_sqlite` in memory, or `MySQL`): the test runs once on
//! each server it names whose variable is set, one after the other, and
//! passes with a note on stderr when none is.
//!
//! Upstream: none
#![allow(dead_code)]

use crate::test_util::TestConnection;
use crate::{db2_support, mysql_support, oci_support, pgsql_support, sqlsrv_support};

/// A database server of upstream's CI matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum On {
    /// `DBAL_TEST_MYSQL_URL` (`MySQL` or `MariaDB`).
    MySql,
    /// `DBAL_TEST_PGSQL_URL`.
    PgSql,
    /// `DBAL_TEST_SQLSRV_URL`.
    SqlSrv,
    /// `DBAL_TEST_OCI_URL`.
    Oracle,
    /// `DBAL_TEST_DB2_URL`.
    Db2,
}

/// `TestUtil::getConnection()` on the server, or `None` when its variable
/// is not set.
pub async fn connection(test: &str, server: On) -> Option<TestConnection> {
    match server {
        On::MySql => mysql_support::mysql(test).await,
        On::PgSql => pgsql_support::pgsql(test).await,
        On::SqlSrv => sqlsrv_support::sqlsrv(test).await,
        On::Oracle => oci_support::oci_connection(test).await,
        On::Db2 => db2_support::db2_connection(test).await,
    }
}

/// Runs the test on each of the servers.
pub async fn for_each<F: AsyncFn(TestConnection)>(test: &str, servers: &[On], body: F) {
    for server in servers {
        if let Some(connection) = connection(test, *server).await {
            body(connection).await;
        }
    }
}
