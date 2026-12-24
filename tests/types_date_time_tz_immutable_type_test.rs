//! Port of tests/Types/DateTimeTzImmutableTypeTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/DateTimeTzImmutableTypeTest.php

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::Value;
use php2rs_compatibility_tools::value::datetime::TimeZone;
use php2rs_doctrine_dbal::ParameterType;
use php2rs_doctrine_dbal::types::{ConversionError, DateTimeTzImmutableType, Type};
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
    let type_ = DateTimeTzImmutableType;
    assert_eq!(
        "Doctrine\\DBAL\\Types\\DateTimeTzImmutableType",
        type_.class()
    );
}

#[test]
fn testReturnsBindingType() {
    let type_ = DateTimeTzImmutableType;
    assert_eq!(ParameterType::String, type_.get_binding_type());
}

#[test]
fn testConvertsDateTimeImmutableInstanceToDatabaseValue() {
    let type_ = DateTimeTzImmutableType;
    let date = date_in("2016-01-01 15:58:59", TimeZone::Utc).object();

    let platform = StubPlatform::new();
    platform.will_return("getDateTimeTzFormatString", "Y-m-d H:i:s T");

    assert_eq!(
        Value::from("2016-01-01 15:58:59 UTC"),
        type_.convert_to_database_value(&date, &platform).unwrap()
    );
    assert_eq!(platform.calls("getDateTimeTzFormatString"), 1);
}

#[test]
fn testConvertsNullToDatabaseValue() {
    let type_ = DateTimeTzImmutableType;
    assert!(
        type_
            .convert_to_database_value(&Value::Null, &StubPlatform::new())
            .unwrap()
            .is_null()
    );
}

#[test]
fn testDoesNotSupportMutableDateTimeToDatabaseValueConversion() {
    let type_ = DateTimeTzImmutableType;
    assert!(is_conversion_exception(&type_.convert_to_database_value(
        &types_support::new_date_time(),
        &StubPlatform::new()
    )));
}

#[test]
fn testConvertsDateTimeImmutableInstanceToPHPValue() {
    let type_ = DateTimeTzImmutableType;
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
    let type_ = DateTimeTzImmutableType;
    assert!(
        type_
            .convert_to_php_value(&Value::Null, &StubPlatform::new())
            .unwrap()
            .is_null()
    );
}

#[test]
fn testConvertsDateTimeWithTimezoneStringToPHPValue() {
    let type_ = DateTimeTzImmutableType;
    let platform = StubPlatform::new();
    platform.will_return("getDateTimeTzFormatString", "Y-m-d H:i:s T");

    let date = type_
        .convert_to_php_value(&Value::from("2016-01-01 15:58:59 UTC"), &platform)
        .unwrap();

    assert!(types_support::is_date_time_immutable(&date));
    assert_eq!(
        "2016-01-01 15:58:59 UTC",
        types_support::format(&date, "Y-m-d H:i:s T")
    );
    assert_eq!(platform.calls("getDateTimeTzFormatString"), 1);
}

#[test]
fn testThrowsExceptionDuringConversionToPHPValueWithInvalidDateTimeWithTimezoneString() {
    let type_ = DateTimeTzImmutableType;
    let platform = StubPlatform::new();
    platform.will_return("getDateTimeTzFormatString", "Y-m-d H:i:s T");

    assert!(is_conversion_exception(&type_.convert_to_php_value(
        &Value::from("invalid datetime with timezone string"),
        &platform
    )));
    assert!(platform.calls("getDateTimeTzFormatString") >= 1);
}
