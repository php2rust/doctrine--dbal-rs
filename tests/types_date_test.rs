//! Port of tests/Types/DateTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! The first four tests are inherited from BaseDateTypeTestCase.php, as
//! PHPUnit runs them for this class.
//!
//! Upstream: doctrine/dbal tests/Types/DateTest.php tests/Types/BaseDateTypeTestCase.php

use common::provider;
use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::Value;
use php2rs_doctrine_dbal::types::{ConversionError, DateType, Type};
use schema_support::expect_deprecation;
use types_support::{StubPlatform, provider_value};

use crate::{common, schema_support, types_support};

fn set_up() -> (StubPlatform, DateType) {
    let platform = StubPlatform::new();
    platform.will_return("getDateFormatString", "Y-m-d");
    (platform, DateType)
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
    let rows = provider("Types/DateTest", "testInvalidTypeConversionToDatabaseValue");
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
fn testDateConvertsToPHPValue() {
    let (platform, type_) = set_up();
    // Birthday of jwage and also birthday of Doctrine. Send him a present ;)
    assert!(types_support::is_date_time(
        &type_
            .convert_to_php_value(&Value::from("1985-09-01"), &platform)
            .unwrap()
    ));
}

#[test]
fn testDateResetsNonDatePartsToZeroUnixTimeValues() {
    let (platform, type_) = set_up();
    let date = type_
        .convert_to_php_value(&Value::from("1985-09-01"), &platform)
        .unwrap();

    assert_eq!("00:00:00", types_support::format(&date, "H:i:s"));
}

#[test]
fn testDateRestsSummerTimeAffection() {
    // BaseDateTypeTestCase::setUp() saves the default time zone and
    // tearDown() puts it back; the default is per thread here.
    let current_timezone = php_value::datetime::date_default_timezone_get();
    let (platform, type_) = set_up();
    php_value::datetime::date_default_timezone_set("Europe/Berlin");

    let date = type_
        .convert_to_php_value(&Value::from("2009-08-01"), &platform)
        .unwrap();
    assert_eq!("00:00:00", types_support::format(&date, "H:i:s"));
    assert_eq!("2009-08-01", types_support::format(&date, "Y-m-d"));

    let date = type_
        .convert_to_php_value(&Value::from("2009-11-01"), &platform)
        .unwrap();
    assert_eq!("00:00:00", types_support::format(&date, "H:i:s"));
    assert_eq!("2009-11-01", types_support::format(&date, "Y-m-d"));

    php_value::datetime::date_default_timezone_set(&current_timezone.name());
}

#[test]
fn testInvalidDateFormatConversion() {
    let (platform, type_) = set_up();
    assert!(is_conversion_exception(
        &type_.convert_to_php_value(&Value::from("abcdefg"), &platform)
    ));
}

#[test]
fn testIsDeprecated() {
    let (platform, type_) = set_up();
    expect_deprecation("https://github.com/doctrine/dbal/pull/7575", || {
        type_
            .convert_to_php_value(&Value::from("1985-09-01"), &platform)
            .unwrap();
    });
}
