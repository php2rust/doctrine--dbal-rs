//! Port of tests/Functional/StatementTest.php on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server).
//! The tables and the SQL of `SQLitePlatform` are recorded
//! (tests/data/connection.json).
//!
//! Upstream: doctrine/dbal tests/Functional/StatementTest.php

use connection_support::{array, drop_and_create_table, i, list, no_types, platform_sql, s};
use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::Value;
use php2rs_compatibility_tools::value::vectors::phpunit_equals;
use php2rs_doctrine_dbal::{Connection, Exception, ParameterType};
use test_util::TestConnection;

use crate::{connection_support, schema_manager_support, test_util};

async fn set_up() -> TestConnection {
    let connection = test_util::connection().await;
    drop_and_create_table(&connection, "stmt_test").await;
    connection
}

async fn insert_ids(connection: &Connection) {
    for id in [1, 2] {
        connection
            .insert("stmt_test", &array([("id", i(id))]), &no_types())
            .await
            .unwrap();
    }
}

fn rows(rows: Vec<php_value::PhpArray>) -> Value {
    Value::Array(php_value::PhpArray::list(
        rows.into_iter().map(Value::Array),
    ))
}

#[tokio::test]
async fn testStatementIsReusableAfterFreeingResult() {
    let connection = set_up().await;
    insert_ids(&connection).await;
    let mut stmt = connection
        .prepare("SELECT id FROM stmt_test ORDER BY id")
        .await
        .unwrap();
    let mut result = stmt.execute_query().await.unwrap();
    let id = result.fetch_one().unwrap();
    assert!(phpunit_equals(&i(1), &id.unwrap()));
    result.free();
    let mut result = stmt.execute_query().await.unwrap();
    assert!(phpunit_equals(&i(1), &result.fetch_one().unwrap().unwrap()));
    assert!(phpunit_equals(&i(2), &result.fetch_one().unwrap().unwrap()));
}

#[tokio::test]
async fn testReuseStatementWithLongerResults() {
    if test_util::is_driver_one_of(&["pdo_oci"]) {
        test_util::mark_test_skipped(
            "testReuseStatementWithLongerResults",
            "PDO_OCI doesn't support fetching blobs via PDOStatement::fetchAll()",
        );
        return;
    }
    let connection = set_up().await;
    drop_and_create_table(&connection, "stmt_longer_results").await;
    connection
        .insert(
            "stmt_longer_results",
            &array([("param", s("param1")), ("val", s("X"))]),
            &no_types(),
        )
        .await
        .unwrap();
    let mut stmt = connection
        .prepare("SELECT param, val FROM stmt_longer_results ORDER BY param")
        .await
        .unwrap();
    let result = stmt
        .execute_query()
        .await
        .unwrap()
        .fetch_all_numeric()
        .unwrap();
    assert!(phpunit_equals(
        &rows(vec![list([s("param1"), s("X")])]),
        &rows(result)
    ));
    connection
        .insert(
            "stmt_longer_results",
            &array([("param", s("param2")), ("val", s("A bit longer value"))]),
            &no_types(),
        )
        .await
        .unwrap();
    let result = stmt
        .execute_query()
        .await
        .unwrap()
        .fetch_all_numeric()
        .unwrap();
    assert!(phpunit_equals(
        &rows(vec![
            list([s("param1"), s("X")]),
            list([s("param2"), s("A bit longer value")]),
        ]),
        &rows(result)
    ));
}

#[tokio::test]
async fn testFetchLongBlob() {
    if test_util::is_driver_one_of(&["pdo_oci"]) {
        // markTestSkipped("DBAL doesn't support storing LOBs represented as streams using PDO_OCI")
        return;
    }
    let connection = set_up().await;

    // ini_set('memory_limit', '4G') has no Rust counterpart.

    let table = php2rs_doctrine_dbal::schema::Table::editor()
        .set_unquoted_name("stmt_long_blob", None)
        .set_columns(vec![
            schema_manager_support::column("contents", php2rs_doctrine_dbal::types::Types::BLOB)
                .set_length(Some(0xffff_ffff))
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    schema_manager_support::drop_and_create_table(&connection, &table).await;

    // base64_decode(<<<'EOF' ... EOF, true), through a data: stream.
    let encoded = concat!(
        "H4sICJRACVgCA2RvY3RyaW5lLmljbwDtVNtLFHEU/ia1i9fVzVWxvJSrZmoXS6pd0zK7QhdNc03z",
        "lrpppq1pWqJCFERZkUFEDybYBQqJhB6iUOqhh+whgl4qkF6MfGh+s87O7GVmO6OlBfUfdIZvznxn",
        "fpzznW9gAI4unQ50XwirH2AAkEygEuIwU58ODnPBzXGv14sEq4BrwzKKL4sY++SGTz6PodcutN5x",
        "IPvsFCa+K9CXMfS/cOL5OxesN0Wceygho0WAXVLwcUJBdDVDaqOAij4Rrz640XlXQmAxQ16PHU63",
        "iqdvXbg4JOHLpILBUSdM7XZEVDDcfuZEbI2ASaYguUGAroSh97GMngcSeFFFerMdI+/dyGy1o+GW",
        "Ax5FxfAbFwoviajuc+DCIwn+RTwGRmRIThXxdQJyu+z4/NUDYz2DKCsILuERWsoQfoQhqpLhyhMZ",
        "XfcknBmU0NLvQArpTm0SsI5mqKqKuFoGc8cUcjrtqLohom1AgtujQnapmJJU+BbwCLIwhJXyiKlh",
        "MB4TkFgvIK3JjrRmAefJm+77Eiqvi+SvCq/qJahQyWuVuEpcIa7QLh7Kbsourb9b66/pZdAd1voz",
        "fCNfwsp46OnZQPojSX9UFcNy+mYJNDeJPHtJfqeR/nSaPTzmwlXar5dQ1adpd+B//I9/hi0xuCPQ",
        "Nkvb5um37Wtc+auQXZsVxEVYD5hnCilxTaYYjsuxLlsxXUitzd2hs3GWHLM5UOM7Fy8t3xiat4fb",
        "sneNxmNb/POO1pRXc7vnF2nc13Rq0cFWiyXkuHmzxuOtzUYfC7fEmK/3mx4QZd5u4E7XJWz6+dey",
        "Za4tXHUiPyB8Vm781oaT+3fN6Y/eUFDfPkcNWetNxb+tlxEZsPqPdZMOzS4rxwJ8CDC+ABj1+Tu0",
        "d+N0hqezcjblboJ3Bj8ARJilHX4FAAA=",
    );
    let decoder = php_value::stream::fopen(
        format!("data://text/plain;base64,{encoded}").as_bytes(),
        b"r",
    )
    .unwrap()
    .unwrap();
    let contents = Value::String(
        php_value::stream::stream_get_contents(&decoder, None, -1)
            .unwrap()
            .unwrap(),
    );

    let mut data = php_value::PhpArray::new();
    data.insert("contents", contents.clone());
    connection
        .insert(
            "stmt_long_blob",
            &data,
            &std::iter::once((0_i64.into(), ParameterType::LargeObject.into())).collect(),
        )
        .await
        .unwrap();

    let mut stmt = connection
        .prepare("SELECT contents FROM stmt_long_blob")
        .await
        .unwrap();
    let mut result = stmt.execute_query().await.unwrap();

    let stream = php2rs_doctrine_dbal::types::get_type(php2rs_doctrine_dbal::types::Types::BLOB)
        .unwrap()
        .convert_to_php_value(
            &result.fetch_one().unwrap().unwrap_or(Value::Bool(false)),
            schema_manager_support::platform(&connection).await,
        )
        .unwrap();

    let Value::Resource(stream) = stream else {
        panic!("{stream:?} is not a stream resource");
    };
    assert!(
        contents.identical(&Value::String(
            php_value::stream::stream_get_contents(&stream, None, -1)
                .unwrap()
                .unwrap()
        ))
    );
}

#[tokio::test]
async fn testIncompletelyFetchedStatementDoesNotBlockConnection() {
    let connection = set_up().await;
    insert_ids(&connection).await;
    let mut stmt1 = connection
        .prepare("SELECT id FROM stmt_test")
        .await
        .unwrap();
    let mut result = stmt1.execute_query().await.unwrap();
    result.fetch_associative().unwrap();
    let mut result = stmt1.execute_query().await.unwrap();
    // fetching only one record out of two
    result.fetch_associative().unwrap();
    assert!(phpunit_equals(
        &i(1),
        &connection
            .fetch_one(
                "SELECT id FROM stmt_test WHERE id = ?",
                &list([i(1)]),
                &no_types()
            )
            .await
            .unwrap()
            .unwrap()
    ));
}

#[tokio::test]
async fn testReuseStatementAfterFreeingResult() {
    let connection = set_up().await;
    insert_ids(&connection).await;
    let mut stmt = connection
        .prepare("SELECT id FROM stmt_test WHERE id = ?")
        .await
        .unwrap();
    stmt.bind_string(1, i(1)).unwrap();
    let mut result = stmt.execute_query().await.unwrap();
    let id = result.fetch_one().unwrap();
    assert!(phpunit_equals(&i(1), &id.unwrap()));
    result.free();
    stmt.bind_string(1, i(2)).unwrap();
    let mut result = stmt.execute_query().await.unwrap();
    let id = result.fetch_one().unwrap();
    assert!(phpunit_equals(&i(2), &id.unwrap()));
}

#[tokio::test]
async fn testReuseStatementWithReboundValue() {
    let connection = set_up().await;
    insert_ids(&connection).await;
    let mut stmt = connection
        .prepare("SELECT id FROM stmt_test WHERE id = ?")
        .await
        .unwrap();
    stmt.bind_string(1, i(1)).unwrap();
    let mut result = stmt.execute_query().await.unwrap();
    assert!(phpunit_equals(&i(1), &result.fetch_one().unwrap().unwrap()));
    stmt.bind_string(1, i(2)).unwrap();
    let mut result = stmt.execute_query().await.unwrap();
    assert!(phpunit_equals(&i(2), &result.fetch_one().unwrap().unwrap()));
}

#[tokio::test]
async fn testBindInvalidNamedParameter() {
    if test_util::is_driver_one_of(&["ibm_db2", "mysqli", "pgsql", "sqlsrv"]) {
        test_util::mark_test_skipped(
            "testBindInvalidNamedParameter",
            "The driver does not support named statement parameters",
        );
        return;
    }
    if test_util::is_driver_one_of(&["sqlite3"]) {
        test_util::mark_test_skipped(
            "testBindInvalidNamedParameter",
            "SQLite3 does not report this error",
        );
        return;
    }
    let connection = set_up().await;
    let mut statement = connection
        .prepare(&platform_sql(&connection, "dummy_select_foo").await)
        .await
        .unwrap();
    let e = async {
        statement.bind_string("bar", s("baz"))?;
        statement.execute_query().await
    }
    .await
    .unwrap_err();
    assert!(e.is_instance_of(Exception::DRIVER_EXCEPTION));
}

#[tokio::test]
async fn testParameterBindingOrder() {
    let connection = set_up().await;
    // some supported drivers don't support selecting an untyped literal
    // from a dummy table, so we wrap it into a function that assumes its
    // type
    let mut stmt = connection
        .prepare(&platform_sql(&connection, "length_length").await)
        .await
        .unwrap();
    stmt.bind_string(2, s("banana")).unwrap();
    stmt.bind_string(1, s("apple")).unwrap();
    let row = stmt.execute_query().await.unwrap().fetch_numeric().unwrap();
    assert!(phpunit_equals(
        &Value::Array(list([i(5), i(6)])),
        &Value::Array(row.unwrap())
    ));
}

#[tokio::test]
async fn testFetchInColumnMode() {
    let connection = set_up().await;
    let result = connection
        .execute_query(
            &platform_sql(&connection, "dummy_select").await,
            &connection_support::none(),
            &no_types(),
        )
        .await
        .unwrap()
        .fetch_one()
        .unwrap();
    assert!(phpunit_equals(&i(1), &result.unwrap()));
}

#[tokio::test]
async fn testExecWithRedundantParameters() {
    let connection = set_up().await;
    if test_util::is_driver_one_of(&["pdo_mysql", "pdo_oci", "pdo_sqlsrv"]) {
        test_util::mark_test_skipped(
            "testExecWithRedundantParameters",
            "The underlying implementation of the driver does not report redundant parameters",
        );
        return;
    }
    if test_util::is_driver_one_of(&["ibm_db2"]) {
        test_util::mark_test_skipped(
            "testExecWithRedundantParameters",
            "db2_execute() does not report redundant parameters",
        );
        return;
    }
    if test_util::is_driver_one_of(&["sqlsrv"]) {
        test_util::mark_test_skipped(
            "testExecWithRedundantParameters",
            "sqlsrv_prepare() does not report redundant parameters",
        );
        return;
    }
    let mut stmt = connection
        .prepare(&platform_sql(&connection, "dummy_select").await)
        .await
        .unwrap();
    let e = async {
        stmt.bind_string(1, Value::Null)?;
        stmt.execute_query().await
    }
    .await
    .unwrap_err();
    if test_util::is_driver_one_of(&["mysqli"]) {
        assert!(e.is_instance_of("Error"), "{e}");
    } else {
        // we want to make sure the exception is thrown by the DBAL code,
        // not by PHPUnit due to a PHP-level error, but the wrapper
        // connection wraps everything in a DBAL exception
        assert!(e.is_instance_of("Doctrine\\DBAL\\Exception"));
    }
}

#[tokio::test]
async fn testExecuteQuery() {
    let connection = set_up().await;
    let result = connection
        .prepare(&platform_sql(&connection, "dummy_select").await)
        .await
        .unwrap()
        .execute_query()
        .await
        .unwrap()
        .fetch_one()
        .unwrap();
    assert!(phpunit_equals(&i(1), &result.unwrap()));
}

#[tokio::test]
async fn testExecuteStatement() {
    let connection = set_up().await;
    connection
        .insert("stmt_test", &array([("id", i(1))]), &no_types())
        .await
        .unwrap();
    let mut stmt = connection
        .prepare("UPDATE stmt_test SET name = ? WHERE id = 1")
        .await
        .unwrap();
    stmt.bind_string(1, s("bar")).unwrap();
    assert_eq!(stmt.execute_statement().await.unwrap(), 1);
    let mut stmt = connection
        .prepare("UPDATE stmt_test SET name = ? WHERE id = ?")
        .await
        .unwrap();
    stmt.bind_string(1, s("foo")).unwrap();
    stmt.bind_value(2, i(1), ParameterType::String).unwrap();
    assert_eq!(stmt.execute_statement().await.unwrap(), 1);
}
