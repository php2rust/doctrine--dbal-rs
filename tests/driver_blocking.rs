//! A query that waits for the database leaves the other tasks of an
//! asynchronous server running (`src/driver/blocking.rs`). PHP has no such
//! test: each of its processes serves one request.
//!
//! Upstream: none

use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::{Connection, DriverManager, ParameterTypes};
use tokio::sync::oneshot;

/// A connection to the `SQLite` file at `path`, which waits up to a second
/// for a lock.
async fn connect(driver: &str, path: &str) -> Connection {
    let mut params = PhpArray::new();
    params.insert("driver", Value::from(driver));
    params.insert("path", Value::from(path));
    let connection = DriverManager::get_connection(params, None).unwrap();
    connection
        .execute_statement(
            "PRAGMA busy_timeout = 1000",
            &PhpArray::new(),
            &ParameterTypes::new(),
        )
        .await
        .unwrap();
    connection
}

/// On a server with one worker thread, a request waits for the lock that
/// another request holds. The other one can only release it if the first
/// one does not hold up the worker.
async fn a_waiting_query_lets_the_other_tasks_run(driver: &str) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("test.db");
    let path = path.to_str().unwrap().to_owned();
    let holder = connect(driver, &path).await;
    holder
        .execute_statement(
            "CREATE TABLE t (id INTEGER)",
            &PhpArray::new(),
            &ParameterTypes::new(),
        )
        .await
        .unwrap();
    holder
        .execute_statement("BEGIN IMMEDIATE", &PhpArray::new(), &ParameterTypes::new())
        .await
        .unwrap();
    let waiting = connect(driver, &path).await;

    let (started, has_started) = oneshot::channel();
    let insert = tokio::spawn(async move {
        started.send(()).unwrap();
        waiting
            .execute_statement(
                "INSERT INTO t VALUES (1)",
                &PhpArray::new(),
                &ParameterTypes::new(),
            )
            .await
    });
    let release = tokio::spawn(async move {
        has_started.await.unwrap();
        holder
            .execute_statement("COMMIT", &PhpArray::new(), &ParameterTypes::new())
            .await
    });

    let (insert, release) = tokio::join!(insert, release);
    assert_eq!(
        (Some(1), true),
        (insert.unwrap().ok(), release.unwrap().is_ok())
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_waiting_pdo_sqlite_query_lets_the_other_tasks_run() {
    a_waiting_query_lets_the_other_tasks_run("pdo_sqlite").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_waiting_sqlite3_query_lets_the_other_tasks_run() {
    a_waiting_query_lets_the_other_tasks_run("sqlite3").await;
}
