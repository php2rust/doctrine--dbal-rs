//! Port of `testPostgreSQLJSONBQuestionOperator` of
//! tests/Functional/SQL/ParserTest.php at doctrine/dbal
//! c435cd7ea33e17d2a89288caf994cf3d4549b879, on a live `PostgreSQL`
//! server: the `pdo_pgsql` cargo feature and `DBAL_TEST_PGSQL_URL`
//! (without the variable the test passes with a note). The driver does
//! not stringify fetches (`PDO::ATTR_STRINGIFY_FETCHES` is off, as on PHP
//! 8.1+), so the `assertTrue()` branch is the one ported.
//!
//! Upstream: doctrine/dbal tests/Functional/SQL/ParserTest.php
#![cfg(feature = "pdo_pgsql")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers; a panic is a test failure"
)]
#![allow(non_snake_case)]

mod pgsql_support;
mod test_util;

use php_value::{PhpArray, Value};
use php2rust_doctrine_dbal::ParameterTypes;

#[tokio::test]
async fn testPostgreSQLJSONBQuestionOperator() {
    let Some(connection) = pgsql_support::pgsql("testPostgreSQLJSONBQuestionOperator").await else {
        return;
    };

    let mut params = PhpArray::new();
    params.insert("key", Value::string("a"));
    let result = connection
        .fetch_one(
            "SELECT '{\"a\":null}'::jsonb ?? :key",
            &params,
            &ParameterTypes::new(),
        )
        .await
        .unwrap()
        .unwrap_or(Value::Bool(false));

    assert!(result.identical(&Value::Bool(true)), "{result:?}");
}
