//! Port of `testMySQLEscaping` of tests/Functional/SQL/ParserTest.php at
//! doctrine/dbal c435cd7ea33e17d2a89288caf994cf3d4549b879, on the
//! functional tests' connection (`tests/test_util`): it runs on
//! `pdo_mysql` (`DBAL_TEST_MYSQL_URL`) and is skipped on the others, as
//! upstream skips it off `mysqli` and `pdo_mysql`. The `PostgreSQL` test
//! of the file is `functional_sql_parser_pgsql_test.rs`.
//!
//! Upstream: doctrine/dbal tests/Functional/SQL/ParserTest.php

use php_value::vectors::phpunit_equals;
use php_value::{PhpArray, Value};
use php2rust_doctrine_dbal::ParameterTypes;

use crate::test_util;

#[tokio::test]
async fn testMySQLEscaping() {
    let connection = test_util::connection().await;
    if !test_util::is_driver_one_of(&["mysqli", "pdo_mysql"]) {
        test_util::mark_test_skipped(
            "testMySQLEscaping",
            "This test requires the mysqli or pdo_mysql driver",
        );
        return;
    }

    let mut params = PhpArray::new();
    params.insert("parameter", Value::string("value"));
    let result = connection
        .fetch_numeric(r"SELECT '\'?', :parameter", &params, &ParameterTypes::new())
        .await
        .unwrap()
        .map_or(Value::Bool(false), Value::Array);

    let expected = Value::Array(PhpArray::list([
        Value::string("'?"),
        Value::string("value"),
    ]));
    assert!(phpunit_equals(&expected, &result), "{result:?}");
}
