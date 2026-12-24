//! Port of tests/Functional/Connection/ConnectionLostTest.php at
//! doctrine/dbal 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the
//! functional tests' connection (`tests/test_util`): it runs on `MySQL`
//! (`DBAL_TEST_MYSQL_URL`) and is skipped on the others, as upstream.
//!
//! Upstream: doctrine/dbal tests/Functional/Connection/ConnectionLostTest.php

use std::time::Duration;

use php2rs_compatibility_tools::value::vectors::phpunit_equals;
use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::{Exception, ParameterTypes};

use crate::test_util;

#[tokio::test]
async fn testConnectionLost() {
    let connection = test_util::connection().await;
    if !test_util::is_mysql(&connection).await {
        test_util::mark_test_skipped("testConnectionLost", "Currently only supported with MySQL");
        return;
    }

    connection
        .execute_statement(
            "SET SESSION wait_timeout=1",
            &PhpArray::new(),
            &ParameterTypes::new(),
        )
        .await
        .unwrap();

    std::thread::sleep(Duration::from_secs(2));

    let query = connection
        .get_database_platform()
        .await
        .unwrap()
        .get_dummy_select_sql("1");

    match connection
        .execute_query(&query, &PhpArray::new(), &ParameterTypes::new())
        .await
    {
        Err(e) if e.is_instance_of(Exception::CONNECTION_LOST) => {
            let one = connection
                .fetch_one(&query, &PhpArray::new(), &ParameterTypes::new())
                .await
                .unwrap()
                .unwrap_or(Value::Bool(false));
            assert!(phpunit_equals(&Value::Int(1), &one), "{one:?}");
        }
        Err(e) => panic!("{e:?}"),
        Ok(_) => panic!("The connection should have lost"),
    }
}
