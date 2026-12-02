//! Port of tests/Types/FloatTest.php at doctrine/dbal
//! c435cd7ea33e17d2a89288caf994cf3d4549b879. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/FloatTest.php

use crate::types_support;

use php_value::Value;
use php2rust_doctrine_dbal::types::{FloatType, Type};
use types_support::StubPlatform;

#[test]
fn testFloatConvertsToPHPValue() {
    let (platform, type_) = (StubPlatform::new(), FloatType);
    assert!(matches!(
        type_
            .convert_to_php_value(&Value::from("5.5"), &platform)
            .unwrap(),
        Value::Float(_)
    ));
}

#[test]
fn testFloatNullConvertsToPHPValue() {
    let (platform, type_) = (StubPlatform::new(), FloatType);
    assert!(
        type_
            .convert_to_php_value(&Value::Null, &platform)
            .unwrap()
            .is_null()
    );
}

#[test]
fn testFloatConvertToDatabaseValue() {
    let (platform, type_) = (StubPlatform::new(), FloatType);
    assert!(matches!(
        type_
            .convert_to_database_value(&Value::Float(5.5), &platform)
            .unwrap(),
        Value::Float(_)
    ));
}

#[test]
fn testFloatNullConvertToDatabaseValue() {
    let (platform, type_) = (StubPlatform::new(), FloatType);
    assert!(
        type_
            .convert_to_database_value(&Value::Null, &platform)
            .unwrap()
            .is_null()
    );
}
