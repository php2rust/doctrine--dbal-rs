//! Port of tests/Functional/Platform/QuotingTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server).
//! Names and assertions are PHPUnit's; a data provider's cases run in one
//! test, in order. The `Oracle` skip does not apply on `SQLite`.
//!
//! Upstream: doctrine/dbal tests/Functional/Platform/QuotingTest.php

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::ParameterTypes;
use schema_manager_support::platform;

use crate::{schema_manager_support, test_util};

/// `stringLiteralProvider()`.
const STRING_LITERAL_PROVIDER: [(&str, &str); 2] = [("backslash", "\\"), ("single-quote", "'")];

/// `identifierProvider()`.
const IDENTIFIER_PROVIDER: [&str; 4] = ["[", "]", "\"", "`"];

#[tokio::test]
async fn testQuoteStringLiteral() {
    for (case, string) in STRING_LITERAL_PROVIDER {
        let connection = test_util::connection().await;
        let platform = platform(&connection).await;
        let query = platform.get_dummy_select_sql(&platform.quote_string_literal(string));

        let actual = connection
            .fetch_one(&query, &PhpArray::new(), &ParameterTypes::new())
            .await
            .unwrap()
            .unwrap_or(Value::Bool(false));
        assert!(
            Value::string(string).identical(&actual),
            "{case}: {actual:?}"
        );
    }
}

#[tokio::test]
async fn testQuoteIdentifier() {
    for identifier in IDENTIFIER_PROVIDER {
        let connection = test_util::connection().await;
        let platform = platform(&connection).await;
        if identifier == "\""
            && test_util::skip_on(
                &connection,
                "testQuoteIdentifier",
                &["OraclePlatform"],
                "Oracle does not support double quotes in identifiers",
            )
            .await
        {
            continue;
        }
        let query = platform.get_dummy_select_sql(&format!(
            "NULL AS {}",
            platform.quote_single_identifier(identifier)
        ));

        let row = connection
            .fetch_associative(&query, &PhpArray::new(), &ParameterTypes::new())
            .await
            .unwrap();

        let row = row.expect("assertNotFalse($row)");
        let key = row.iter().next().map(|(key, _)| key.clone());
        assert_eq!(Some(Key::from(identifier)), key, "{identifier}");
    }
}
