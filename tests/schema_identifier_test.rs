//! Port of tests/Schema/IdentifierTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's.
//!
//! Upstream: doctrine/dbal tests/Schema/IdentifierTest.php

use php2rust_doctrine_dbal::schema::Identifier;
use php2rust_doctrine_dbal::schema::name::Identifier as NameIdentifier;
use schema_support::expect_deprecation;

use crate::schema_support;

#[test]
fn testEmptyName() {
    expect_deprecation("https://github.com/doctrine/dbal/pull/6646", || {
        Identifier::new("", false);
    });
}

#[test]
fn testGetObjectName() {
    let identifier = Identifier::new("warehouse.inventory.products.id", false);
    let name = identifier.get_object_name().unwrap();
    let expected: Vec<NameIdentifier> = ["warehouse", "inventory", "products", "id"]
        .into_iter()
        .map(|value| NameIdentifier::unquoted(value).unwrap())
        .collect();
    assert_eq!(name.get_identifiers(), expected.as_slice());
}
