//! Port of tests/Schema/Name/UnqualifiedNameTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's.
//!
//! Upstream: doctrine/dbal tests/Schema/Name/UnqualifiedNameTest.php

use php2rust_doctrine_dbal::schema::name::{UnqualifiedName, UnquotedIdentifierFolding};

#[test]
fn testQuoted() {
    let name = UnqualifiedName::quoted("id").unwrap();
    let identifier = name.get_identifier();
    assert!(identifier.is_quoted());
    assert_eq!(identifier.get_value(), "id");
    assert_eq!(name.to_string(), "\"id\"");
}

#[test]
fn testUnquoted() {
    let name = UnqualifiedName::unquoted("id").unwrap();
    let identifier = name.get_identifier();
    assert!(!identifier.is_quoted());
    assert_eq!(identifier.get_value(), "id");
    assert_eq!(name.to_string(), "id");
}

#[test]
fn testEqualsToSelf() {
    let name = UnqualifiedName::unquoted("id").unwrap();
    assert!(name.equals(&name, UnquotedIdentifierFolding::None));
}

#[test]
fn testEqualsToOther() {
    let name1 = UnqualifiedName::unquoted("id").unwrap();
    let name2 = UnqualifiedName::unquoted("id").unwrap();
    assert!(name1.equals(&name2, UnquotedIdentifierFolding::None));
    assert!(name2.equals(&name1, UnquotedIdentifierFolding::None));
}

#[test]
fn testNotEqualsToOther() {
    let name1 = UnqualifiedName::unquoted("id").unwrap();
    let name2 = UnqualifiedName::unquoted("name").unwrap();
    assert!(!name1.equals(&name2, UnquotedIdentifierFolding::None));
    assert!(!name2.equals(&name1, UnquotedIdentifierFolding::None));
}
