//! The `ibm_db2` driver (on what IBM's CLI driver gives PHP) against what
//! the `ibm_db2` extension gives through DBAL in PHP 8.4 on a live Db2 11.5
//! (`tests/data/db2.json`, `scripts/record.sh dbal-db2`): the binding of
//! each value with each parameter type, value types, errors and their
//! conversion, `rowCount()`, `columnCount()`, `free()`, `lastInsertId()`,
//! `quote()`, column names, bound parameters, transactions and the
//! driver's connection parameters.
//!
//! The server is `DBAL_TEST_DB2_URL` (the `ibm_db2` feature). Without the
//! variable each test passes with a note. A generated constraint name
//! (`SQL261203145046870`) is compared as `SQL<id>`, a table's internal ids
//! (`TBSPACEID=2, TABLEID=6`) as `<id>`, and the address and socket error
//! of a failed connection as `<host>` and `<code>`.
//!
//! Upstream: none
#![cfg(feature = "ibm_db2")]

use connection_support::{no_types, none, text};
use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::vectors::decode;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::driver::ibm_db2;
use php2rs_doctrine_dbal::{Connection, DriverManager, Exception, ParameterType};

use crate::{connection_support, db2_support, test_util};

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

/// `text` with each run of `marker` then digits (at least `min` of them)
/// as `marker<id>`.
fn ids(text: &str, marker: &str, min: usize) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(marker) {
        out.push_str(&rest[..start]);
        let after = &rest[start + marker.len()..];
        let digits = after
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(after.len());
        out.push_str(marker);
        if digits >= min {
            out.push_str("<id>");
            rest = &after[digits..];
        } else {
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// `text` with the quoted value after `label` as `replacement`.
fn quoted_after(text: &str, label: &str, replacement: &str) -> String {
    let Some(start) = text.find(label) else {
        return text.to_owned();
    };
    let value_from = start + label.len();
    let Some(end) = text[value_from..].find('"') else {
        return text.to_owned();
    };
    format!(
        "{}{replacement}{}",
        &text[..value_from],
        &text[value_from + end..]
    )
}

/// A message as compared: generated names and ids, and the address of a
/// failed connection, replaced.
fn normalize(message: &str) -> String {
    let message = ids(message, ".SQL", 9);
    let message = ids(&message, "TBSPACEID=", 1);
    let message = ids(&message, "TABLEID=", 1);
    let message = quoted_after(
        &message,
        "Location where the error was detected: \"",
        "<host>",
    );
    quoted_after(&message, "Protocol specific error code(s): \"", "<code>")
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
/// cases, or `None` without `DBAL_TEST_DB2_URL`.
async fn server(test: &str) -> Option<(test_util::TestConnection, &'static serde_json::Value)> {
    static DATA: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    let live = db2_support::db2(test).await?;
    let data = DATA.get_or_init(|| {
        let json =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/db2.json"))
                .expect("tests/data/db2.json");
        serde_json::from_str(&json).expect("JSON")
    });
    Some((live, data))
}

/// A fresh connection with the parameters (`DriverManager::getConnection()`,
/// the oracle's `db2()`).
fn fresh(params: &PhpArray) -> Connection {
    DriverManager::get_connection(params.clone(), None).unwrap()
}

fn texts(json: &serde_json::Value) -> Vec<String> {
    json.as_array().unwrap().iter().map(text).collect()
}

/// The oracle's `drop()`: drops the tables, ignoring a missing one.
async fn drop_tables(connection: &Connection, tables: &str) -> Result<(), Exception> {
    for table in tables.split(',') {
        match connection
            .execute_statement(&format!("DROP TABLE {table}"), &none(), &no_types())
            .await
        {
            Err(e) if e.is_instance_of(Exception::TABLE_NOT_FOUND_EXCEPTION) => {}
            other => {
                other?;
            }
        }
    }
    Ok(())
}

/// Drops the recorder's tables, which the schema manager tests would
/// otherwise introspect (`rec_v` has a `BOOLEAN` column, which
/// `DB2Platform` does not map, as upstream's does not).
async fn clean_up(connection: &Connection) {
    drop_tables(connection, "rec_c,rec_l,rec_p,rec_t,rec_u,rec_v,rec_w")
        .await
        .unwrap();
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
    let connection = fresh(live.get_params());
    for case in data["bind"].as_array().unwrap() {
        let type_ = parameter_type(&case[0]);
        let value = decode(&case[1]).unwrap();
        let outcome = async {
            let mut statement = connection
                .prepare("SELECT CAST(? AS VARCHAR(200)), CASE WHEN CAST(? AS VARCHAR(200)) IS NULL THEN 1 ELSE 0 END FROM SYSIBM.SYSDUMMY1")
                .await?;
            statement.bind_value(1, value.clone(), type_)?;
            statement.bind_value(2, value.clone(), type_)?;
            let row = statement.execute_query().await?.fetch_numeric()?;
            Ok::<_, Exception>(recorded(row.map_or(Value::Bool(false), Value::Array)))
        }
        .await;
        assert_outcome(&format!("{type_:?} {value:?}"), &case[2], outcome);
        let outcome = async {
            let mut statement = connection
                .prepare("SELECT HEX(CAST(? AS VARCHAR(200) FOR BIT DATA)) FROM SYSIBM.SYSDUMMY1")
                .await?;
            statement.bind_value(1, value.clone(), type_)?;
            let one = statement.execute_query().await?.fetch_one()?;
            Ok::<_, Exception>(one.unwrap_or(Value::Bool(false)))
        }
        .await;
        assert_outcome(&format!("HEX {type_:?} {value:?}"), &case[3], outcome);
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
    clean_up(&fresh(params)).await;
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
    clean_up(&fresh(params)).await;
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
async fn step(connection: &Connection, step: &PhpArray) -> Result<Value, Exception> {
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
            let columns = nested(
                result
                    .column_count()
                    .map(|count| Value::Int(i64::try_from(count).unwrap())),
            );
            let count = nested(result.row_count().map(Value::Int));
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
            assert!(ibm_db2::is_ibm_db2(&native));
            Value::string("resource (DB2 Connection)")
        }
        "serverVersion" => {
            let version = connection.get_server_version().await?;
            let selected = connection
                .fetch_one(
                    "SELECT service_level FROM TABLE (sysproc.env_get_inst_info())",
                    &none(),
                    &no_types(),
                )
                .await?
                .unwrap_or(Value::Bool(false));
            Value::Array(PhpArray::list([Value::string(version.as_str()), selected]))
        }
        "bindBinary" | "bindInteger" => {
            let mut statement = connection.prepare(&arg_text(step, 1)).await?;
            let type_ = if op == "bindBinary" {
                ParameterType::Binary
            } else {
                ParameterType::Integer
            };
            statement.bind_value(1, arg(step, 2), type_)?;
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
            rows(statement.execute_query().await?.fetch_all_numeric()?)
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
        "bindIndex" => {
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

/// One connection through a sequence of operations.
#[tokio::test]
async fn sequence() {
    let Some((live, data)) = server("sequence").await else {
        return;
    };
    let connection = fresh(live.get_params());
    drop_tables(&connection, "rec_t,rec_l").await.unwrap();
    for case in data["sequence"].as_array().unwrap() {
        let Value::Array(steps) = decode(&case[0]).unwrap() else {
            panic!("step");
        };
        let context = format!("{steps:?}");
        let outcome = step(&connection, &steps).await;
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
    clean_up(&connection).await;
    report();
}

#[tokio::test]
async fn connectErrors() {
    let Some((live, data)) = server("connectErrors").await else {
        return;
    };
    let cases = data["connect"].as_array().unwrap();
    let with = |pairs: &[(&str, Value)]| {
        let mut params = live.get_params().clone();
        for (key, value) in pairs {
            params.insert(*key, value.clone());
        }
        DriverManager::get_connection(params, None).unwrap()
    };
    let one = |connection: Connection, sql: &'static str| async move {
        connection
            .fetch_one(sql, &none(), &no_types())
            .await
            .map(|value| value.unwrap_or(Value::Bool(false)))
    };
    let dummy = "SELECT 1 FROM SYSIBM.SYSDUMMY1";
    assert_outcome(
        "dbname",
        &cases[0],
        one(with(&[("dbname", Value::string("nodb"))]), dummy).await,
    );
    assert_outcome(
        "password",
        &cases[1],
        one(with(&[("password", Value::string("wrong"))]), dummy).await,
    );
    assert_outcome(
        "user",
        &cases[2],
        one(with(&[("user", Value::string("no_such_user"))]), dummy).await,
    );
    assert_outcome(
        "port 1",
        &cases[3],
        one(with(&[("port", Value::Int(1))]), dummy).await,
    );
    assert_outcome(
        "persistent",
        &cases[4],
        one(with(&[("persistent", Value::Bool(true))]), dummy).await,
    );
    // Without a host, the CLI connects to the local host, where the
    // recorder has no server.
    match one(with(&[("host", Value::Null), ("port", Value::Null)]), dummy).await {
        Err(e) if e.code() == -30_081 || e.code() == -1_031 => {}
        other => failure("no host", &format!("{other:?}")),
    }
    assert_outcome(
        "schema",
        &cases[6],
        one(with(&[]), "SELECT CURRENT SCHEMA FROM SYSIBM.SYSDUMMY1").await,
    );
    // The application is the client program (`php` for PHP).
    match one(
        with(&[]),
        "SELECT APPLICATION_NAME FROM TABLE(MON_GET_CONNECTION(MON_GET_APPLICATION_HANDLE(), -1))",
    )
    .await
    {
        Ok(Value::String(_)) => {}
        other => failure("application", &format!("{other:?}")),
    }
    report();
}

#[test]
fn messages_are_normalized() {
    assert_eq!(
        normalize(
            "FOREIGN KEY \"DB2INST1.REC_C.SQL261203145046870\" ... column \"TBSPACEID=2, TABLEID=6, COLNO=0\""
        ),
        "FOREIGN KEY \"DB2INST1.REC_C.SQL<id>\" ... column \"TBSPACEID=<id>, TABLEID=<id>, COLNO=0\""
    );
    assert_eq!(
        normalize(
            "Location where the error was detected: \"127.0.0.1\".  Protocol specific error code(s): \"111\", \"*\""
        ),
        "Location where the error was detected: \"<host>\".  Protocol specific error code(s): \"<code>\", \"*\""
    );
}
