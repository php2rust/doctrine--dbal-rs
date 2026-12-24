//! Port of tests/Functional/SequenceTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Of the servers the tests
//! run on, only `PostgreSQL` supports sequences (`SQLite` and `MySQL`
//! skip, as upstream does), so the test runs on `DBAL_TEST_PGSQL_URL`
//! with the `pdo_pgsql` cargo feature, and otherwise passes with a note.
//!
//! Upstream: doctrine/dbal tests/Functional/SequenceTest.php
#![cfg(feature = "pdo_pgsql")]

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::PhpArray;
use php2rs_doctrine_dbal::ParameterTypes;
use php2rs_doctrine_dbal::schema::{AbstractSchemaManager, Sequence};
use schema_manager_support::{platform, schema_manager};

use crate::{pgsql_support, schema_manager_support, test_util};

#[tokio::test]
async fn testNextValue() {
    let Some(connection) = pgsql_support::pgsql("testNextValue").await else {
        return;
    };
    if !platform(&connection).await.supports_sequences() {
        test_util::mark_test_skipped("testNextValue", "The platform does not support sequences.");
        return;
    }

    schema_manager(&connection)
        .await
        .create_sequence(
            &Sequence::editor()
                .set_unquoted_name("next_value_test_seq", None)
                .create()
                .unwrap(),
        )
        .await
        .unwrap();

    let sql = platform(&connection)
        .await
        .get_sequence_next_val_sql("next_value_test_seq")
        .unwrap();

    let fetch = async || {
        connection
            .fetch_one(&sql, &PhpArray::new(), &ParameterTypes::new())
            .await
            .unwrap()
            .map_or(0, |value| php_value::ops::to_int(&value))
    };
    let first = fetch().await;
    let second = fetch().await;

    assert!(second > first, "{second} > {first}");
}
