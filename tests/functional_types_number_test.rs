//! Port of tests/Functional/Types/NumberTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server).
//! `#[RequiresPhp('>= 8.4')]` and `#[RequiresPhpExtension('bcmath')]`:
//! the oracle's PHP 8.4.27 runs it.
//!
//! Upstream: doctrine/dbal tests/Functional/Types/NumberTest.php

use std::sync::Arc;

use php2rs_compatibility_tools::value::bcmath::BcNumber;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::schema::{AbstractSchemaManager, Table};
use php2rs_doctrine_dbal::types::Types;
use php2rs_doctrine_dbal::{ParameterTypes, WrapperParameterType};
use schema_manager_support::{column, drop_and_create_table, schema_manager};

use crate::{schema_manager_support, test_util};

fn number_table() -> Table {
    Table::editor()
        .set_unquoted_name("number_table", None)
        .set_columns(vec![
            column("val", Types::NUMBER)
                .set_precision(Some(4))
                .set_scale(2)
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap()
}

/// `#[TestWith(['13.37'])]`, `#[TestWith(['13.0'])]`.
#[tokio::test]
async fn testInsertAndRetrieveNumber() {
    for number_as_string in ["13.37", "13.0"] {
        let connection = test_util::connection().await;
        let expected = BcNumber::parse(number_as_string.as_bytes()).unwrap();

        drop_and_create_table(&connection, &number_table()).await;

        let mut data = PhpArray::new();
        data.insert("val", Value::Object(Arc::new(expected.clone())));
        let types: ParameterTypes =
            std::iter::once((Key::from("val"), WrapperParameterType::from(Types::NUMBER)))
                .collect();
        connection
            .insert("number_table", &data, &types)
            .await
            .unwrap();

        let fetched = connection
            .fetch_one(
                "SELECT val FROM number_table",
                &PhpArray::new(),
                &ParameterTypes::new(),
            )
            .await
            .unwrap()
            .unwrap_or(Value::Bool(false));
        let value = connection
            .convert_to_php_value(&fetched, Types::NUMBER)
            .await
            .unwrap();

        let value = value
            .as_object()
            .and_then(|object| object.downcast_ref::<BcNumber>())
            .unwrap_or_else(|| panic!("{number_as_string}: not a BcMath\\Number"));
        assert!(expected.compare(value).is_eq(), "{number_as_string}");
    }
}

#[tokio::test]
async fn testCompareNumberTable() {
    let connection = test_util::connection().await;
    let table = number_table();

    drop_and_create_table(&connection, &table).await;

    let schema_manager = schema_manager(&connection).await;

    assert!(
        schema_manager
            .create_comparator()
            .await
            .unwrap()
            .compare_tables(
                &schema_manager
                    .introspect_table_by_unquoted_name("number_table", None)
                    .await
                    .unwrap(),
                &table,
            )
            .unwrap()
            .is_empty()
    );
}
