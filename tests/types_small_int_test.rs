//! Port of tests/Types/SmallIntTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/SmallIntTest.php

use php2rs_compatibility_tools::value::Value;
use php2rs_doctrine_dbal::types::{SmallIntType, Type};
use types_support::StubPlatform;

use crate::types_support;

#[test]
fn testSmallIntConvertsToPHPValue() {
    let (platform, type_) = (StubPlatform::new(), SmallIntType);
    assert!(matches!(
        type_
            .convert_to_php_value(&Value::from("1"), &platform)
            .unwrap(),
        Value::Int(_)
    ));
    assert!(matches!(
        type_
            .convert_to_php_value(&Value::from("0"), &platform)
            .unwrap(),
        Value::Int(_)
    ));
}

#[test]
fn testSmallIntNullConvertsToPHPValue() {
    let (platform, type_) = (StubPlatform::new(), SmallIntType);
    assert!(
        type_
            .convert_to_php_value(&Value::Null, &platform)
            .unwrap()
            .is_null()
    );
}
