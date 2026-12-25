//! The `pdo_mysql` driver (the `mysql` crate) against what `pdo_mysql`
//! (mysqlnd) gives through DBAL in PHP 8.4 on a live server
//! (`tests/data/pdo_mysql.json`, `scripts/record.sh dbal-pdo-mysql`): the
//! binding of each value with each parameter type, value types through
//! the text and the binary protocol, errors and their conversion,
//! results that are not buffered, `rowCount()`, `executeStatement()`, `lastInsertId()`, `quote()`,
//! column names, transactions and connection errors.
//!
//! The server is `DBAL_TEST_MYSQL_URL` (the `pdo_mysql` feature); the
//! cases replayed are those recorded on the same kind of server (`mysql`
//! or `mariadb`, from its version). Without the variable each test passes
//! with a note.
//!
//! Upstream: none
#![cfg(feature = "pdo_mysql")]

use std::sync::Mutex;

use connection_support::{no_types, none, text};
use php2rs_compatibility_tools::value::vectors::decode;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::driver::pdo_mysql;
use php2rs_doctrine_dbal::{
    Connection, DriverManager, Exception, ParameterType, Result as DbalResult, Statement,
};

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
            "/tests/data/pdo_mysql.json"
        ))
        .expect("tests/data/pdo_mysql.json");
        serde_json::from_str(&json).expect("JSON")
    });
    Some((live, &data[key]))
}

/// A fresh connection with the parameters (`DriverManager::getConnection()`),
/// on `pdo_mysql` whatever driver the URL names.
fn fresh(params: &PhpArray) -> Connection {
    let mut params = params.clone();
    params.insert("driver", Value::string("pdo_mysql"));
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
        if several_statements(&sql) {
            continue;
        }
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

/// `prepare()` with several statements: PDO prepares on the client and
/// runs them as `query()` does, the server refuses to prepare them
/// (README.md, Differences).
fn several_statements(sql: &str) -> bool {
    sql.trim_end_matches(';').contains(';')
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

/// One connection with `PDO::MYSQL_ATTR_USE_BUFFERED_QUERY` off: results
/// that stay open while other statements run.
#[tokio::test]
async fn unbuffered() {
    let Some((live, data)) = server("unbuffered").await else {
        return;
    };
    // An async connection buffers each result.
    let mut params = live.get_params().clone();
    params.insert("async", Value::Bool(false));
    let connection = fresh(&params);
    let mut open: Option<DbalResult> = None;
    let mut statement: Option<Statement> = None;
    for case in data["unbuffered"].as_array().unwrap() {
        let Value::Array(step) = decode(&case[0]).unwrap() else {
            panic!("step");
        };
        let outcome = unbuffered_step(&connection, &step, &mut open, &mut statement).await;
        assert_outcome(&format!("{step:?}"), &case[1], outcome);
    }
    report();
}

/// The row, or `false` after the last one.
fn row(row: Option<PhpArray>) -> Value {
    row.map_or(Value::Bool(false), Value::Array)
}

async fn native<T>(
    connection: &Connection,
    f: impl FnOnce(&mut pdo_mysql::Inner) -> Result<T, Exception>,
) -> Result<T, Exception> {
    let native = connection.get_native_connection().await?;
    let mut inner = native
        .downcast_ref::<Mutex<pdo_mysql::Inner>>()
        .unwrap()
        .lock()
        .unwrap();
    f(&mut inner)
}

async fn unbuffered_step<'a>(
    connection: &'a Connection,
    step: &PhpArray,
    open: &mut Option<DbalResult<'a>>,
    statement: &mut Option<Statement<'a>>,
) -> Result<Value, Exception> {
    const ATTRIBUTE: i64 = pdo_mysql::Inner::ATTR_USE_BUFFERED_QUERY;
    Ok(match arg_text(step, 0).as_str() {
        "get" => native(connection, |pdo| Ok(pdo.get_attribute(ATTRIBUTE).unwrap())).await?,
        "set" => {
            let value = arg(step, 1);
            Value::Bool(native(connection, |pdo| pdo.set_attribute(ATTRIBUTE, &value)).await?)
        }
        "driverOptions" => {
            let mut params = connection.get_params().clone();
            let mut options = PhpArray::new();
            options.insert(ATTRIBUTE, Value::Bool(false));
            params.insert("driverOptions", Value::Array(options));
            let other = fresh(&params);
            native(&other, |pdo| Ok(pdo.get_attribute(ATTRIBUTE).unwrap())).await?
        }
        "open" => {
            let sql = arg_text(step, 2);
            *open = Some(connection.execute_query(&sql, &none(), &no_types()).await?);
            Value::Null
        }
        "openParams" => {
            let Value::Array(params) = arg(step, 3) else {
                panic!("params");
            };
            let sql = arg_text(step, 2);
            *open = Some(connection.execute_query(&sql, &params, &no_types()).await?);
            Value::Null
        }
        "drop" => {
            *open = None;
            Value::Null
        }
        "free" => {
            open.as_mut().unwrap().free();
            Value::Null
        }
        "prepare" => {
            let mut prepared = connection.prepare(&arg_text(step, 1)).await?;
            prepared.bind_value(1, arg(step, 2), ParameterType::String)?;
            *statement = Some(prepared);
            Value::Null
        }
        "execute" => {
            let mut result = statement.as_mut().unwrap().execute_query().await?;
            result.fetch_one()?.unwrap_or(Value::Bool(false))
        }
        "forget" => {
            *statement = None;
            Value::Null
        }
        "rowCount" => Value::Int(open.as_ref().unwrap().row_count()?),
        "columnCount" => Value::Int(i64::try_from(open.as_ref().unwrap().column_count()?).unwrap()),
        "columnName" => {
            let Value::Int(index) = arg(step, 2) else {
                panic!("index");
            };
            Value::String(open.as_ref().unwrap().get_column_name(index)?)
        }
        "fetchAssociative" => row(open.as_mut().unwrap().fetch_associative()?),
        "fetchNumeric" => row(open.as_mut().unwrap().fetch_numeric()?),
        "fetchAll" => rows(open.as_mut().unwrap().fetch_all_numeric()?),
        "fetchOne" => connection
            .fetch_one(&arg_text(step, 1), &none(), &no_types())
            .await?
            .unwrap_or(Value::Bool(false)),
        "statement" => Value::Int(
            connection
                .execute_statement(&arg_text(step, 1), &none(), &no_types())
                .await?,
        ),
        "quote" => Value::String(
            connection
                .quote(arg(step, 1).as_string().unwrap().as_bytes())
                .await?,
        ),
        "begin" => {
            connection.begin_transaction().await?;
            Value::Null
        }
        "commit" => {
            connection.commit().await?;
            Value::Null
        }
        other => panic!("unknown step {other}"),
    })
}

/// `quote()` under each character set of a connection, read by the
/// server (no vectors: `mysql_support::assert_quote_holds`).
#[tokio::test]
async fn quoteInEachCharacterSet() {
    let Some((live, _)) = server("quoteInEachCharacterSet").await else {
        return;
    };
    mysql_support::assert_quote_holds(live.get_params(), "pdo_mysql", false).await;
    mysql_support::assert_quote_holds(live.get_params(), "pdo_mysql", true).await;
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
        "unknown charset",
        &cases[5],
        one(with("charset", Value::string("no_such_charset"))).await,
    );
    assert_outcome(
        "charset with SQL",
        &cases[6],
        row(
            with("charset", Value::string("utf8mb4; SET @x = 1")),
            "SELECT @@character_set_client, @x",
        )
        .await,
    );
    let gbk = with("charset", Value::string("GBK"));
    let quoted = gbk.quote(b"\xbf' OR 1=1 -- ").await.unwrap();
    assert_outcome(
        "quote under gbk",
        &cases[7],
        async {
            gbk.execute_query(
                &format!(
                    "SELECT @@character_set_client, HEX({})",
                    quoted.to_string_lossy()
                ),
                &none(),
                &no_types(),
            )
            .await?
            .fetch_numeric()
            .map(|row| row.map_or(Value::Bool(false), Value::Array))
        }
        .await,
    );
    report();
}
