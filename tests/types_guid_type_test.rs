//! Port of tests/Types/GuidTypeTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/GuidTypeTest.php

use php2rs_compatibility_tools::value::Value;
use php2rs_doctrine_dbal::types::{GuidType, Type};
use types_support::StubPlatform;

use crate::types_support;

#[test]
fn testConvertToPHPValue() {
    let (platform, type_) = (StubPlatform::new(), GuidType);
    assert!(matches!(
        type_
            .convert_to_php_value(&Value::from("foo"), &platform)
            .unwrap(),
        Value::String(_)
    ));
    assert!(matches!(
        type_
            .convert_to_php_value(&Value::from(""), &platform)
            .unwrap(),
        Value::String(_)
    ));
}

#[test]
fn testNullConversion() {
    let (platform, type_) = (StubPlatform::new(), GuidType);
    assert!(
        type_
            .convert_to_php_value(&Value::Null, &platform)
            .unwrap()
            .is_null()
    );
}
