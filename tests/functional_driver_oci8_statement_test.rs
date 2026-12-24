//! Port of tests/Functional/Driver/OCI8/StatementTest.php, on a live Oracle
//! Database (`DBAL_TEST_OCI_URL` naming the oci8 driver; otherwise each
//! test passes with a note).
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/OCI8/StatementTest.php
#![cfg(feature = "oci8")]

use connection_support::{array, i, list, s};
use php2rs_compatibility_tools::value::vectors::phpunit_equals;
use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::ParameterTypes;

use crate::{connection_support, oci_support};

fn assert_equals(context: &str, expected: &PhpArray, actual: Option<PhpArray>) {
    let actual = Value::Array(actual.unwrap_or_default());
    let expected = Value::Array(expected.clone());
    assert!(
        phpunit_equals(&expected, &actual),
        "{context}: expected {expected:?}, got {actual:?}"
    );
}

/// `queryConversionProvider()`.
fn query_conversion_provider() -> Vec<(&'static str, &'static str, PhpArray, PhpArray)> {
    vec![
        (
            "positional",
            "SELECT ? COL1 FROM DUAL",
            list([i(1)]),
            array([("COL1", i(1))]),
        ),
        (
            "named",
            "SELECT :COL COL1 FROM DUAL",
            array([("COL", i(1))]),
            array([("COL1", i(1))]),
        ),
        (
            "literal-with-placeholder",
            "SELECT '?' COL1, ? COL2 FROM DUAL",
            list([i(2)]),
            array([("COL1", s("?")), ("COL2", i(2))]),
        ),
        (
            "literal-with-quotes",
            "SELECT ? COL1, '?\"?''?' \"COL?\" FROM DUAL",
            list([i(3)]),
            array([("COL1", i(3)), ("COL?", s("?\"?'?"))]),
        ),
        (
            "placeholder-at-the-end",
            "SELECT ? COL1 FROM DUAL WHERE 1 = ?",
            list([i(4), i(1)]),
            array([("COL1", i(4))]),
        ),
        (
            "multi-line-literal",
            "SELECT 'Hello,\nWorld?!' COL1 FROM DUAL WHERE 1 = ?",
            list([i(1)]),
            array([("COL1", s("Hello,\nWorld?!"))]),
        ),
        (
            "empty-literal",
            "SELECT '' COL1 FROM DUAL",
            PhpArray::new(),
            array([("COL1", s(""))]),
        ),
    ]
}

#[tokio::test]
async fn testQueryConversion() {
    // setUp(): the oci8 driver only.
    let Some(connection) = oci_support::on_driver("testQueryConversion", "oci8").await else {
        return;
    };
    for (name, query, params, expected) in query_conversion_provider() {
        let row = connection
            .execute_query(query, &params, &ParameterTypes::new())
            .await
            .unwrap()
            .fetch_associative()
            .unwrap();
        assert_equals(name, &expected, row);
    }
}

#[tokio::test]
async fn testBindPositionalParameter() {
    let Some(connection) = oci_support::on_driver("testBindPositionalParameter", "oci8").await
    else {
        return;
    };
    let mut statement = connection.prepare("SELECT ? COL1 FROM DUAL").await.unwrap();
    statement.bind_string(1, i(1)).unwrap();

    let row = statement
        .execute_query()
        .await
        .unwrap()
        .fetch_associative()
        .unwrap();
    assert_equals("testBindPositionalParameter", &array([("COL1", i(1))]), row);
}
