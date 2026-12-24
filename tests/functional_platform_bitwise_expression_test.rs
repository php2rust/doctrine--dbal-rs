//! Port of tests/Functional/Platform/BitwiseExpressionTest.php at
//! doctrine/dbal 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server). Names and assertions are PHPUnit's;
//! `assertEquals()` is PHPUnit's loose comparison.
//!
//! Upstream: doctrine/dbal tests/Functional/Platform/BitwiseExpressionTest.php

use php2rs_compatibility_tools::value::vectors::phpunit_equals;
use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::ParameterTypes;
use php2rs_doctrine_dbal::platforms::AbstractPlatform;
use schema_manager_support::platform;

use crate::{schema_manager_support, test_util};

/// `assertExpressionEquals($expected, $expression)`.
async fn assert_expression_equals(expected: &str, expression: fn(&dyn AbstractPlatform) -> String) {
    let connection = test_util::connection().await;
    let platform = platform(&connection).await;
    let query = platform.get_dummy_select_sql(&expression(platform.as_dyn()));

    let actual = connection
        .fetch_one(&query, &PhpArray::new(), &ParameterTypes::new())
        .await
        .unwrap()
        .unwrap_or(Value::Bool(false));
    assert!(
        phpunit_equals(&Value::string(expected), &actual),
        "{actual:?}"
    );
}

#[tokio::test]
async fn testBitwiseAnd() {
    assert_expression_equals("2", |platform| {
        platform.get_bit_and_comparison_expression("3", "6")
    })
    .await;
}

#[tokio::test]
async fn testBitwiseOr() {
    assert_expression_equals("7", |platform| {
        platform.get_bit_or_comparison_expression("3", "6")
    })
    .await;
}
