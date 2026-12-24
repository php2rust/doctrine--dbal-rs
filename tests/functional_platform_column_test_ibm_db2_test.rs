//! Port of tests/Functional/Platform/ColumnTest/IBMDB2.php and the tests
//! it inherits from tests/Functional/Platform/AbstractColumnTestCase.php,
//! at doctrine/dbal 1b56fbfb22704712786fea81ff4bb156fcc6427e, on a live
//! Db2: the `ibm_db2` cargo feature and
//! `DBAL_TEST_DB2_URL` (without the variable each test passes with a
//! note). Names and assertions are PHPUnit's; a data provider's cases run
//! in one test, in order. `testVariableLengthStringNoLength` and
//! `testVariableLengthBinaryNoLength` are skipped upstream on Db2.
//!
//! The unicode cases of the string tests fail in PHP on Db2 11.5 (a UTF-8
//! database, whose lengths count bytes): the CLI refuses the 2-byte
//! characters with CLI0109E (`22001`), as PHP's `ibm_db2` does (checked with
//! the oracle container). Here they assert that failure.
//!
//! Upstream: doctrine/dbal tests/Functional/Platform/ColumnTest/IBMDB2.php
//! Upstream: doctrine/dbal tests/Functional/Platform/AbstractColumnTestCase.php
#![cfg(feature = "ibm_db2")]

use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};
use php2rs_doctrine_dbal::schema::{Column, ColumnEditor, Table};
use php2rs_doctrine_dbal::types::Types;
use php2rs_doctrine_dbal::{ParameterType, ParameterTypes};
use schema_manager_support::{drop_and_create_table, platform};

use crate::{db2_support, schema_manager_support};

/// `string1Provider()`.
const STRING1: [(&str, &str); 2] = [("ansi", "Z"), ("unicode", "Я")];

/// `string8Provider()`.
const STRING8: [(&str, &str); 2] = [("ansi", "Doctrine"), ("unicode", "Доктрина")];

fn bytes(value: &[u8]) -> Value {
    Value::String(PhpString::from(value.to_vec()))
}

/// `assertColumn($editor, $value, $bindType)`.
/// Without `DBAL_TEST_DB2_URL` it returns early, as the test does.
async fn assert_column(test: &str, editor: ColumnEditor, value: Value, bind_type: ParameterType) {
    let column = editor.set_unquoted_name("val").create().unwrap();

    let table = Table::editor()
        .set_unquoted_name("column_test", None)
        .set_columns(vec![column.clone()])
        .create()
        .unwrap();

    let Some(connection) = db2_support::db2_connection(test).await else {
        return;
    };
    drop_and_create_table(&connection, &table).await;

    let mut data = PhpArray::new();
    data.insert("val", value.clone());
    let mut types = ParameterTypes::new();
    types.insert(Key::Int(0), bind_type.into());
    assert_eq!(
        1,
        connection
            .insert("column_test", &data, &types)
            .await
            .unwrap()
    );

    let fetched = connection
        .fetch_one(
            "SELECT val FROM column_test",
            &PhpArray::new(),
            &ParameterTypes::new(),
        )
        .await
        .unwrap()
        .unwrap_or(Value::Bool(false));
    let converted = column
        .get_type()
        .unwrap()
        .convert_to_php_value(&fetched, platform(&connection).await.as_dyn())
        .unwrap();
    assert!(value.identical(&converted), "{value:?} {converted:?}");
}

/// The insert of a unicode case, as it fails in PHP on Db2.
async fn assert_column_truncated(test: &str, editor: ColumnEditor, value: &str) {
    let column = editor.set_unquoted_name("val").create().unwrap();

    let table = Table::editor()
        .set_unquoted_name("column_test", None)
        .set_columns(vec![column])
        .create()
        .unwrap();

    let Some(connection) = db2_support::db2_connection(test).await else {
        return;
    };
    drop_and_create_table(&connection, &table).await;

    let mut data = PhpArray::new();
    data.insert("val", Value::string(value));
    let mut types = ParameterTypes::new();
    types.insert(Key::Int(0), ParameterType::String.into());
    let error = connection
        .insert("column_test", &data, &types)
        .await
        .expect_err("CLI0109E");
    assert_eq!(
        "An exception occurred while executing a query: [IBM][CLI Driver] CLI0109E  String data right truncation. SQLSTATE=22001",
        error.message().to_string_lossy()
    );
}

fn string() -> ColumnEditor {
    Column::editor().set_type_name(Types::STRING)
}

fn binary() -> ColumnEditor {
    Column::editor().set_type_name(Types::BINARY)
}

#[tokio::test]
async fn testVariableLengthStringWithLength() {
    for (name, value) in STRING8 {
        if name == "unicode" {
            assert_column_truncated(
                "testVariableLengthStringWithLength",
                string().set_length(Some(8)),
                value,
            )
            .await;
            continue;
        }
        assert_column(
            "testVariableLengthStringWithLength",
            string().set_length(Some(8)),
            Value::string(value),
            ParameterType::String,
        )
        .await;
    }
}

#[tokio::test]
async fn testFixedLengthStringNoLength() {
    for (name, value) in STRING1 {
        if name == "unicode" {
            assert_column_truncated(
                "testFixedLengthStringNoLength",
                string().set_fixed(true),
                value,
            )
            .await;
            continue;
        }
        assert_column(
            "testFixedLengthStringNoLength",
            string().set_fixed(true),
            Value::string(value),
            ParameterType::String,
        )
        .await;
    }
}

#[tokio::test]
async fn testFixedLengthStringWithLength() {
    for (name, value) in STRING8 {
        if name == "unicode" {
            assert_column_truncated(
                "testFixedLengthStringWithLength",
                string().set_fixed(true).set_length(Some(8)),
                value,
            )
            .await;
            continue;
        }
        assert_column(
            "testFixedLengthStringWithLength",
            string().set_fixed(true).set_length(Some(8)),
            Value::string(value),
            ParameterType::String,
        )
        .await;
    }
}

#[tokio::test]
async fn testVariableLengthBinaryWithLength() {
    assert_column(
        "testVariableLengthBinaryWithLength",
        binary().set_length(Some(8)),
        bytes(b"\xCE\xC6\x6B\xDD\x9F\xD8\x07\xB4"),
        ParameterType::Binary,
    )
    .await;
}

#[tokio::test]
async fn testFixedLengthBinaryNoLength() {
    assert_column(
        "testFixedLengthBinaryNoLength",
        binary().set_fixed(true),
        bytes(b"\xFF"),
        ParameterType::Binary,
    )
    .await;
}

#[tokio::test]
async fn testFixedLengthBinaryWithLength() {
    assert_column(
        "testFixedLengthBinaryWithLength",
        binary().set_fixed(true).set_length(Some(8)),
        bytes(b"\xA0\x0A\x7B\x0E\xA4\x60\x78\xD8"),
        ParameterType::Binary,
    )
    .await;
}
