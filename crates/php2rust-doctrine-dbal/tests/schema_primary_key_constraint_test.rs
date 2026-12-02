//! Port of tests/Schema/PrimaryKeyConstraintTest.php at doctrine/dbal
//! c435cd7ea33e17d2a89288caf994cf3d4549b879. Names and assertions are
//! PHPUnit's.
//!
//! Upstream: doctrine/dbal tests/Schema/PrimaryKeyConstraintTest.php

use php2rust_doctrine_dbal::schema::PrimaryKeyConstraint;
use schema_support::expect_exception;

use crate::schema_support;

#[test]
fn testEmptyReferencingColumnNames() {
    expect_exception(
        "InvalidPrimaryKeyConstraintDefinition",
        PrimaryKeyConstraint::new(None, Vec::new(), false),
    );
}
