//! `Doctrine\DBAL\Driver\IBMDB2\Statement`: `db2_bind_param()` at
//! `bindValue()` (it describes the marker, so a marker that is not in the
//! statement fails there), `db2_execute()` with the values in the order
//! they were first bound.
//!
//! A value binds as PHP's string of it (`null` as `NULL`, `false` as
//! `''`), whatever its type; the CLI converts it to the type of its
//! marker. `LARGE_OBJECT` binds at the execution: a stream as its bytes
//! (the extension copies it to a temporary file that the CLI reads), any
//! other value as text.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/IBMDB2/Statement.php

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{Key, Value};

use super::cli::{CliStatement, Param, SharedStatement, lock};
use super::exception::{cannot_copy_stream_to_stream, statement_error};
use super::result::Result as Db2Result;
use crate::driver::blocking::blocking;
use crate::driver::{BoxFuture, Result as DriverResult, Statement as DriverStatement};
use crate::{Exception, ParameterType};

/// `Doctrine\DBAL\Driver\IBMDB2\Statement`.
pub(super) struct Statement {
    stmt: SharedStatement,
    /// `$this->parameters`: position => value, in the order of the first
    /// bind of each position.
    parameters: Vec<(i64, Param)>,
    /// `$this->lobs`: position => value, bound at the execution.
    lobs: Vec<(i64, Value)>,
}

/// `StatementError::new($stmt)` of a CLI diagnostic.
fn error_of(error: &super::cli::CliError) -> Exception {
    statement_error(error.message.clone(), error.state.clone())
}

impl Statement {
    pub(super) fn new(stmt: SharedStatement) -> Self {
        Self {
            stmt,
            parameters: Vec::new(),
            lobs: Vec::new(),
        }
    }

    /// `bind()`: `db2_bind_param()` describes the marker; the value is
    /// kept for the execution.
    fn bind(&mut self, position: i64, value: Option<Vec<u8>>) -> Result<(), Exception> {
        let number = u16::try_from(position).unwrap_or(0);
        let data_type = lock(&self.stmt)
            .describe_param(number)
            .map_err(|error| error_of(&error))?;
        let param = Param { value, data_type };
        if let Some((_, bound)) = self.parameters.iter_mut().find(|(at, _)| *at == position) {
            *bound = param;
        } else {
            self.parameters.push((position, param));
        }
        Ok(())
    }

    /// `bindLobs()`: a stream binds as its bytes, another value as text.
    fn bind_lobs(&mut self) -> Result<(), Exception> {
        for (position, value) in std::mem::take(&mut self.lobs) {
            let bytes = match &value {
                Value::Resource(stream) => Some(
                    php_value::stream::stream_get_contents(stream, None, -1)?
                        .ok_or_else(|| cannot_copy_stream_to_stream(None))?
                        .as_bytes()
                        .to_vec(),
                ),
                other => text(other),
            };
            self.bind(position, bytes)?;
        }
        Ok(())
    }

    /// `execute()`: the result shares the statement resource.
    pub(super) fn execute_now(&mut self) -> Result<Db2Result, Exception> {
        self.bind_lobs()?;
        let params: Vec<Param> = self
            .parameters
            .iter()
            .map(|(_, param)| param.clone())
            .collect();
        {
            let mut stmt = lock(&self.stmt);
            missing_parameters(&mut stmt, params.len())?;
            stmt.execute(&params).map_err(|error| error_of(&error))?;
        }
        Ok(Db2Result::new(self.stmt.clone()))
    }
}

/// `db2_execute()` with fewer values than the statement's markers fails
/// without a diagnostic.
fn missing_parameters(stmt: &mut CliStatement, given: usize) -> Result<(), Exception> {
    let markers = stmt.num_params().map_err(|error| error_of(&error))?;
    if given < usize::from(markers) {
        return Err(statement_error(String::new(), String::new()));
    }
    Ok(())
}

/// The text PHP binds for a value: `null` binds `NULL`.
fn text(value: &Value) -> Option<Vec<u8>> {
    if value.is_null() {
        return None;
    }
    Some(
        value
            .to_php_string()
            .map_or_else(Vec::new, |text| text.as_bytes().to_vec()),
    )
}

impl DriverStatement for Statement {
    fn bind_value(
        &mut self,
        param: &Key,
        value: Value,
        r#type: ParameterType,
    ) -> Result<(), Exception> {
        let Key::Int(position) = *param else {
            return Err(Exception::new("AssertionError", "assert(is_int($param))"));
        };
        match r#type {
            ParameterType::LargeObject => {
                if let Some((_, bound)) = self.lobs.iter_mut().find(|(at, _)| *at == position) {
                    *bound = value;
                } else {
                    self.lobs.push((position, value));
                }
                Ok(())
            }
            // `DB2_LONG` and `DB2_CHAR` bind PHP's string of the value
            // alike.
            _ => self.bind(position, text(&value)),
        }
    }

    fn execute(&mut self) -> BoxFuture<'_, Result<Box<dyn DriverResult>, Exception>> {
        blocking(move || Ok(Box::new(self.execute_now()?) as Box<dyn DriverResult>))
    }
}
