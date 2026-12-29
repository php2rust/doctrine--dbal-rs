//! `Doctrine\DBAL\Driver\PgSQL\Statement`: a named statement of the
//! connection, with its bound values by position.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PgSQL/Statement.php

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{Key, Value};

use super::connection::result_of;
use super::result::Result as PgSqlResult;
use super::{PgSql, exception, lock};
use crate::driver::blocking::blocking;
use crate::driver::mode::complete;
use crate::driver::pdo_pgsql::encoding::escape_identifier;
use crate::driver::{BoxFuture, Result as DriverResult, Statement as DriverStatement};
use crate::{Exception, ParameterType};

/// The text that `pg_send_execute()` sends for a value: `(string)
/// $value` (`Array` for an array), to its first NUL byte.
pub(super) fn text(value: &Value) -> Result<Vec<u8>, Exception> {
    let mut bytes = if let Value::Array(_) = value {
        // "Array to string conversion" (a warning).
        b"Array".to_vec()
    } else {
        value
            .to_php_string_or_stringable()
            .map(|s| s.as_bytes().to_vec())
            .ok_or_else(|| {
                let class = value
                    .as_object()
                    .map_or_else(|| value.debug_type(), |o| o.class().to_owned());
                Exception::new(
                    Exception::ERROR,
                    format!("Object of class {class} could not be converted to string"),
                )
            })?
    };
    if let Some(end) = bytes.iter().position(|&b| b == 0) {
        bytes.truncate(end);
    }
    Ok(bytes)
}

/// `pg_escape_bytea($connection, $value)`: the hex format of `bytea`
/// (`\x...`). The driver is strict: a value that is not a string is a
/// `TypeError`.
/// `is_resource($value) ? stream_get_contents($value) : $value`.
fn read_stream(value: &Value) -> Result<Value, Exception> {
    Ok(match value {
        Value::Resource(stream) if stream.is_open() => {
            php_value::stream::stream_get_contents(stream, None, -1)?
                .map_or(Value::Bool(false), Value::String)
        }
        other => other.clone(),
    })
}

fn escape_bytea(value: &Value) -> Result<Vec<u8>, Exception> {
    let Value::String(bytes) = value else {
        return Err(Exception::new(
            "TypeError",
            format!(
                "pg_escape_bytea(): Argument #2 ($string) must be of type string, {} given",
                value.value_name()
            ),
        ));
    };
    let mut hex = String::with_capacity(2 + bytes.len() * 2);
    hex.push_str("\\x");
    for byte in bytes.as_bytes() {
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex.into_bytes())
}

/// `Doctrine\DBAL\Driver\PgSQL\Statement`.
pub(super) struct Statement {
    connection: Arc<Mutex<PgSql>>,
    name: String,
    parameter_map: Vec<(Key, i64)>,
    /// The values and their types by position (`ksort()`ed).
    parameters: BTreeMap<i64, (Value, ParameterType)>,
}

impl Statement {
    pub(super) fn new(
        connection: Arc<Mutex<PgSql>>,
        name: String,
        parameter_map: Vec<(Key, i64)>,
    ) -> Self {
        Self {
            connection,
            name,
            parameter_map,
            parameters: BTreeMap::new(),
        }
    }
}

impl Drop for Statement {
    fn drop(&mut self) {
        // The name is ASCII.
        let name = escape_identifier(self.name.as_bytes(), "UTF8").unwrap_or_default();
        let sql = [b"DEALLOCATE ", name.as_slice()].concat();
        lock(&self.connection).query(&String::from_utf8_lossy(&sql));
    }
}

impl DriverStatement for Statement {
    fn bind_value(
        &mut self,
        param: &Key,
        value: Value,
        r#type: ParameterType,
    ) -> Result<(), Exception> {
        let Some(&(_, position)) = self.parameter_map.iter().find(|(key, _)| key == param) else {
            let name = match param {
                Key::Int(i) => i.to_string(),
                Key::Str(s) => s.to_string_lossy().into_owned(),
            };
            return Err(exception::unknown_parameter(&name));
        };
        let r#type = if value.is_null() {
            ParameterType::Null
        } else {
            r#type
        };
        let bound = if r#type == ParameterType::Boolean {
            let flag = if value.is_truthy() { "t" } else { "f" };
            (Value::from(flag), ParameterType::String)
        } else {
            (value, r#type)
        };
        self.parameters.insert(position, bound);
        Ok(())
    }

    fn execute(&mut self) -> BoxFuture<'_, Result<Box<dyn DriverResult>, Exception>> {
        blocking(move || {
            let mut escaped = Vec::with_capacity(self.parameters.len());
            for (value, r#type) in self.parameters.values() {
                escaped.push(match r#type {
                    _ if value.is_null() => None,
                    // `is_resource($value) ? stream_get_contents($value) : $value`
                    ParameterType::Binary | ParameterType::LargeObject => {
                        Some(escape_bytea(&read_stream(value)?)?)
                    }
                    _ => Some(text(value)?),
                });
            }

            let mut native = lock(&self.connection);
            native.start_send()?;
            let outcome = complete(native.connection.exec_prepared(&self.name, &escaped));
            drop(native);

            Ok(Box::new(PgSqlResult::new(result_of(outcome)?)) as Box<dyn DriverResult>)
        })
    }
}
