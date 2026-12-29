//! The attributes of `new PDO(..., $driverOptions)` that every PDO driver
//! has, and what they do to the values of a result
//! ([`PdoAttributes::apply`]). The attributes of one driver are with that
//! driver.
//!
//! PDO ignores an attribute that the driver does not know, and
//! `ATTR_ERRMODE` and `ATTR_DEFAULT_FETCH_MODE` have no effect, because DBAL
//! sets the error mode and names a fetch mode in each call.
//!
//! Upstream: none

use std::sync::Arc;

use php2rs_compatibility_tools::value::numeric::int_cast;
use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};

use super::{BoxFuture, Connection, NativeConnection, Result as DriverResult, Statement};
use crate::{Exception, ParameterType};

const ATTR_ERRMODE: i64 = 3;
const ATTR_CASE: i64 = 8;
const ATTR_ORACLE_NULLS: i64 = 11;
const ATTR_STATEMENT_CLASS: i64 = 13;
const ATTR_STRINGIFY_FETCHES: i64 = 17;
const ATTR_DEFAULT_FETCH_MODE: i64 = 19;
const ATTR_DEFAULT_STR_PARAM: i64 = 21;
/// `PDO::PARAM_STR_NATL`.
const PARAM_STR_NATL: i64 = 0x4000_0000;

/// `$params['driverOptions'][$attribute]`.
pub(crate) fn driver_option(params: &PhpArray, attribute: i64) -> Option<&Value> {
    match params.get(&Key::from("driverOptions")) {
        Some(Value::Array(options)) => options.get(&Key::Int(attribute)),
        _ => None,
    }
}

fn type_error(r#type: &str, value: &Value) -> Exception {
    Exception::new(
        Exception::TYPE_ERROR,
        format!(
            "Attribute value must be of type {type} for selected attribute, {} given",
            value.debug_type()
        ),
    )
}

/// `pdo_get_bool_param()`.
pub(crate) fn bool_value(value: &Value) -> Result<bool, Exception> {
    match value {
        Value::Bool(_) | Value::Int(_) => Ok(value.is_truthy()),
        _ => Err(type_error("bool", value)),
    }
}

/// `pdo_get_long_param()`.
pub(crate) fn int_value(value: &Value) -> Result<i64, Exception> {
    let numeric = match value {
        Value::Bool(_) | Value::Int(_) => true,
        Value::String(text) => {
            let text = text.as_bytes();
            let digits = text.strip_prefix(b"-").unwrap_or(text);
            !digits.is_empty() && digits.iter().all(u8::is_ascii_digit)
        }
        _ => false,
    };
    if numeric {
        Ok(int_cast(value))
    } else {
        Err(type_error("int", value))
    }
}

/// `pdo_attr_lval()`: what a driver reads while it connects.
pub(crate) fn int_option(params: &PhpArray, attribute: i64) -> Option<i64> {
    driver_option(params, attribute).map(int_cast)
}

/// `PDO::CASE_*`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Case {
    #[default]
    Natural,
    Upper,
    Lower,
}

/// `PDO::NULL_*`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Nulls {
    #[default]
    Natural,
    EmptyString,
    ToString,
}

/// The attributes that change the names and the values of a result.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PdoAttributes {
    case: Case,
    nulls: Nulls,
    stringify: bool,
}

impl PdoAttributes {
    /// # Errors
    ///
    /// PDO's errors for a value of the wrong type, and an exception for the
    /// two attributes that the ports do not have.
    pub fn new(params: &PhpArray) -> Result<Self, Exception> {
        let int = |attribute| driver_option(params, attribute).map(int_value).transpose();
        int(ATTR_ERRMODE)?;
        int(ATTR_DEFAULT_FETCH_MODE)?;
        let case = match int(ATTR_CASE)?.unwrap_or(0) {
            0 => Case::Natural,
            1 => Case::Upper,
            2 => Case::Lower,
            _ => {
                return Err(Exception::new(
                    Exception::VALUE_ERROR,
                    "Case folding mode must be one of the PDO::CASE_* constants",
                ));
            }
        };
        let nulls = match int(ATTR_ORACLE_NULLS)?.unwrap_or(0) {
            1 => Nulls::EmptyString,
            2 => Nulls::ToString,
            _ => Nulls::Natural,
        };
        let stringify = driver_option(params, ATTR_STRINGIFY_FETCHES)
            .map(bool_value)
            .transpose()?
            .unwrap_or_default();
        statement_class(params)?;
        if int_option(params, ATTR_DEFAULT_STR_PARAM).unwrap_or(0) & PARAM_STR_NATL != 0 {
            return Err(Exception::new(
                Exception::UNSUPPORTED,
                "PDO::ATTR_DEFAULT_STR_PARAM with PDO::PARAM_STR_NATL",
            ));
        }
        Ok(Self {
            case,
            nulls,
            stringify,
        })
    }

    /// The connection, whose results have the names and values that the
    /// attributes ask for.
    pub fn apply(self, connection: Arc<dyn Connection>) -> Arc<dyn Connection> {
        if self == Self::default() {
            return connection;
        }
        Arc::new(AttributesConnection {
            connection,
            attributes: self,
        })
    }

    fn result(self, result: Box<dyn DriverResult>) -> Box<dyn DriverResult> {
        Box::new(AttributesResult {
            result,
            attributes: self,
        })
    }

    fn name(self, name: PhpString) -> PhpString {
        match self.case {
            Case::Natural => name,
            Case::Upper => PhpString::from(name.as_bytes().to_ascii_uppercase()),
            Case::Lower => PhpString::from(name.as_bytes().to_ascii_lowercase()),
        }
    }

    fn value(self, value: Value) -> Value {
        let value = match value {
            Value::Bool(value) if self.stringify => Value::string(if value { "1" } else { "0" }),
            Value::Int(_) | Value::Float(_) if self.stringify => {
                value.to_php_string().map_or(value, Value::String)
            }
            value => value,
        };
        match (self.nulls, &value) {
            (Nulls::EmptyString, Value::String(text)) if text.as_bytes().is_empty() => Value::Null,
            (Nulls::ToString, Value::Null) => Value::string(""),
            _ => value,
        }
    }

    fn row(self, row: &PhpArray, associative: bool) -> PhpArray {
        let mut changed = PhpArray::new();
        for (key, value) in row {
            let key = match key {
                Key::Str(name) if associative => Key::from(self.name(name.clone())),
                key => key.clone(),
            };
            changed.insert(key, self.value(value.clone()));
        }
        changed
    }
}

/// `PDO::ATTR_STATEMENT_CLASS`: PHP's checks, and an exception for a class
/// other than `PDOStatement`.
fn statement_class(params: &PhpArray) -> Result<(), Exception> {
    let class = match driver_option(params, ATTR_STATEMENT_CLASS) {
        None => return Ok(()),
        Some(Value::Array(class)) => class.get(&Key::Int(0)),
        Some(value) => {
            return Err(Exception::new(
                Exception::TYPE_ERROR,
                format!(
                    "PDO::ATTR_STATEMENT_CLASS value must be of type array, {} given",
                    value.debug_type()
                ),
            ));
        }
    };
    match class {
        Some(Value::String(class)) if class.as_bytes().eq_ignore_ascii_case(b"PDOStatement") => {
            Ok(())
        }
        // The port cannot tell whether PHP has the class.
        Some(Value::String(class)) => Err(Exception::new(
            Exception::UNSUPPORTED,
            format!("PDO::ATTR_STATEMENT_CLASS {}", class.to_string_lossy()),
        )),
        _ => Err(Exception::new(
            Exception::TYPE_ERROR,
            "PDO::ATTR_STATEMENT_CLASS class must be a valid class",
        )),
    }
}

struct AttributesConnection {
    connection: Arc<dyn Connection>,
    attributes: PdoAttributes,
}

impl Connection for AttributesConnection {
    fn prepare<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<Box<dyn Statement>, Exception>> {
        Box::pin(async move {
            Ok(Box::new(AttributesStatement {
                statement: self.connection.prepare(sql).await?,
                attributes: self.attributes,
            }) as Box<dyn Statement>)
        })
    }

    fn query<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverResult>, Exception>> {
        Box::pin(async move { Ok(self.attributes.result(self.connection.query(sql).await?)) })
    }

    fn quote(&self, value: &[u8]) -> Result<PhpString, Exception> {
        self.connection.quote(value)
    }

    fn exec<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<i64, Exception>> {
        self.connection.exec(sql)
    }

    fn last_insert_id(&self) -> BoxFuture<'_, Result<Value, Exception>> {
        self.connection.last_insert_id()
    }

    fn begin_transaction(&self) -> BoxFuture<'_, Result<(), Exception>> {
        self.connection.begin_transaction()
    }

    fn commit(&self) -> BoxFuture<'_, Result<(), Exception>> {
        self.connection.commit()
    }

    fn roll_back(&self) -> BoxFuture<'_, Result<(), Exception>> {
        self.connection.roll_back()
    }

    fn get_server_version(&self) -> BoxFuture<'_, Result<String, Exception>> {
        self.connection.get_server_version()
    }

    fn get_native_connection(&self) -> NativeConnection {
        self.connection.get_native_connection()
    }
}

struct AttributesStatement {
    statement: Box<dyn Statement>,
    attributes: PdoAttributes,
}

impl Statement for AttributesStatement {
    fn bind_value(
        &mut self,
        param: &Key,
        value: Value,
        r#type: ParameterType,
    ) -> Result<(), Exception> {
        self.statement.bind_value(param, value, r#type)
    }

    fn execute(&mut self) -> BoxFuture<'_, Result<Box<dyn DriverResult>, Exception>> {
        Box::pin(async move { Ok(self.attributes.result(self.statement.execute().await?)) })
    }
}

struct AttributesResult {
    result: Box<dyn DriverResult>,
    attributes: PdoAttributes,
}

impl DriverResult for AttributesResult {
    fn fetch_numeric(&mut self) -> Result<Option<PhpArray>, Exception> {
        let row = self.result.fetch_numeric()?;
        Ok(row.map(|row| self.attributes.row(&row, false)))
    }

    fn fetch_associative(&mut self) -> Result<Option<PhpArray>, Exception> {
        let row = self.result.fetch_associative()?;
        Ok(row.map(|row| self.attributes.row(&row, true)))
    }

    fn row_count(&self) -> Result<i64, Exception> {
        self.result.row_count()
    }

    fn column_count(&self) -> Result<usize, Exception> {
        self.result.column_count()
    }

    fn free(&mut self) {
        self.result.free();
    }

    fn get_column_name(&self, index: i64) -> Option<Result<PhpString, Exception>> {
        let name = self.result.get_column_name(index)?;
        Some(name.map(|name| self.attributes.name(name)))
    }

    fn class(&self) -> &str {
        self.result.class()
    }
}
