//! Port of tests/Functional/FetchBooleanTest.php, which upstream runs on
//! `PostgreSQL` only (`DBAL_TEST_PGSQL_URL`; without it the test passes
//! with a note). The data provider's cases run in one test, in order.
//!
//! Upstream: doctrine/dbal tests/Functional/FetchBooleanTest.php

use connection_support::{no_types, none};
use php2rs_compatibility_tools::value::Value;
use servers_support::{On, for_each};

use crate::{connection_support, servers_support};

#[tokio::test]
async fn testBooleanConversionSqlLiteral() {
    let test = "testBooleanConversionSqlLiteral";
    for_each(test, &[On::PgSql], async |connection| {
        // booleanLiteralProvider()
        for (literal, expected) in [("true", true), ("false", false)] {
            let sql = connection
                .get_database_platform()
                .await
                .unwrap()
                .get_dummy_select_sql(literal);
            let row = connection
                .fetch_numeric(&sql, &none(), &no_types())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(1, row.len());
            assert!(
                row.get(&0.into())
                    .is_some_and(|value| value.identical(&Value::Bool(expected))),
                "{literal}: {row:?}"
            );
        }
    })
    .await;
}
