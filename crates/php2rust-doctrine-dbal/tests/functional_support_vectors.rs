//! Checks the helpers that build the functional tests' tables and SQL on
//! a platform other than `SQLite` (`connection_support::table_definition`,
//! `build_sql`): on `SQLitePlatform` they give what the recorder built
//! with PHP (tests/data/connection.json).
//!
//! Upstream: none
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers; a panic is a test failure"
)]

mod connection_support;

use connection_support::{build_sql, data, ddl, sql, table_definition};
use php2rust_doctrine_dbal::platforms::{AbstractPlatform, SQLitePlatform};

#[test]
fn sql_is_the_recorded_sqlite_sql() {
    let platform = SQLitePlatform::new();
    let mut checked = 0;
    for name in data()["sql"].as_object().unwrap().keys() {
        if name.starts_with("isolation_")
            || name.ends_with("_savepoint")
            || name == "current_database"
        {
            continue;
        }
        assert_eq!(sql(name), build_sql(&platform, name), "{name}");
        checked += 1;
    }
    assert!(checked > 50, "{checked}");
}

#[test]
fn tables_are_the_recorded_sqlite_tables() {
    let platform = SQLitePlatform::new();
    for name in data()["ddl"].as_object().unwrap().keys() {
        assert_eq!(
            ddl(name),
            platform
                .get_create_table_sql(&table_definition(name))
                .unwrap(),
            "{name}"
        );
    }
}
