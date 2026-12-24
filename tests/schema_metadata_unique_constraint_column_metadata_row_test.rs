//! Port of tests/Schema/Metadata/UniqueConstraintColumnMetadataRowTest.php.
//!
//! Upstream: doctrine/dbal tests/Schema/Metadata/UniqueConstraintColumnMetadataRowTest.php

use php2rust_doctrine_dbal::Exception;
use php2rust_doctrine_dbal::schema::metadata::UniqueConstraintColumnMetadataRow;
use schema_support::expect_deprecation;

use crate::schema_support;

#[test]
fn testNeitherIdNorName() {
    let result =
        UniqueConstraintColumnMetadataRow::new(None, "orders", None, None, "user_id", Some(false));

    let Err(e) = result else {
        panic!("expected InvalidArgumentException");
    };
    assert!(
        e.is_instance_of(Exception::INVALID_ARGUMENT_EXCEPTION),
        "{e}"
    );
}

#[test]
fn testNotPassingIsClusteredIsDeprecated() {
    expect_deprecation("https://github.com/doctrine/dbal/pull/7591", || {
        UniqueConstraintColumnMetadataRow::new(
            None,
            "orders",
            None,
            Some("orders_user_id_uq"),
            "user_id",
            None,
        )
        .unwrap();
    });
}
