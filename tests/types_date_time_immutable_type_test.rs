//! Port of tests/Types/DateTimeImmutableTypeTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/DateTimeImmutableTypeTest.php

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::Value;
use php2rs_compatibility_tools::value::datetime::TimeZone;
use php2rs_doctrine_dbal::ParameterType;
use php2rs_doctrine_dbal::types::{ConversionError, DateTimeImmutableType, Type};
use types_support::StubPlatform;

use crate::types_support;

fn is_conversion_exception(result: &Result<Value, ConversionError>) -> bool {
    matches!(result, Err(ConversionError::Conversion(_)))
}

/// `new DateTimeImmutable($text, new DateTimeZone($zone))`.
fn date_in(text: &str, zone: TimeZone) -> php_value::datetime::DateTimeImmutable {
    php_value::date_create::date_create(text.as_bytes(), Some(zone))
        .unwrap()
        .unwrap()
}

#[test]
fn testFactoryCreatesCorrectType() {
    let type_ = DateTimeImmutableType;
    assert_eq!(
        "Doctrine\\DBAL\\Types\\DateTimeImmutableType",
        type_.class()
    );
}

#[test]
fn testReturnsBindingType() {
    let type_ = DateTimeImmutableType;
    assert_eq!(ParameterType::String, type_.get_binding_type());
}

#[test]
fn testConvertsDateTimeImmutableInstanceToDatabaseValue() {
    let type_ = DateTimeImmutableType;
    let date = date_in("2016-01-01 15:58:59", TimeZone::Utc).object();

    let platform = StubPlatform::new();
    platform.will_return("getDateTimeFormatString", "Y-m-d H:i:s");

    assert_eq!(
        Value::from("2016-01-01 15:58:59"),
        type_.convert_to_database_value(&date, &platform).unwrap()
    );
    assert_eq!(platform.calls("getDateTimeFormatString"), 1);
}

#[test]
fn testConvertsNullToDatabaseValue() {
    let type_ = DateTimeImmutableType;
    assert!(
        type_
            .convert_to_database_value(&Value::Null, &StubPlatform::new())
            .unwrap()
            .is_null()
    );
}

#[test]
fn testDoesNotSupportMutableDateTimeToDatabaseValueConversion() {
    let type_ = DateTimeImmutableType;
    assert!(is_conversion_exception(&type_.convert_to_database_value(
        &types_support::new_date_time(),
        &StubPlatform::new()
    )));
}

#[test]
fn testConvertsDateTimeImmutableInstanceToPHPValue() {
    let type_ = DateTimeImmutableType;
    let date = types_support::new_date_time_immutable();

    assert_eq!(
        date,
        type_
            .convert_to_php_value(&date, &StubPlatform::new())
            .unwrap()
    );
}

#[test]
fn testConvertsNullToPHPValue() {
    let type_ = DateTimeImmutableType;
    assert!(
        type_
            .convert_to_php_value(&Value::Null, &StubPlatform::new())
            .unwrap()
            .is_null()
    );
}

#[test]
fn testConvertsDateTimeStringToPHPValue() {
    let type_ = DateTimeImmutableType;
    let platform = StubPlatform::new();
    platform.will_return("getDateTimeFormatString", "Y-m-d H:i:s");

    let date = type_
        .convert_to_php_value(&Value::from("2016-01-01 15:58:59"), &platform)
        .unwrap();

    assert!(types_support::is_date_time_immutable(&date));
    assert_eq!(
        "2016-01-01 15:58:59",
        types_support::format(&date, "Y-m-d H:i:s")
    );
    assert_eq!(platform.calls("getDateTimeFormatString"), 1);
}

#[test]
fn testConvertsDateTimeStringWithMicrosecondsToPHPValue() {
    let type_ = DateTimeImmutableType;
    let platform = StubPlatform::new();
    platform.will_return("getDateTimeFormatString", "Y-m-d H:i:s");

    let date = type_
        .convert_to_php_value(&Value::from("2016-01-01 15:58:59.123456"), &platform)
        .unwrap();

    assert!(!date.is_null());
    assert_eq!(
        "2016-01-01 15:58:59",
        types_support::format(&date, "Y-m-d H:i:s")
    );
}

#[test]
fn testThrowsExceptionDuringConversionToPHPValueWithInvalidDateTimeString() {
    let type_ = DateTimeImmutableType;
    let platform = StubPlatform::new();
    platform.will_return("getDateTimeFormatString", "Y-m-d H:i:s");

    assert!(is_conversion_exception(&type_.convert_to_php_value(
        &Value::from("invalid datetime string"),
        &platform
    )));
    assert!(platform.calls("getDateTimeFormatString") >= 1);
}
