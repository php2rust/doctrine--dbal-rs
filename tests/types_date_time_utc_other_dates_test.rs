//! The UTC date-time types with the date objects of
//! `php2rs_compatibility_tools::date`, which the Symfony ports make, and
//! with an object of a user class that extends `DateTime`: for PHP all of
//! them are `DateTime` (or `DateTimeImmutable`) objects.
//!
//! Upstream: none

use php2rs_compatibility_tools::date::object::DateTime;
use php2rs_compatibility_tools::date::{DateTimeImmutable, DateTimeZone};
use php2rs_compatibility_tools::value::{PhpArray, PhpObject, Value};
use php2rs_doctrine_dbal::types::{
    ConversionError, DateTimeUtcImmutableType, DateTimeUtcType, Type,
};
use types_support::StubPlatform;

use crate::types_support;

/// `class AppDateTime extends DateTime {}`.
#[derive(Debug)]
struct AppDateTime(DateTime);

impl PhpObject for AppDateTime {
    fn class(&self) -> &'static str {
        "App\\AppDateTime"
    }

    fn properties(&self) -> PhpArray {
        self.0.properties()
    }

    fn instance_of(&self, class: &str) -> bool {
        self.0.instance_of(class)
    }

    fn internal_parent(&self) -> Option<&dyn PhpObject> {
        Some(&self.0)
    }
}

/// `new DateTimeImmutable('2016-01-01 15:58:59', new
/// DateTimeZone('America/New_York'))`.
fn new_york() -> DateTimeImmutable {
    let zone = DateTimeZone::new("America/New_York").unwrap();
    DateTimeImmutable::new("2016-01-01 15:58:59", Some(&zone)).unwrap()
}

fn to_database(type_: &dyn Type, date: &Value) -> Result<Value, ConversionError> {
    let platform = StubPlatform::new();
    platform.will_return("getDateTimeFormatString", "Y-m-d H:i:s");
    type_.convert_to_database_value(date, &platform)
}

#[test]
fn date_time_is_written_in_utc() {
    let date = DateTime::object(new_york());
    let written = to_database(&DateTimeUtcType, &date).unwrap();
    assert_eq!(Value::from("2016-01-01 20:58:59"), written);
}

#[test]
fn date_time_immutable_is_written_in_utc() {
    let date = Value::new_object(new_york());
    let written = to_database(&DateTimeUtcImmutableType, &date).unwrap();
    assert_eq!(Value::from("2016-01-01 20:58:59"), written);
}

#[test]
fn subclass_is_written_in_utc() {
    let date = Value::new_object(AppDateTime(DateTime::new(new_york())));
    let written = to_database(&DateTimeUtcType, &date).unwrap();
    assert_eq!(Value::from("2016-01-01 20:58:59"), written);
}

#[test]
fn date_time_is_not_immutable() {
    let result = to_database(&DateTimeUtcImmutableType, &DateTime::object(new_york()));
    assert!(
        matches!(result, Err(ConversionError::Conversion(_))),
        "{result:?}"
    );
}
