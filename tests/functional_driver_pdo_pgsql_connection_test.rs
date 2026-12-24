//! Port of tests/Functional/Driver/PDO/PgSQL/ConnectionTest.php, on a
//! live `PostgreSQL` server (the `pdo_pgsql` cargo feature and
//! `DBAL_TEST_PGSQL_URL`; without the variable the test passes with a
//! note). The data provider's rows run in one test.
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/PDO/PgSQL/ConnectionTest.php
#![cfg(feature = "pdo_pgsql")]

use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::{DriverManager, ParameterTypes};

use crate::pgsql_support;

/// `getValidCharsets()`.
fn get_valid_charsets() -> [&'static str; 2] {
    ["UTF8", "LATIN1"]
}

#[tokio::test]
async fn testConnectsWithValidCharsetOption() {
    let Some(live) = pgsql_support::pdo_pgsql("testConnectsWithValidCharsetOption").await else {
        return;
    };
    for charset in get_valid_charsets() {
        let mut params = live.get_params().clone();
        params.insert("charset", Value::string(charset));

        let connection =
            DriverManager::get_connection(params, Some(live.get_configuration().clone())).unwrap();

        // assertEquals($charset, ...)
        let encoding = connection
            .fetch_one(
                "SHOW client_encoding",
                &PhpArray::new(),
                &ParameterTypes::new(),
            )
            .await
            .unwrap();
        assert!(
            encoding.is_some_and(|e| e.identical(&Value::string(charset))),
            "{charset}"
        );
    }
}
