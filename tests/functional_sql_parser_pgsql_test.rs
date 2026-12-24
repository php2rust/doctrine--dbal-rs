//! Port of `testPostgreSQLJSONBQuestionOperator` of
//! tests/Functional/SQL/ParserTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e, on a live `PostgreSQL`
//! server: the `pdo_pgsql` cargo feature and `DBAL_TEST_PGSQL_URL`
//! (without the variable the test passes with a note). The driver does
//! not stringify fetches (`PDO::ATTR_STRINGIFY_FETCHES` is off, as on PHP
//! 8.1+), so the `assertTrue()` branch is the one ported.
//!
//! Upstream: doctrine/dbal tests/Functional/SQL/ParserTest.php
#![cfg(feature = "pdo_pgsql")]

use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::ParameterTypes;

use crate::pgsql_support;

#[tokio::test]
async fn testPostgreSQLJSONBQuestionOperator() {
    let Some(connection) = pgsql_support::pdo_pgsql("testPostgreSQLJSONBQuestionOperator").await
    else {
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
