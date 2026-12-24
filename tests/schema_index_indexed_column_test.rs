//! Port of tests/Schema/Index/IndexedColumnTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's.
//!
//! Upstream: doctrine/dbal tests/Schema/Index/IndexedColumnTest.php

use php2rust_doctrine_dbal::schema::IndexedColumn;
use php2rust_doctrine_dbal::schema::name::UnqualifiedName;
use schema_support::expect_exception;

use crate::schema_support;

#[test]
fn testNonPositiveColumnLength() {
    expect_exception(
        "InvalidIndexDefinition",
        IndexedColumn::new(UnqualifiedName::unquoted("id").unwrap(), Some(-1)),
    );
}
