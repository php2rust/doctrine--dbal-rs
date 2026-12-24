//! Port of tests/Types/BinaryTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/BinaryTest.php

use common::provider;
use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{PhpString, Value};
use php2rs_doctrine_dbal::ParameterType;
use php2rs_doctrine_dbal::types::{BinaryType, ConversionError, Type};
use types_support::{StubPlatform, provider_value};

use crate::{common, types_support};

fn set_up() -> (StubPlatform, BinaryType) {
    (StubPlatform::new(), BinaryType)
}

/// Creates a binary string containing all possible byte values.
fn get_binary_string() -> Value {
    Value::String(PhpString::from((0..=255u8).collect::<Vec<u8>>()))
}

#[test]
fn testReturnsBindingType() {
    let (_, type_) = set_up();
    assert_eq!(type_.get_binding_type(), ParameterType::Binary);
}

#[test]
fn testBinaryNullConvertsToPHPValue() {
    let (platform, type_) = set_up();
    assert!(
        type_
            .convert_to_php_value(&Value::Null, &platform)
            .unwrap()
            .is_null()
    );
}

#[test]
fn testBinaryStringConvertsToPHPValue() {
    let (platform, type_) = set_up();
    let database_value = get_binary_string();
    let php_value = type_
        .convert_to_php_value(&database_value, &platform)
        .unwrap();

    assert_eq!(database_value, php_value);
}

#[test]
fn testBinaryResourceConvertsToPHPValue() {
    let (platform, type_) = set_up();
    // fopen('data://text/plain;base64,' . base64_encode('binary string'), 'r')
    let database_value = Value::Resource(
        php_value::stream::fopen(b"data://text/plain;base64,YmluYXJ5IHN0cmluZw==", b"r")
            .unwrap()
            .unwrap(),
    );
    let php_value = type_
        .convert_to_php_value(&database_value, &platform)
        .unwrap();

    assert!(
        php_value.identical(&Value::from("binary string")),
        "{php_value:?}"
    );
}

#[test]
fn testThrowsConversionExceptionOnInvalidDatabaseValue() {
    let rows = provider(
        "Types/BinaryTest",
        "testThrowsConversionExceptionOnInvalidDatabaseValue",
    );
    assert_eq!(rows.len(), 8);
    for (name, args) in rows {
        let (platform, type_) = set_up();
        let value = provider_value(&args[0]);
        let result = type_.convert_to_php_value(&value, &platform);
        assert!(
            matches!(result, Err(ConversionError::Conversion(_))),
            "{name}: {result:?}"
        );
    }
}
