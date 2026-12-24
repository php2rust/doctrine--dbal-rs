//! Port of tests/Functional/ResultTest.php on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server). The
//! `methodProvider` rows are closures; they are written out here, with
//! upstream's names and expected values.
//!
//! Upstream: doctrine/dbal tests/Functional/ResultTest.php

use connection_support::{no_types, none, platform_sql};
use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::{Exception, Result};

use crate::{connection_support, test_util};

fn false_or(row: Option<PhpArray>) -> Value {
    row.map_or(Value::Bool(false), Value::Array)
}

fn list(rows: Vec<PhpArray>) -> Value {
    Value::Array(PhpArray::list(rows.into_iter().map(Value::Array)))
}

type Method = fn(&mut Result<'_>) -> std::result::Result<Value, Exception>;

fn method_provider() -> Vec<(&'static str, Method, Value)> {
    let empty = Value::Array(PhpArray::new());
    vec![
        (
            "fetchNumeric",
            |result| result.fetch_numeric().map(false_or),
            Value::Bool(false),
        ),
        (
            "fetchAssociative",
            |result| result.fetch_associative().map(false_or),
            Value::Bool(false),
        ),
        (
            "fetchOne",
            |result| {
                result
                    .fetch_one()
                    .map(|value| value.unwrap_or(Value::Bool(false)))
            },
            Value::Bool(false),
        ),
        (
            "fetchAllNumeric",
            |result| result.fetch_all_numeric().map(list),
            empty.clone(),
        ),
        (
            "fetchAllAssociative",
            |result| result.fetch_all_associative().map(list),
            empty.clone(),
        ),
        (
            "fetchFirstColumn",
            |result| {
                result
                    .fetch_first_column()
                    .map(|values| Value::Array(PhpArray::list(values)))
            },
            empty,
        ),
    ]
}

#[tokio::test]
async fn testExceptionHandling() {
    for (name, method, expected) in method_provider() {
        let connection = test_util::connection().await;
        let mut result = connection
            .execute_query(
                &platform_sql(&connection, "dummy_select").await,
                &none(),
                &no_types(),
            )
            .await
            .unwrap();
        result.free();
        let Ok(value) = method(&mut result) else {
            // The drivers that enforce the command sequencing internally
            // throw an exception
            continue;
        };
        assert!(
            !test_util::is_driver_one_of(&["ibm_db2"]),
            "We expect ibm_db2 driver to throw an exception."
        );
        // Other drivers silently return an empty result
        assert!(value.identical(&expected), "{name}: {value:?}");
    }
}
