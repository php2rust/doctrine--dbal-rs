//! Port of tests/Functional/BlobTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server).
//! `fopen()` and `stream_get_contents()` are `php_value::stream`'s.
//!
//! Upstream: doctrine/dbal tests/Functional/BlobTest.php

use php2rs_compatibility_tools::value::stream::{fopen, stream_get_contents};
use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::schema::Table;
use php2rs_doctrine_dbal::types::{self, Types};
use php2rs_doctrine_dbal::{Connection, ParameterType, ParameterTypes};
use schema_manager_support::{column, drop_and_create_table, platform, primary_key};
use test_util::TestConnection;

use crate::{schema_manager_support, test_util};

async fn set_up() -> Option<TestConnection> {
    if test_util::is_driver_one_of(&["pdo_oci"]) {
        test_util::mark_test_skipped(
            module_path!(),
            "DBAL doesn't support storing LOBs represented as streams using PDO_OCI",
        );
        return None;
    }
    let connection = test_util::connection().await;
    let table = Table::editor()
        .set_unquoted_name("blob_table", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("clobcolumn", Types::TEXT)
                .set_not_null(false)
                .create()
                .unwrap(),
            column("blobcolumn", Types::BLOB)
                .set_not_null(false)
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;
    Some(connection)
}

/// `[ParameterType::INTEGER, ParameterType::STRING, ParameterType::LARGE_OBJECT]`.
fn insert_types() -> ParameterTypes {
    [
        ParameterType::Integer,
        ParameterType::String,
        ParameterType::LargeObject,
    ]
    .into_iter()
    .zip(0_i64..)
    .map(|(type_, index)| (index.into(), type_.into()))
    .collect()
}

fn row(id: i64, clob: Value, blob: Value) -> PhpArray {
    let mut data = PhpArray::new();
    data.insert("id", Value::Int(id));
    data.insert("clobcolumn", clob);
    data.insert("blobcolumn", blob);
    data
}

/// `fetchRow()`.
async fn fetch_row(connection: &Connection) -> PhpArray {
    let mut rows = connection
        .fetch_all_numeric(
            "SELECT clobcolumn, blobcolumn FROM blob_table",
            &PhpArray::new(),
            &ParameterTypes::new(),
        )
        .await
        .unwrap();

    assert_eq!(rows.len(), 1);

    rows.remove(0)
}

#[tokio::test]
async fn testInsert() {
    let Some(connection) = set_up().await else {
        return;
    };
    let ret = connection
        .insert(
            "blob_table",
            &row(1, Value::string("test"), Value::string("test")),
            &insert_types(),
        )
        .await
        .unwrap();

    assert_eq!(1, ret);
}

#[tokio::test]
async fn testInsertNull() {
    let Some(connection) = set_up().await else {
        return;
    };
    let ret = connection
        .insert(
            "blob_table",
            &row(1, Value::Null, Value::Null),
            &insert_types(),
        )
        .await
        .unwrap();

    assert_eq!(1, ret);

    let row = fetch_row(&connection).await;
    assert_eq!(row.len(), 2);

    assert!(row.get(&0_i64.into()).unwrap().is_null());
    assert!(row.get(&1_i64.into()).unwrap().is_null());
}

/// `fopen($filename, 'r')`.
fn open(filename: &[u8]) -> Value {
    Value::Resource(fopen(filename, b"r").unwrap().unwrap())
}

/// `stream_get_contents($stream)` of a value that must be a resource
/// (`assertIsResource()`).
fn contents(stream: &Value) -> Value {
    let Value::Resource(stream) = stream else {
        panic!("Failed asserting that {stream:?} is of type resource.");
    };
    stream_get_contents(stream, None, -1)
        .unwrap()
        .map_or(Value::Bool(false), Value::String)
}

/// `assertBlobContains()`.
async fn assert_blob_contains(connection: &Connection, text: &str) {
    let row = fetch_row(connection).await;
    let blob_value = row.get(&1_i64.into()).unwrap();

    let blob_value = types::get_type(Types::BLOB)
        .unwrap()
        .convert_to_php_value(blob_value, platform(connection).await)
        .unwrap();

    assert_eq!(Value::from(text), contents(&blob_value));
}

#[tokio::test]
async fn testInsertProcessesStream() {
    // https://github.com/doctrine/dbal/issues/3290
    if test_util::is_driver_one_of(&["oci8"]) {
        // markTestIncomplete('The oci8 driver does not support stream resources as parameters')
        return;
    }
    let Some(connection) = set_up().await else {
        return;
    };

    let long_blob = "x".repeat(4 * 8192); // send 4 chunks
    connection
        .insert(
            "blob_table",
            &row(
                1,
                Value::string("ignored"),
                open(format!("data://text/plain,{long_blob}").as_bytes()),
            ),
            &insert_types(),
        )
        .await
        .unwrap();

    assert_blob_contains(&connection, &long_blob).await;
}

#[tokio::test]
async fn testSelect() {
    let Some(connection) = set_up().await else {
        return;
    };
    connection
        .insert(
            "blob_table",
            &row(1, Value::string("test"), Value::string("test")),
            &insert_types(),
        )
        .await
        .unwrap();

    assert_blob_contains(&connection, "test").await;
}

/// `[ParameterType::LARGE_OBJECT, ParameterType::INTEGER]`, or the types
/// given, by position.
fn types_list(types: &[ParameterType]) -> ParameterTypes {
    types
        .iter()
        .zip(0_i64..)
        .map(|(type_, index)| (index.into(), (*type_).into()))
        .collect()
}

fn criteria_id(id: i64) -> PhpArray {
    let mut criteria = PhpArray::new();
    criteria.insert("id", Value::Int(id));
    criteria
}

#[tokio::test]
async fn testUpdate() {
    let Some(connection) = set_up().await else {
        return;
    };
    connection
        .insert(
            "blob_table",
            &row(1, Value::string("test"), Value::string("test")),
            &insert_types(),
        )
        .await
        .unwrap();

    let mut data = PhpArray::new();
    data.insert("blobcolumn", Value::string("test2"));
    connection
        .update(
            "blob_table",
            &data,
            &criteria_id(1),
            &types_list(&[ParameterType::LargeObject, ParameterType::Integer]),
        )
        .await
        .unwrap();

    assert_blob_contains(&connection, "test2").await;
}

#[tokio::test]
async fn testUpdateProcessesStream() {
    // https://github.com/doctrine/dbal/issues/3290
    if test_util::is_driver_one_of(&["oci8"]) {
        // markTestIncomplete('The oci8 driver does not support stream resources as parameters')
        return;
    }
    let Some(connection) = set_up().await else {
        return;
    };
    connection
        .insert(
            "blob_table",
            &row(1, Value::string("ignored"), Value::string("test")),
            &insert_types(),
        )
        .await
        .unwrap();

    let mut data = PhpArray::new();
    data.insert("id", Value::Int(1));
    data.insert("blobcolumn", open(b"data://text/plain,test2"));
    connection
        .update(
            "blob_table",
            &data,
            &criteria_id(1),
            &types_list(&[ParameterType::Integer, ParameterType::LargeObject]),
        )
        .await
        .unwrap();

    assert_blob_contains(&connection, "test2").await;
}

#[tokio::test]
async fn testBindParamProcessesStream() {
    if test_util::is_driver_one_of(&["oci8"]) {
        // markTestIncomplete('The oci8 driver does not support stream resources as parameters')
        return;
    }
    let Some(connection) = set_up().await else {
        return;
    };

    let mut stmt = connection
        .prepare("INSERT INTO blob_table(id, clobcolumn, blobcolumn) VALUES (1, 'ignored', ?)")
        .await
        .unwrap();

    let stream = open(b"data://text/plain,test");
    stmt.bind_value(1_i64, stream, ParameterType::LargeObject)
        .unwrap();

    stmt.execute_statement().await.unwrap();
    drop(stmt);

    assert_blob_contains(&connection, "test").await;
}

#[tokio::test]
async fn testBlobBindingDoesNotOverwritePrevious() {
    let Some(connection) = set_up().await else {
        return;
    };
    let table = Table::editor()
        .set_unquoted_name("blob_table", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("blobcolumn1", Types::BLOB)
                .set_not_null(false)
                .create()
                .unwrap(),
            column("blobcolumn2", Types::BLOB)
                .set_not_null(false)
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let params = PhpArray::list(vec![Value::string("test1"), Value::string("test2")]);
    connection
        .execute_statement(
            "INSERT INTO blob_table(id, blobcolumn1, blobcolumn2) VALUES (1, ?, ?)",
            &params,
            &types_list(&[ParameterType::LargeObject, ParameterType::LargeObject]),
        )
        .await
        .unwrap();

    let blobs = connection
        .fetch_numeric(
            "SELECT blobcolumn1, blobcolumn2 FROM blob_table",
            &PhpArray::new(),
            &ParameterTypes::new(),
        )
        .await
        .unwrap();
    // assertIsArray()
    let blobs = blobs.expect("Failed asserting that false is of type array.");

    let mut actual = Vec::new();
    for (_, blob) in blobs.iter() {
        let blob = types::get_type("blob")
            .unwrap()
            .convert_to_php_value(blob, platform(&connection).await)
            .unwrap();
        actual.push(contents(&blob));
    }

    assert_eq!(vec![Value::from("test1"), Value::from("test2")], actual);
}
