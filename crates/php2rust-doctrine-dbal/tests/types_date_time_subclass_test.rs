//! The date-time type with an object of a user class that extends
//! `DateTime` (doctrine/orm's `DDC1209Test` keys entities by one): upstream's
//! `$value instanceof DateTime` holds for it, so `convertToDatabaseValue()`
//! calls its `format()` and `convertToPHPValue()` gives it back unchanged.
//!
//! Upstream: none

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers; a panic is a test failure"
)]

mod types_support;

use std::sync::Arc;

use php_value::datetime::{DateTime, DateTimeImmutable, TimeZone};
use php_value::{PhpArray, PhpObject, PhpString, Thrown, Value};
use php2rust_doctrine_dbal::types::{ConversionError, DateTimeImmutableType, DateTimeType, Type};
use types_support::StubPlatform;

/// `class DateTime2 extends DateTime implements Stringable`, whose
/// `__toString()` is `$this->format('Y')`.
#[derive(Debug)]
struct DateTime2(DateTime);

impl PhpObject for DateTime2 {
    fn class(&self) -> &'static str {
        "App\\DateTime2"
    }

    fn properties(&self) -> PhpArray {
        self.0.properties()
    }

    fn to_php_string(&self) -> Option<PhpString> {
        Some(PhpString::from(self.0.get().format("Y")))
    }

    fn instance_of(&self, class: &str) -> bool {
        class.eq_ignore_ascii_case(DateTime::CLASS)
            || class.eq_ignore_ascii_case("Stringable")
            || self.0.instance_of(class)
    }

    /// The inherited `format()`.
    fn call_method(&self, name: &str, arguments: &[Value]) -> Option<Result<Value, Thrown>> {
        let format = arguments.first().and_then(Value::as_string)?;
        name.eq_ignore_ascii_case("format")
            .then(|| Ok(Value::from(self.0.get().format(&format.to_string_lossy()))))
    }
}

fn date_time2() -> Value {
    let date = DateTimeImmutable::from_timestamp(1_700_000_000, 0, TimeZone::Utc);
    Value::Object(Arc::new(DateTime2(DateTime::new(date))))
}

fn platform() -> StubPlatform {
    let platform = StubPlatform::new();
    platform.will_return("getDateTimeFormatString", "Y-m-d H:i:s");
    platform
}

#[test]
fn subclass_converts_to_database_value() {
    let value = DateTimeType
        .convert_to_database_value(&date_time2(), &platform())
        .unwrap();
    assert_eq!(value, Value::from("2023-11-14 22:13:20"));
}

#[test]
fn subclass_passes_through_to_php_value() {
    let date = date_time2();
    let value = DateTimeType
        .convert_to_php_value(&date, &platform())
        .unwrap();
    assert!(value.identical(&date));
}

#[test]
fn mutable_subclass_is_not_immutable() {
    let result = DateTimeImmutableType.convert_to_database_value(&date_time2(), &platform());
    assert!(
        matches!(result, Err(ConversionError::Conversion(_))),
        "{result:?}"
    );
}
