//! Port of tests/Functional/Driver/DBAL6044Test.php at doctrine/dbal
//! c435cd7ea33e17d2a89288caf994cf3d4549b879, on a live `PostgreSQL`
//! server: the `pdo_pgsql` cargo feature and `DBAL_TEST_PGSQL_URL`
//! (without the variable the test passes with a note, as upstream skips
//! it off `pdo_pgsql`). The driver does not stringify fetches.
//!
//! Upstream: doctrine/dbal tests/Functional/Driver/DBAL6044Test.php
#![cfg(feature = "pdo_pgsql")]

use php_value::vectors::phpunit_equals;
use php_value::{PhpArray, Value};
use php2rust_doctrine_dbal::ParameterType;
use php2rust_doctrine_dbal::schema::{AbstractSchemaManager, Table};
use php2rust_doctrine_dbal::types::Types;
use schema_manager_support::{column, drop_and_create_table, schema_manager};

use crate::{pgsql_support, schema_manager_support};

#[tokio::test]
async fn testUnloggedTables() {
    let Some(connection) = pgsql_support::pgsql("testUnloggedTables").await else {
        return;
    };

    let mut options = PhpArray::new();
    options.insert("unlogged", Value::Bool(true));
    let unlogged_table = Table::editor()
        .set_unquoted_name("my_unlogged", None)
        .set_columns(vec![column("foo", Types::STRING).create().unwrap()])
        .set_options(options)
        .create()
        .unwrap();
    drop_and_create_table(&connection, &unlogged_table).await;

    let logged_table = Table::editor()
        .set_unquoted_name("my_logged", None)
        .set_columns(vec![column("foo", Types::STRING).create().unwrap()])
        .create()
        .unwrap();
    drop_and_create_table(&connection, &logged_table).await;

    let schema_manager = schema_manager(&connection).await;
    let validation_schema = schema_manager.introspect_schema().await.unwrap();
    let unlogged_name = unlogged_table.get_object_name().unwrap().to_string();
    let logged_name = logged_table.get_object_name().unwrap().to_string();

    let validation_unlogged_table = validation_schema.get_table(&unlogged_name).unwrap();
    assert!(
        validation_unlogged_table
            .get_option("unlogged")
            .identical(&Value::Bool(true))
    );
    let validation_logged_table = validation_schema.get_table(&logged_name).unwrap();
    assert!(
        validation_logged_table
            .get_option("unlogged")
            .identical(&Value::Bool(false))
    );

    let mut stmt = connection
        .prepare("SELECT relpersistence FROM pg_class WHERE relname = ?")
        .await
        .unwrap();
    stmt.bind_value(1, Value::string(unlogged_name), ParameterType::String)
        .unwrap();
    let persistence = stmt.execute_query().await.unwrap().fetch_one().unwrap();
    assert!(
        phpunit_equals(
            &Value::string("u"),
            &persistence.clone().unwrap_or(Value::Bool(false))
        ),
        "{persistence:?}"
    );

    stmt.bind_value(1, Value::string(logged_name), ParameterType::String)
        .unwrap();
    let persistence = stmt.execute_query().await.unwrap().fetch_one().unwrap();
    assert!(
        phpunit_equals(
            &Value::string("p"),
            &persistence.clone().unwrap_or(Value::Bool(false))
        ),
        "{persistence:?}"
    );
}
