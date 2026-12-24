//! Port of Doctrine\DBAL\Types\Type.php: the base of the so-called Doctrine
//! mapping types, and the static registry functions (`Type::getType()`,
//! `Type::addType()`, ...), here free functions of this module.
//!
//! A type is an `Arc<dyn Type>`: PHP's type objects are flyweights, and
//! the registry tells them apart by identity (`Arc::ptr_eq`), as PHP does
//! with `spl_object_id()`. Values cross a type as `php_value::Value`, the
//! PHP side of a conversion being any PHP value (`mixed`).
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Types/Type.php

use std::fmt;
use std::sync::{Arc, OnceLock};

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{PhpArray, PhpString, Thrown, Value};

use crate::exception::Exception;
use crate::platforms::AbstractPlatform;
use crate::{ParameterType, deprecations};

mod binary_type;
mod boolean_type;
mod conversion_exception;
mod date_interval_type;
mod date_time_type;
mod date_type;
mod enum_type;
mod exception;
mod float_type;
mod integer_type;
mod json_type;
mod names;
mod php_mapping_type;
mod simple_array_type;
mod string_type;
mod type_provider;
mod type_registry;

pub use binary_type::{BinaryType, BlobType};
pub use boolean_type::BooleanType;
pub use conversion_exception::{ConversionException, ConversionExceptionKind, Previous};
pub use date_interval_type::DateIntervalType;
pub use date_time_type::{
    DateTimeImmutableType, DateTimeType, DateTimeTzImmutableType, DateTimeTzType,
    DateTimeUtcImmutableType, DateTimeUtcType, VarDateTimeImmutableType, VarDateTimeType,
};
pub use date_type::{DateImmutableType, DateType, TimeImmutableType, TimeType};
pub use enum_type::EnumType;
pub use exception::TypesException;
pub use float_type::{DecimalType, FloatType, NumberType, SmallFloatType};
pub use integer_type::{BigIntType, IntegerType, SmallIntType};
pub use json_type::{JsonObjectType, JsonType, JsonbObjectType, JsonbType};
pub use names::Types;
pub use php_mapping_type::PhpMappingType;
pub use simple_array_type::SimpleArrayType;
pub use string_type::{AsciiStringType, GuidType, StringType, TextType};
pub(crate) use type_provider::TypeProviderProperty;
pub use type_provider::{TypeIterator, TypeProvider};
pub use type_registry::{TypeRegistry, TypeServices};

/// What a conversion throws.
#[derive(Debug, Clone)]
pub enum ConversionError {
    /// A `Types\ConversionException`.
    Conversion(ConversionException),
    /// A PHP error raised on the way: a `TypeError` for an argument of the
    /// wrong type (`strict_types`), an `Error` for an object without
    /// `__toString()` in a string, an `AssertionError` (assertions on, as
    /// under PHPUnit), or what a `jsonSerialize()` threw.
    Thrown(Thrown),
    /// Not PHP: a value this port does not read (a date or interval text
    /// outside what `php_value` parses, a stream). PHP gives an answer for
    /// it that is not reproduced.
    Unsupported(String),
}

impl ConversionError {
    /// The class of what PHP throws (`None` for [`Self::Unsupported`]).
    pub fn class(&self) -> Option<&str> {
        match self {
            Self::Conversion(e) => Some(e.kind().class()),
            Self::Thrown(t) => Some(&t.class),
            Self::Unsupported(_) => None,
        }
    }

    /// The conversion exception, when that is what was thrown.
    pub fn as_conversion(&self) -> Option<&ConversionException> {
        match self {
            Self::Conversion(e) => Some(e),
            _ => None,
        }
    }
}

impl From<ConversionException> for ConversionError {
    fn from(e: ConversionException) -> Self {
        Self::Conversion(e)
    }
}

impl From<Thrown> for ConversionError {
    fn from(e: Thrown) -> Self {
        Self::Thrown(e)
    }
}

/// `is_resource($value) ? stream_get_contents($value) : $value`: an open
/// stream's contents from the current position (`false` where PHP gives
/// false), any other value unchanged.
pub(crate) fn read_stream(value: &Value) -> Result<Value, ConversionError> {
    match value {
        Value::Resource(stream) if stream.is_open() => {
            Ok(php_value::stream::stream_get_contents(stream, None, -1)?
                .map_or(Value::Bool(false), Value::String))
        }
        other => Ok(other.clone()),
    }
}

impl From<php_value::dateparse::Unsupported> for ConversionError {
    fn from(e: php_value::dateparse::Unsupported) -> Self {
        Self::Unsupported(e.to_string())
    }
}

impl fmt::Display for ConversionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Conversion(e) => write!(f, "{e}"),
            Self::Thrown(t) => write!(f, "{t}"),
            Self::Unsupported(text) => write!(f, "not supported by this port: {text}"),
        }
    }
}

impl std::error::Error for ConversionError {}

/// A Doctrine mapping type (`Doctrine\DBAL\Types\Type`).
pub trait Type: Send + Sync + fmt::Debug {
    /// `$type::class`, the class name messages and `getTypesMap()` show.
    fn class(&self) -> &str;

    /// Converts a value from its PHP representation to its database
    /// representation of this type.
    fn convert_to_database_value(
        &self,
        value: &Value,
        _platform: &dyn AbstractPlatform,
    ) -> Result<Value, ConversionError> {
        Ok(value.clone())
    }

    /// Converts a value from its database representation to its PHP
    /// representation of this type.
    fn convert_to_php_value(
        &self,
        value: &Value,
        _platform: &dyn AbstractPlatform,
    ) -> Result<Value, ConversionError> {
        Ok(value.clone())
    }

    /// Gets the SQL declaration snippet for a column of this type.
    fn get_sql_declaration(
        &self,
        column: &PhpArray,
        platform: &dyn AbstractPlatform,
    ) -> Result<PhpString, Exception>;

    /// Gets the (preferred) binding type for values of this type that can
    /// be used when binding parameters to prepared statements.
    fn get_binding_type(&self) -> ParameterType {
        ParameterType::String
    }

    /// Modifies the SQL expression (identifier, parameter) to convert to a
    /// database value.
    fn convert_to_database_value_sql(
        &self,
        sql_expr: &[u8],
        _platform: &dyn AbstractPlatform,
    ) -> PhpString {
        PhpString::from(sql_expr)
    }

    /// Modifies the SQL expression (identifier, parameter) to convert to a
    /// PHP value.
    fn convert_to_php_value_sql(
        &self,
        sql_expr: &[u8],
        _platform: &dyn AbstractPlatform,
    ) -> PhpString {
        PhpString::from(sql_expr)
    }

    /// Gets an array of database types that map to this Doctrine type.
    fn get_mapped_database_types(&self, _platform: &dyn AbstractPlatform) -> Vec<PhpString> {
        Vec::new()
    }

    /// The `Php*MappingType` marker interface the class implements.
    fn php_mapping_type(&self) -> Option<PhpMappingType> {
        None
    }
}

/// How `new $class()` goes for a class string, which PHP reads from its
/// reflection.
#[derive(Debug, Clone, Copy)]
pub enum TypeConstructor {
    /// A constructor without required parameters.
    New(fn() -> Result<Arc<dyn Type>, Thrown>),
    /// A constructor with required parameters.
    RequiredParameters,
    /// An abstract class, or one whose constructor is not public.
    NotInstantiable,
    /// A class that does not extend `Type`.
    NotAType,
}

/// A class name given to a [`TypeRegistry`] (`class-string<Type>`).
#[derive(Debug, Clone, Copy)]
pub struct TypeClass {
    pub name: &'static str,
    pub constructor: TypeConstructor,
}

/// `class-string<Type>|Type`.
#[derive(Debug, Clone)]
pub enum TypeArgument {
    Class(TypeClass),
    Instance(Arc<dyn Type>),
}

impl From<Arc<dyn Type>> for TypeArgument {
    fn from(type_: Arc<dyn Type>) -> Self {
        Self::Instance(type_)
    }
}

impl From<TypeClass> for TypeArgument {
    fn from(class: TypeClass) -> Self {
        Self::Class(class)
    }
}

/// `new $class()` of a built-in type.
type BuiltinType = fn() -> Arc<dyn Type>;

/// Type names and their corresponding classes.
const BUILTIN_TYPES_MAP: [(&str, BuiltinType); 31] = [
    (Types::ASCII_STRING, || Arc::new(AsciiStringType)),
    (Types::BIGINT, || Arc::new(BigIntType)),
    (Types::BINARY, || Arc::new(BinaryType)),
    (Types::BLOB, || Arc::new(BlobType)),
    (Types::BOOLEAN, || Arc::new(BooleanType)),
    (Types::DATE_MUTABLE, || Arc::new(DateType)),
    (Types::DATE_IMMUTABLE, || Arc::new(DateImmutableType)),
    (Types::DATEINTERVAL, || Arc::new(DateIntervalType)),
    (Types::DATETIME_MUTABLE, || Arc::new(DateTimeType)),
    (Types::DATETIME_IMMUTABLE, || {
        Arc::new(DateTimeImmutableType)
    }),
    (Types::DATETIME_UTC_MUTABLE, || Arc::new(DateTimeUtcType)),
    (Types::DATETIME_UTC_IMMUTABLE, || {
        Arc::new(DateTimeUtcImmutableType)
    }),
    (Types::DATETIMETZ_MUTABLE, || Arc::new(DateTimeTzType)),
    (Types::DATETIMETZ_IMMUTABLE, || {
        Arc::new(DateTimeTzImmutableType)
    }),
    (Types::DECIMAL, || Arc::new(DecimalType)),
    (Types::NUMBER, || Arc::new(NumberType)),
    (Types::ENUM, || Arc::new(EnumType)),
    (Types::FLOAT, || Arc::new(FloatType)),
    (Types::GUID, || Arc::new(GuidType)),
    (Types::INTEGER, || Arc::new(IntegerType)),
    (Types::JSON, || Arc::new(JsonType)),
    (Types::JSON_OBJECT, || Arc::new(JsonObjectType)),
    (Types::JSONB, || Arc::new(JsonbType)),
    (Types::JSONB_OBJECT, || Arc::new(JsonbObjectType)),
    (Types::SIMPLE_ARRAY, || Arc::new(SimpleArrayType)),
    (Types::SMALLFLOAT, || Arc::new(SmallFloatType)),
    (Types::SMALLINT, || Arc::new(SmallIntType)),
    (Types::STRING, || Arc::new(StringType)),
    (Types::TEXT, || Arc::new(TextType)),
    (Types::TIME_MUTABLE, || Arc::new(TimeType)),
    (Types::TIME_IMMUTABLE, || Arc::new(TimeImmutableType)),
];

/// The class of a built-in type.
fn builtin_type(name: &str) -> Option<BuiltinType> {
    BUILTIN_TYPES_MAP
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, new)| *new)
}

/// The registry of [`get_type_registry`], as the package's own code gets
/// it (`triggerIfCalledFromOutside()`).
pub(crate) fn global_type_registry() -> &'static Arc<TypeRegistry> {
    static REGISTRY: OnceLock<Arc<TypeRegistry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Arc::new(TypeRegistry::new()))
}

const LINK_TYPE_PROVIDER: &str = "https://github.com/doctrine/dbal/pull/7342";

/// `Type::$method is deprecated. $replacement`
fn trigger_static_deprecation(method: &str, replacement: &str) {
    deprecations::trigger(LINK_TYPE_PROVIDER, || {
        format!("Doctrine\\DBAL\\Types\\Type::{method} is deprecated. {replacement}")
    });
}

/// `Type::getTypeRegistry()`: the process-wide registry.
///
/// Deprecated upstream since doctrine/dbal 4.6: use
/// `Configuration::get_type_provider()`, or inject your own type provider.
/// There will be no static type provider in DBAL 5.
pub fn get_type_registry() -> &'static Arc<TypeRegistry> {
    deprecations::trigger_if_called_from_outside(LINK_TYPE_PROVIDER, || {
        "Doctrine\\DBAL\\Types\\Type::getTypeRegistry is deprecated. Use Configuration::getTypeProvider(), or inject your own type provider.".to_owned()
    });
    global_type_registry()
}

/// `Type::getType($name)`: factory method to create type instances.
///
/// Deprecated upstream since doctrine/dbal 4.6: resolve the type through
/// the type provider of the connection instead.
pub fn get_type(name: &str) -> Result<Arc<dyn Type>, TypesException> {
    deprecations::trigger_if_called_from_outside(LINK_TYPE_PROVIDER, || {
        "Doctrine\\DBAL\\Types\\Type::getType is deprecated. Resolve the type through the type provider of the connection instead.".to_owned()
    });
    global_type_registry().get(name)
}

/// `Type::lookupName($type)`: finds a name for the given type.
///
/// Deprecated upstream since doctrine/dbal 4.6: track the type name
/// instead of the instance.
pub fn lookup_name(type_: &Arc<dyn Type>) -> Result<String, TypesException> {
    trigger_static_deprecation("lookupName", "Track the type name instead of the instance.");
    global_type_registry().lookup_name(type_)
}

/// `Type::addType($name, $type)`: adds a custom type to the type map.
///
/// Deprecated upstream since doctrine/dbal 4.6: register the type in the
/// type provider of the connection instead.
pub fn add_type(name: &str, type_: TypeArgument) -> Result<(), TypesException> {
    trigger_static_deprecation(
        "addType",
        "Register the type in the type provider of the connection instead.",
    );
    global_type_registry().register(name, type_)
}

/// `Type::hasType($name)`: checks if exists support for a type.
///
/// Deprecated upstream since doctrine/dbal 4.6: ask the type provider of
/// the connection instead.
pub fn has_type(name: &str) -> bool {
    trigger_static_deprecation(
        "hasType",
        "Ask the type provider of the connection instead.",
    );
    global_type_registry().has(name)
}

/// `Type::overrideType($name, $type)`: overrides an already defined type
/// to use a different implementation.
///
/// Deprecated upstream since doctrine/dbal 4.6: build a type provider with
/// the type already overridden instead.
pub fn override_type(name: &str, type_: TypeArgument) -> Result<(), TypesException> {
    trigger_static_deprecation(
        "overrideType",
        "Build a type provider with the type already overridden instead.",
    );
    global_type_registry().override_type(name, type_)
}

/// `Type::getTypesMap()`: the registered type names and their classes.
///
/// Deprecated upstream since doctrine/dbal 4.6: iterate the type provider
/// of the connection instead.
pub fn get_types_map() -> Result<Vec<(String, String)>, TypesException> {
    trigger_static_deprecation(
        "getTypesMap",
        "Iterate the type provider of the connection instead.",
    );
    global_type_registry()
        .types()
        .map(|entry| entry.map(|(name, type_)| (name, type_.class().to_owned())))
        .collect()
}

/// `triggerDeprecation()` of a mutable date type: `FooType` names
/// `FooImmutableType`.
fn trigger_mutable_deprecation(class: &str) {
    deprecations::trigger("https://github.com/doctrine/dbal/pull/7575", || {
        let replacement = class.strip_suffix("Type").unwrap_or(class);
        format!(
            "The \"{class}\" type is deprecated. Use the \"{replacement}ImmutableType\" type instead."
        )
    });
}
