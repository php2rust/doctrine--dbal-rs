//! Port of tests/Types/StringTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/StringTest.php

use php2rs_compatibility_tools::value::{PhpArray, PhpString, Value};
use php2rs_doctrine_dbal::types::{StringType, Type};
use types_support::StubPlatform;

use crate::types_support;

#[test]
fn testReturnsSQLDeclaration() {
    let type_ = StringType;
    let platform = StubPlatform::new();
    platform.will_return("getStringTypeDeclarationSQL", "TEST_STRING");

    assert_eq!(
        type_
            .get_sql_declaration(&PhpArray::new(), &platform)
            .unwrap(),
        PhpString::from("TEST_STRING")
    );
    assert_eq!(platform.calls("getStringTypeDeclarationSQL"), 1);
}

#[test]
fn testConvertToPHPValue() {
    let (platform, type_) = (StubPlatform::new(), StringType);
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
    let (platform, type_) = (StubPlatform::new(), StringType);
    assert!(
        type_
            .convert_to_php_value(&Value::Null, &platform)
            .unwrap()
            .is_null()
    );
}

#[test]
fn testSQLConversion() {
    let (platform, type_) = (StubPlatform::new(), StringType);
    assert_eq!(
        type_.convert_to_database_value_sql(b"t.foo", &platform),
        PhpString::from("t.foo")
    );
    assert_eq!(
        type_.convert_to_php_value_sql(b"t.foo", &platform),
        PhpString::from("t.foo")
    );
}
