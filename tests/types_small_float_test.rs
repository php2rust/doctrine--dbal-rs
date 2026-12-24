//! Port of tests/Types/SmallFloatTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/SmallFloatTest.php

use php2rs_compatibility_tools::value::Value;
use php2rs_doctrine_dbal::types::{SmallFloatType, Type};
use types_support::StubPlatform;

use crate::types_support;

#[test]
fn testFloatConvertsToPHPValue() {
    let (platform, type_) = (StubPlatform::new(), SmallFloatType);
    assert_eq!(
        type_
            .convert_to_php_value(&Value::from("5.5"), &platform)
            .unwrap(),
        Value::Float(5.5)
    );
}

#[test]
fn testFloatNullConvertsToPHPValue() {
    let (platform, type_) = (StubPlatform::new(), SmallFloatType);
    assert!(
        type_
            .convert_to_php_value(&Value::Null, &platform)
            .unwrap()
            .is_null()
    );
}

#[test]
fn testFloatConvertToDatabaseValue() {
    let (platform, type_) = (StubPlatform::new(), SmallFloatType);
    assert_eq!(
        type_
            .convert_to_database_value(&Value::Float(5.5), &platform)
            .unwrap(),
        Value::Float(5.5)
    );
}

#[test]
fn testFloatNullConvertToDatabaseValue() {
    let (platform, type_) = (StubPlatform::new(), SmallFloatType);
    assert!(
        type_
            .convert_to_database_value(&Value::Null, &platform)
            .unwrap()
            .is_null()
    );
}
