//! Port of tests/Functional/Platform/ModExpressionTest.php at
//! doctrine/dbal 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server). Names and assertions are PHPUnit's;
//! `assertEquals()` is PHPUnit's loose comparison.
//!
//! Upstream: doctrine/dbal tests/Functional/Platform/ModExpressionTest.php

use php2rs_compatibility_tools::value::vectors::phpunit_equals;
use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::ParameterTypes;
use schema_manager_support::platform;

use crate::{schema_manager_support, test_util};

#[tokio::test]
async fn testModExpression() {
    let connection = test_util::connection().await;
    let platform = platform(&connection).await;
    let query = platform.get_dummy_select_sql(&platform.get_mod_expression("5", "2"));

    let actual = connection
        .fetch_one(&query, &PhpArray::new(), &ParameterTypes::new())
        .await
        .unwrap()
        .unwrap_or(Value::Bool(false));
    assert!(phpunit_equals(&Value::string("1"), &actual), "{actual:?}");
}
