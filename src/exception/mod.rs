//! Port of Doctrine\DBAL\Exception.php and the column declaration exceptions.
//!
//! Exception.php is the interface every DBAL exception implements; the
//! platform's column declarations throw Exception\InvalidArgumentException.php,
//! Exception\InvalidColumnDeclaration.php, Exception\InvalidColumnType.php
//! and Exception\InvalidColumnType\*.php.
//!
//! The Query slice's typed exceptions (`QueryException`, `NotSupported`,
//! [`InvalidArgumentException`]) convert into it with `From`.
//!
//! One [`Exception`] value stands for a thrown object: its class (one of
//! the constants below, or a PHP engine error such as `TypeError` that a
//! `strict_types` call raises), its message and its previous exception.
//! The Connection slice adds `getCode()`, the driver's `SQLSTATE` and the
//! query of a `DriverException` (`driver_exception.rs`).
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Exception.php src/Exception/InvalidArgumentException.php
//! Upstream: doctrine/dbal src/Exception/InvalidColumnDeclaration.php src/Exception/InvalidColumnType.php
//! Upstream: doctrine/dbal src/Exception/InvalidColumnType/ColumnLengthRequired.php
//! Upstream: doctrine/dbal src/Exception/InvalidColumnType/ColumnPrecisionRequired.php
//! Upstream: doctrine/dbal src/Exception/InvalidColumnType/ColumnScaleRequired.php
//! Upstream: doctrine/dbal src/Exception/InvalidColumnType/ColumnValuesRequired.php

use std::fmt;

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::PhpString;

use crate::Query;
use crate::platforms::NotSupported;
use crate::query::{QueryException, QueryExceptionKind};
use crate::types::TypesException;

mod driver_exception;

/// A thrown DBAL exception (or PHP error).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exception {
    class: &'static str,
    message: PhpString,
    previous: Option<Box<Self>>,
    // Slice Connection: `getCode()`, a driver exception's SQLSTATE and a
    // `DriverException`'s query.
    code: i64,
    sql_state: Option<String>,
    query: Option<Box<Query>>,
}

impl Exception {
    pub const INVALID_ARGUMENT_EXCEPTION: &'static str =
        "Doctrine\\DBAL\\Exception\\InvalidArgumentException";
    pub const INVALID_COLUMN_DECLARATION: &'static str =
        "Doctrine\\DBAL\\Exception\\InvalidColumnDeclaration";
    pub const COLUMN_LENGTH_REQUIRED: &'static str =
        "Doctrine\\DBAL\\Exception\\InvalidColumnType\\ColumnLengthRequired";
    pub const COLUMN_PRECISION_REQUIRED: &'static str =
        "Doctrine\\DBAL\\Exception\\InvalidColumnType\\ColumnPrecisionRequired";
    pub const COLUMN_SCALE_REQUIRED: &'static str =
        "Doctrine\\DBAL\\Exception\\InvalidColumnType\\ColumnScaleRequired";
    pub const COLUMN_VALUES_REQUIRED: &'static str =
        "Doctrine\\DBAL\\Exception\\InvalidColumnType\\ColumnValuesRequired";
    /// PHP's `\TypeError`, for an argument of the wrong type under
    /// `strict_types` (its message leaves out PHP's "called in" suffix).
    pub const TYPE_ERROR: &'static str = "TypeError";
    /// Not PHP: input this port does not read. PHP gives an answer for it
    /// that is not reproduced.
    pub const UNSUPPORTED: &'static str = "(unsupported by this port)";

    pub fn new(class: &'static str, message: impl Into<PhpString>) -> Self {
        Self {
            class,
            message: message.into(),
            previous: None,
            code: 0,
            sql_state: None,
            query: None,
        }
    }

    #[must_use]
    pub fn with_previous(mut self, previous: Self) -> Self {
        self.previous = Some(Box::new(previous));
        self
    }

    /// `$e::class`.
    pub fn class(&self) -> &'static str {
        self.class
    }

    /// `getMessage()`.
    pub fn message(&self) -> &PhpString {
        &self.message
    }

    /// `getPrevious()`.
    pub fn previous(&self) -> Option<&Self> {
        self.previous.as_deref()
    }

    /// `$e instanceof $class`: the class itself or one of its
    /// [`ancestors()`].
    pub fn is_instance_of(&self, class: &str) -> bool {
        class_is_a(self.class, class)
    }

    /// `ColumnLengthRequired::new($platform, $type)`; `platform` is
    /// `get_debug_type($platform)`.
    pub fn column_length_required(platform: &str, type_: &str) -> Self {
        Self::new(
            Self::COLUMN_LENGTH_REQUIRED,
            format!("{platform} requires the length of a {type_} column to be specified"),
        )
    }

    /// `ColumnPrecisionRequired::new()`.
    pub fn column_precision_required() -> Self {
        Self::new(
            Self::COLUMN_PRECISION_REQUIRED,
            "Column precision is not specified",
        )
    }

    /// `ColumnScaleRequired::new()`.
    pub fn column_scale_required() -> Self {
        Self::new(Self::COLUMN_SCALE_REQUIRED, "Column scale is not specified")
    }

    /// `ColumnValuesRequired::new($platform, $type)`.
    pub fn column_values_required(platform: &str, type_: &str) -> Self {
        Self::new(
            Self::COLUMN_VALUES_REQUIRED,
            format!("{platform} requires the values of a {type_} column to be specified"),
        )
    }

    /// `InvalidColumnDeclaration::fromInvalidColumnType($columnName, $e)`.
    pub fn invalid_column_declaration(column_name: &[u8], previous: Self) -> Self {
        let mut message = b"Column \"".to_vec();
        message.extend_from_slice(column_name);
        message.extend_from_slice(b"\" has invalid type");
        Self::new(Self::INVALID_COLUMN_DECLARATION, message).with_previous(previous)
    }

    /// `InvalidColumnDeclaration::fromMissingColumnType($columnName)`.
    pub fn missing_column_type(column_name: &[u8]) -> Self {
        let mut message = b"Column \"".to_vec();
        message.extend_from_slice(column_name);
        message.extend_from_slice(
            b"\" has no type. The column definition must contain a \"typeName\" key.",
        );
        Self::new(Self::INVALID_COLUMN_DECLARATION, message)
    }

    /// `new InvalidArgumentException($message)`.
    pub fn invalid_argument(message: impl Into<PhpString>) -> Self {
        Self::new(Self::INVALID_ARGUMENT_EXCEPTION, message)
    }
}

impl fmt::Display for Exception {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.class, self.message.to_string_lossy())
    }
}

impl std::error::Error for Exception {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.previous
            .as_deref()
            .map(|e| e as &(dyn std::error::Error + 'static))
    }
}

/// `Doctrine\DBAL\Exception\InvalidArgumentException`: invalid arguments
/// passed to a DBAL API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidArgumentException {
    message: String,
}

impl InvalidArgumentException {
    pub const CLASS: &'static str = "Doctrine\\DBAL\\Exception\\InvalidArgumentException";

    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for InvalidArgumentException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for InvalidArgumentException {}

impl From<InvalidArgumentException> for Exception {
    fn from(value: InvalidArgumentException) -> Self {
        Self::invalid_argument(value.message().to_owned())
    }
}

impl From<QueryException> for Exception {
    fn from(value: QueryException) -> Self {
        Self::new(value.kind().class(), value.message().to_owned())
    }
}

impl From<NotSupported> for Exception {
    fn from(value: NotSupported) -> Self {
        Self::new(NotSupported::CLASS, value.message().to_owned())
    }
}

/// The classes and interfaces that a DBAL exception class extends or implements.
///
/// Directly or through its parents, nearest first (what
/// `class_parents()` and `class_implements()` give together, without the
/// order PHP lists them in). Empty for a class this crate does not throw.
///
/// For a caller that keeps its own class table, as PHP's `instanceof` on a
/// DBAL exception that crossed into another package needs.
pub fn ancestors(class: &str) -> Vec<&'static str> {
    let mut found: Vec<&'static str> = Vec::new();
    let mut index = 0;
    let mut current = class;
    loop {
        for parent in parents(current) {
            if parent != class && !found.contains(&parent) {
                found.push(parent);
            }
        }
        let Some(&next) = found.get(index) else {
            return found;
        };
        current = next;
        index += 1;
    }
}

/// The direct parents (class and interfaces) of `class`, from the tables of
/// each slice.
fn parents(class: &str) -> impl Iterator<Item = &'static str> {
    const DBAL: &str = r"Doctrine\DBAL\Exception";
    const INVALID_COLUMN_TYPE: &str = r"Doctrine\DBAL\Exception\InvalidColumnType";
    let own: &'static [&'static str] = match class {
        Exception::COLUMN_LENGTH_REQUIRED
        | Exception::COLUMN_PRECISION_REQUIRED
        | Exception::COLUMN_SCALE_REQUIRED
        | Exception::COLUMN_VALUES_REQUIRED => &[INVALID_COLUMN_TYPE],
        INVALID_COLUMN_TYPE | Exception::INVALID_COLUMN_DECLARATION => &["LogicException", DBAL],
        DBAL => &["Throwable"],
        _ if class == NotSupported::CLASS => &[DBAL],
        _ if [
            QueryExceptionKind::NonUniqueAlias,
            QueryExceptionKind::UnknownAlias,
        ]
        .iter()
        .any(|kind| kind.class() == class) =>
        {
            &[QUERY_EXCEPTION]
        }
        QUERY_EXCEPTION => &[DBAL],
        _ => &[],
    };
    own.iter()
        // Slice SQLite platform: the Schema and Platforms exceptions.
        .chain(crate::schema::exception::ancestors(class))
        // Slice Connection.
        .chain(driver_exception::parents(class))
        .chain(crate::cache::cache_exception::parents(class))
        .copied()
}

/// `Query\QueryException::class`.
const QUERY_EXCEPTION: &str = r"Doctrine\DBAL\Query\QueryException";

/// `is_a($sub, $class, true)`.
fn class_is_a(sub: &str, class: &str) -> bool {
    sub == class || ancestors(sub).contains(&class)
}

// Slice Connection: what `Connection` lets through from the layers below.

/// The class of a PHP error that a lower layer reports by name.
fn thrown_class(class: &str) -> &'static str {
    match class {
        "TypeError" => Exception::TYPE_ERROR,
        "Error" => Exception::ERROR,
        "ValueError" => Exception::VALUE_ERROR,
        "ArgumentCountError" => "ArgumentCountError",
        "AssertionError" => "AssertionError",
        "JsonException" => "JsonException",
        "InvalidArgumentException" => Exception::PHP_INVALID_ARGUMENT_EXCEPTION,
        "LogicException" => Exception::LOGIC_EXCEPTION,
        "Exception" => "Exception",
        _ => Exception::UNSUPPORTED,
    }
}

impl From<php_value::Thrown> for Exception {
    fn from(value: php_value::Thrown) -> Self {
        Self::new(thrown_class(&value.class), value.message).with_code(value.code)
    }
}

impl From<crate::ArrayParametersException> for Exception {
    fn from(value: crate::ArrayParametersException) -> Self {
        Self::new(value.class(), value.message())
    }
}

impl From<TypesException> for Exception {
    fn from(value: TypesException) -> Self {
        match value {
            TypesException::Thrown(thrown) => {
                let previous = thrown.previous.clone();
                let exception = Self::from(thrown);
                match previous {
                    Some(previous) => exception.with_previous((*previous).clone().into()),
                    None => exception,
                }
            }
            TypesException::InvalidArgument(message) => {
                Self::new(Self::PHP_INVALID_ARGUMENT_EXCEPTION, message)
            }
            other => Self::new(other.static_class(), other.message()),
        }
    }
}

impl From<crate::types::ConversionError> for Exception {
    fn from(value: crate::types::ConversionError) -> Self {
        match value {
            crate::types::ConversionError::Conversion(e) => {
                Self::new(e.kind().class(), e.message().clone())
            }
            crate::types::ConversionError::Thrown(t) => t.into(),
            crate::types::ConversionError::Unsupported(text) => Self::new(Self::UNSUPPORTED, text),
        }
    }
}
