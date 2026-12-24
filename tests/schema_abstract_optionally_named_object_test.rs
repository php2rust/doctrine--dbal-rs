//! Port of tests/Schema/AbstractOptionallyNamedObjectTest.php at
//! doctrine/dbal 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and
//! assertions are PHPUnit's; the anonymous subclasses of
//! `AbstractOptionallyNamedObject` are `AbstractAsset::new()` with
//! `AssetKind::OptionallyNamed`.
//!
//! Upstream: doctrine/dbal tests/Schema/AbstractOptionallyNamedObjectTest.php

use php2rust_doctrine_dbal::schema::{AbstractAsset, AssetKind, NameParser};
use schema_support::expect_exception;

use crate::schema_support;

const CLASS: &str = "Doctrine\\DBAL\\Schema\\AbstractOptionallyNamedObject@anonymous";

#[test]
fn testEmptyName() {
    for (row, name) in [("empty-string", Some("")), ("empty-null", None)] {
        let object = AbstractAsset::new(
            CLASS,
            AssetKind::OptionallyNamed,
            NameParser::NotImplemented(CLASS),
            name,
        );
        assert!(object.get_object_name().unwrap().is_none(), "{row}");
    }
}

/// The PHP test's subclass has a constructor that does not call
/// `parent::__construct()`.
#[test]
fn testSetAccessToUninitializedName() {
    let object = AbstractAsset::without_parent_constructor(
        CLASS,
        AssetKind::OptionallyNamed,
        NameParser::NotImplemented(CLASS),
    );
    expect_exception("InvalidState", object.get_object_name());
}
