//! Port of tests/Functional/Schema/PostgreSQL/SchemaTest.php at
//! doctrine/dbal c435cd7ea33e17d2a89288caf994cf3d4549b879, on a live
//! `PostgreSQL` server: the `pdo_pgsql` cargo feature and
//! `DBAL_TEST_PGSQL_URL` (without the variable the test passes with a
//! note). Names and assertions are PHPUnit's.
//!
//! Upstream: doctrine/dbal tests/Functional/Schema/PostgreSQL/SchemaTest.php
#![cfg(feature = "pdo_pgsql")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers; a panic is a test failure"
)]
#![allow(non_snake_case)]

mod pgsql_support;
mod schema_manager_support;
mod test_util;

use php_value::vectors::phpunit_equals;
use php_value::{Key, PhpArray, Value};
use php2rust_doctrine_dbal::ParameterTypes;
use php2rust_doctrine_dbal::schema::{Column, Schema, Sequence, Table};
use php2rust_doctrine_dbal::types::Types;
use schema_manager_support::{drop_table_if_exists, platform};

#[tokio::test]
async fn testCreateTableWithSequenceInColumnDefinition() {
    let Some(connection) =
        pgsql_support::pgsql("testCreateTableWithSequenceInColumnDefinition").await
    else {
        return;
    };
    let platform = platform(&connection).await;

    drop_table_if_exists(&connection, "my_table").await;

    let table = Table::editor()
        .set_unquoted_name("my_table", None)
        .set_columns(vec![
            Column::editor()
                .set_unquoted_name("id")
                .set_type_name(Types::INTEGER)
                .set_default_value(Value::string("nextval('my_table_id_seq'::regclass)"))
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    let sequence = Sequence::editor()
        .set_unquoted_name("my_table_id_seq", None)
        .create()
        .unwrap();

    let schema = Schema::editor()
        .add_table(table)
        .add_sequence(sequence)
        .create()
        .unwrap();

    for sql in schema.to_sql(platform.as_dyn()).unwrap() {
        connection
            .execute_statement(&sql, &PhpArray::new(), &ParameterTypes::new())
            .await
            .unwrap();
    }

    let result = connection
        .fetch_associative(
            "SELECT column_default FROM information_schema.columns WHERE table_name = ?",
            &PhpArray::list([Value::string("my_table")]),
            &ParameterTypes::new(),
        )
        .await
        .unwrap();

    let result = result.expect("assertNotFalse");
    let column_default = result
        .get(&Key::from("column_default"))
        .cloned()
        .unwrap_or(Value::Null);
    assert!(
        phpunit_equals(
            &Value::string("nextval('my_table_id_seq'::regclass)"),
            &column_default
        ),
        "{column_default:?}"
    );
}
