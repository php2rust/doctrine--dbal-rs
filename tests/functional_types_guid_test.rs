//! Port of tests/Functional/Types/GuidTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server).
//!
//! Upstream: doctrine/dbal tests/Functional/Types/GuidTest.php

use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::ParameterTypes;
use php2rs_doctrine_dbal::schema::Table;
use php2rs_doctrine_dbal::types::Types;
use schema_manager_support::{column, drop_and_create_table};

use crate::{schema_manager_support, test_util};

#[tokio::test]
async fn testInsertAndSelect() {
    let connection = test_util::connection().await;
    let table = Table::editor()
        .set_unquoted_name("guid_table", None)
        .set_columns(vec![column("guid", Types::GUID).create().unwrap()])
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let guid = "7c620eda-ea79-11eb-9a03-0242ac130003";

    let mut data = PhpArray::new();
    data.insert("guid", Value::string(guid));
    let result = connection
        .insert("guid_table", &data, &ParameterTypes::new())
        .await
        .unwrap();
    assert_eq!(1, result);

    let value = connection
        .fetch_one(
            "SELECT guid FROM guid_table",
            &PhpArray::new(),
            &ParameterTypes::new(),
        )
        .await
        .unwrap()
        .unwrap();

    // the platforms with native UUID support inconsistently format the binary value
    // as a string using the lower or the upper case; this is acceptable since
    // regardless of the case they encode the same binary value
    let Value::String(value) = value else {
        panic!("{value:?}");
    };
    assert_eq!(guid.to_lowercase(), value.to_string_lossy().to_lowercase());
}
