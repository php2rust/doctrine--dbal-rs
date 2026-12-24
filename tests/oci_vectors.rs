//! The oci8 and `pdo_oci` drivers (on what the Oracle Call Interface gives
//! PHP) against what the oci8 and `pdo_oci` extensions give through DBAL in
//! PHP 8.4 on a live Oracle Database 23 Free (`tests/data/oci.json`,
//! `scripts/record.sh dbal-oci`): the binding of each value with each
//! parameter type, value types, errors and their conversion,
//! `rowCount()`, `columnCount()`, `free()`, `lastInsertId()`, `quote()`,
//! column names, bound parameters, transactions and the driver's
//! connection parameters.
//!
//! The server is `DBAL_TEST_OCI_URL` (the `pdo_oci` feature); each case
//! runs on both drivers, whatever driver the URL names, with the
//! `InitializeSession` middleware unless the case is without it. Without
//! the variable each test passes with a note. A constraint's generated
//! name (`SYS_C009063`) is compared as `SYS_C<id>`, the user's name (the
//! recorder's own `DOCTRINE_VECTORS`, or the test user's) as `<user>`, and
//! the session's
//! module (the client program: `php@<host> (TNS V1-V3)` for PHP) only as a
//! string. A stream (a `pdo_oci` LOB) is compared as `['stream', its
//! contents]`, as the oracle records it.
//!
//! Upstream: none
#![cfg(feature = "pdo_oci")]

use connection_support::{no_types, none, text};
use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::vectors::decode;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::driver::{oci8, pdo_oci};
use php2rs_doctrine_dbal::{Connection, DriverManager, Exception, ParameterType};

use crate::{connection_support, oci_support, test_util};

const DRIVERS: [&str; 2] = ["oci8", "pdo_oci"];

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

/// The user the vectors were recorded as (`scripts/record.sh`): one of the
/// recorder's own, made again for each recording, as the functional tests'
/// setup grants the test user DBA.
const RECORDED_USER: &str = "DOCTRINE_VECTORS";

/// The test user's name, in capitals, as Oracle reports it.
fn test_user() -> &'static str {
    static USER: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    USER.get_or_init(|| {
        test_util::server_params(&oci_support::SERVER)
            .and_then(|params| match params.get(&Key::from("user")) {
                Some(Value::String(user)) => {
                    Some(String::from_utf8_lossy(user.as_bytes()).to_uppercase())
                }
                _ => None,
            })
            .unwrap_or_default()
    })
}

/// A message as compared: each generated constraint name (`SYS_C` then
/// digits) as `SYS_C<id>`, and the user's name as `<user>`.
///
/// Two differences of the thin client are accepted: a message without the
/// spaces at its end (issue 74), and a `TIMESTAMP WITH TIME ZONE` in UTC
/// (issue 72, the two recorded values).
fn normalize(message: &str) -> String {
    let message = message
        .replace(RECORDED_USER, "<user>")
        .replace(" \nHelp:", "\nHelp:")
        .replace("2020-01-02 03:04:05 +02:00", "2020-01-02 01:04:05 +00:00")
        .replace("2020-01-02 03:04:05 -05:30", "2020-01-02 08:34:05 +00:00");
    let message = match test_user() {
        "" => message,
        user => message.replace(user, "<user>"),
    };
    let message = message.as_str();
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(start) = rest.find("SYS_C") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 5..];
        let digits = after
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(after.len());
        out.push_str(if digits > 0 { "SYS_C<id>" } else { "SYS_C" });
        rest = &after[digits..];
    }
    out.push_str(rest);
    out
}

fn failure(context: &str, message: &str) {
    FAILURES.with(|failures| failures.borrow_mut().push(format!("{context}: {message}")));
}

/// `connection_support::assert_outcome` with the messages normalized,
/// noted in `FAILURES` so that a test reports every case that differs.
fn assert_outcome(context: &str, expected: &serde_json::Value, actual: Result<Value, Exception>) {
    match (expected[0].as_str(), actual) {
        (Some("ok"), Ok(value)) => {
            let expected = normalize_nested(decode(&expected[1]).expect("typed value"));
            let value = normalize_nested(value);
            if !expected.identical(&value) {
                failure(context, &format!("expected {expected:?}, got {value:?}"));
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
                failure(context, &differences.join("; "));
            }
        }
        (_, actual) => failure(context, &format!("expected {expected}, got {actual:?}")),
    }
}

/// A value as the oracle records it: a stream as `['stream', its
/// contents]`.
fn recorded(value: Value) -> Value {
    match value {
        Value::Resource(stream) => {
            let contents = php_value::stream::stream_get_contents(&stream, None, -1)
                .unwrap()
                .map_or(Value::Bool(false), Value::String);
            Value::Array(PhpArray::list([Value::string("stream"), contents]))
        }
        Value::Array(array) => {
            let mut out = PhpArray::new();
            for (key, value) in array.iter() {
                out.insert(key.clone(), recorded(value.clone()));
            }
            Value::Array(out)
        }
        other => other,
    }
}

fn rows(rows: Vec<PhpArray>) -> Value {
    recorded(Value::Array(PhpArray::list(
        rows.into_iter().map(Value::Array),
    )))
}

fn parameter_type(json: &serde_json::Value) -> ParameterType {
    assert_eq!(json[0], "enum");
    ParameterType::from_name(json[2].as_str().unwrap()).unwrap()
}

/// The server's connection (holding the test lock) and the recorded
/// cases, or `None` without `DBAL_TEST_OCI_URL`.
async fn server(test: &str) -> Option<(test_util::TestConnection, &'static serde_json::Value)> {
    static DATA: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    let live = oci_support::oci(test).await?;
    let data = DATA.get_or_init(|| {
        let json =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/oci.json"))
                .expect("tests/data/oci.json");
        serde_json::from_str(&json).expect("JSON")
    });
    Some((live, data))
}

/// The parameters on the driver.
fn on(params: &PhpArray, driver: &str) -> PhpArray {
    let mut params = params.clone();
    params.insert("driver", Value::string(driver));
    params
}

/// A fresh connection with the parameters (`DriverManager::getConnection()`)
/// on the driver, with the `InitializeSession` middleware (the oracle's
/// `ora()`).
fn fresh(params: &PhpArray, driver: &str) -> Connection {
    DriverManager::get_connection(on(params, driver), Some(oci_support::configuration())).unwrap()
}

fn texts(json: &serde_json::Value) -> Vec<String> {
    json.as_array().unwrap().iter().map(text).collect()
}

/// The oracle's `drop()`: drops the tables, ignoring a missing one.
async fn drop_tables(connection: &Connection, tables: &str) -> Result<(), Exception> {
    for table in tables.split(',') {
        connection
            .execute_statement(
                &format!(
                    "BEGIN EXECUTE IMMEDIATE 'DROP TABLE {table} PURGE'; EXCEPTION WHEN OTHERS THEN IF SQLCODE != -942 THEN RAISE; END IF; END;"
                ),
                &none(),
                &no_types(),
            )
            .await?;
    }
    Ok(())
}

/// The oracle's `setup()`: the first item names the tables to drop first.
async fn set_up(connection: &Connection, setup: &[String]) -> Result<(), Exception> {
    let Some((tables, statements)) = setup.split_first() else {
        return Ok(());
    };
    drop_tables(connection, tables).await?;
    for statement in statements {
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
                    .prepare("SELECT ?, CASE WHEN ? IS NULL THEN 1 ELSE 0 END FROM DUAL")
                    .await?;
                statement.bind_value(1, value.clone(), type_)?;
                statement.bind_value(2, value.clone(), type_)?;
                let row = statement.execute_query().await?.fetch_numeric()?;
                Ok::<_, Exception>(recorded(row.map_or(Value::Bool(false), Value::Array)))
            }
            .await;
            assert_outcome(&format!("{driver} {type_:?} {value:?}"), &case[2], outcome);
            let outcome = async {
                let mut statement = connection.prepare("SELECT DUMP(?) FROM DUAL").await?;
                statement.bind_value(1, value.clone(), type_)?;
                let one = statement.execute_query().await?.fetch_one()?;
                Ok::<_, Exception>(one.unwrap_or(Value::Bool(false)))
            }
            .await;
            assert_outcome(
                &format!("{driver} DUMP {type_:?} {value:?}"),
                &case[3],
                outcome,
            );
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

/// `fopen('php://memory', 'r+')` with the bytes, rewound.
fn memory(bytes: &[u8]) -> Value {
    let stream = php_value::stream::fopen(b"php://memory", b"r+")
        .unwrap()
        .unwrap();
    php_value::stream::fwrite(&stream, bytes).unwrap();
    php_value::stream::rewind(&stream).unwrap();
    Value::Resource(stream)
}

/// A value as the oracle's `typed_value()` records it, inside a step's
/// value (a string as its base64).
fn typed(value: &Value) -> Value {
    let pair = |tag: &str, value: Value| Value::Array(PhpArray::list([Value::string(tag), value]));
    match value {
        Value::Null => Value::Array(PhpArray::list([Value::string("null")])),
        Value::Bool(b) => pair("bool", Value::Bool(*b)),
        Value::Int(i) => pair("int", Value::Int(*i)),
        Value::Float(f) => pair(
            "float",
            Value::string(format!("{:016x}", f.to_bits()).as_str()),
        ),
        Value::String(s) => pair(
            "string",
            Value::string(php_value::base64::encode(s.as_bytes()).as_str()),
        ),
        Value::Array(array) => pair(
            "array",
            Value::Array(PhpArray::list(array.iter().map(|(key, value)| {
                let key = match key {
                    Key::Int(i) => Value::Int(*i),
                    Key::Str(s) => Value::String(s.clone()),
                };
                Value::Array(PhpArray::list([typed(&key), typed(value)]))
            }))),
        ),
        other => pair("unsupported", Value::string(format!("{other:?}").as_str())),
    }
}

/// An outcome as the oracle's `outcome()` records it, inside a step.
fn nested(outcome: Result<Value, Exception>) -> Value {
    match outcome {
        Ok(value) => Value::Array(PhpArray::list([
            Value::string("ok"),
            typed(&recorded(value)),
        ])),
        Err(e) => Value::Array(PhpArray::list([
            Value::string("throws"),
            Value::string(e.class()),
            Value::String(e.message().clone()),
        ])),
    }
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
            let after = Value::Int(result.row_count()?);
            Value::Array(PhpArray::list([count, columns, all, after]))
        }
        "rowCount" => Value::Int(
            connection
                .execute_query(&arg_text(step, 1), &none(), &no_types())
                .await?
                .row_count()?,
        ),
        "fetchThenRowCount" => {
            let mut result = connection
                .execute_query(&arg_text(step, 1), &none(), &no_types())
                .await?;
            let before = Value::Int(result.row_count()?);
            result.fetch_numeric()?;
            let one = Value::Int(result.row_count()?);
            result.fetch_all_numeric()?;
            let all = Value::Int(result.row_count()?);
            Value::Array(PhpArray::list([before, one, all]))
        }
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
            let second = nested(
                result
                    .fetch_numeric()
                    .map(|row| row.map_or(Value::Bool(false), Value::Array)),
            );
            let all = nested(result.fetch_all_numeric().map(rows));
            let columns = Value::Int(i64::try_from(result.column_count()?).unwrap());
            let count = Value::Int(result.row_count()?);
            Value::Array(PhpArray::list([first, second, all, columns, count]))
        }
        "fetchNonQuery" => {
            let mut result = connection
                .execute_query(&arg_text(step, 1), &none(), &no_types())
                .await?;
            let numeric = nested(
                result
                    .fetch_numeric()
                    .map(|row| row.map_or(Value::Bool(false), Value::Array)),
            );
            let associative = nested(
                result
                    .fetch_associative()
                    .map(|row| row.map_or(Value::Bool(false), Value::Array)),
            );
            let one = nested(
                result
                    .fetch_one()
                    .map(|value| value.unwrap_or(Value::Bool(false))),
            );
            let all_numeric = nested(result.fetch_all_numeric().map(rows));
            let all_associative = nested(result.fetch_all_associative().map(rows));
            let first_column = nested(
                result
                    .fetch_first_column()
                    .map(|values| Value::Array(PhpArray::list(values))),
            );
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
            if driver == "oci8" {
                assert!(oci8::is_oci8(&native));
                Value::string("resource (oci8 connection)")
            } else {
                assert!(pdo_oci::is_pdo_oci(&native));
                Value::string("PDO")
            }
        }
        "serverVersion" => {
            let version = connection.get_server_version().await?;
            let selected = connection
                .fetch_one(
                    "SELECT version_full FROM product_component_version WHERE product LIKE 'Oracle%'",
                    &none(),
                    &no_types(),
                )
                .await?
                .unwrap_or(Value::Bool(false));
            Value::Array(PhpArray::list([Value::string(version.as_str()), selected]))
        }
        "session" => rows(
            connection
                .fetch_all_numeric(
                    "SELECT parameter, value FROM nls_session_parameters ORDER BY parameter",
                    &none(),
                    &no_types(),
                )
                .await?,
        ),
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
                memory(&vec![b'x'; 20000])
            } else {
                Value::string("not a stream")
            };
            let mut statement = connection.prepare(&arg_text(step, 1)).await?;
            statement.bind_value(1, value, ParameterType::LargeObject)?;
            let fetched = statement.execute_query().await?.fetch_all_numeric()?;
            Value::Array(PhpArray::list(fetched.into_iter().map(
                |row| match row.get(&Key::Int(0)) {
                    Some(Value::String(bytes)) => {
                        let bytes = bytes.as_bytes();
                        Value::Array(PhpArray::list([
                            Value::Int(i64::try_from(bytes.len()).unwrap()),
                            Value::String(bytes[..bytes.len().min(4)].to_vec().into()),
                        ]))
                    }
                    _ => Value::Array(row),
                },
            )))
        }
        "bindDml" => {
            let value = match arg(step, 3) {
                Value::String(s) if s.as_bytes() == b"lob" => memory(b"stream"),
                other => other,
            };
            let type_ = ParameterType::from_name(&arg_text(step, 2)).unwrap();
            let mut statement = connection.prepare(&arg_text(step, 1)).await?;
            statement.bind_value(1, value, type_)?;
            Value::Int(statement.execute_statement().await?)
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

/// A recorded value with each nested outcome (`["throws", class, base64
/// message, ...]`) as `["throws", class, message]`, as `nested()` gives it.
fn nested_recorded(value: Value) -> Value {
    let Value::Array(items) = value else {
        return value;
    };
    let is_throws = |value: &Value| {
        matches!(value, Value::Array(outcome)
            if matches!(outcome.get(&Key::Int(0)), Some(Value::String(tag)) if tag.as_bytes() == b"throws"))
    };
    let mut out = PhpArray::new();
    for (key, value) in items.iter() {
        let value = match value {
            Value::Array(outcome) if is_throws(value) => {
                let message = outcome
                    .get(&Key::Int(2))
                    .and_then(Value::as_string)
                    .and_then(|encoded| php_value::vectors::base64(&encoded.to_string_lossy()).ok())
                    .unwrap_or_default();
                Value::Array(PhpArray::list([
                    Value::string("throws"),
                    outcome.get(&Key::Int(1)).cloned().unwrap_or(Value::Null),
                    Value::String(normalize(&String::from_utf8_lossy(&message)).into()),
                ]))
            }
            other => other.clone(),
        };
        out.insert(key.clone(), value);
    }
    Value::Array(out)
}

/// One connection through a sequence of operations.
#[tokio::test]
async fn sequence() {
    let Some((live, data)) = server("sequence").await else {
        return;
    };
    for driver in DRIVERS {
        let connection = fresh(live.get_params(), driver);
        drop_tables(&connection, "rec_t").await.unwrap();
        for case in data[driver]["sequence"].as_array().unwrap() {
            let Value::Array(steps) = decode(&case[0]).unwrap() else {
                panic!("step");
            };
            let context = format!("{driver} {steps:?}");
            let outcome = step(&connection, driver, &steps).await;
            match (case[1][0].as_str(), outcome) {
                (Some("ok"), Ok(value)) => {
                    let expected = normalize_nested(nested_recorded(decode(&case[1][1]).unwrap()));
                    let value = normalize_nested(value);
                    if !expected.identical(&value) {
                        failure(&context, &format!("expected {expected:?}, got {value:?}"));
                    }
                }
                (_, outcome) => assert_outcome(&context, &case[1], outcome),
            }
        }
    }
    report();
}

/// The messages of nested outcomes normalized.
fn normalize_nested(value: Value) -> Value {
    match value {
        Value::String(s) => match std::str::from_utf8(s.as_bytes()) {
            Ok(text) => Value::String(normalize(text).into()),
            Err(_) => Value::String(s),
        },
        Value::Array(array) => {
            let mut out = PhpArray::new();
            for (key, value) in array.iter() {
                out.insert(key.clone(), normalize_nested(value.clone()));
            }
            Value::Array(out)
        }
        other => other,
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one case per recorded connection")]
async fn connectErrors() {
    let Some((live, data)) = server("connectErrors").await else {
        return;
    };
    for driver in DRIVERS {
        // The oracle's connection of its other sections stays open: oci8's
        // `oci_connect()` gives it again to a connection of the same
        // parameters.
        let open = fresh(live.get_params(), driver);
        open.fetch_one("SELECT 1 FROM DUAL", &none(), &no_types())
            .await
            .unwrap();
        let cases = data[driver]["connect"].as_array().unwrap();
        let with = |pairs: &[(&str, Value)], session: bool| {
            let mut params = on(live.get_params(), driver);
            for (key, value) in pairs {
                params.insert(*key, value.clone());
            }
            DriverManager::get_connection(params, session.then(oci_support::configuration)).unwrap()
        };
        let one = |connection: Connection, sql: &'static str| async move {
            connection
                .fetch_one(sql, &none(), &no_types())
                .await
                .map(|value| value.unwrap_or(Value::Bool(false)))
        };
        let all = |connection: Connection, sql: &'static str| async move {
            connection
                .fetch_all_numeric(sql, &none(), &no_types())
                .await
                .map(rows)
        };
        let context = |name: &str| format!("{driver} {name}");
        let dual = "SELECT 1 FROM DUAL";
        assert_outcome(
            &context("servicename"),
            &cases[0],
            one(
                with(&[("servicename", Value::string("no_such_service"))], true),
                dual,
            )
            .await,
        );
        assert_outcome(
            &context("password"),
            &cases[1],
            one(with(&[("password", Value::string("wrong"))], true), dual).await,
        );
        assert_outcome(
            &context("user"),
            &cases[2],
            one(with(&[("user", Value::string("no_such_user"))], true), dual).await,
        );
        assert_outcome(
            &context("port 1"),
            &cases[3],
            one(with(&[("port", Value::Int(1))], true), dual).await,
        );
        let mut exclusive = PhpArray::new();
        exclusive.insert("exclusive", Value::Bool(true));
        assert_outcome(
            &context("persistent exclusive"),
            &cases[4],
            one(
                with(
                    &[
                        ("persistent", Value::Bool(true)),
                        ("driverOptions", Value::Array(exclusive)),
                    ],
                    true,
                ),
                dual,
            )
            .await,
        );
        assert_outcome(
            &context("no charset"),
            &cases[5],
            one(
                with(&[("charset", Value::Null)], true),
                "SELECT N'Я' FROM DUAL",
            )
            .await,
        );
        assert_outcome(
            &context("no session"),
            &cases[6],
            all(
                with(&[], false),
                "SELECT SYSDATE - SYSDATE, TO_CHAR(DATE '2020-01-02'), 1.5, TIMESTAMP '2020-01-02 03:04:05' FROM DUAL",
            )
            .await,
        );
        assert_outcome(
            &context("no session NLS"),
            &cases[7],
            all(
                with(&[], false),
                "SELECT parameter, value FROM nls_session_parameters WHERE parameter IN ('NLS_DATE_FORMAT', 'NLS_NUMERIC_CHARACTERS', 'NLS_TIMESTAMP_FORMAT', 'NLS_LANGUAGE', 'NLS_TERRITORY') ORDER BY parameter",
            )
            .await,
        );
        // The module is the client program (`php@<host> (TNS V1-V3)`).
        match one(
            with(&[], true),
            "SELECT SYS_CONTEXT('USERENV', 'MODULE') FROM DUAL",
        )
        .await
        {
            Ok(Value::String(_)) => {}
            other => failure(&context("module"), &format!("{other:?}")),
        }
        assert_outcome(
            &context("schema"),
            &cases[9],
            one(
                with(&[], true),
                "SELECT SYS_CONTEXT('USERENV', 'CURRENT_SCHEMA') FROM DUAL",
            )
            .await,
        );
        drop(open);
    }
    report();
}

#[test]
fn messages_are_normalized() {
    assert_eq!(
        normalize("unique constraint (DOCTRINE_VECTORS.SYS_C009063) violated; SYS_C"),
        "unique constraint (<user>.SYS_C<id>) violated; SYS_C"
    );
}

/// A `BLOB` parameter of each size that the thin client sends in another
/// way, into a `BLOB` and a `CLOB` column and from a PL/SQL block.
#[tokio::test]
async fn blobParameterSizes() {
    let Some((live, _)) = server("blobParameterSizes").await else {
        return;
    };
    let connection = fresh(live.get_params(), "oci8");
    drop_tables(&connection, "rec_s").await.unwrap();
    connection
        .execute_statement(
            "CREATE TABLE rec_s (n NUMBER(9), b BLOB, c CLOB)",
            &none(),
            &no_types(),
        )
        .await
        .unwrap();
    for size in [1, 2000, 2001, 4001, 32_767, 32_768, 200_000] {
        for sql in [
            "INSERT INTO rec_s (b, n) VALUES (?, ?)",
            "INSERT INTO rec_s (c, n) VALUES (?, ?)",
            "BEGIN INSERT INTO rec_s (b, n) VALUES (?, ?); END;",
        ] {
            let mut statement = connection.prepare(sql).await.unwrap();
            statement
                .bind_value(
                    1,
                    Value::String(vec![b'x'; size].into()),
                    ParameterType::LargeObject,
                )
                .unwrap();
            statement
                .bind_value(
                    2,
                    Value::Int(i64::try_from(size).unwrap()),
                    ParameterType::Integer,
                )
                .unwrap();
            let outcome = statement.execute_statement().await;
            // More than a `RAW` holds goes into a `BLOB` column only
            // (issue 73).
            if size > 32_767 && !sql.starts_with("INSERT INTO rec_s (b") {
                assert!(
                    [1460, 1461].contains(&outcome.unwrap_err().code()),
                    "{size} {sql}"
                );
                continue;
            }
            assert_eq!(outcome.unwrap(), 1, "{size} {sql}");
            let column = if sql.contains("(c, n)") { "c" } else { "b" };
            let text = if column == "c" { "c" } else { "TO_CLOB(b)" };
            let read = connection
                .fetch_numeric(
                    &format!(
                        "SELECT DBMS_LOB.GETLENGTH({column}), TO_CHAR(DBMS_LOB.SUBSTR({text}, 4, 1)) FROM rec_s"
                    ),
                    &none(),
                    &no_types(),
                )
                .await
                .unwrap();
            assert_eq!(
                read,
                Some(PhpArray::list([
                    Value::string(size.to_string()),
                    Value::string(&"xxxx"[..size.min(4)]),
                ])),
                "{size} {sql}"
            );
            connection
                .execute_statement("DELETE FROM rec_s", &none(), &no_types())
                .await
                .unwrap();
        }
    }
    drop_tables(&connection, "rec_s").await.unwrap();
}
