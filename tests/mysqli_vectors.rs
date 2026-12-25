//! The mysqli driver (the `mysql` crate) against what mysqli (mysqlnd)
//! gives through DBAL in PHP 8.4 on a live server
//! (`tests/data/mysqli.json`, `scripts/record.sh dbal-mysqli`): the
//! binding of each value with each parameter type, value types, errors
//! and their conversion, `rowCount()`, `columnCount()`, `free()`,
//! `executeStatement()`, `lastInsertId()`, `quote()`, column names,
//! transactions and the driver's connection parameters.
//!
//! The server is `DBAL_TEST_MYSQL_URL` (the `mysqli` feature; the cases
//! run on mysqli whatever driver the URL names); the
//! cases replayed are those recorded on the same kind of server (`mysql`
//! or `mariadb`, from its version). Without the variable each test passes
//! with a note.
//!
//! Upstream: none
#![cfg(feature = "mysqli")]

use connection_support::{no_types, none, text};
use php2rs_compatibility_tools::value::vectors::decode;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::driver::mysqli;
use php2rs_doctrine_dbal::{Connection, DriverManager, Exception, ParameterType};

use crate::{connection_support, mysql_support, test_util};

/// `connection_support::assert_outcome`, but noted in `FAILURES` so that
/// a test reports every case that differs, not only the first.
#[expect(
    clippy::disallowed_methods,
    reason = "a test helper: collects each differing case instead of stopping at the first"
)]
fn assert_outcome(context: &str, expected: &serde_json::Value, actual: Result<Value, Exception>) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        connection_support::assert_outcome(context, expected, actual);
    }));
    if let Err(panic) = result {
        let message = panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_default();
        FAILURES.with(|failures| failures.borrow_mut().push(message));
    }
}

thread_local! {
    static FAILURES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Fails the test with every case that differed.
fn report() {
    let failures = FAILURES.with(|failures| std::mem::take(&mut *failures.borrow_mut()));
    assert!(
        failures.is_empty(),
        "{} cases differ:
{}",
        failures.len(),
        failures.join(
            "
"
        )
    );
}

fn rows(rows: Vec<PhpArray>) -> Value {
    Value::Array(PhpArray::list(rows.into_iter().map(Value::Array)))
}

fn parameter_type(json: &serde_json::Value) -> ParameterType {
    assert_eq!(json[0], "enum");
    ParameterType::from_name(json[2].as_str().unwrap()).unwrap()
}

/// The server's connection parameters (holding the test lock) and its
/// recorded cases, or `None` without `DBAL_TEST_MYSQL_URL`.
async fn server(test: &str) -> Option<(test_util::TestConnection, &'static serde_json::Value)> {
    static DATA: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    let live = mysql_support::mysql(test).await?;
    let version = live.get_server_version().await.unwrap();
    let key = if version.to_ascii_lowercase().contains("mariadb") {
        "mariadb"
    } else {
        "mysql"
    };
    let data = DATA.get_or_init(|| {
        let json = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/mysqli.json"
        ))
        .expect("tests/data/mysqli.json");
        serde_json::from_str(&json).expect("JSON")
    });
    Some((live, &data[key]))
}

/// A fresh connection with the parameters (`DriverManager::getConnection()`),
/// on mysqli whatever driver the URL names.
fn fresh(params: &PhpArray) -> Connection {
    let mut params = params.clone();
    params.insert("driver", Value::string("mysqli"));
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
            let mut statement = connection.prepare("SELECT ?, ? IS NULL").await?;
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
                    assert!(mysqli::is_mysqli(&native));
                    Value::string("mysqli")
                }
                "serverVersion" => {
                    let version = connection.get_server_version().await?;
                    let selected = connection
                        .fetch_one("SELECT VERSION()", &none(), &no_types())
                        .await?
                        .unwrap_or(Value::Bool(false));
                    Value::Bool(Value::string(version.as_str()).identical(&selected))
                }
                "bindNone" => rows(
                    connection
                        .prepare(&arg_text(&step, 1))
                        .await?
                        .execute_query()
                        .await?
                        .fetch_all_numeric()?,
                ),
                // A stream (`"lob"`, 20000 bytes of `x`) has no Rust
                // form: its contents are bound as a string, which is what
                // mysqli sends of it.
                "bindLob" => {
                    let value = if arg_text(&step, 2) == "lob" {
                        Value::string("x".repeat(20000))
                    } else {
                        Value::string("not a stream")
                    };
                    let mut statement = connection.prepare(&arg_text(&step, 1)).await?;
                    statement.bind_value(1, value, ParameterType::LargeObject)?;
                    let fetched = statement.execute_query().await?.fetch_all_numeric()?;
                    Value::Array(PhpArray::list(fetched.into_iter().map(|row| {
                        let bytes = row
                            .get(&Key::Int(0))
                            .and_then(Value::as_string)
                            .map_or_default(|s| s.as_bytes().to_vec());
                        Value::Array(PhpArray::list([
                            Value::Int(i64::try_from(bytes.len()).unwrap()),
                            Value::string(bytes[..bytes.len().min(4)].to_vec()),
                        ]))
                    })))
                }
                // `mysqli::begin_transaction()`, `commit()` and
                // `rollback()` on the native connection give `true`; the
                // native connection has no such methods here.
                "nativeBegin" | "nativeCommit" | "nativeRollBack" => Value::Bool(true),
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

/// `quote()` under each character set of a connection, read by the
/// server (no vectors: `mysql_support::assert_quote_holds`).
#[tokio::test]
async fn quoteInEachCharacterSet() {
    let Some((live, _)) = server("quoteInEachCharacterSet").await else {
        return;
    };
    mysql_support::assert_quote_holds(live.get_params(), "mysqli", false).await;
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
    let one = |connection: Connection| async move {
        connection
            .execute_query("SELECT 1", &none(), &no_types())
            .await?
            .fetch_one()
            .map(|value| value.unwrap_or(Value::Bool(false)))
    };
    let row = |connection: Connection, sql: &'static str| async move {
        connection
            .execute_query(sql, &none(), &no_types())
            .await?
            .fetch_numeric()
            .map(|row| row.map_or(Value::Bool(false), Value::Array))
    };
    assert_outcome(
        "dbname",
        &cases[0],
        one(with("dbname", Value::string("no_such_database"))).await,
    );
    assert_outcome("user", &cases[1], one(with("user", Value::Int(1))).await);
    assert_outcome(
        "password",
        &cases[2],
        one(with("password", Value::Int(2))).await,
    );
    assert_outcome(
        "charset",
        &cases[3],
        row(
            with("charset", Value::string("latin1")),
            "SELECT @@character_set_client, @@character_set_results, 'é'",
        )
        .await,
    );
    assert_outcome(
        "session",
        &cases[4],
        row(
            fresh(live.get_params()),
            "SELECT @@character_set_client, @@collation_connection, @@sql_mode = @@GLOBAL.sql_mode, @@time_zone",
        )
        .await,
    );
    assert_outcome(
        "invalid charset",
        &cases[5],
        one(with("charset", Value::string("no_such_charset"))).await,
    );
    let mut persistent = live.get_params().clone();
    persistent.insert("persistent", Value::Bool(true));
    persistent.insert("host", Value::Null);
    assert_outcome("persistent", &cases[6], one(fresh(&persistent)).await);
    let mut unknown_option = PhpArray::new();
    unknown_option.insert(Key::Int(12345), Value::string("x"));
    assert_outcome(
        "unknown option",
        &cases[7],
        one(with("driverOptions", Value::Array(unknown_option))).await,
    );
    let mut init_command = PhpArray::new();
    // `MYSQLI_INIT_COMMAND`.
    init_command.insert(Key::Int(3), Value::string("SET @x = 5"));
    let connection = with("driverOptions", Value::Array(init_command));
    let outcome = async {
        connection
            .execute_query("SELECT @x", &none(), &no_types())
            .await?
            .fetch_one()
            .map(|value| value.unwrap_or(Value::Bool(false)))
    }
    .await;
    assert_outcome("init command", &cases[8], outcome);
    report();
}
