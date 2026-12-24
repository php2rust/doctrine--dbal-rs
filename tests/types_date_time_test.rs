//! Port of tests/Types/DateTimeTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! The first four tests are inherited from BaseDateTypeTestCase.php, as
//! PHPUnit runs them for this class.
//!
//! Upstream: doctrine/dbal tests/Types/DateTimeTest.php tests/Types/BaseDateTypeTestCase.php

use common::provider;
use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::Value;
use php2rs_doctrine_dbal::types::{ConversionError, DateTimeType, Type};
use schema_support::expect_deprecation;
use types_support::{StubPlatform, provider_value};

use crate::{common, schema_support, types_support};

fn set_up() -> (StubPlatform, DateTimeType) {
    let platform = StubPlatform::new();
    platform.will_return("getDateTimeFormatString", "Y-m-d H:i:s");
    (platform, DateTimeType)
}

fn is_conversion_exception(result: &Result<Value, ConversionError>) -> bool {
    matches!(result, Err(ConversionError::Conversion(_)))
}

#[test]
fn testDateConvertsToDatabaseValue() {
    let (platform, type_) = set_up();
    assert!(matches!(
        type_
            .convert_to_database_value(&types_support::new_date_time(), &platform)
            .unwrap(),
        Value::String(_)
    ));
}

#[test]
fn testInvalidTypeConversionToDatabaseValue() {
    let rows = provider(
        "Types/DateTimeTest",
        "testInvalidTypeConversionToDatabaseValue",
    );
    assert_eq!(rows.len(), 12);
    for (name, args) in rows {
        let (platform, type_) = set_up();
        let value = provider_value(&args[0]);
        let result = type_.convert_to_database_value(&value, &platform);
        assert!(is_conversion_exception(&result), "{name}: {result:?}");
    }
}

#[test]
fn testNullConversion() {
    let (platform, type_) = set_up();
    assert!(
        type_
            .convert_to_php_value(&Value::Null, &platform)
            .unwrap()
            .is_null()
    );
}

#[test]
fn testConvertDateTimeToPHPValue() {
    let (platform, type_) = set_up();
    let date = types_support::new_date_time();

    assert_eq!(date, type_.convert_to_php_value(&date, &platform).unwrap());
}

#[test]
fn testDateTimeConvertsToDatabaseValue() {
    let (platform, type_) = set_up();
    let date = types_support::date("1985-09-01 10:10:10");

    let expected = date.format(
        &php2rs_doctrine_dbal::platforms::AbstractPlatform::get_date_time_format_string(&platform),
    );
    let actual = type_
        .convert_to_database_value(&php_value::datetime::DateTime::object(date), &platform)
        .unwrap();

    assert_eq!(Value::from(expected), actual);
}

#[test]
fn testDateTimeConvertsToPHPValue() {
    let (platform, type_) = set_up();
    // Birthday of jwage and also birthday of Doctrine. Send him a present ;)
    let date = type_
        .convert_to_php_value(&Value::from("1985-09-01 00:00:00"), &platform)
        .unwrap();
    assert!(types_support::is_date_time(&date));
    assert_eq!(
        "1985-09-01 00:00:00",
        types_support::format(&date, "Y-m-d H:i:s")
    );
}

#[test]
fn testInvalidDateTimeFormatConversion() {
    let (platform, type_) = set_up();
    assert!(is_conversion_exception(
        &type_.convert_to_php_value(&Value::from("abcdefg"), &platform)
    ));
}

#[test]
fn testConvertsNonMatchingFormatToPhpValueWithParser() {
    let (platform, type_) = set_up();
    let date = Value::from("1985/09/01 10:10:10.12345");

    let actual = type_.convert_to_php_value(&date, &platform).unwrap();

    assert_eq!(
        "1985-09-01 10:10:10",
        types_support::format(&actual, "Y-m-d H:i:s")
    );
}

#[test]
fn testIsDeprecated() {
    let (platform, type_) = set_up();
    expect_deprecation("https://github.com/doctrine/dbal/pull/7575", || {
        type_
            .convert_to_php_value(&Value::from("1985-09-01 00:00:00"), &platform)
            .unwrap();
    });
}
