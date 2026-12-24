//! Port of tests/Functional/Driver/OCI8/ResultTest.php, on a live Oracle
//! Database (`DBAL_TEST_OCI_URL` naming the oci8 driver; otherwise each
//! test passes with a note). `oci8.default_prefetch` is PHP's default,
//! 100.
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/OCI8/ResultTest.php
#![cfg(feature = "oci8")]

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{Key, Value};
use php2rs_doctrine_dbal::{Exception, ParameterTypes};

use crate::test_util::TestConnection;
use crate::{oci_support, test_util};

/// `ini_get('oci8.default_prefetch')`.
const DEFAULT_PREFETCH: i64 = 100;

/// `dataProviderForTestTruncatedFetch()`.
const DATA_PROVIDER_FOR_TEST_TRUNCATED_FETCH: [(&str, bool); 2] = [
    (
        "it should return all rows if no data invalidation occurs",
        false,
    ),
    (
        "it should convert oci8 data invalidation error to DriverException",
        true,
    ),
];

async fn execute(connection: &TestConnection, sql: &str) {
    connection
        .execute_query(sql, &php_value::PhpArray::new(), &ParameterTypes::new())
        .await
        .unwrap();
}

/// `tearDown()`.
async fn tear_down(connection: &TestConnection) {
    execute(connection, "DROP FUNCTION test_oracle_fetch_failure").await;
    execute(connection, "DROP TYPE return_numbers").await;
}

async fn create_return_type_needed_for_pipelined_function(connection: &TestConnection) {
    execute(
        connection,
        "CREATE TYPE return_numbers AS TABLE OF NUMBER(11)",
    )
    .await;
}

/// A pipelined function that returns `total_row_count` rows, each with its
/// row number as `column_value`.
async fn create_or_replace_pipelined_function(connection: &TestConnection, total_row_count: i64) {
    execute(
        connection,
        &format!(
            "CREATE OR REPLACE FUNCTION test_oracle_fetch_failure
            RETURN return_numbers PIPELINED
            AS
                v_number_list return_numbers;
            BEGIN
                SELECT ROWNUM r
                BULK COLLECT INTO v_number_list
                FROM DUAL
                CONNECT BY ROWNUM <= {total_row_count};

                FOR i IN 1 .. v_number_list.COUNT
                LOOP
                    PIPE ROW (v_number_list(i));
                END LOOP;

                RETURN;
            END;"
        ),
    )
    .await;
}

/// A data set larger than the default prefetch, invalidated on the server
/// after a fetch has begun but before it has completed. The function is
/// changed by the test user while another user (the privileged one) reads
/// it.
async fn truncated_fetch(
    connection: &TestConnection,
    invalidate_data_mid_fetch: bool,
) -> Result<(), Exception> {
    create_return_type_needed_for_pipelined_function(connection).await;
    let expected_total_row_count = DEFAULT_PREFETCH + 10;
    create_or_replace_pipelined_function(connection, expected_total_row_count).await;

    let separate_connection = test_util::get_privileged_connection_for(connection.get_params());
    let user = match connection.get_params().get(&Key::from("user")) {
        Some(Value::String(user)) => user.to_string_lossy().into_owned(),
        _ => String::new(),
    };
    let mut statement = separate_connection
        .prepare(&format!(
            "SELECT * FROM TABLE({user}.test_oracle_fetch_failure())"
        ))
        .await?;
    let mut result = statement.execute_query().await?;

    // The first row, and with it the first prefetched rows.
    result.fetch_one()?;

    if invalidate_data_mid_fetch {
        create_or_replace_pipelined_function(connection, expected_total_row_count + 10).await;
    }

    while result.fetch_one()?.is_some() {}

    let row_count = result.row_count()?;
    assert_eq!(
        expected_total_row_count, row_count,
        "Expected to have {expected_total_row_count} total rows fetched but only found {row_count} rows fetched"
    );
    Ok(())
}

#[tokio::test]
async fn testTruncatedFetch() {
    // setUp(): the oci8 driver only.
    let Some(connection) = oci_support::on_driver("testTruncatedFetch", "oci8").await else {
        return;
    };
    for (name, invalidate_data_mid_fetch) in DATA_PROVIDER_FOR_TEST_TRUNCATED_FETCH {
        let outcome = truncated_fetch(&connection, invalidate_data_mid_fetch).await;
        tear_down(&connection).await;
        if invalidate_data_mid_fetch {
            let e = outcome.expect_err(name);
            assert!(e.is_instance_of(Exception::DRIVER_EXCEPTION), "{name}: {e}");
            assert_eq!(4068, e.code(), "{name}: {e}");
        } else {
            outcome.unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }
}
