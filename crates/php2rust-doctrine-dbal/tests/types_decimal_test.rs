//! Port of tests/Types/DecimalTest.php at doctrine/dbal
//! c435cd7ea33e17d2a89288caf994cf3d4549b879. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/DecimalTest.php

use php_value::Value;
use php2rust_doctrine_dbal::types::{DecimalType, Type};
use types_support::StubPlatform;

use crate::types_support;

#[test]
fn testDecimalConvertsToPHPValue() {
    let (platform, type_) = (StubPlatform::new(), DecimalType);
    assert!(matches!(
        type_
            .convert_to_php_value(&Value::from("5.5"), &platform)
            .unwrap(),
        Value::String(_)
    ));
}

#[test]
fn testDecimalNullConvertsToPHPValue() {
    let (platform, type_) = (StubPlatform::new(), DecimalType);
    assert!(
        type_
            .convert_to_php_value(&Value::Null, &platform)
            .unwrap()
            .is_null()
    );
}
