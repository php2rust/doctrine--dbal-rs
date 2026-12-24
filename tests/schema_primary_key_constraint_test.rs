//! Port of tests/Schema/PrimaryKeyConstraintTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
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
