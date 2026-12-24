//! Port of tests/Schema/ViewTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's.
//!
//! Upstream: doctrine/dbal tests/Schema/ViewTest.php

use php2rust_doctrine_dbal::schema::View;
use php2rust_doctrine_dbal::schema::name::Identifier;
use schema_support::expect_deprecation;

use crate::schema_support;

#[test]
fn testEmptyName() {
    expect_deprecation("https://github.com/doctrine/dbal/pull/6646", || {
        View::new("", "");
    });
}

#[test]
fn testGetUnqualifiedObjectName() {
    let view = View::new("active_users", "");
    let name = view.get_object_name().unwrap();

    assert_eq!(
        &Identifier::unquoted("active_users").unwrap(),
        name.get_unqualified_name()
    );
    assert!(name.get_qualifier().is_none());
}

#[test]
fn testGetQualifiedObjectName() {
    let view = View::new("inventory.available_products", "");
    let name = view.get_object_name().unwrap();

    assert_eq!(
        &Identifier::unquoted("available_products").unwrap(),
        name.get_unqualified_name()
    );
    assert_eq!(
        Some(&Identifier::unquoted("inventory").unwrap()),
        name.get_qualifier()
    );
}
