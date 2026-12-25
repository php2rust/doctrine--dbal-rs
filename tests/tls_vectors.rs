//! TLS with the `pdo_pgsql`, `pgsql`, `pdo_mysql` and `mysqli` drivers
//! against what they give in PHP 8.4 (`tests/data/tls.json`,
//! `scripts/record.sh dbal-tls`): the modes and the files, a server with a
//! good certificate, one for another host, an expired one, one signed by
//! itself, one of X.509 version 1, and a server without TLS.
//!
//! The servers are those of `scripts/servers/tls/compose.yaml`, and
//! `scripts/tls-tests.sh` runs these tests in their network.
//! `DBAL_TEST_TLS_CERTS` is the directory of the certificates; without it
//! each test passes with a note.
//!
//! Upstream: none
#![cfg(all(feature = "pgsql", feature = "mysqli", feature = "pdo_mysql"))]

use std::process::Command;
use std::time::Duration;

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::driver::pgsql::{PGSQL_ASSOC, PgSql};
use php2rs_doctrine_dbal::{Connection, DriverManager, Exception};
use serde_json::{Value as Json, json};

use crate::connection_support::{list, no_types, none};

/// The case that a child process runs (see [`in_a_process_of_its_own`]).
const CASE: &str = "DBAL_TEST_TLS_CASE";

fn certificates() -> Option<String> {
    let directory = std::env::var("DBAL_TEST_TLS_CERTS").ok();
    if directory.is_none() {
        eprintln!("skipped: DBAL_TEST_TLS_CERTS is not set");
    }
    directory
}

fn cases() -> Vec<Json> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tls.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn value(json: &Json, certificates: &str) -> Value {
    match json {
        Json::Null => Value::Null,
        Json::Bool(value) => Value::Bool(*value),
        Json::Number(number) => Value::Int(number.as_i64().unwrap()),
        Json::String(text) => Value::string(text.replace("{certs}", certificates)),
        Json::Array(_) => unreachable!("no case has a list"),
        Json::Object(members) => Value::Array(
            members
                .iter()
                .map(|(key, member)| {
                    let key = key
                        .parse()
                        .map_or_else(|_| Key::from(key.as_str()), Key::Int);
                    (key, value(member, certificates))
                })
                .collect(),
        ),
    }
}

/// The recorder's `DEFAULTS`, with the parameters of a case.
fn connection(driver: &str, params: &Json, certificates: &str) -> Connection {
    DriverManager::get_connection(all_params(driver, params, certificates), None).unwrap()
}

fn all_params(driver: &str, params: &Json, certificates: &str) -> PhpArray {
    let (host, port, user) = if driver.contains("pgsql") {
        ("localhost", 5441, "postgres")
    } else {
        ("127.0.0.1", 3341, "root")
    };
    let mut merged = PhpArray::new();
    merged.insert("driver", Value::string(driver));
    merged.insert("host", Value::string(host));
    merged.insert("port", Value::Int(port));
    merged.insert("user", Value::string(user));
    merged.insert("password", Value::string(user));
    merged.insert("dbname", Value::string("doctrine_tests"));
    if let Value::Array(params) = value(params, certificates) {
        for (key, value) in &params {
            merged.insert(key.clone(), value.clone());
        }
    }
    merged
}

/// Whether the connection is encrypted, and its user.
async fn state(driver: &str, connection: &Connection) -> Result<(bool, String), Exception> {
    let one = async |sql: &str, column: i64| {
        let row = connection
            .fetch_numeric(sql, &none(), &no_types())
            .await?
            .unwrap();
        Ok::<_, Exception>(row.get(&Key::Int(column)).unwrap().clone())
    };
    let text = |value: Value| {
        value
            .to_php_string()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    };
    if driver.contains("pgsql") {
        let encrypted = "SELECT ssl FROM pg_stat_ssl WHERE pid = pg_backend_pid()";
        Ok((
            one(encrypted, 0).await?.is_truthy(),
            text(one("SELECT current_user", 0).await?),
        ))
    } else {
        let user = text(one("SELECT CURRENT_USER()", 0).await?);
        Ok((
            !text(one("SHOW SESSION STATUS LIKE 'Ssl_cipher'", 1).await?).is_empty(),
            user.split('@').next().unwrap().to_owned(),
        ))
    }
}

/// The result of a case, as the recorder writes it.
async fn outcome(case: &Json, certificates: &str, is_async: bool) -> Json {
    let driver = case["driver"].as_str().unwrap();
    let mut params = all_params(driver, &case["params"], certificates);
    params.insert("async", Value::Bool(is_async));
    let connection = DriverManager::get_connection(params, None).unwrap();
    match state(driver, &connection).await {
        Ok((encrypted, user)) => json!(["ok", encrypted, user]),
        Err(e) => json!([
            "throws",
            e.class(),
            e.message()
                .to_string_lossy()
                .replace(certificates, "{certs}"),
            e.code(),
            e.sql_state(),
        ]),
    }
}

/// A difference from PHP that docs/differences.md describes: the result of
/// this port, or `None` for a case that must be the same.
fn known_difference(case: &Json) -> Option<Json> {
    // PHP connects, with a good certificate that rustls does not take.
    if case["result"] != json!(["ok", true, "postgres"])
        && case["result"] != json!(["ok", true, "root"])
    {
        return None;
    }
    let params = &case["params"];
    let options = &params["driverOptions"];
    let authority = [&params["sslrootcert"], &params["ssl_ca"], &options["1009"]]
        .iter()
        .find_map(|authority| authority.as_str());
    let verifies = authority.is_some() && options["1014"] != json!(false);
    match params["port"].as_i64()? {
        // X.509 version 1, checked against its authority.
        5446 if verifies && params["sslmode"] == "prefer" => Some(json!(["ok", false, "postgres"])),
        5446 if verifies => Some(json!([
            "throws",
            "Doctrine\\DBAL\\Exception\\ConnectionException",
            "An exception occurred in the driver: SQLSTATE[08006] [7] connection to server at \"db.test\" (127.0.0.1), port 5446 failed: SSL error: certificate verify failed",
            7,
            "08006",
        ])),
        // Signed by itself, and of version 1, with the `mysql` crate.
        3345 | 3346 if verifies => {
            let prefix = if case["driver"] == "pdo_mysql" {
                "SQLSTATE[HY000] [2002] "
            } else {
                ""
            };
            Some(json!([
                "throws",
                "Doctrine\\DBAL\\Exception\\ConnectionException",
                format!(
                    "An exception occurred in the driver: {prefix}Cannot connect to MySQL using SSL"
                ),
                2002,
                "HY000",
            ]))
        }
        _ => None,
    }
}

/// What the `mysql_async` crate cannot do: a list of ciphers, and a
/// certificate of X.509 version 1 even when it is not checked.
fn known_async_difference(case: &Json) -> Option<Json> {
    if case["driver"] != "pdo_mysql" {
        return None;
    }
    let options = &case["params"]["driverOptions"];
    // Without a cipher that OpenSSL knows, the error is PHP's.
    if options["1011"]
        .as_str()
        .is_some_and(|list| list.contains("SHA") || list.contains("HIGH"))
        && options["1011"] != "TLS_AES_128_GCM_SHA256"
    {
        return Some(json!([
            "throws",
            "(unsupported by this port)",
            "MYSQL_ATTR_SSL_CIPHER on a connection with the parameter \"async\"",
            0,
            null,
        ]));
    }
    (case["params"]["port"] == 3346 && case["result"][1] == true).then(|| {
        json!([
            "throws",
            "Doctrine\\DBAL\\Exception\\ConnectionException",
            "An exception occurred in the driver: SQLSTATE[HY000] [2002] Cannot connect to MySQL using SSL",
            2002,
            "HY000",
        ])
    })
}

/// The problem with a case, or `None` when the result is PHP's.
async fn check(index: usize, case: &Json, certificates: &str) -> Option<String> {
    let blocking = check_mode(index, case, certificates, false).await;
    // The PDO drivers of these servers have an async mode.
    let is_pdo = case["driver"]
        .as_str()
        .is_some_and(|driver| driver.starts_with("pdo_"));
    let waiting = if is_pdo {
        check_mode(index, case, certificates, true).await
    } else {
        None
    };
    let problems: Vec<String> = blocking.into_iter().chain(waiting).collect();
    (!problems.is_empty()).then(|| problems.join("\n"))
}

async fn check_mode(
    index: usize,
    case: &Json,
    certificates: &str,
    is_async: bool,
) -> Option<String> {
    let expected = is_async
        .then(|| known_async_difference(case))
        .flatten()
        .or_else(|| known_difference(case))
        .unwrap_or_else(|| case["result"].clone());
    let actual = outcome(case, certificates, is_async).await;
    (actual != expected).then(|| {
        format!(
            "{index} {} {} {} async: {is_async}\n  expected {expected}\n  actual   {actual}",
            case["driver"], case["params"], case["env"]
        )
    })
}

fn has_environment(case: &Json) -> bool {
    case["env"].as_object().is_some_and(|env| !env.is_empty())
}

#[tokio::test]
async fn connections_are_as_in_php() {
    let Some(certificates) = certificates() else {
        return;
    };
    let mut problems = Vec::new();
    for (index, case) in cases().iter().enumerate() {
        if !has_environment(case) {
            problems.extend(check(index, case, &certificates).await);
        }
    }
    assert!(
        problems.is_empty(),
        "{} cases differ:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// The cases that set environment variables: each in a child process, which
/// runs [`in_a_process_of_its_own`].
#[test]
fn the_environment_is_read_as_in_php() {
    let Some(certificates) = certificates() else {
        return;
    };
    for (index, case) in cases().iter().enumerate() {
        if !has_environment(case) {
            continue;
        }
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", "tls_vectors::in_a_process_of_its_own"])
            .env(CASE, index.to_string());
        for (name, value) in case["env"].as_object().unwrap() {
            let value = value.as_str().unwrap();
            child.env(name, value.replace("{certs}", &certificates));
        }
        let output = child.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

#[tokio::test]
async fn in_a_process_of_its_own() {
    let Ok(index) = std::env::var(CASE) else {
        return;
    };
    let index: usize = index.parse().unwrap();
    let problem = check(index, &cases()[index], &certificates().unwrap()).await;
    assert_eq!(problem, None);
}

/// Results larger than a TLS record, and larger than what one read takes.
#[tokio::test]
async fn large_values_pass_an_encrypted_connection() {
    let Some(certificates) = certificates() else {
        return;
    };
    let size = 3_000_000;
    for (driver, params, sql) in [
        (
            "pdo_pgsql",
            json!({"async": true, "sslmode": "verify-full", "sslrootcert": "{certs}/ca.crt"}),
            "SELECT ?::text, length(?)",
        ),
        (
            "pdo_mysql",
            json!({"async": true, "driverOptions": {"1009": "{certs}/ca.crt"}}),
            "SELECT ?, LENGTH(?)",
        ),
        (
            "pdo_pgsql",
            json!({"sslmode": "verify-full", "sslrootcert": "{certs}/ca.crt"}),
            "SELECT ?::text, length(?)",
        ),
        (
            "mysqli",
            json!({"ssl_ca": "{certs}/ca.crt"}),
            "SELECT ?, LENGTH(?)",
        ),
    ] {
        let connection = connection(driver, &params, &certificates);
        let text = Value::string("x".repeat(size));
        let row = connection
            .fetch_numeric(sql, &list([text.clone(), text.clone()]), &no_types())
            .await
            .unwrap()
            .unwrap();
        assert!(row.get(&Key::Int(0)) == Some(&text), "{driver}");
        assert_eq!(
            row.get(&Key::Int(1)),
            Some(&Value::Int(i64::try_from(size).unwrap())),
            "{driver}"
        );
    }
}

/// PHP has no TLS on a Unix socket, and does not go on without it.
#[tokio::test]
async fn mysql_has_no_tls_on_a_unix_socket() {
    for (driver, options, prefix) in [
        (
            "pdo_mysql",
            json!({"driverOptions": {"1009": "ca.crt", "1014": false}}),
            "SQLSTATE[HY000] [2002] ",
        ),
        ("mysqli", json!({"ssl_ca": "ca.crt"}), ""),
        ("mysqli", json!({"driverOptions": {"flags": 2048}}), ""),
    ] {
        let mut params = options;
        params["unix_socket"] = json!("mysqld.sock");
        let error = state(driver, &connection(driver, &params, ""))
            .await
            .unwrap_err();
        assert_eq!(
            error.message().to_string_lossy(),
            format!(
                "An exception occurred in the driver: {prefix}Cannot connect to MySQL using SSL"
            )
        );
        assert_eq!(error.code(), 2002);
    }
}

/// `pg_get_notify()` and the waits read without blocking, or for a time.
#[tokio::test]
#[expect(
    clippy::await_holding_lock,
    reason = "the connection of the lock is not the one that sends"
)]
async fn notifications_pass_an_encrypted_connection() {
    let Some(certificates) = certificates() else {
        return;
    };
    let params = json!({"sslmode": "require"});
    let listener = connection("pgsql", &params, &certificates);
    let sender = connection("pgsql", &params, &certificates);
    let run = async |connection: &Connection, sql: &str| {
        connection
            .execute_statement(sql, &none(), &no_types())
            .await
            .unwrap();
    };
    run(&listener, "LISTEN tls").await;
    let native = listener
        .get_native_connection()
        .await
        .unwrap()
        .downcast::<std::sync::Mutex<PgSql>>()
        .unwrap();
    let mut native = native.lock().unwrap();
    assert!(!native.wait_for_socket(Duration::ZERO).unwrap());
    assert!(!native.wait_for_socket(Duration::from_millis(50)).unwrap());
    assert!(native.get_notify(PGSQL_ASSOC).unwrap().is_none());

    for payload in ["first", "second"] {
        run(&sender, &format!("NOTIFY tls, '{payload}'")).await;
        assert!(native.wait_for_socket(Duration::from_secs(5)).unwrap());
        let notification = native.get_notify(PGSQL_ASSOC).unwrap().unwrap();
        assert_eq!(
            notification.get(&Key::from("payload")),
            Some(&Value::string(payload))
        );
    }
}
