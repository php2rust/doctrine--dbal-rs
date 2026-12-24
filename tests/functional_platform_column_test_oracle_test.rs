//! Port of tests/Functional/Platform/ColumnTest/Oracle.php and the tests it
//! inherits from tests/Functional/Platform/AbstractColumnTestCase.php, at
//! doctrine/dbal 1b56fbfb22704712786fea81ff4bb156fcc6427e, on a live Oracle
//! Database: the `pdo_oci` cargo feature and `DBAL_TEST_OCI_URL` (without
//! the variable each test passes with a note). Names and assertions are
//! PHPUnit's; a data provider's cases run in one test, in order.
//! `testVariableLengthStringNoLength`, `testVariableLengthBinaryNoLength`
//! and `testFixedLengthBinaryNoLength` are skipped upstream on Oracle.
//!
//! The unicode cases of the string tests fail in PHP too on Oracle Database
//! 23 Free (ORA-12899: `VARCHAR2(8)` and `CHAR` count bytes, and the value
//! is longer in AL32UTF8), with oci8 and `pdo_oci` alike (checked with the
//! oracle container). Here they assert that failure. The binary tests run on
//! oci8 only: `pdo_oci` binds a binary value as a LOB, which PHP inserts
//! into a `RAW` column as `NULL` (ORA-01400).
//!
//! Upstream: doctrine/dbal tests/Functional/Platform/ColumnTest/Oracle.php
//! Upstream: doctrine/dbal tests/Functional/Platform/AbstractColumnTestCase.php
#![cfg(feature = "pdo_oci")]

use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};
use php2rs_doctrine_dbal::schema::{Column, ColumnEditor, Table};
use php2rs_doctrine_dbal::types::Types;
use php2rs_doctrine_dbal::{ParameterType, ParameterTypes};
use schema_manager_support::{drop_and_create_table, platform};

use crate::{oci_support, schema_manager_support};

/// `string1Provider()`.
const STRING1: [(&str, &str); 2] = [("ansi", "Z"), ("unicode", "Я")];

/// `string8Provider()`.
const STRING8: [(&str, &str); 2] = [("ansi", "Doctrine"), ("unicode", "Доктрина")];

fn bytes(value: &[u8]) -> Value {
    Value::String(PhpString::from(value.to_vec()))
}

/// `assertColumn($editor, $value, $bindType)`.
/// Without `DBAL_TEST_OCI_URL` it returns early, as the test does.
async fn assert_column(test: &str, editor: ColumnEditor, value: Value, bind_type: ParameterType) {
    let column = editor.set_unquoted_name("val").create().unwrap();

    let table = Table::editor()
        .set_unquoted_name("column_test", None)
        .set_columns(vec![column.clone()])
        .create()
        .unwrap();

    let Some(connection) = oci_support::oci(test).await else {
        return;
    };
    if bind_type == ParameterType::Binary
        && connection
            .get_params()
            .get(&Key::from("driver"))
            .is_some_and(|driver| driver.identical(&Value::string("pdo_oci")))
    {
        eprintln!("{test}: skipped, pdo_oci inserts a binary value bound as a LOB as NULL");
        return;
    }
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

/// The insert of a unicode case, as it fails in PHP on Oracle: the value
/// has `actual` bytes, the column `maximum`.
async fn assert_column_too_small(
    test: &str,
    editor: ColumnEditor,
    value: &str,
    (actual, maximum): (usize, usize),
) {
    let column = editor.set_unquoted_name("val").create().unwrap();

    let table = Table::editor()
        .set_unquoted_name("column_test", None)
        .set_columns(vec![column])
        .create()
        .unwrap();

    let Some(connection) = oci_support::oci(test).await else {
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
        .expect_err("ORA-12899");
    let message = error.message().to_string_lossy();
    assert!(
        message.contains("ORA-12899: value too large for column "),
        "{message}"
    );
    assert!(
        message.contains(&format!(
            "\"COLUMN_TEST\".\"VAL\" (actual: {actual}, maximum: {maximum})"
        )),
        "{message}"
    );
}

/// The two cases of a string test: `value.len()` bytes do not fit in
/// `maximum` in the unicode case.
async fn assert_string_column(
    test: &str,
    editor: impl Fn() -> ColumnEditor,
    cases: [(&str, &str); 2],
    maximum: usize,
) {
    for (name, value) in cases {
        if name == "unicode" {
            assert_column_too_small(test, editor(), value, (value.len(), maximum)).await;
        } else {
            assert_column(test, editor(), Value::string(value), ParameterType::String).await;
        }
    }
}

fn string() -> ColumnEditor {
    Column::editor().set_type_name(Types::STRING)
}

fn binary() -> ColumnEditor {
    Column::editor().set_type_name(Types::BINARY)
}

#[tokio::test]
async fn testVariableLengthStringWithLength() {
    assert_string_column(
        "testVariableLengthStringWithLength",
        || string().set_length(Some(8)),
        STRING8,
        8,
    )
    .await;
}

#[tokio::test]
async fn testFixedLengthStringNoLength() {
    assert_string_column(
        "testFixedLengthStringNoLength",
        || string().set_fixed(true),
        STRING1,
        1,
    )
    .await;
}

#[tokio::test]
async fn testFixedLengthStringWithLength() {
    assert_string_column(
        "testFixedLengthStringWithLength",
        || string().set_fixed(true).set_length(Some(8)),
        STRING8,
        8,
    )
    .await;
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
async fn testFixedLengthBinaryWithLength() {
    assert_column(
        "testFixedLengthBinaryWithLength",
        binary().set_fixed(true).set_length(Some(8)),
        bytes(b"\xA0\x0A\x7B\x0E\xA4\x60\x78\xD8"),
        ParameterType::Binary,
    )
    .await;
}
