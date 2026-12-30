//! Port of Doctrine\DBAL\Types\DateType.php, DateImmutableType.php,
//! TimeType.php and TimeImmutableType.php, and the date helpers the
//! date-time types share.
//!
//! Dates are `php2rs_compatibility_tools::value::datetime`'s `DateTime` (mutable) and
//! `DateTimeImmutable` objects; texts are read by
//! `php2rs_compatibility_tools::value::date_create`, which refuses a text that is not UTF-8
//! or is out of range ([`ConversionError::Unsupported`]).
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Types/DateType.php src/Types/DateImmutableType.php
//! Upstream: doctrine/dbal src/Types/TimeType.php src/Types/TimeImmutableType.php

use std::borrow::Cow;

use php2rs_compatibility_tools::date::object::date_of;
use php2rs_compatibility_tools::value::date_create::create_from_format;
use php2rs_compatibility_tools::value::datetime::{DateTime, DateTimeImmutable, TimeZone};
use php2rs_compatibility_tools::value::{Object, PhpArray, PhpString, Thrown, Value};

use super::{
    ConversionError, ConversionException, PhpMappingType, Type, trigger_mutable_deprecation,
};
use crate::exception::Exception;
use crate::platforms::AbstractPlatform;

/// `$value instanceof DateTimeImmutable`.
pub(super) fn immutable(value: &Value) -> Option<DateTimeImmutable> {
    value
        .as_object()
        .and_then(|o| o.downcast_ref::<DateTimeImmutable>())
        .cloned()
}

/// `$value instanceof DateTime`.
pub(super) fn mutable(value: &Value) -> Option<&DateTime> {
    value.as_object().and_then(|o| o.downcast_ref::<DateTime>())
}

/// The instant of a date of the class that a type takes, `None` for any
/// other value. A date is an object of
/// `php2rs_compatibility_tools::value::datetime`, one of
/// `php2rs_compatibility_tools::date` (which has the same PHP classes), or
/// an object of a user class that extends one of them.
pub(super) fn instant(value: &Value, immutable_class: bool) -> Option<DateTimeImmutable> {
    let date = if immutable_class {
        immutable(value)
    } else {
        mutable(value).map(DateTime::get)
    };
    date.or_else(|| {
        subclass(value, immutable_class)?;
        date_of(value).as_ref().map(DateTimeImmutable::from)
    })
}

/// The `$datetime` string argument of a PHP date method: anything else is
/// a `TypeError` (`strict_types`).
pub(super) fn datetime_argument<'a>(
    value: &'a Value,
    method: &str,
    position: u8,
) -> Result<&'a [u8], ConversionError> {
    match value {
        Value::String(s) => Ok(s.as_bytes()),
        other => Err(Thrown::new(
            "TypeError",
            format!(
                "{method}(): Argument #{position} ($datetime) must be of type string, {} given",
                other.value_name()
            ),
            0,
        )
        .into()),
    }
}

/// The class of a mutable or immutable date object.
pub(super) fn date_class(immutable: bool) -> &'static str {
    if immutable {
        DateTimeImmutable::CLASS
    } else {
        DateTime::CLASS
    }
}

/// A date object of the class asked for.
pub(super) fn date_object(date: DateTimeImmutable, immutable: bool) -> Value {
    if immutable {
        date.object()
    } else {
        DateTime::object(date)
    }
}

/// `$value->format($platform->get...FormatString())` for a date of the
/// class the type takes, else `InvalidType`.
pub(super) fn format_date(
    value: &Value,
    class: &str,
    immutable_class: bool,
    format: impl FnOnce() -> String,
) -> Result<Value, ConversionError> {
    if value.is_null() {
        return Ok(Value::Null);
    }
    let date = if immutable_class {
        immutable(value)
    } else {
        mutable(value).map(DateTime::get)
    };
    if let Some(date) = date {
        return Ok(Value::from(date.format(&format())));
    }
    if let Some(object) = subclass(value, immutable_class) {
        return call_format(object, format());
    }
    Err(ConversionException::invalid_type(
        value,
        class,
        &["null", date_class(immutable_class)],
        None,
    )
    .into())
}

/// An object of `php2rs_compatibility_tools::date`, or of a user class that
/// extends `DateTime` (or `DateTimeImmutable`): `$value instanceof DateTime` holds for it, and
/// its own methods (`format()`) answer for it.
fn subclass(value: &Value, immutable_class: bool) -> Option<&Object> {
    value
        .as_object()
        .filter(|object| object.instance_of(date_class(immutable_class)))
}

/// `$object->format($format)` on an object of a user class.
fn call_format(object: &Object, format: String) -> Result<Value, ConversionError> {
    match object.call_method("format", &[Value::from(format)]) {
        Some(result) => Ok(result?),
        None => Err(Thrown::new(
            "Error",
            format!("Call to undefined method {}::format()", object.class()),
            0,
        )
        .into()),
    }
}

/// The value itself when it is null or a date of the type's class.
pub(super) fn passes_through(value: &Value, immutable_class: bool) -> bool {
    value.is_null()
        || if immutable_class {
            immutable(value).is_some()
        } else {
            mutable(value).is_some()
        }
        || subclass(value, immutable_class).is_some()
}

/// `DateTime(Immutable)::createFromFormat($format, $value[, $zone])` or
/// `InvalidFormat` naming `expected` (the platform's format, asked again
/// as PHP asks it).
pub(super) fn from_format_or_invalid(
    value: &Value,
    class: &str,
    immutable_class: bool,
    format: &str,
    expected: impl FnOnce() -> String,
) -> Result<Value, ConversionError> {
    let method = format!("{}::createFromFormat", date_class(immutable_class));
    let text = datetime_argument(value, &method, 2)?;
    let format = escape_digits(format);
    match create_from_format(&format, &without_space_before_offset(text), None)? {
        Some(date) => Ok(date_object(date, immutable_class)),
        None => {
            Err(ConversionException::invalid_format(text, class, Some(&expected()), None).into())
        }
    }
}

macro_rules! date_type {
    (
        $(#[$doc:meta])* $name:ident, $class:literal, $immutable:literal,
        $declaration:ident, $format:ident, $mapping:ident
    ) => {
        $(#[$doc])*
        #[derive(Debug, Default)]
        pub struct $name;

        impl Type for $name {
            fn class(&self) -> &'static str {
                $class
            }

            fn get_sql_declaration(
                &self,
                column: &PhpArray,
                platform: &dyn AbstractPlatform,
            ) -> Result<PhpString, Exception> {
                if !$immutable {
                    trigger_mutable_deprecation($class);
                }
                platform.$declaration(column)
            }

            fn convert_to_database_value(
                &self,
                value: &Value,
                platform: &dyn AbstractPlatform,
            ) -> Result<Value, ConversionError> {
                if !$immutable {
                    trigger_mutable_deprecation($class);
                }
                format_date(value, $class, $immutable, || platform.$format())
            }

            /// Read with `'!' . $format`: fields the format does not set
            /// are reset to the Unix epoch's.
            fn convert_to_php_value(
                &self,
                value: &Value,
                platform: &dyn AbstractPlatform,
            ) -> Result<Value, ConversionError> {
                if !$immutable {
                    trigger_mutable_deprecation($class);
                }
                if passes_through(value, $immutable) {
                    return Ok(value.clone());
                }
                let format = format!("!{}", platform.$format());
                from_format_or_invalid(value, $class, $immutable, &format, || platform.$format())
            }

            fn php_mapping_type(&self) -> Option<PhpMappingType> {
                Some(PhpMappingType::$mapping)
            }
        }
    };
}

date_type!(
    /// Mutable variant of [`DateImmutableType`] (deprecated upstream).
    DateType,
    "Doctrine\\DBAL\\Types\\DateType",
    false,
    get_date_type_declaration_sql,
    get_date_format_string,
    Date
);

date_type!(
    /// Type that maps an SQL DATE to a PHP `DateTimeImmutable` object.
    DateImmutableType,
    "Doctrine\\DBAL\\Types\\DateImmutableType",
    true,
    get_date_type_declaration_sql,
    get_date_format_string,
    Date
);

date_type!(
    /// Mutable variant of [`TimeImmutableType`] (deprecated upstream).
    TimeType,
    "Doctrine\\DBAL\\Types\\TimeType",
    false,
    get_time_type_declaration_sql,
    get_time_format_string,
    Time
);

date_type!(
    /// Type that maps an SQL TIME to a PHP `DateTimeImmutable` object.
    TimeImmutableType,
    "Doctrine\\DBAL\\Types\\TimeImmutableType",
    true,
    get_time_type_declaration_sql,
    get_time_format_string,
    Time
);

/// `new DateTimeZone('UTC')`.
pub(super) const UTC: TimeZone = TimeZone::Utc;

/// The text without the spaces and tabs before its UTC offset, which PHP's
/// `createFromFormat()` skips: Oracle's `TIMESTAMP WITH TIME ZONE` is
/// `2010-04-05 10:10:10 +00:00` in a session of `InitializeSession`.
pub(super) fn without_space_before_offset(text: &[u8]) -> Cow<'_, [u8]> {
    let Some(sign) = text.iter().rposition(|byte| matches!(byte, b'+' | b'-')) else {
        return Cow::Borrowed(text);
    };
    let (date, offset) = text.split_at(sign);
    let end = date
        .iter()
        .rposition(|byte| !matches!(byte, b' ' | b'\t'))
        .map_or(0, |last| last + 1);
    if end == 0 || end == sign {
        return Cow::Borrowed(text);
    }
    Cow::Owned([&date[..end], offset].concat())
}

/// The format with a backslash before its digits, which are fixed text:
/// Oracle's date format is `Y-m-d 00:00:00`.
fn escape_digits(format: &str) -> Vec<u8> {
    let mut escaped = Vec::with_capacity(format.len());
    for byte in format.bytes() {
        if byte.is_ascii_digit() {
            escaped.push(b'\\');
        }
        escaped.push(byte);
    }
    escaped
}
