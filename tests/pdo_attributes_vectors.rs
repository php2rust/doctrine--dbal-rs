//! The `driverOptions` of the PDO drivers, several statements in one
//! `prepare()`, and the state of `MySQL`'s transaction, against what PHP 8.4
//! gives (`tests/data/pdo_attributes.json`, `scripts/record.sh
//! dbal-pdo-attributes`).
//!
//! `SQLite` always runs. The servers are `DBAL_TEST_PGSQL_URL` and
//! `DBAL_TEST_MYSQL_URL`; without the variable a test passes with a note.
//!
//! Upstream: none

use std::sync::{Arc, OnceLock};

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::driver::{Connection, Driver};
use php2rs_doctrine_dbal::{Exception, ParameterType};
use serde_json::{Value as Json, json};

/// The cases of a server: `[driver options, steps, outcomes]`.
fn cases(server: &str) -> &'static [Json] {
    static DATA: OnceLock<Json> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        serde_json::from_str(include_str!("data/pdo_attributes.json")).expect("JSON")
    });
    data[server].as_array().expect("cases")
}

fn value(json: &Json) -> Value {
    match json {
        Json::Null => Value::Null,
        Json::Bool(value) => Value::Bool(*value),
        Json::Number(number) => number
            .as_i64()
            .map_or_else(|| Value::Float(number.as_f64().unwrap()), Value::Int),
        Json::String(text) => Value::string(text.as_str()),
        Json::Array(values) => Value::Array(PhpArray::list(values.iter().map(value))),
        Json::Object(_) => panic!("{json}"),
    }
}

fn to_json(value: &Value) -> Json {
    match value {
        Value::Null => Json::Null,
        Value::Bool(value) => json!(value),
        Value::Int(value) => json!(value),
        Value::Float(value) => json!(value),
        Value::String(text) => json!(text.to_string_lossy()),
        other => panic!("{other:?}"),
    }
}

fn list<'a>(values: impl IntoIterator<Item = &'a Value>) -> Json {
    values.into_iter().map(to_json).collect()
}

fn objects(rows: &[PhpArray]) -> Json {
    let object = |row: &PhpArray| -> Json {
        let pairs = row.iter().map(|(key, value)| {
            let name = match key {
                Key::Int(key) => key.to_string(),
                Key::Str(key) => key.to_string_lossy().into_owned(),
            };
            (name, to_json(value))
        });
        Json::Object(pairs.collect())
    };
    rows.iter().map(object).collect()
}

/// `$connection->getNativeConnection()->inTransaction()`.
#[cfg_attr(
    not(feature = "pdo_mysql"),
    expect(clippy::unused_async, reason = "only MySQL waits")
)]
async fn in_transaction(connection: &dyn Connection) -> bool {
    let native = connection.get_native_connection();
    #[cfg(feature = "pdo_mysql")]
    {
        use php2rs_doctrine_dbal::driver::pdo_mysql::{AsyncConnection, Inner};

        if let Some(inner) = native.downcast_ref::<std::sync::Mutex<Inner>>() {
            return inner.lock().unwrap().in_transaction();
        }
        if let Some(connection) = native.downcast_ref::<AsyncConnection>() {
            return connection.in_transaction().await;
        }
    }
    drop(native);
    unreachable!("a step of the MySQL cases")
}

async fn run(connection: &dyn Connection, step: &Json) -> Result<Json, Exception> {
    let sql = step[1].as_str().unwrap_or_default();
    Ok(match step[0].as_str().unwrap() {
        "query" => objects(&connection.query(sql).await?.fetch_all_associative()?),
        "numeric" => {
            let rows = connection.query(sql).await?.fetch_all_numeric()?;
            rows.iter().map(|row| list(row.values())).collect()
        }
        "one" => to_json(&connection.query(sql).await?.fetch_one()?.unwrap()),
        "column" => list(&connection.query(sql).await?.fetch_first_column()?),
        "names" => {
            let result = connection.query(sql).await?;
            (0..result.column_count()?)
                .map(|index| {
                    let name = result.get_column_name(i64::try_from(index).unwrap());
                    Ok(json!(name.unwrap()?.to_string_lossy()))
                })
                .collect::<Result<_, Exception>>()?
        }
        "exec" => json!(connection.exec(sql).await?),
        "prepare" => json!(connection.prepare(sql).await.map(|_| true)?),
        "execute" => {
            let mut statement = connection.prepare(sql).await?;
            for (position, argument) in (1..).zip(step[2].as_array().unwrap()) {
                let r#type = if argument.is_i64() {
                    ParameterType::Integer
                } else {
                    ParameterType::String
                };
                statement.bind_value(&Key::Int(position), value(argument), r#type)?;
            }
            let mut result = statement.execute().await?;
            if result.column_count()? > 0 {
                objects(&result.fetch_all_associative()?)
            } else {
                json!(result.row_count()?)
            }
        }
        "quote" => json!(connection.quote(sql.as_bytes())?.to_string_lossy()),
        "begin" => json!(connection.begin_transaction().await.map(|()| true)?),
        "commit" => json!(connection.commit().await.map(|()| true)?),
        "rollBack" => json!(connection.roll_back().await.map(|()| true)?),
        "in" => json!(in_transaction(connection).await),
        step => panic!("{step}"),
    })
}

fn thrown(error: &Exception) -> Json {
    json!({"throws": [error.class(), error.message().to_string(), error.code()]})
}

/// Replays the cases of a server and compares each outcome. `is_known`
/// holds for an outcome that is another one on purpose
/// (docs/differences.md).
async fn replay(
    server: &str,
    driver: &dyn Driver,
    params: &PhpArray,
    is_known: fn(&Json, &Json, &Json) -> bool,
) {
    let mut wrong = Vec::new();
    for case in cases(server) {
        let (options, steps, outcomes) = (&case[0], &case[1], case[2].as_array().unwrap());
        let mut all = PhpArray::new();
        for option in options.as_array().unwrap() {
            all.insert(Key::Int(option[0].as_i64().unwrap()), value(&option[1]));
        }
        let mut params = params.clone();
        params.insert("driverOptions", Value::Array(all));
        let connection: Arc<dyn Connection> = match driver.connect(&params).await {
            Ok(connection) => connection,
            Err(error) => {
                let actual = thrown(&error);
                if actual != outcomes[0] && !is_known(options, &json!(["connect"]), &actual) {
                    wrong.push(format!("{options}: {actual}, PHP {}", outcomes[0]));
                }
                continue;
            }
        };
        let steps = steps.as_array().unwrap();
        if steps.len() != outcomes.len() {
            wrong.push(format!("{options}: connected, PHP {}", outcomes[0]));
        }
        for (at, (step, expected)) in steps.iter().zip(outcomes).enumerate() {
            let actual = run(&*connection, step)
                .await
                .unwrap_or_else(|error| thrown(&error));
            if actual != *expected && !is_known(options, step, &actual) {
                let before = &steps[at.saturating_sub(3)..at];
                wrong.push(format!(
                    "{options} {step} after {before:?}:\n    {actual}\nPHP {expected}"
                ));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// The attributes that no driver has: another class of statements.
fn is_refused(options: &Json, actual: &Json) -> bool {
    options[0][0] == 13 && actual["throws"][0] == Exception::UNSUPPORTED
}

#[cfg(feature = "pdo_sqlite")]
#[tokio::test]
async fn sqlite() {
    use php2rs_doctrine_dbal::driver::pdo_sqlite;

    let params = PhpArray::from_iter([("memory", Value::Bool(true))]);
    replay(
        "sqlite",
        &pdo_sqlite::Driver::new(),
        &params,
        |options, _, actual| {
            // `SQLITE_ATTR_EXTENDED_RESULT_CODES`.
            let refused = options[0][0] == 1002 && actual["throws"][0] == Exception::UNSUPPORTED;
            refused || is_refused(options, actual)
        },
    )
    .await;
}

#[cfg(feature = "pdo_pgsql")]
#[tokio::test]
async fn pgsql() {
    use php2rs_doctrine_dbal::driver::pdo_pgsql;

    let Some(params) = crate::pgsql_support::params("pdo_attributes pgsql") else {
        return;
    };
    replay(
        "pgsql",
        &pdo_pgsql::Driver::new(),
        &params,
        |options, _, actual| is_refused(options, actual),
    )
    .await;
}

/// PDO writes the values into the SQL. They show in the name of a column
/// without an alias, and in the text of a syntax error.
#[cfg(feature = "pdo_mysql")]
fn is_bound(options: &Json, step: &Json, actual: &Json) -> bool {
    if options[0][0] == 1013 {
        actual["throws"][2] == 1064
    } else {
        step[1] == "SELECT ?" && *actual == json!([{"?": 1}])
    }
}

/// Each server of `DBAL_TEST_MYSQL_URL`, with and without the parameter
/// `async`.
#[cfg(feature = "pdo_mysql")]
#[tokio::test]
async fn mysql() {
    use php2rs_doctrine_dbal::driver::pdo_mysql;

    let Some(live) = crate::mysql_support::mysql("pdo_attributes mysql").await else {
        return;
    };
    let version = live.get_server_version().await.unwrap();
    let server = if version.to_ascii_lowercase().contains("mariadb") {
        "mariadb"
    } else {
        "mysql"
    };
    let mut params = crate::mysql_support::params("pdo_attributes mysql").unwrap();
    for is_async in [false, true] {
        params.insert("async", Value::Bool(is_async));
        replay(
            server,
            &pdo_mysql::Driver::new(),
            &params,
            |options, step, actual| is_refused(options, actual) || is_bound(options, step, actual),
        )
        .await;
    }
}
