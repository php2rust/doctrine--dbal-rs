//! Port of tests/Functional/ParameterTypes/AsciiTest.php, which upstream
//! runs on the sqlsrv and `pdo_sqlsrv` drivers only
//! (`DBAL_TEST_SQLSRV_URL`; without it the test passes with a note).
//!
//! Upstream: doctrine/dbal tests/Functional/ParameterTypes/AsciiTest.php

use connection_support::s;
use php2rs_compatibility_tools::value::vectors::phpunit_equals;
use php2rs_doctrine_dbal::ParameterType;
use servers_support::{On, for_each};

use crate::{connection_support, servers_support};

#[tokio::test]
async fn testAsciiBinding() {
    for_each("testAsciiBinding", &[On::SqlSrv], async |connection| {
        let mut statement = connection
            .prepare("SELECT sql_variant_property(?, 'BaseType')")
            .await
            .unwrap();

        statement
            .bind_value(1, s("test"), ParameterType::Ascii)
            .unwrap();
        let results = statement
            .execute_query()
            .await
            .unwrap()
            .fetch_one()
            .unwrap()
            .unwrap();

        assert!(phpunit_equals(&s("varchar"), &results), "{results:?}");
    })
    .await;
}
