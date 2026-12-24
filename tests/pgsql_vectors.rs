//! The pgsql driver (on the libpq calls of `pdo_pgsql`) against what the
//! pgsql extension (libpq) gives through DBAL in PHP 8.4 on a live
//! `PostgreSQL` server (`tests/data/pgsql.json`, `scripts/record.sh
//! dbal-pgsql`): the binding of each value with each parameter type,
//! value types, errors and their conversion, the results left on the
//! connection by several statements, `rowCount()`, `columnCount()`,
//! `free()`, `lastInsertId()`, `quote()`, column names, bound parameters,
//! transactions and the driver's connection parameters.
//!
//! The server is `DBAL_TEST_PGSQL_URL` (the `pgsql` feature; the cases
//! run on the pgsql driver whatever driver the URL names). Without the
//! variable each test passes with a note. The name of a prepared
//! statement is compared as `dbal<id>`, as recorded, and the server in a
//! connection error as `<server>` (the oracle reached the server through
//! Docker's host name).
//!
//! Upstream: none
#![cfg(feature = "pgsql")]

use connection_support::{no_types, none, text};
use php2rs_compatibility_tools::value::vectors::decode;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::driver::pgsql;
use php2rs_doctrine_dbal::{Connection, DriverManager, Exception, ParameterType};

use crate::{connection_support, pgsql_support, test_util};

thread_local! {
    static FAILURES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Fails the test with every case that differed.
fn report() {
    let failures = FAILURES.with(|failures| std::mem::take(&mut *failures.borrow_mut()));
    assert!(
        failures.is_empty(),
        "{} cases differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// A message as compared: each `dbal<hex>.<digits>` statement name as
/// `dbal<id>`, and the server of a connection error as `<server>`.
fn normalize(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(start) = rest.find("dbal") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 4..];
        let hex = after
            .find(|c: char| !c.is_ascii_hexdigit())
            .unwrap_or(after.len());
        let tail = &after[hex..];
        let digits = tail
            .strip_prefix('.')
            .map(|t| t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len()));
        match digits {
            Some(digits) if hex > 0 && digits > 0 => {
                out.push_str("dbal<id>");
                rest = &tail[1 + digits..];
            }
            _ => {
                out.push_str("dbal");
                rest = after;
            }
        }
    }
    out.push_str(rest);

    let marker = "connection to server at ";
    if let Some(start) = out.find(marker)
        && let Some(end) = out[start..].find(" failed: ")
    {
        out.replace_range(start + marker.len()..start + end, "<server>");
    }
    out
}

/// `connection_support::assert_outcome` with the messages normalized,
/// noted in `FAILURES` so that a test reports every case that differs.
fn assert_outcome(context: &str, expected: &serde_json::Value, actual: Result<Value, Exception>) {
    let failure = |message: String| {
        FAILURES.with(|failures| failures.borrow_mut().push(format!("{context}: {message}")));
    };
    match (expected[0].as_str(), actual) {
        (Some("ok"), Ok(value)) => {
            let expected = decode(&expected[1]).expect("typed value");
            if !expected.identical(&value) {
                failure(format!("expected {expected:?}, got {value:?}"));
            }
        }
        (Some("throws"), Err(e)) => {
            let mut differences = Vec::new();
            if e.class() != expected[1].as_str().unwrap() {
                differences.push(format!("class {} / {}", expected[1], e.class()));
            }
            let message = normalize(&e.message().to_string_lossy());
            let expected_message = normalize(&text(&expected[2]));
            if message != expected_message {
                differences.push(format!("message {expected_message:?} / {message:?}"));
            }
            if e.code() != expected[3].as_i64().unwrap() {
                differences.push(format!("code {} / {}", expected[3], e.code()));
            }
            if e.sql_state() != expected[4].as_str() {
                differences.push(format!("sqlstate {} / {:?}", expected[4], e.sql_state()));
            }
            let previous = expected[5].as_array().unwrap();
            match (previous.first(), e.previous()) {
                (Some(first), Some(actual)) => {
                    if actual.class() != first[0].as_str().unwrap() {
                        differences.push(format!(
                            "previous class {} / {}",
                            first[0],
                            actual.class()
                        ));
                    }
                    let message = normalize(&actual.message().to_string_lossy());
                    let expected_message = normalize(&text(&first[1]));
                    if message != expected_message {
                        differences.push(format!(
                            "previous message {expected_message:?} / {message:?}"
                        ));
                    }
                }
                (None, None) => {}
                (first, actual) => differences.push(format!("previous {first:?} / {actual:?}")),
            }
            let query = e.query().map(|query| query.get_sql().to_owned());
            let expected_query = expected[6].as_str().map(|_| text(&expected[6]));
            if query != expected_query {
                differences.push(format!("query {expected_query:?} / {query:?}"));
            }
            if !differences.is_empty() {
                failure(differences.join("; "));
            }
        }
        (_, actual) => failure(format!("expected {expected}, got {actual:?}")),
    }
}

fn rows(rows: Vec<PhpArray>) -> Value {
    Value::Array(PhpArray::list(rows.into_iter().map(Value::Array)))
}

fn parameter_type(json: &serde_json::Value) -> ParameterType {
    assert_eq!(json[0], "enum");
    ParameterType::from_name(json[2].as_str().unwrap()).unwrap()
}

/// The server's connection (holding the test lock) and the recorded
/// cases, or `None` without `DBAL_TEST_PGSQL_URL`.
async fn server(test: &str) -> Option<(test_util::TestConnection, &'static serde_json::Value)> {
    static DATA: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    let live = pgsql_support::pgsql(test).await?;
    let data = DATA.get_or_init(|| {
        let json = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/pgsql.json"
        ))
        .expect("tests/data/pgsql.json");
        serde_json::from_str(&json).expect("JSON")
    });
    Some((live, data))
}

/// A fresh connection with the parameters (`DriverManager::getConnection()`),
/// on the pgsql driver whatever driver the URL names.
fn fresh(params: &PhpArray) -> Connection {
    let mut params = params.clone();
    params.insert("driver", Value::string("pgsql"));
    DriverManager::get_connection(params, None).unwrap()
}

fn texts(json: &serde_json::Value) -> Vec<String> {
    json.as_array().unwrap().iter().map(text).collect()
}

async fn set_up(connection: &Connection, setup: &[String]) -> Result<(), Exception> {
    for statement in setup {
        connection
            .execute_statement(statement, &none(), &no_types())
            .await?;
    }
    Ok(())
}

#[tokio::test]
async fn bindingMatrix() {
    let Some((live, data)) = server("bindingMatrix").await else {
        return;
    };
    let connection = fresh(live.get_params());
    for case in data["bind"].as_array().unwrap() {
        let type_ = parameter_type(&case[0]);
        let value = decode(&case[1]).unwrap();
        let outcome = async {
            let mut statement = connection
                .prepare("SELECT ?::text, ?::text IS NULL")
                .await?;
            statement.bind_value(1, value.clone(), type_)?;
            statement.bind_value(2, value.clone(), type_)?;
            let row = statement.execute_query().await?.fetch_numeric()?;
            Ok::<_, Exception>(row.map_or(Value::Bool(false), Value::Array))
        }
        .await;
        assert_outcome(&format!("{type_:?} {value:?}"), &case[2], outcome);
    }
    report();
}

#[tokio::test]
async fn fetchedValues() {
    let Some((live, data)) = server("fetchedValues").await else {
        return;
    };
    let params = live.get_params();
    for case in data["fetched"].as_array().unwrap() {
        let setup = texts(&case[0]);
        let sql = text(&case[1]);
        let connection = fresh(params);
        let outcome = async {
            set_up(&connection, &setup).await?;
            Ok(rows(
                connection
                    .execute_query(&sql, &none(), &no_types())
                    .await?
                    .fetch_all_numeric()?,
            ))
        }
        .await;
        assert_outcome(&format!("query {sql}"), &case[2], outcome);
        let connection = fresh(params);
        let outcome = async {
            set_up(&connection, &setup).await?;
            Ok(rows(
                connection
                    .prepare(&sql)
                    .await?
                    .execute_query()
                    .await?
                    .fetch_all_associative()?,
            ))
        }
        .await;
        assert_outcome(&format!("prepare {sql}"), &case[3], outcome);
    }
    report();
}

#[tokio::test]
async fn errors() {
    let Some((live, data)) = server("errors").await else {
        return;
    };
    let params = live.get_params();
    for case in data["errors"].as_array().unwrap() {
        let setup = texts(&case[0]);
        let sql = text(&case[1]);
        let connection = fresh(params);
        let outcome = async {
            set_up(&connection, &setup).await?;
            Ok(Value::Int(
                connection
                    .execute_statement(&sql, &none(), &no_types())
                    .await?,
            ))
        }
        .await;
        assert_outcome(&format!("executeStatement {sql}"), &case[2], outcome);
        let connection = fresh(params);
        let outcome = async {
            set_up(&connection, &setup).await?;
            Ok(rows(
                connection
                    .execute_query(&sql, &none(), &no_types())
                    .await?
                    .fetch_all_numeric()?,
            ))
        }
        .await;
        assert_outcome(&format!("executeQuery {sql}"), &case[3], outcome);
        let connection = fresh(params);
        let outcome = async {
            set_up(&connection, &setup).await?;
            Ok(rows(
                connection
                    .prepare(&sql)
                    .await?
                    .execute_query()
                    .await?
                    .fetch_all_numeric()?,
            ))
        }
        .await;
        assert_outcome(&format!("prepare {sql}"), &case[4], outcome);
    }
    report();
}

fn arg(step: &PhpArray, index: i64) -> Value {
    step.get(&Key::Int(index)).cloned().unwrap_or(Value::Null)
}

fn arg_text(step: &PhpArray, index: i64) -> String {
    arg(step, index)
        .as_string()
        .map_or_default(|s| s.to_string_lossy().into_owned())
}

/// One connection through a sequence of operations.
#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one arm per recorded step")]
async fn sequence() {
    let Some((live, data)) = server("sequence").await else {
        return;
    };
    let connection = fresh(live.get_params());
    for case in data["sequence"].as_array().unwrap() {
        let Value::Array(step) = decode(&case[0]).unwrap() else {
            panic!("step");
        };
        let op = arg_text(&step, 0);
        let outcome: Result<Value, Exception> = async {
            Ok(match op.as_str() {
                "lastInsertId" => connection.last_insert_id().await?,
                "statement" => Value::Int(
                    connection
                        .execute_statement(&arg_text(&step, 1), &none(), &no_types())
                        .await?,
                ),
                "statementParams" => {
                    let Value::Array(params) = arg(&step, 2) else {
                        panic!("params");
                    };
                    Value::Int(
                        connection
                            .execute_statement(&arg_text(&step, 1), &params, &no_types())
                            .await?,
                    )
                }
                "rowCount" => Value::Int(
                    connection
                        .execute_query(&arg_text(&step, 1), &none(), &no_types())
                        .await?
                        .row_count()?,
                ),
                "quote" => Value::String(
                    connection
                        .quote(arg(&step, 1).as_string().unwrap().as_bytes())
                        .await?,
                ),
                "columnCount" => Value::Int(
                    i64::try_from(
                        connection
                            .execute_query(&arg_text(&step, 1), &none(), &no_types())
                            .await?
                            .column_count()?,
                    )
                    .unwrap(),
                ),
                "freeFetch" => {
                    let mut result = connection
                        .execute_query(&arg_text(&step, 1), &none(), &no_types())
                        .await?;
                    let first = result
                        .fetch_numeric()?
                        .map_or(Value::Bool(false), Value::Array);
                    result.free();
                    let second = result
                        .fetch_numeric()?
                        .map_or(Value::Bool(false), Value::Array);
                    let all = rows(result.fetch_all_numeric()?);
                    let columns = Value::Int(i64::try_from(result.column_count()?).unwrap());
                    let count = Value::Int(result.row_count()?);
                    Value::Array(PhpArray::list([first, second, all, columns, count]))
                }
                "fetchNonQuery" => {
                    let mut result = connection
                        .execute_query(&arg_text(&step, 1), &none(), &no_types())
                        .await?;
                    let numeric = result
                        .fetch_numeric()?
                        .map_or(Value::Bool(false), Value::Array);
                    let associative = result
                        .fetch_associative()?
                        .map_or(Value::Bool(false), Value::Array);
                    let one = result.fetch_one()?.unwrap_or(Value::Bool(false));
                    let all_numeric = rows(result.fetch_all_numeric()?);
                    let all_associative = rows(result.fetch_all_associative()?);
                    let first_column = Value::Array(PhpArray::list(result.fetch_first_column()?));
                    Value::Array(PhpArray::list([
                        numeric,
                        associative,
                        one,
                        all_numeric,
                        all_associative,
                        first_column,
                    ]))
                }
                // `$connection->getNativeConnection()::class`.
                "nativeConnection" => {
                    let native = connection.get_native_connection().await?;
                    assert!(pgsql::is_pgsql(&native));
                    Value::string("PgSql\\Connection")
                }
                "serverVersion" => {
                    let version = connection.get_server_version().await?;
                    let selected = connection
                        .fetch_one("SHOW server_version", &none(), &no_types())
                        .await?
                        .unwrap_or(Value::Bool(false));
                    Value::Bool(Value::string(version.as_str()).identical(&selected))
                }
                "bindBinary" => {
                    let mut statement = connection.prepare(&arg_text(&step, 1)).await?;
                    statement.bind_value(1, arg(&step, 2), ParameterType::Binary)?;
                    rows(statement.execute_query().await?.fetch_all_numeric()?)
                }
                "bindNone" => rows(
                    connection
                        .prepare(&arg_text(&step, 1))
                        .await?
                        .execute_query()
                        .await?
                        .fetch_all_numeric()?,
                ),
                "columnName" => {
                    let Value::Int(index) = arg(&step, 2) else {
                        panic!("index");
                    };
                    Value::String(
                        connection
                            .execute_query(&arg_text(&step, 1), &none(), &no_types())
                            .await?
                            .get_column_name(index)?,
                    )
                }
                "bindNamed" | "bindIndex" => {
                    let mut statement = connection.prepare(&arg_text(&step, 1)).await?;
                    let param = Key::from_value(&arg(&step, 2)).unwrap();
                    statement.bind_value(param, arg(&step, 3), ParameterType::String)?;
                    rows(statement.execute_query().await?.fetch_all_numeric()?)
                }
                "begin" => {
                    connection.begin_transaction().await?;
                    Value::Null
                }
                "commit" => {
                    connection.commit().await?;
                    Value::Null
                }
                "rollBack" => {
                    connection.roll_back().await?;
                    Value::Null
                }
                "database" => connection
                    .get_database()
                    .await?
                    .unwrap_or(Value::Bool(false)),
                other => panic!("unknown step {other}"),
            })
        }
        .await;
        assert_outcome(&format!("{step:?}"), &case[1], outcome);
    }
    report();
}

#[tokio::test]
async fn connectErrors() {
    let Some((live, data)) = server("connectErrors").await else {
        return;
    };
    let cases = data["connect"].as_array().unwrap();
    let with = |key: &str, value: Value| {
        let mut params = live.get_params().clone();
        params.insert(key, value);
        fresh(&params)
    };
    let one = |connection: Connection, sql: &'static str| async move {
        connection
            .execute_query(sql, &none(), &no_types())
            .await?
            .fetch_one()
            .map(|value| value.unwrap_or(Value::Bool(false)))
    };
    assert_outcome(
        "dbname",
        &cases[0],
        one(
            with("dbname", Value::string("no_such_database")),
            "SELECT 1",
        )
        .await,
    );
    assert_outcome(
        "password",
        &cases[1],
        one(with("password", Value::string("wrong")), "SELECT 1").await,
    );
    assert_outcome(
        "user",
        &cases[2],
        one(with("user", Value::string("no_such_user")), "SELECT 1").await,
    );
    assert_outcome(
        "application_name",
        &cases[3],
        one(
            with("application_name", Value::string("dbal's test")),
            "SELECT current_setting('application_name')",
        )
        .await,
    );
    let session = async {
        fresh(live.get_params())
            .execute_query(
                "SELECT current_setting('client_encoding'), current_setting('DateStyle'), current_setting('standard_conforming_strings')",
                &none(),
                &no_types(),
            )
            .await?
            .fetch_numeric()
            .map(|row| row.map_or(Value::Bool(false), Value::Array))
    }
    .await;
    assert_outcome("session", &cases[4], session);
    assert_outcome(
        "no dbname",
        &cases[5],
        one(with("dbname", Value::Null), "SELECT current_database()").await,
    );
    assert_outcome(
        "sslmode require",
        &cases[6],
        one(with("sslmode", Value::string("require")), "SELECT 1").await,
    );
    // `[127.0.0.1]` connects to the address (`hostaddr`): the oracle had
    // no server there (connection refused), this machine may have one.
    let bracketed = with("host", Value::string("[127.0.0.1]"));
    match bracketed.get_database_platform().await {
        Ok(_) => {}
        Err(e) => assert_outcome("[127.0.0.1]", &cases[7], Err(e)),
    }
    report();
}

#[test]
fn messages_are_normalized() {
    assert_eq!(
        normalize("prepared statement \"dbal674a1b2c3d4e5.12345678\" requires 2"),
        "prepared statement \"dbal<id>\" requires 2"
    );
    assert_eq!(normalize("dbal's dbalx"), "dbal's dbalx");
    assert_eq!(
        normalize("connection to server at \"a\" (1.2.3.4), port 5432 failed: x"),
        "connection to server at <server> failed: x"
    );
}
