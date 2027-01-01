//! The statement that a prepare keeps for its execution.
//!
//! Upstream: none

use std::sync::Arc;

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::ParameterType;
use php2rs_doctrine_dbal::driver::pdo_sqlite::Driver;
use php2rs_doctrine_dbal::driver::{Connection, Driver as _};
use tempfile::TempDir;

async fn connection() -> Arc<dyn Connection> {
    let mut params = PhpArray::new();
    params.insert("memory", Value::Bool(true));
    let connection = Driver::new().connect(&params).await.unwrap();
    connection
        .exec("CREATE TABLE t (a); INSERT INTO t VALUES (1)")
        .await
        .unwrap();
    connection
}

fn names(row: Option<PhpArray>) -> Vec<Key> {
    row.unwrap().keys().cloned().collect()
}

#[tokio::test]
async fn the_same_sql_sees_a_new_column() {
    let connection = connection().await;
    connection.query("SELECT * FROM t").await.unwrap();
    connection
        .exec("ALTER TABLE t ADD COLUMN b DEFAULT 2")
        .await
        .unwrap();

    let mut result = connection.query("SELECT * FROM t").await.unwrap();

    assert_eq!(
        names(result.fetch_associative().unwrap()),
        [Key::from("a"), Key::from("b")]
    );
}

#[tokio::test]
async fn two_prepared_statements_keep_their_columns() {
    let connection = connection().await;
    let mut first = connection.prepare("SELECT a AS x FROM t").await.unwrap();
    let mut second = connection.prepare("SELECT a AS y FROM t").await.unwrap();

    let mut first = first.execute().await.unwrap();
    let mut second = second.execute().await.unwrap();

    assert_eq!(names(first.fetch_associative().unwrap()), [Key::from("x")]);
    assert_eq!(names(second.fetch_associative().unwrap()), [Key::from("y")]);
}

#[tokio::test]
async fn only_the_first_statement_runs() {
    let connection = connection().await;

    let mut result = connection
        .query("SELECT a FROM t; SELECT nothing FROM nowhere")
        .await
        .unwrap();

    assert_eq!(names(result.fetch_associative().unwrap()), [Key::from("a")]);
}

/// The names of the columns of `t`, read with the same SQL each time.
async fn columns(connection: &Arc<dyn Connection>) -> Vec<Key> {
    let mut result = connection.query("SELECT * FROM t").await.unwrap();
    names(result.fetch_associative().unwrap())
}

/// The columns of `t` after a statement, and not those that were kept before.
async fn columns_after(connection: &Arc<dyn Connection>, change: &str) -> Vec<Key> {
    columns(connection).await;
    connection.query(change).await.unwrap();
    columns(connection).await
}

#[tokio::test]
async fn a_statement_adds_a_column() {
    let connection = connection().await;
    let found = columns_after(&connection, "ALTER TABLE t ADD COLUMN b DEFAULT 2").await;
    assert_eq!(found, [Key::from("a"), Key::from("b")]);
}

#[tokio::test]
async fn a_temporary_table_hides_the_table() {
    let connection = connection().await;
    let found = columns_after(&connection, "CREATE TEMP TABLE t AS SELECT 1 AS c").await;
    assert_eq!(found, [Key::from("c")]);
}

#[tokio::test]
async fn a_setting_changes_the_names() {
    let connection = connection().await;
    let short = "PRAGMA short_column_names = OFF";
    connection.query(short).await.unwrap();
    let found = columns_after(&connection, "PRAGMA full_column_names = ON").await;
    assert_eq!(found, [Key::from("t.a")]);
}

#[tokio::test]
async fn a_rolled_back_column_is_gone() {
    let connection = connection().await;
    connection.begin_transaction().await.unwrap();
    let change = "ALTER TABLE t ADD COLUMN b DEFAULT 2";
    connection.exec(change).await.unwrap();
    columns(&connection).await;

    connection.roll_back().await.unwrap();

    assert_eq!(columns(&connection).await, [Key::from("a")]);
}

#[tokio::test]
async fn a_column_from_another_connection_is_seen() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("test.sqlite");
    let mut params = PhpArray::new();
    params.insert("path", Value::from(path.to_str().unwrap()));
    let connection = Driver::new().connect(&params).await.unwrap();
    let other = Driver::new().connect(&params).await.unwrap();
    let make = "CREATE TABLE t (a); INSERT INTO t VALUES (1)";
    connection.exec(make).await.unwrap();
    columns(&connection).await;

    let change = "ALTER TABLE t ADD COLUMN b DEFAULT 2";
    other.exec(change).await.unwrap();

    let expected = [Key::from("a"), Key::from("b")];
    assert_eq!(columns(&connection).await, expected);
}

#[tokio::test]
async fn a_kept_statement_takes_new_values() {
    let connection = connection().await;
    let sql = "SELECT a FROM t WHERE a = :a";
    let mut found = Vec::new();

    for value in [1, 2, 1] {
        let mut statement = connection.prepare(sql).await.unwrap();
        let name = Key::from(":a");
        let integer = ParameterType::Integer;
        statement.bind_value(&name, value.into(), integer).unwrap();
        let mut result = statement.execute().await.unwrap();
        found.push(result.fetch_numeric().unwrap().is_some());
    }

    assert_eq!(found, [true, false, true]);
}

/// Two connections to one file with the table `t`. The second one does not
/// wait for a lock.
async fn connections(folder: &TempDir) -> [Arc<dyn Connection>; 2] {
    let path = folder.path().join("test.sqlite");
    let mut params = PhpArray::new();
    params.insert("path", Value::from(path.to_str().unwrap()));
    let connection = Driver::new().connect(&params).await.unwrap();
    let other = Driver::new().connect(&params).await.unwrap();
    connection.exec("CREATE TABLE t (a)").await.unwrap();
    other.exec("PRAGMA busy_timeout = 0").await.unwrap();
    [connection, other]
}

#[tokio::test]
async fn a_prepare_in_a_transaction_takes_no_lock() {
    let folder = tempfile::tempdir().unwrap();
    let [connection, other] = connections(&folder).await;
    let sql = "INSERT INTO t VALUES (1)";

    connection.begin_transaction().await.unwrap();
    let _statement = connection.prepare(sql).await.unwrap();

    assert!(other.exec(sql).await.is_ok());
}

#[tokio::test]
async fn a_known_statement_in_a_transaction_takes_no_lock() {
    let folder = tempfile::tempdir().unwrap();
    let [connection, other] = connections(&folder).await;
    let sql = "INSERT INTO t VALUES (1)";
    connection.query(sql).await.unwrap();

    connection.begin_transaction().await.unwrap();
    let _statement = connection.prepare(sql).await.unwrap();

    assert!(other.exec(sql).await.is_ok());
}
