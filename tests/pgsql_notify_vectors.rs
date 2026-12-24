//! The native connection of the pgsql driver (`PgSql`) against what the
//! pgsql extension (libpq) gives in PHP 8.4 on a live `PostgreSQL` server
//! for LISTEN/NOTIFY and an asynchronous query
//! (`tests/data/pgsql_notify.json`, `scripts/record.sh
//! dbal-pgsql-notify`): `pg_get_notify()` in each mode, a notification
//! sent by another connection or by a query of the waiting one,
//! `pg_consume_input()`, `pg_connection_status()`, `pg_get_pid()`, a wait
//! on `pg_socket()`, `pg_send_query()` and `pg_get_result()`, a backend
//! that the server terminates, and `pg_close()`.
//!
//! The server is `DBAL_TEST_PGSQL_URL` (the `pgsql` feature; the cases
//! run on the pgsql driver whatever driver the URL names). Without the
//! variable each test passes with a note. A query that PHP runs with
//! `pg_query()` runs through DBAL here; its values are text, which both
//! give alike.
//!
//! Upstream: none
#![cfg(feature = "pgsql")]

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use connection_support::{no_types, none};
use php2rs_compatibility_tools::value::vectors::decode;
use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::driver::pgsql::{
    PGSQL_ASSOC, PGSQL_BOTH, PGSQL_CONNECTION_OK, PGSQL_NUM, PgSql,
};
use php2rs_doctrine_dbal::{Connection, DriverManager, Exception};

use crate::{connection_support, pgsql_support};

type Outcome = Result<Value, Exception>;

/// The recorded steps of a case.
fn recorded(case: &str) -> Vec<serde_json::Value> {
    static DATA: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    let data = DATA.get_or_init(|| {
        let json = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/pgsql_notify.json"
        ))
        .expect("tests/data/pgsql_notify.json");
        serde_json::from_str(&json).expect("JSON")
    });
    data["cases"][case].as_array().expect("case").clone()
}

/// A connection of its own on the pgsql driver, and its native
/// connection.
async fn connect(params: &PhpArray) -> (Connection, Arc<Mutex<PgSql>>) {
    let mut params = params.clone();
    params.insert("driver", Value::string("pgsql"));
    let connection = DriverManager::get_connection(params, None).unwrap();
    let native = connection
        .get_native_connection()
        .await
        .unwrap()
        .downcast::<Mutex<PgSql>>()
        .unwrap();
    (connection, native)
}

fn lock(native: &Mutex<PgSql>) -> MutexGuard<'_, PgSql> {
    native.lock().unwrap()
}

/// What PHP's process IDs are written as: `<own pid>`, `<sender pid>` or
/// `<pid>`.
struct Pids {
    own: i64,
    sender: i64,
}

impl Pids {
    fn mask(&self, value: Value) -> Value {
        match value {
            Value::Int(pid) if pid > 1 => Value::string(if pid == self.own {
                "<own pid>"
            } else if pid == self.sender {
                "<sender pid>"
            } else {
                "<pid>"
            }),
            Value::Array(array) => Value::Array(
                array
                    .iter()
                    .map(|(key, value)| (key.clone(), self.mask(value.clone())))
                    .collect(),
            ),
            other => other,
        }
    }
}

/// `pg_get_notify()`'s `array|false`.
fn notify(native: &Mutex<PgSql>, mode: i64) -> Outcome {
    Ok(lock(native)
        .get_notify(mode)?
        .map_or(Value::Bool(false), Value::Array))
}

/// `pg_fetch_row()` of a query DBAL runs: the first row, or `false`.
async fn fetch_row(connection: &Connection, sql: &str) -> Outcome {
    Ok(connection
        .fetch_numeric(sql, &none(), &no_types())
        .await?
        .map_or(Value::Bool(false), Value::Array))
}

/// `pg_query($c, $sql) !== false` (a statement whose result is unused).
async fn query(connection: &Connection, sql: &str) -> Outcome {
    connection
        .execute_statement(sql, &none(), &no_types())
        .await
        .map(|_| Value::Bool(true))
}

fn list(values: impl IntoIterator<Item = Value>) -> Value {
    Value::Array(PhpArray::list(values))
}

/// Compares each step with its recording.
fn assert_steps(case: &str, pids: &Pids, actual: Vec<Outcome>) {
    let expected = recorded(case);
    assert_eq!(expected.len(), actual.len(), "{case}: the number of steps");
    let mut failures = Vec::new();
    for (index, (expected, actual)) in expected.iter().zip(actual).enumerate() {
        match (expected[0].as_str(), actual) {
            (Some("throws"), Err(e)) => {
                let message = e.message().to_string_lossy().into_owned();
                if e.class() != expected[1] || message != expected[2] {
                    failures.push(format!(
                        "step {index}: expected {expected}, got {} {message:?}",
                        e.class()
                    ));
                }
            }
            (Some("throws"), Ok(value)) => {
                failures.push(format!("step {index}: expected {expected}, got {value:?}"));
            }
            (_, Ok(value)) => {
                let expected = decode(expected).expect("typed value");
                let value = pids.mask(value);
                if !expected.identical(&value) {
                    failures.push(format!(
                        "step {index}: expected {expected:?}, got {value:?}"
                    ));
                }
            }
            (_, Err(e)) => failures.push(format!("step {index}: expected {expected}, got {e:?}")),
        }
    }
    assert!(failures.is_empty(), "{case}:\n{}", failures.join("\n"));
}

const LISTEN: &str = "LISTEN \"queue_table\"";

#[tokio::test]
#[expect(
    clippy::vec_init_then_push,
    reason = "one step at a time: each step's lock is released before the next takes it"
)]
async fn idle() {
    let Some(live) = pgsql_support::pgsql("idle").await else {
        return;
    };
    let (_connection, own) = connect(live.get_params()).await;
    let pids = Pids {
        own: lock(&own).get_pid().unwrap(),
        sender: 0,
    };
    let mut steps = Vec::new();
    steps.push(notify(&own, PGSQL_ASSOC));
    steps.push(notify(&own, PGSQL_ASSOC));
    steps.push(notify(&own, 0));
    steps.push(
        lock(&own)
            .connection_status()
            .map(|status| Value::Bool(status == PGSQL_CONNECTION_OK)),
    );
    steps.push(lock(&own).consume_input().map(Value::Bool));
    steps.push(lock(&own).get_pid().map(|pid| Value::Bool(pid > 0)));
    assert_steps("idle", &pids, steps);
}

#[tokio::test]
async fn fromSender() {
    let Some(live) = pgsql_support::pgsql("fromSender").await else {
        return;
    };
    let (connection, own) = connect(live.get_params()).await;
    let (sender, sender_native) = connect(live.get_params()).await;
    let pids = Pids {
        own: lock(&own).get_pid().unwrap(),
        sender: lock(&sender_native).get_pid().unwrap(),
    };
    let mut steps = vec![
        query(&connection, LISTEN).await,
        query(&sender, "SELECT pg_notify('queue_table', 'default')").await,
        query(&sender, "NOTIFY \"queue_table\"").await,
    ];
    std::thread::sleep(Duration::from_millis(200));
    steps.push(notify(&own, PGSQL_ASSOC));
    steps.push(notify(&own, PGSQL_ASSOC));
    steps.push(notify(&own, PGSQL_ASSOC));
    assert_steps("from_sender", &pids, steps);
}

#[tokio::test]
async fn modes() {
    let Some(live) = pgsql_support::pgsql("modes").await else {
        return;
    };
    let (connection, own) = connect(live.get_params()).await;
    let (sender, sender_native) = connect(live.get_params()).await;
    let pids = Pids {
        own: lock(&own).get_pid().unwrap(),
        sender: lock(&sender_native).get_pid().unwrap(),
    };
    let mut steps = vec![query(&connection, LISTEN).await];
    for payload in ["a", "b", "c"] {
        steps.push(
            query(
                &sender,
                &format!("SELECT pg_notify('queue_table', '{payload}')"),
            )
            .await,
        );
    }
    std::thread::sleep(Duration::from_millis(200));
    // pg_get_notify()'s default mode is PGSQL_ASSOC.
    steps.push(notify(&own, PGSQL_ASSOC));
    steps.push(notify(&own, PGSQL_NUM));
    steps.push(notify(&own, PGSQL_BOTH));
    assert_steps("modes", &pids, steps);
}

#[tokio::test]
async fn duringQuery() {
    let Some(live) = pgsql_support::pgsql("duringQuery").await else {
        return;
    };
    let (connection, own) = connect(live.get_params()).await;
    let (sender, sender_native) = connect(live.get_params()).await;
    let pids = Pids {
        own: lock(&own).get_pid().unwrap(),
        sender: lock(&sender_native).get_pid().unwrap(),
    };
    let mut steps = vec![
        query(&connection, LISTEN).await,
        fetch_row(
            &connection,
            "SELECT '1'::text FROM (SELECT pg_notify('queue_table', 'own')) AS n",
        )
        .await,
        query(&sender, "SELECT pg_notify('queue_table', 'sender')").await,
    ];
    std::thread::sleep(Duration::from_millis(200));
    steps.push(fetch_row(&connection, "SELECT '2'::text").await);
    steps.push(notify(&own, PGSQL_ASSOC));
    steps.push(notify(&own, PGSQL_ASSOC));
    steps.push(notify(&own, PGSQL_ASSOC));
    assert_steps("during_query", &pids, steps);
}

/// `pg_get_result()`'s `PgSql\Result|false`.
fn get_result(native: &Mutex<PgSql>) -> Outcome {
    Ok(lock(native)
        .get_result()?
        .map_or(Value::Bool(false), |_| Value::string("<result>")))
}

#[tokio::test]
async fn wait() {
    let Some(live) = pgsql_support::pgsql("wait").await else {
        return;
    };
    let (connection, own) = connect(live.get_params()).await;
    let (_sender, sender) = connect(live.get_params()).await;
    let pids = Pids {
        own: lock(&own).get_pid().unwrap(),
        sender: lock(&sender).get_pid().unwrap(),
    };
    let mut steps = vec![query(&connection, LISTEN).await];
    // stream_select()'s count of ready streams.
    let select = |timeout| {
        lock(&own)
            .wait_for_socket(timeout)
            .map(|ready| Value::Int(i64::from(ready)))
    };
    steps.push(select(Duration::from_millis(100)));
    lock(&sender)
        .send_query("SELECT pg_sleep(0.3); SELECT pg_notify('queue_table', 'default')")
        .unwrap();
    let started = Instant::now();
    let ready = select(Duration::from_secs(10));
    let elapsed = started.elapsed().as_secs_f64();
    steps.push(ready.map(|ready| {
        list([
            ready,
            Value::Bool(elapsed >= 0.25),
            Value::Bool(elapsed < 5.0),
        ])
    }));
    steps.push(notify(&own, PGSQL_ASSOC));
    steps.push(get_result(&sender));
    steps.push(get_result(&sender));
    steps.push(get_result(&sender));
    assert_steps("wait", &pids, steps);
}

#[tokio::test]
async fn sendQuery() {
    let Some(live) = pgsql_support::pgsql("sendQuery").await else {
        return;
    };
    let (connection, own) = connect(live.get_params()).await;
    let pids = Pids {
        own: lock(&own).get_pid().unwrap(),
        sender: 0,
    };
    let started = Instant::now();
    let sent = lock(&own)
        .send_query("SELECT pg_sleep(0.3); SELECT '1'::text; SELECT * FROM no_table; SELECT 2");
    let fast = started.elapsed() < Duration::from_millis(250);
    let mut steps = vec![sent.map(|sent| list([Value::Bool(sent), Value::Bool(fast)]))];
    steps.push(lock(&own).send_query("SELECT 3").map(Value::Bool));
    for _ in 0..2 {
        steps.push(lock(&own).get_result().and_then(|result| {
            Ok(match result {
                Some(mut result) => result
                    .fetch_numeric()?
                    .map_or(Value::Bool(false), Value::Array),
                None => Value::Bool(false),
            })
        }));
    }
    steps.push(get_result(&own));
    steps.push(get_result(&own));
    steps.push(fetch_row(&connection, "SELECT '4'::text").await);
    assert_steps("send_query", &pids, steps);
}

#[tokio::test]
async fn terminated() {
    let Some(live) = pgsql_support::pgsql("terminated").await else {
        return;
    };
    let (connection, own) = connect(live.get_params()).await;
    let (sender, sender_native) = connect(live.get_params()).await;
    let pids = Pids {
        own: lock(&own).get_pid().unwrap(),
        sender: lock(&sender_native).get_pid().unwrap(),
    };
    let mut steps = vec![
        query(&connection, LISTEN).await,
        query(
            &sender,
            &format!("SELECT pg_terminate_backend({}, 5000)", pids.own),
        )
        .await,
    ];
    std::thread::sleep(Duration::from_millis(100));
    steps.push(lock(&own).consume_input().map(Value::Bool));
    steps.push(lock(&own).connection_status().map(Value::Int));
    steps.push(notify(&own, PGSQL_ASSOC));
    steps.push(lock(&own).connection_status().map(Value::Int));
    steps.push(lock(&own).consume_input().map(Value::Bool));
    assert_steps("terminated", &pids, steps);
}

#[tokio::test]
async fn closed() {
    let Some(live) = pgsql_support::pgsql("closed").await else {
        return;
    };
    let (connection, own) = connect(live.get_params()).await;
    let pids = Pids {
        own: lock(&own).get_pid().unwrap(),
        sender: 0,
    };
    let mut steps = Vec::new();
    steps.push(lock(&own).close().map(Value::Bool));
    steps.push(lock(&own).close().map(Value::Bool));
    steps.push(notify(&own, PGSQL_ASSOC));
    steps.push(lock(&own).connection_status().map(Value::Int));
    steps.push(lock(&own).consume_input().map(Value::Bool));
    steps.push(lock(&own).get_pid().map(Value::Int));
    steps.push(
        lock(&own)
            .wait_for_socket(Duration::ZERO)
            .map(|ready| Value::Int(i64::from(ready))),
    );
    steps.push(lock(&own).send_query("SELECT 1").map(Value::Bool));
    steps.push(get_result(&own));
    steps.push(fetch_row(&connection, "SELECT 1").await);
    assert_steps("closed", &pids, steps);
}
