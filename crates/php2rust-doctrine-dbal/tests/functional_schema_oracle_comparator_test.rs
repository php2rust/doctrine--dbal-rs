//! Port of tests/Functional/Schema/Oracle/ComparatorTest.php at
//! doctrine/dbal c435cd7ea33e17d2a89288caf994cf3d4549b879, on a live Oracle
//! Database: the `pdo_oci` cargo feature and `DBAL_TEST_OCI_URL` (without
//! the variable each test passes with a note). Names and assertions are
//! PHPUnit's.
//!
//! Upstream: doctrine/dbal tests/Functional/Schema/Oracle/ComparatorTest.php
#![cfg(feature = "pdo_oci")]

use comparator_test_utils::{diff_from_actual_to_desired_table, diff_from_desired_to_actual_table};
use php2rust_doctrine_dbal::schema::{Column, Table};
use php2rust_doctrine_dbal::types::Types;
use schema_manager_support::{drop_and_create_table, schema_manager};

use crate::{comparator_test_utils, oci_support, schema_manager_support};

/// Oracle does not support fixed length binary columns. The DBAL maps the
/// `Types::BINARY` type to the variable-length RAW column type regardless
/// of the "fixed" attribute, so there is no diff between a variable-length
/// and a fixed-length column that are otherwise the same
/// (`OraclePlatform::getBinaryTypeDeclarationSQLSnippet()`).
#[tokio::test]
async fn testChangeBinaryColumnFixed() {
    let Some(connection) = oci_support::oci("testChangeBinaryColumnFixed").await else {
        return;
    };
    let schema_manager = schema_manager(&connection).await;
    let comparator = schema_manager.create_comparator().await.unwrap();

    let table = Table::editor()
        .set_unquoted_name("comparator_test", None)
        .set_columns(vec![
            Column::editor()
                .set_unquoted_name("id")
                .set_type_name(Types::BINARY)
                .set_length(Some(32))
                .set_fixed(true)
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let table = table
        .edit()
        .unwrap()
        .modify_column_by_unquoted_name("id", |editor| editor.set_fixed(false))
        .create()
        .unwrap();

    assert!(
        diff_from_actual_to_desired_table(&schema_manager, &comparator, &table)
            .await
            .unwrap()
            .is_empty()
    );

    assert!(
        diff_from_desired_to_actual_table(&schema_manager, &comparator, &table)
            .await
            .unwrap()
            .is_empty()
    );
}
