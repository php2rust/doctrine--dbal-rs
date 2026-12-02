//! Port of tests/Functional/Types/EnumTypeTest.php at doctrine/dbal
//! c435cd7ea33e17d2a89288caf994cf3d4549b879, on the functional tests'
//! connection (`tests/test_util`: `pdo_sqlite` in memory, or a server).
//! `testIntrospectEnum` and `testIntrospectEnumValues` need `MySQL` or
//! `MariaDB` and return early on another platform.
//!
//! Upstream: doctrine/dbal tests/Functional/Types/EnumTypeTest.php
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers; a panic is a test failure"
)]
#![allow(non_snake_case)]

mod schema_manager_support;
mod test_util;

use php_value::vectors::phpunit_equals;
use php_value::{Key, PhpArray, Value};
use php2rust_doctrine_dbal::schema::{AbstractSchemaManager, Table};
use php2rust_doctrine_dbal::types::{self, Types};
use php2rust_doctrine_dbal::{Exception, ParameterTypes, WrapperParameterType};
use schema_manager_support::{
    column, drop_and_create_table, drop_table_if_exists, exec, primary_key, schema_manager,
};

#[tokio::test]
async fn testDeployEnum() {
    let connection = test_util::connection().await;
    let table = Table::editor()
        .set_unquoted_name("my_enum_table", None)
        .set_columns(vec![
            column("id", Types::BIGINT).create().unwrap(),
            column("suit", Types::ENUM)
                .set_values(PhpArray::list(
                    ["hearts", "diamonds", "clubs", "spades"].map(Value::string),
                ))
                .set_default_value(Value::string("hearts"))
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let schema_manager = schema_manager(&connection).await;

    let introspected_table = schema_manager
        .introspect_table_by_unquoted_name("my_enum_table", None)
        .await
        .unwrap();

    assert!(
        schema_manager
            .create_comparator()
            .await
            .unwrap()
            .compare_tables(&introspected_table, &table)
            .unwrap()
            .is_empty()
    );

    let mut data = PhpArray::new();
    data.insert("id", Value::Int(1));
    data.insert("suit", Value::string("hearts"));
    let types: ParameterTypes = [(Key::from("suit"), WrapperParameterType::from(Types::ENUM))]
        .into_iter()
        .collect();
    connection
        .insert("my_enum_table", &data, &types)
        .await
        .unwrap();

    let mut data = PhpArray::new();
    data.insert("id", Value::Int(2));
    data.insert("suit", Value::string("diamonds"));
    let types: ParameterTypes = [(
        Key::from("suit"),
        WrapperParameterType::from(types::get_type(Types::ENUM).unwrap()),
    )]
    .into_iter()
    .collect();
    connection
        .insert("my_enum_table", &data, &types)
        .await
        .unwrap();

    let expected = Value::Array(PhpArray::list([
        Value::Array(PhpArray::list([Value::Int(1), Value::string("hearts")])),
        Value::Array(PhpArray::list([Value::Int(2), Value::string("diamonds")])),
    ]));
    let actual = Value::Array(PhpArray::list(
        connection
            .fetch_all_numeric(
                "SELECT id, suit FROM my_enum_table ORDER BY id ASC",
                &PhpArray::new(),
                &ParameterTypes::new(),
            )
            .await
            .unwrap()
            .into_iter()
            .map(Value::Array),
    ));
    assert!(
        phpunit_equals(&expected, &actual),
        "expected {expected:?}, got {actual:?}"
    );
}

#[tokio::test]
async fn testDeployEmptyEnum() {
    let connection = test_util::connection().await;
    let schema_manager = schema_manager(&connection).await;

    let table = Table::editor()
        .set_unquoted_name("my_enum_table", None)
        .set_columns(vec![column("suit", Types::ENUM).create().unwrap()])
        .create()
        .unwrap();

    let e = schema_manager.create_table(&table).await.unwrap_err();
    assert!(e.is_instance_of(Exception::COLUMN_VALUES_REQUIRED), "{e}");
}

/// `setUp()`: the connection, without `my_enum_table`.
async fn set_up() -> test_util::TestConnection {
    let connection = test_util::connection().await;
    drop_table_if_exists(&connection, "my_enum_table").await;
    connection
}

/// The values of an enum column.
fn values(column: &php2rust_doctrine_dbal::schema::Column) -> Vec<String> {
    column
        .get_values()
        .iter()
        .map(|(_, value)| {
            value
                .to_php_string()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

#[tokio::test]
async fn testIntrospectEnum() {
    let connection = set_up().await;
    if !test_util::is_mysql(&connection).await {
        test_util::mark_test_skipped("testIntrospectEnum", "This test requires MySQL or MariaDB.");
        return;
    }

    exec(
        &connection,
        "CREATE TABLE my_enum_table (
    id BIGINT NOT NULL PRIMARY KEY,
    suit ENUM('hearts', 'diamonds', 'clubs', 'spades') NOT NULL DEFAULT 'hearts'
);",
    )
    .await;

    let schema_manager = schema_manager(&connection).await;
    let table = schema_manager
        .introspect_table_by_unquoted_name("my_enum_table", None)
        .await
        .unwrap();

    assert_eq!(2, table.get_columns().len());
    assert!(table.has_column("suit"));
    let suit = table.get_column("suit").unwrap();
    assert_eq!(Types::ENUM, suit.get_type_name());
    assert_eq!(vec!["hearts", "diamonds", "clubs", "spades"], values(suit));
    assert!(Value::string("hearts").identical(suit.get_default()));
}

#[tokio::test]
async fn testIntrospectEnumValues() {
    // provideEnumDefinitions()
    let cases: [(&str, &str, &[&str]); 12] = [
        ("simple", r#"ENUM("a", "b", "c")"#, &["a", "b", "c"]),
        (
            "empty first",
            r#"ENUM("", "a", "b", "c")"#,
            &["", "a", "b", "c"],
        ),
        (
            "empty in the middle",
            r#"ENUM("a", "", "b", "c")"#,
            &["a", "", "b", "c"],
        ),
        (
            "empty last",
            r#"ENUM("a", "b", "c", "")"#,
            &["a", "b", "c", ""],
        ),
        (
            "with spaces",
            r#"ENUM("a b", "c d", "e f")"#,
            &["a b", "c d", "e f"],
        ),
        (
            "with quotes",
            r#"ENUM("a'b", "c'd", "e'f")"#,
            &["a'b", "c'd", "e'f"],
        ),
        (
            "with commas",
            r#"ENUM("a,b", "c,d", "e,f")"#,
            &["a,b", "c,d", "e,f"],
        ),
        (
            "with parentheses",
            r#"ENUM("(a)", "(b)", "(c)")"#,
            &["(a)", "(b)", "(c)"],
        ),
        (
            "with quotes and commas",
            r#"ENUM("a'b", "c'd", "e'f")"#,
            &["a'b", "c'd", "e'f"],
        ),
        (
            "with quotes and parentheses",
            r#"ENUM("(a)", "(b)", "(c)")"#,
            &["(a)", "(b)", "(c)"],
        ),
        (
            "with commas and parentheses",
            r#"ENUM("(a,b)", "(c,d)", "(e,f)")"#,
            &["(a,b)", "(c,d)", "(e,f)"],
        ),
        (
            "with quotes, commas and parentheses",
            r#"ENUM("(a'b)", "(c'd)", "(e'f)")"#,
            &["(a'b)", "(c'd)", "(e'f)"],
        ),
    ];
    for (case, definition, expected_values) in cases {
        let connection = set_up().await;
        if !test_util::is_mysql(&connection).await {
            test_util::mark_test_skipped(
                "testIntrospectEnumValues",
                "This test requires MySQL or MariaDB.",
            );
            return;
        }

        exec(
            &connection,
            &format!(
                "CREATE TABLE my_enum_table (
    id BIGINT NOT NULL PRIMARY KEY,
    my_enum {definition} DEFAULT NULL
);"
            ),
        )
        .await;

        let schema_manager = schema_manager(&connection).await;
        let table = schema_manager
            .introspect_table_by_unquoted_name("my_enum_table", None)
            .await
            .unwrap();

        let my_enum = table.get_column("my_enum").unwrap();
        assert_eq!(Types::ENUM, my_enum.get_type_name(), "{case}");
        assert_eq!(expected_values.to_vec(), values(my_enum), "{case}");
        assert!(my_enum.get_default().is_null(), "{case}");
    }
}
