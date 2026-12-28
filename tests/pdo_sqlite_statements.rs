//! The statement that a prepare keeps for its execution.
//!
//! Upstream: none

use std::sync::Arc;

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::driver::pdo_sqlite::Driver;
use php2rs_doctrine_dbal::driver::{Connection, Driver as _};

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
