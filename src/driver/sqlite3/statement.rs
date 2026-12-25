//! `Doctrine\DBAL\Driver\SQLite3\Statement`. `SQLite3Stmt::bindValue()`
//! keeps the value; `execute()` binds the kept values, in the order they
//! were first bound: an index the statement does not have fails there
//! (`Unable to bind parameter number <n>`, `SQLITE_RANGE`), and a name it
//! does not have is not kept.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/SQLite3/Statement.php

use std::sync::{Arc, Mutex};

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{Key, Value};

use super::result::Result as Sqlite3Result;
use super::{Prepared, Sqlite3, exception, lock, step_once};
use crate::driver::blocking::blocking;
use crate::driver::pdo_sqlite::{Bound, bound_string, changes};
use crate::driver::{BoxFuture, Result as DriverResult, Statement as DriverStatement};
use crate::{Exception, ParameterType};

/// `SQLITE_RANGE`.
const SQLITE_RANGE: i64 = 25;

/// The `SQLITE3_*` type of a parameter type (`convertParamType()`).
#[derive(Clone, Copy)]
enum Sqlite3Type {
    Blob,
    Integer,
    Null,
    Text,
}

/// `convertParamType($type)`.
fn convert_param_type(r#type: ParameterType) -> Sqlite3Type {
    match r#type {
        ParameterType::Null => Sqlite3Type::Null,
        ParameterType::Integer | ParameterType::Boolean => Sqlite3Type::Integer,
        ParameterType::String | ParameterType::Ascii => Sqlite3Type::Text,
        ParameterType::Binary | ParameterType::LargeObject => Sqlite3Type::Blob,
    }
}

/// What the `SQLite3` extension binds for a value of a `SQLITE3_*` type:
/// null for null whatever the type, `(int)` for an integer, the string for
/// text or a blob.
fn bind_argument(value: &Value, r#type: Sqlite3Type) -> Result<Bound, Exception> {
    if value.is_null() {
        return Ok(Bound::Null);
    }
    Ok(match r#type {
        Sqlite3Type::Null => Bound::Null,
        Sqlite3Type::Integer => Bound::Int(php_value::numeric::int_cast(value)),
        Sqlite3Type::Text => Bound::Text(bound_string(value)?),
        Sqlite3Type::Blob => Bound::Blob(bound_string(value)?),
    })
}

/// `Doctrine\DBAL\Driver\SQLite3\Statement`.
pub(super) struct Statement {
    connection: Arc<Mutex<Sqlite3>>,
    prepared: Prepared,
    /// The kept values: the parameter number, the value and its type.
    bound: Vec<(i64, Value, Sqlite3Type)>,
}

impl Statement {
    /// The statement can be only instantiated by its driver connection.
    pub(super) fn new(connection: Arc<Mutex<Sqlite3>>, prepared: Prepared) -> Self {
        Self {
            connection,
            prepared,
            bound: Vec::new(),
        }
    }
}

impl DriverStatement for Statement {
    fn bind_value(
        &mut self,
        param: &Key,
        value: Value,
        r#type: ParameterType,
    ) -> Result<(), Exception> {
        let number = match param {
            Key::Int(number) => *number,
            Key::Str(name) => {
                let mut name = name.as_bytes().to_vec();
                if name.first() != Some(&b':') {
                    name.insert(0, b':');
                }
                // sqlite3_bind_parameter_index(): 0 for an unknown name,
                // which is not kept.
                let Some(index) = self
                    .prepared
                    .names
                    .iter()
                    .find(|(known, _)| *known == name)
                    .and_then(|(_, index)| i64::try_from(*index).ok())
                else {
                    return Ok(());
                };
                index
            }
        };
        let r#type = convert_param_type(r#type);
        match self.bound.iter_mut().find(|(known, _, _)| *known == number) {
            Some(kept) => *kept = (number, value, r#type),
            None => self.bound.push((number, value, r#type)),
        }
        Ok(())
    }

    fn execute(&mut self) -> BoxFuture<'_, Result<Box<dyn DriverResult>, Exception>> {
        blocking(move || {
            let mut arguments = Vec::with_capacity(self.bound.len());
            for (number, value, r#type) in &self.bound {
                let index = usize::try_from(*number)
                    .ok()
                    .filter(|index| (1..=self.prepared.parameter_count).contains(index))
                    .ok_or_else(|| {
                        exception::new(exception::sqlite3_exception(
                            SQLITE_RANGE,
                            format!("Unable to bind parameter number {number}"),
                        ))
                    })?;
                arguments.push((index, bind_argument(value, *r#type)?));
            }

            let native = lock(&self.connection);
            step_once(&native.connection, &self.prepared, &arguments).map_err(|e| {
                exception::new(exception::failed(Some("Unable to execute statement"), &e))
            })?;
            let changes = changes(&native.connection);

            Ok(Box::new(Sqlite3Result::new(
                Arc::clone(&self.connection),
                self.prepared.clone(),
                arguments,
                changes,
            )) as Box<dyn DriverResult>)
        })
    }
}
