//! Port of tests/Functional/Types/JsonTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server).
//! Only `pdo_oci` fetches a stream (`is_resource()`).
//!
//! Upstream: doctrine/dbal tests/Functional/Types/JsonTest.php

use php2rs_compatibility_tools::value::stream::stream_get_contents;
use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::schema::Table;
use php2rs_doctrine_dbal::types::{self, Types};
use php2rs_doctrine_dbal::{Connection, ParameterType, ParameterTypes, WrapperParameterType};
use schema_manager_support::{column, drop_and_create_table, platform, primary_key};
use test_util::TestConnection;

use crate::{schema_manager_support, test_util};

async fn set_up() -> TestConnection {
    let connection = test_util::connection().await;
    let table = Table::editor()
        .set_unquoted_name("json_test_table", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("val", Types::JSON).create().unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;
    connection
}

fn array(pairs: impl IntoIterator<Item = (&'static str, Value)>) -> PhpArray {
    let mut array = PhpArray::new();
    for (key, value) in pairs {
        array.insert(key, value);
    }
    array
}

async fn insert(connection: &Connection, id: i64, value: &PhpArray) {
    let mut data = PhpArray::new();
    data.insert("id", Value::Int(id));
    data.insert("val", Value::Array(value.clone()));
    let types: ParameterTypes = [
        (0_i64.into(), ParameterType::Integer.into()),
        (
            1_i64.into(),
            WrapperParameterType::from(types::get_type(Types::JSON).unwrap()),
        ),
    ]
    .into_iter()
    .collect();
    let result = connection
        .insert("json_test_table", &data, &types)
        .await
        .unwrap();

    assert_eq!(1, result);
}

async fn select(connection: &Connection, id: i64) -> PhpArray {
    let value = connection
        .fetch_one(
            "SELECT val FROM json_test_table WHERE id = ?",
            &PhpArray::list([Value::Int(id)]),
            &std::iter::once((0_i64.into(), ParameterType::Integer.into())).collect(),
        )
        .await
        .unwrap()
        .unwrap_or(Value::Bool(false));

    let value = match value {
        Value::Resource(stream) => {
            Value::String(stream_get_contents(&stream, None, -1).unwrap().unwrap())
        }
        value => value,
    };
    assert!(matches!(value, Value::String(_)), "{value:?}");

    let value = types::get_type(Types::JSON)
        .unwrap()
        .convert_to_php_value(&value, platform(connection).await)
        .unwrap();

    let Value::Array(value) = value else {
        panic!("{value:?}");
    };
    value
}

#[tokio::test]
async fn testInsertAndSelect() {
    let connection = set_up().await;
    let id1 = 1;
    let id2 = 2;

    let mut value1 = array([
        ("firstKey", Value::string("firstVal")),
        ("secondKey", Value::string("secondVal")),
        (
            "nestedKey",
            Value::Array(array([
                ("nestedKey1", Value::string("nestedVal1")),
                ("nestedKey2", Value::Int(2)),
            ])),
        ),
    ]);

    // json_decode('{"key1":"Val1","key2":2,"key3":"Val3"}', true)
    let mut value2 = array([
        ("key1", Value::string("Val1")),
        ("key2", Value::Int(2)),
        ("key3", Value::string("Val3")),
    ]);

    insert(&connection, id1, &value1).await;
    insert(&connection, id2, &value2).await;

    let mut res1 = select(&connection, id1).await;
    let mut res2 = select(&connection, id2).await;

    // The returned arrays are not guaranteed to be in the same order so sort them
    value1.ksort();
    value2.ksort();
    res1.ksort();
    res2.ksort();

    assert!(Value::Array(value1).identical(&Value::Array(res1)));
    assert!(Value::Array(value2).identical(&Value::Array(res2)));
}
