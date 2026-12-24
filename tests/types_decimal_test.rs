//! Port of tests/Types/DecimalTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/DecimalTest.php

use php2rs_compatibility_tools::value::Value;
use php2rs_doctrine_dbal::types::{DecimalType, Type};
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
