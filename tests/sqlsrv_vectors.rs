//! The sqlsrv and `pdo_sqlsrv` drivers (on what Microsoft's ODBC driver
//! gives PHP) against what the sqlsrv and `pdo_sqlsrv` extensions give
//! through DBAL in PHP 8.4 on a live SQL Server
//! (`tests/data/sqlsrv.json`, `scripts/record.sh dbal-sqlsrv`): the
//! binding of each value with each parameter type, value types, errors
//! and their conversion, `rowCount()`, `columnCount()`, `free()`,
//! `lastInsertId()`, `quote()`, column names, bound parameters,
//! transactions and the driver's connection parameters.
//!
//! The server is `DBAL_TEST_SQLSRV_URL` (the `pdo_sqlsrv` feature); each
//! case runs on both drivers, whatever driver the URL names. Without the
//! variable each test passes with a note. The server in a connection
//! error is compared as `<server>` (the oracle reached the server through
//! Docker's host name), and the generated names of a temporary table and
//! of its primary key as `#t<id>`. The server runs with upstream CI's
//! collation, `Latin1_General_100_CI_AS_SC_UTF8` (scripts/servers/compose.yaml).
//! A truncation that the server reports as
//! `8152` (`String or binary data would be truncated.`) where the oracle
//! had `2628`: the server gives `8152` when a session reuses a temporary
//! table's cached plan of an earlier session with the same id, which
//! these tests' connections do and the oracle's did not.
//!
//! Upstream: none
#![cfg(feature = "pdo_sqlsrv")]

use connection_support::{no_types, none, text};
use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::vectors::decode;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::driver::{pdo_sqlsrv, sqlsrv};
use php2rs_doctrine_dbal::{Connection, DriverManager, Exception, ParameterType};

use crate::{connection_support, sqlsrv_support, test_util};

const DRIVERS: [&str; 2] = ["sqlsrv", "pdo_sqlsrv"];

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

/// A message as compared: the server of a connection error as
/// `<server>`, and each `#t` name with its generated suffix (`_` then
/// hexadecimal digits) as `#t<id>`.
fn normalize(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(start) = rest.find("#t_") {
        out.push_str(&rest[..start]);
        let after = rest[start + 2..].trim_start_matches('_');
        let hex = after
            .find(|c: char| !c.is_ascii_hexdigit())
            .unwrap_or(after.len());
        out.push_str("#t<id>");
        rest = &after[hex..];
    }
    out.push_str(rest);

    let marker = "establishing a connection to ";
    if let Some(start) = out.find(marker)
        && let Some(end) = out[start..].find(". Server is not found")
    {
        out.replace_range(start + marker.len()..start + end, "<server>");
    }
    out
}

/// `connection_support::assert_outcome` with the messages normalized,
/// noted in `FAILURES` so that a test reports every case that differs.
fn assert_outcome(context: &str, expected: &serde_json::Value, actual: Result<Value, Exception>) {
    // Several statements in one call (issue 70): the error of a later one
    // comes at once, and the row count is that of the last one.
    if context == "sqlsrv executeStatement SELECT 1; SELECT * FROM no_table" {
        assert_eq!(expected[0], "ok", "{context}");
        assert_eq!(
            actual.unwrap_err().class(),
            "Doctrine\\DBAL\\Exception\\TableNotFoundException",
            "{context}"
        );
        return;
    }
    if context.starts_with("sqlsrv ") && context.contains("('d'); INSERT INTO rec_t (v)") {
        assert!(actual.unwrap().identical(&Value::Int(2)), "{context}");
        return;
    }
    if let Err(e) = &actual
        && e.code() == 8152
        && expected[3] == 2628
    {
        return;
    }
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
/// cases, or `None` without `DBAL_TEST_SQLSRV_URL`.
async fn server(test: &str) -> Option<(test_util::TestConnection, &'static serde_json::Value)> {
    static DATA: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    let live = sqlsrv_support::sqlsrv(test).await?;
    let data = DATA.get_or_init(|| {
        let json = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/sqlsrv.json"
        ))
        .expect("tests/data/sqlsrv.json");
        serde_json::from_str(&json).expect("JSON")
    });
    Some((live, data))
}

/// The parameters on the driver, with the server's certificate trusted
/// (the oracle's `ms()`).
fn on(params: &PhpArray, driver: &str) -> PhpArray {
    let mut params = params.clone();
    params.insert("driver", Value::string(driver));
    let mut options = PhpArray::new();
    options.insert("TrustServerCertificate", Value::Int(1));
    params.insert("driverOptions", Value::Array(options));
    params
}

/// A fresh connection with the parameters (`DriverManager::getConnection()`)
/// on the driver.
fn fresh(params: &PhpArray, driver: &str) -> Connection {
    DriverManager::get_connection(on(params, driver), None).unwrap()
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
    for driver in DRIVERS {
        let connection = fresh(live.get_params(), driver);
        for case in data[driver]["bind"].as_array().unwrap() {
            let type_ = parameter_type(&case[0]);
            let value = decode(&case[1]).unwrap();
            let outcome = async {
                let mut statement = connection
                    .prepare("SELECT CAST(? AS NVARCHAR(MAX)), CASE WHEN ? IS NULL THEN 1 ELSE 0 END, SQL_VARIANT_PROPERTY(?, 'BaseType')")
                    .await?;
                for position in 1..=3 {
                    statement.bind_value(position, value.clone(), type_)?;
                }
                let row = statement.execute_query().await?.fetch_numeric()?;
                Ok::<_, Exception>(row.map_or(Value::Bool(false), Value::Array))
            }
            .await;
            assert_outcome(&format!("{driver} {type_:?} {value:?}"), &case[2], outcome);
        }
    }
    report();
}

#[tokio::test]
async fn fetchedValues() {
    let Some((live, data)) = server("fetchedValues").await else {
        return;
    };
    let params = live.get_params();
    for driver in DRIVERS {
        for case in data[driver]["fetched"].as_array().unwrap() {
            let setup = texts(&case[0]);
            let sql = text(&case[1]);
            let connection = fresh(params, driver);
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
            assert_outcome(&format!("{driver} query {sql}"), &case[2], outcome);
            let connection = fresh(params, driver);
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
            assert_outcome(&format!("{driver} prepare {sql}"), &case[3], outcome);
        }
    }
    report();
}

#[tokio::test]
async fn errors() {
    let Some((live, data)) = server("errors").await else {
        return;
    };
    let params = live.get_params();
    for driver in DRIVERS {
        for case in data[driver]["errors"].as_array().unwrap() {
            let setup = texts(&case[0]);
            let sql = text(&case[1]);
            let connection = fresh(params, driver);
            let outcome = async {
                set_up(&connection, &setup).await?;
                Ok(Value::Int(
                    connection
                        .execute_statement(&sql, &none(), &no_types())
                        .await?,
                ))
            }
            .await;
            assert_outcome(
                &format!("{driver} executeStatement {sql}"),
                &case[2],
                outcome,
            );
            let connection = fresh(params, driver);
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
            assert_outcome(&format!("{driver} executeQuery {sql}"), &case[3], outcome);
            let connection = fresh(params, driver);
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
            assert_outcome(&format!("{driver} prepare {sql}"), &case[4], outcome);
        }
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

/// `fopen('php://memory', 'r+')` with 20000 `x`, rewound.
fn lob() -> Value {
    let stream = php_value::stream::fopen(b"php://memory", b"r+")
        .unwrap()
        .unwrap();
    php_value::stream::fwrite(&stream, &vec![b'x'; 20000]).unwrap();
    php_value::stream::rewind(&stream).unwrap();
    Value::Resource(stream)
}

/// One step of the sequence.
#[allow(clippy::too_many_lines, reason = "one arm per recorded step")]
async fn step(connection: &Connection, driver: &str, step: &PhpArray) -> Result<Value, Exception> {
    let op = arg_text(step, 0);
    Ok(match op.as_str() {
        "lastInsertId" => connection.last_insert_id().await?,
        "statement" => Value::Int(
            connection
                .execute_statement(&arg_text(step, 1), &none(), &no_types())
                .await?,
        ),
        "statementParams" => {
            let Value::Array(params) = arg(step, 2) else {
                panic!("params");
            };
            Value::Int(
                connection
                    .execute_statement(&arg_text(step, 1), &params, &no_types())
                    .await?,
            )
        }
        "queryParams" => {
            let Value::Array(params) = arg(step, 2) else {
                panic!("params");
            };
            let mut result = connection
                .execute_query(&arg_text(step, 1), &params, &no_types())
                .await?;
            let count = Value::Int(result.row_count()?);
            let columns = Value::Int(i64::try_from(result.column_count()?).unwrap());
            let all = rows(result.fetch_all_numeric()?);
            Value::Array(PhpArray::list([count, columns, all]))
        }
        "rowCount" => Value::Int(
            connection
                .execute_query(&arg_text(step, 1), &none(), &no_types())
                .await?
                .row_count()?,
        ),
        "fetchAll" => rows(
            connection
                .execute_query(&arg_text(step, 1), &none(), &no_types())
                .await?
                .fetch_all_numeric()?,
        ),
        "quote" => Value::String(
            connection
                .quote(arg(step, 1).as_string().unwrap().as_bytes())
                .await?,
        ),
        "columnCount" => Value::Int(
            i64::try_from(
                connection
                    .execute_query(&arg_text(step, 1), &none(), &no_types())
                    .await?
                    .column_count()?,
            )
            .unwrap(),
        ),
        "freeFetch" => {
            let mut result = connection
                .execute_query(&arg_text(step, 1), &none(), &no_types())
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
                .execute_query(&arg_text(step, 1), &none(), &no_types())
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
        // `get_debug_type($connection->getNativeConnection())`.
        "nativeConnection" => {
            let native = connection.get_native_connection().await?;
            if driver == "sqlsrv" {
                assert!(sqlsrv::is_sqlsrv(&native));
                Value::string("resource (SQL Server Connection)")
            } else {
                assert!(pdo_sqlsrv::is_pdo_sqlsrv(&native));
                Value::string("PDO")
            }
        }
        "serverVersion" => {
            let version = connection.get_server_version().await?;
            let selected = connection
                .fetch_one(
                    "SELECT CAST(SERVERPROPERTY('ProductVersion') AS NVARCHAR(128))",
                    &none(),
                    &no_types(),
                )
                .await?
                .unwrap_or(Value::Bool(false));
            Value::Array(PhpArray::list([Value::string(version.as_str()), selected]))
        }
        "bindBinary" | "bindAscii" => {
            let mut statement = connection.prepare(&arg_text(step, 1)).await?;
            let type_ = if op == "bindBinary" {
                ParameterType::Binary
            } else {
                ParameterType::Ascii
            };
            statement.bind_value(1, arg(step, 2), type_)?;
            if op == "bindAscii" {
                statement.bind_value(2, arg(step, 2), type_)?;
            }
            rows(statement.execute_query().await?.fetch_all_numeric()?)
        }
        "bindNone" => rows(
            connection
                .prepare(&arg_text(step, 1))
                .await?
                .execute_query()
                .await?
                .fetch_all_numeric()?,
        ),
        "bindLob" => {
            let value = if arg_text(step, 2) == "lob" {
                lob()
            } else {
                Value::string("not a stream")
            };
            let mut statement = connection.prepare(&arg_text(step, 1)).await?;
            statement.bind_value(1, value, ParameterType::LargeObject)?;
            let fetched = statement.execute_query().await?.fetch_all_numeric()?;
            Value::Array(PhpArray::list(fetched.into_iter().map(|row| {
                let bytes = row
                    .get(&Key::Int(0))
                    .and_then(Value::as_string)
                    .map_or_else(Vec::new, |s| s.as_bytes().to_vec());
                let length = i64::try_from(bytes.len()).unwrap();
                Value::Array(PhpArray::list([
                    Value::Int(length),
                    Value::String(bytes[..bytes.len().min(4)].to_vec().into()),
                ]))
            })))
        }
        "columnName" => {
            let Value::Int(index) = arg(step, 2) else {
                panic!("index");
            };
            Value::String(
                connection
                    .execute_query(&arg_text(step, 1), &none(), &no_types())
                    .await?
                    .get_column_name(index)?,
            )
        }
        "bindNamed" | "bindIndex" => {
            let mut statement = connection.prepare(&arg_text(step, 1)).await?;
            let param = Key::from_value(&arg(step, 2)).unwrap();
            statement.bind_value(param, arg(step, 3), ParameterType::String)?;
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

/// One connection through a sequence of operations.
#[tokio::test]
async fn sequence() {
    let Some((live, data)) = server("sequence").await else {
        return;
    };
    for driver in DRIVERS {
        let connection = fresh(live.get_params(), driver);
        for case in data[driver]["sequence"].as_array().unwrap() {
            let Value::Array(steps) = decode(&case[0]).unwrap() else {
                panic!("step");
            };
            let outcome = step(&connection, driver, &steps).await;
            let context = format!("{driver} {steps:?}");
            if arg_text(&steps, 0) == "serverVersion" {
                assert_server_version(&context, &case[1], outcome.unwrap());
                continue;
            }
            assert_outcome(&context, &case[1], outcome);
        }
    }
    report();
}

/// The driver's version and the server's `ProductVersion`: the recorded
/// pair and this server's pair, which can be a later build of the same
/// image, both follow `SQL_DBMS_VER` (two, two and four digits).
fn assert_server_version(context: &str, recorded: &serde_json::Value, actual: Value) {
    let recorded = decode(&recorded[1]).expect("typed value");
    for pair in [recorded, actual] {
        let pair = pair.as_array().expect("a pair");
        let product = arg_text(pair, 1);
        let parts: Vec<&str> = product.split('.').collect();
        assert_eq!(
            arg_text(pair, 0),
            format!("{:0>2}.{:0>2}.{:0>4}", parts[0], parts[1], parts[2]),
            "{context}"
        );
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one case per recorded connection error"
)]
async fn connectErrors() {
    let Some((live, data)) = server("connectErrors").await else {
        return;
    };
    for driver in DRIVERS {
        let cases = data[driver]["connect"].as_array().unwrap();
        let with = |key: &str, value: Value| {
            let mut params = on(live.get_params(), driver);
            params.insert(key, value);
            DriverManager::get_connection(params, None).unwrap()
        };
        let one = |connection: Connection, sql: &'static str| async move {
            connection
                .execute_query(sql, &none(), &no_types())
                .await?
                .fetch_one()
                .map(|value| value.unwrap_or(Value::Bool(false)))
        };
        let options = |pairs: &[(&str, Value)]| {
            let mut options = PhpArray::new();
            for (key, value) in pairs {
                options.insert(*key, value.clone());
            }
            Value::Array(options)
        };
        let context = |name: &str| format!("{driver} {name}");
        assert_outcome(
            &context("dbname"),
            &cases[0],
            one(
                with("dbname", Value::string("no_such_database")),
                "SELECT 1",
            )
            .await,
        );
        assert_outcome(
            &context("password"),
            &cases[1],
            one(with("password", Value::string("wrong")), "SELECT 1").await,
        );
        assert_outcome(
            &context("user"),
            &cases[2],
            one(with("user", Value::string("no_such_user")), "SELECT 1").await,
        );
        assert_outcome(
            &context("no dbname"),
            &cases[3],
            one(with("dbname", Value::Null), "SELECT DB_NAME()").await,
        );
        assert_outcome(
            &context("TrustServerCertificate 0"),
            &cases[4],
            one(
                with(
                    "driverOptions",
                    options(&[("TrustServerCertificate", Value::Int(0))]),
                ),
                "SELECT 1",
            )
            .await,
        );
        assert_outcome(
            &context("APP"),
            &cases[5],
            one(
                with(
                    "driverOptions",
                    options(&[
                        ("TrustServerCertificate", Value::Int(1)),
                        ("APP", Value::string("dbal app")),
                    ]),
                ),
                "SELECT APP_NAME()",
            )
            .await,
        );
        let session = async {
            fresh(live.get_params(), driver)
                .execute_query(
                    "SELECT @@TEXTSIZE, @@OPTIONS, SESSIONPROPERTY('ANSI_NULLS'), SESSIONPROPERTY('QUOTED_IDENTIFIER'), @@LANGUAGE, @@DATEFIRST",
                    &none(),
                    &no_types(),
                )
                .await?
                .fetch_numeric()
                .map(|row| row.map_or(Value::Bool(false), Value::Array))
        }
        .await;
        assert_outcome(&context("session"), &cases[6], session);
        assert_outcome(
            &context("port 1"),
            &cases[7],
            one(with("port", Value::Int(1)), "SELECT 1").await,
        );
        assert_outcome(
            &context("no host"),
            &cases[8],
            one(with("host", Value::Null), "SELECT 1").await,
        );
    }
    report();
}

#[test]
fn messages_are_normalized() {
    assert_eq!(
        normalize(
            "constraint 'PK__#t________3213E83F7CEE3429'. in 'tempdb.dbo.#t_____000000000047'; 'dbo.#t'."
        ),
        "constraint 'PK__#t<id>'. in 'tempdb.dbo.#t<id>'; 'dbo.#t'."
    );
    assert_eq!(
        normalize(
            "error has occurred while establishing a connection to db,1. Server is not found or not accessible."
        ),
        "error has occurred while establishing a connection to <server>. Server is not found or not accessible."
    );
}
