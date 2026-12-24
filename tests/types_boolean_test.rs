//! Port of tests/Types/BooleanTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/BooleanTest.php

use php2rs_compatibility_tools::value::Value;
use php2rs_doctrine_dbal::types::{BooleanType, Type};
use types_support::StubPlatform;

use crate::types_support;

#[test]
fn testBooleanConvertsToDatabaseValue() {
    let type_ = BooleanType;
    let platform = StubPlatform::new();
    platform.will_return("convertBooleansToDatabaseValue", 1);

    assert_eq!(
        type_
            .convert_to_database_value(&Value::Bool(true), &platform)
            .unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        platform.arguments("convertBooleansToDatabaseValue"),
        vec![vec![Value::Bool(true)]]
    );
}

#[test]
fn testBooleanConvertsToPHPValue() {
    let type_ = BooleanType;
    let platform = StubPlatform::new();
    platform.will_return("convertFromBoolean", false);

    assert_eq!(
        type_
            .convert_to_php_value(&Value::Int(0), &platform)
            .unwrap(),
        Value::Bool(false)
    );
    assert_eq!(
        platform.arguments("convertFromBoolean"),
        vec![vec![Value::Int(0)]]
    );
}

#[test]
fn testBooleanNullConvertsToPHPValue() {
    let type_ = BooleanType;
    assert!(
        type_
            .convert_to_php_value(&Value::Null, &StubPlatform::new())
            .unwrap()
            .is_null()
    );
}
