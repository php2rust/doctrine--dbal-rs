//! The sqlite3 driver against what it gives through DBAL in PHP 8.4
//! (tests/data/sqlite3.json, `scripts/record.sh dbal-sqlite3`): the
//! binding of each value with each parameter type, errors and their
//! conversion, values, `rowCount()`, `executeStatement()`,
//! `lastInsertId()`, `quote()`, column names, connection errors, and what
//! the `SQLite3` extension does that those leave open ("extra").
//!
//! Upstream: none

use connection_support::{assert_outcome, no_types, none, text};
use php2rs_compatibility_tools::value::vectors::decode;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::driver::Driver as _;
use php2rs_doctrine_dbal::driver::sqlite3::{self, Driver};
use php2rs_doctrine_dbal::{Connection, DriverManager, Exception, ParameterType};

use crate::connection_support;

/// tests/data/sqlite3.json.
fn data() -> &'static serde_json::Value {
    static DATA: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/sqlite3.json"
        ))
        .expect("tests/data/sqlite3.json (scripts/record.sh dbal-sqlite3)");
        serde_json::from_str(&text).expect("valid JSON")
    })
}

/// `DriverManager::getConnection(['driver' => 'sqlite3', 'memory' => true])`.
fn sqlite3() -> Connection {
    DriverManager::get_connection(
        connection_support::array([
            ("driver", connection_support::s("sqlite3")),
            ("memory", Value::Bool(true)),
        ]),
        None,
    )
    .unwrap()
}

fn rows(rows: Vec<PhpArray>) -> Value {
    Value::Array(PhpArray::list(rows.into_iter().map(Value::Array)))
}

fn parameter_type(json: &serde_json::Value) -> ParameterType {
    assert_eq!(json[0], "enum");
    ParameterType::from_name(json[2].as_str().unwrap()).unwrap()
}

#[tokio::test]
async fn bindingMatrix() {
    for case in data()["bind"].as_array().unwrap() {
        let type_ = parameter_type(&case[0]);
        let value = decode(&case[1]).unwrap();
        let connection = sqlite3();
        let outcome = async {
            let mut statement = connection.prepare("SELECT typeof(?), ?").await?;
            statement.bind_value(1, value.clone(), type_)?;
            statement.bind_value(2, value.clone(), type_)?;
            let row = statement.execute_query().await?.fetch_numeric()?;
            Ok::<_, Exception>(row.map_or(Value::Bool(false), Value::Array))
        }
        .await;
        assert_outcome(&format!("{type_:?} {value:?}"), &case[2], outcome);
    }
}

#[tokio::test]
async fn errors() {
    for case in data()["errors"].as_array().unwrap() {
        let sql = text(&case[0]);
        let outcome = sqlite3()
            .execute_statement(&sql, &none(), &no_types())
            .await
            .map(Value::Int);
        assert_outcome(&format!("executeStatement {sql}"), &case[1], outcome);
        let connection = sqlite3();
        let outcome = async {
            Ok(rows(
                connection
                    .execute_query(&sql, &none(), &no_types())
                    .await?
                    .fetch_all_numeric()?,
            ))
        }
        .await;
        assert_outcome(&format!("executeQuery {sql}"), &case[2], outcome);
        let connection = sqlite3();
        let outcome = async {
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
        assert_outcome(&format!("prepare {sql}"), &case[3], outcome);
    }
}

#[tokio::test]
async fn fetchedValues() {
    for case in data()["fetched"].as_array().unwrap() {
        let sql = text(&case[0]);
        let outcome = sqlite3()
            .fetch_numeric(&sql, &none(), &no_types())
            .await
            .map(|row| row.map_or(Value::Bool(false), Value::Array));
        assert_outcome(&format!("fetchNumeric {sql}"), &case[1], outcome);
        let outcome = sqlite3()
            .fetch_associative(&sql, &none(), &no_types())
            .await
            .map(|row| row.map_or(Value::Bool(false), Value::Array));
        assert_outcome(&format!("fetchAssociative {sql}"), &case[2], outcome);
    }
}

fn arg(step: &PhpArray, index: i64) -> Value {
    step.get(&Key::Int(index)).cloned().unwrap_or(Value::Null)
}

fn arg_text(step: &PhpArray, index: i64) -> String {
    arg(step, index)
        .as_string()
        .map_or_default(|s| s.to_string_lossy().into_owned())
}

fn step_of(json: &serde_json::Value) -> PhpArray {
    let Value::Array(step) = decode(json).unwrap() else {
        panic!("step");
    };
    step
}

/// One connection through a sequence of operations.
#[tokio::test]
async fn sequence() {
    let connection = sqlite3();
    for case in data()["sequence"].as_array().unwrap() {
        let step = step_of(&case[0]);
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
}

#[tokio::test]
async fn connectErrors() {
    let cases = data()["connect"].as_array().unwrap();
    let params = [
        connection_support::array([
            ("driver", connection_support::s("sqlite3")),
            ("path", connection_support::s("/nonexistent/dir/db.sqlite")),
        ]),
        connection_support::array([
            ("driver", connection_support::s("sqlite3")),
            ("user", Value::Int(1)),
            ("memory", Value::Bool(true)),
        ]),
    ];
    for (params, expected) in params.into_iter().zip(cases) {
        let connection = DriverManager::get_connection(params, None).unwrap();
        let outcome = connection
            .execute_query("SELECT 1", &none(), &no_types())
            .await
            .map(|_| Value::Null);
        // The recorder's outcome of a Result object is ["object", class, ...].
        match expected[0].as_str() {
            Some("ok") => assert!(outcome.is_ok(), "connect: {outcome:?}"),
            _ => assert_outcome("connect", expected, outcome),
        }
    }
}

/// `(new Driver())->connect(['memory' => true])`.
async fn driver_connection() -> std::sync::Arc<dyn php2rs_doctrine_dbal::driver::Connection> {
    Driver::new()
        .connect(&connection_support::array([("memory", Value::Bool(true))]))
        .await
        .unwrap()
}

/// What the `SQLite3` extension does that the cases above leave open.
#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one arm per recorded case")]
async fn extra() {
    for case in data()["extra"].as_array().unwrap() {
        let step = step_of(&case[0]);
        let op = arg_text(&step, 0);
        if op == "nested" {
            // `$native->exec('BEGIN')` twice: the native SQLite3 object's
            // own API, which the port does not give (it gives the
            // rusqlite connection).
            continue;
        }
        let conn = sqlite3();
        let outcome: Result<Value, Exception> = async {
            Ok(match op.as_str() {
                "twice" => {
                    conn.execute_statement(&arg_text(&step, 1), &none(), &no_types())
                        .await?;
                    let inserted = rows(
                        conn.execute_query(&arg_text(&step, 2), &none(), &no_types())
                            .await?
                            .fetch_all_numeric()?,
                    );
                    let count = conn
                        .fetch_one(&arg_text(&step, 3), &none(), &no_types())
                        .await?
                        .unwrap_or(Value::Bool(false));
                    Value::Array(PhpArray::list([inserted, count]))
                }
                "queryRows" => rows(
                    conn.execute_query(&arg_text(&step, 1), &none(), &no_types())
                        .await?
                        .fetch_all_numeric()?,
                ),
                "prepareRows" => rows(
                    conn.prepare(&arg_text(&step, 1))
                        .await?
                        .execute_query()
                        .await?
                        .fetch_all_numeric()?,
                ),
                "statement" => {
                    let count = conn
                        .execute_statement(&arg_text(&step, 1), &none(), &no_types())
                        .await?;
                    let all = rows(
                        conn.fetch_all_numeric("SELECT * FROM y", &none(), &no_types())
                            .await?,
                    );
                    Value::Array(PhpArray::list([Value::Int(count), all]))
                }
                "columnCount" => Value::Int(
                    i64::try_from(
                        conn.execute_query(&arg_text(&step, 1), &none(), &no_types())
                            .await?
                            .column_count()?,
                    )
                    .unwrap(),
                ),
                "freeThenFetch" => {
                    let mut result = conn
                        .execute_query(&arg_text(&step, 1), &none(), &no_types())
                        .await?;
                    result.free();
                    let row = result
                        .fetch_numeric()?
                        .map_or(Value::Bool(false), Value::Array);
                    let count = i64::try_from(result.column_count()?).unwrap();
                    Value::Array(PhpArray::list([row, Value::Int(count)]))
                }
                "fetchAfterEnd" => {
                    let mut result = conn
                        .execute_query(&arg_text(&step, 1), &none(), &no_types())
                        .await?;
                    let mut fetched = Vec::new();
                    for _ in 0..3 {
                        fetched.push(
                            result
                                .fetch_numeric()?
                                .map_or(Value::Bool(false), Value::Array),
                        );
                    }
                    Value::Array(PhpArray::list(fetched))
                }
                "transaction" => {
                    conn.execute_statement("CREATE TABLE z (id INTEGER)", &none(), &no_types())
                        .await?;
                    conn.begin_transaction().await?;
                    conn.execute_statement("INSERT INTO z VALUES (1)", &none(), &no_types())
                        .await?;
                    if arg_text(&step, 1) == "commit" {
                        conn.commit().await?;
                    } else {
                        conn.roll_back().await?;
                    }
                    rows(
                        conn.fetch_all_numeric("SELECT * FROM z", &none(), &no_types())
                            .await?,
                    )
                }
                "commitWithout" => {
                    driver_connection().await.commit().await?;
                    Value::Null
                }
                "lastInsertIdType" => {
                    conn.execute_statement(
                        "CREATE TABLE w (id INTEGER PRIMARY KEY)",
                        &none(),
                        &no_types(),
                    )
                    .await?;
                    conn.execute_statement("INSERT INTO w VALUES (42)", &none(), &no_types())
                        .await?;
                    conn.last_insert_id().await?
                }
                "driverLastInsertId" => {
                    let driver = driver_connection().await;
                    driver
                        .exec("CREATE TABLE w (id INTEGER PRIMARY KEY)")
                        .await?;
                    driver.exec("INSERT INTO w VALUES (42)").await?;
                    driver.last_insert_id().await?
                }
                "driverParams" => {
                    let Value::Array(params) = arg(&step, 1) else {
                        panic!("params");
                    };
                    Driver::new().connect(&params).await?;
                    Value::Null
                }
                "serverVersion" => {
                    let version = conn.get_server_version().await?;
                    let parts: Vec<&str> = version.split('.').collect();
                    let matches = parts.len() == 3
                        && parts.iter().all(|part| {
                            !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
                        });
                    Value::Int(i64::from(matches))
                }
                "nativeClass" => {
                    // `$conn->getNativeConnection()::class` is `SQLite3`.
                    assert!(sqlite3::is_sqlite3(&conn.get_native_connection().await?));
                    Value::string("SQLite3")
                }
                other => panic!("unknown step {other}"),
            })
        }
        .await;
        assert_outcome(&format!("{step:?}"), &case[1], outcome);
    }
}

/// A column name that is not UTF-8. SQL is UTF-8 here, so the test writes
/// the bytes into the database file, as another program can. PHP 8.4.27
/// gives the same bytes with both drivers.
#[tokio::test]
async fn columnNameThatIsNotUtf8() {
    for driver in ["pdo_sqlite", "sqlite3"] {
        let path = std::env::temp_dir().join(format!(
            "doctrine_dbal_column_name_{driver}_{}.sqlite",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let connect = || {
            let params = connection_support::array([
                ("driver", connection_support::s(driver)),
                ("path", connection_support::s(path.to_str().unwrap())),
            ]);
            DriverManager::get_connection(params, None).unwrap()
        };

        let connection = connect();
        for sql in [
            "CREATE TABLE t (id INTEGER, n_ame TEXT)",
            "INSERT INTO t VALUES (1, 'a')",
        ] {
            connection
                .execute_statement(sql, &none(), &no_types())
                .await
                .unwrap();
        }
        connection.close();
        drop(connection);

        let mut file = std::fs::read(&path).unwrap();
        let at = file.windows(5).position(|w| w == b"n_ame").unwrap();
        file[at + 1] = 0xe9;
        std::fs::write(&path, file).unwrap();

        let connection = connect();
        // The comment is a statement of its own to SQLite.
        for sql in ["SELECT * FROM t", "/* t */; SELECT * FROM t"] {
            let row = connection
                .fetch_associative(sql, &none(), &no_types())
                .await
                .unwrap()
                .unwrap();
            let names: Vec<_> = row.keys().map(|key| key.bytes().into_owned()).collect();
            assert_eq!(
                vec![b"id".to_vec(), b"n\xe9ame".to_vec()],
                names,
                "{driver}"
            );
        }
        let result = connection
            .execute_query("SELECT * FROM t", &none(), &no_types())
            .await
            .unwrap();
        let name = result.get_column_name(1).unwrap();
        assert_eq!(b"n\xe9ame", name.as_bytes(), "{driver}");
        drop(result);
        connection.close();
        drop(connection);
        std::fs::remove_file(&path).unwrap();
    }
}
