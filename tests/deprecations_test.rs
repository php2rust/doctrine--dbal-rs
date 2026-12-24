//! `Deprecation::triggerIfCalledFromOutside()`: a call from outside the
//! package raises the notice; the package's own call of the same method
//! does not.
//!
//! Upstream: none

use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::platforms::keywords::SQLiteKeywords;
use php2rs_doctrine_dbal::platforms::{AbstractPlatform, PostgreSQLPlatform, SQLitePlatform};
use php2rs_doctrine_dbal::schema::{Column, Identifier};
use php2rs_doctrine_dbal::types::Types;

use crate::schema_support::{expect_deprecation, expect_no_deprecation};

const GET_NAME: &str = "https://github.com/doctrine/dbal/pull/7094";
const KEYWORDS: &str = "https://github.com/doctrine/dbal/pull/6607";

type Call = fn(&Identifier);

#[test]
fn an_asset_getter_called_from_outside() {
    let calls: [(&str, Call); 6] = [
        ("6664", |i| assert!(i.is_in_default_namespace("public"))),
        ("6664", |i| assert!(i.get_namespace_name().is_none())),
        ("6657", |i| drop(i.get_shortest_name(None))),
        ("7084", |i| assert!(!i.is_quoted())),
        ("7094", |i| drop(i.get_name())),
        ("6674", |i| drop(i.get_quoted_name(&SQLitePlatform::new()))),
    ];
    let identifier = Identifier::new("users", false);
    for (pull, call) in calls {
        let link = format!("https://github.com/doctrine/dbal/pull/{pull}");
        expect_deprecation(&link, || call(&identifier));
    }
}

#[test]
fn the_package_calls_its_own_getters() {
    let identifier = Identifier::new("users", false);
    expect_no_deprecation(GET_NAME, || identifier.get_shortest_name(None));
    expect_no_deprecation(KEYWORDS, || {
        identifier.get_quoted_name(&SQLitePlatform::new())
    });
}

#[test]
fn the_package_sets_the_options_of_a_column() {
    let options = PhpArray::from_iter([("length", Value::Int(5))]);
    let column = expect_no_deprecation("https://github.com/doctrine/dbal/pull/7381", || {
        Column::new("name", Types::STRING, &options).unwrap()
    });
    assert_eq!(column.get_length(), Some(5));
}

#[test]
fn keyword_lists_are_deprecated() {
    expect_deprecation(KEYWORDS, SQLiteKeywords::new);
    expect_deprecation(KEYWORDS, || {
        SQLitePlatform::new().get_reserved_keywords_list()
    });
}

#[test]
fn dropping_a_primary_key_as_an_index() {
    let sql = expect_deprecation("https://github.com/doctrine/dbal/pull/6867", || {
        PostgreSQLPlatform::new().get_drop_index_sql("users_pkey", "users")
    });
    assert_eq!(sql, "ALTER TABLE users DROP CONSTRAINT users_pkey");
}
