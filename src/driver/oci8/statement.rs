//! `Doctrine\DBAL\Driver\OCI8\Statement`: `oci_parse()` of the statement
//! with its positional placeholders named (`:param1`...),
//! `oci_bind_by_name()` and `oci_execute()`.
//!
//! A value binds as text (`SQLT_CHR`): PHP's string of it, where `false`
//! and `''` are `NULL`. `BINARY` binds a `RAW` (`OCI_B_BIN`),
//! `BOOLEAN` an `OCI_B_BOL` (`SQLT_BOL`) of `true`, `0` or `1`,
//! `LARGE_OBJECT` a temporary `BLOB` of a string (another value is a
//! `TypeError`, as `OCILob::writeTemporary()` gives).
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/OCI8/Statement.php

use std::collections::BTreeMap;

use php2rs_compatibility_tools::value::{Key, Value};

use super::exception::{error, unknown_parameter_index};
use super::result::Result as Oci8Result;
use super::{ConvertPositionalToNamedPlaceholders, Handle, lock};
use crate::driver::abstract_oracle_driver::oci_client::{Bind, OciCall, OciError};
use crate::driver::blocking::blocking;
use crate::driver::{BoxFuture, Result as DriverResult, Statement as DriverStatement};
use crate::sql::Parser;
use crate::{Exception, ParameterType};

/// The bytes PHP converts a bound value to.
fn text(value: &Value) -> Vec<u8> {
    value
        .to_php_string()
        .map_or_else(Vec::new, |text| text.as_bytes().to_vec())
}

/// A bind variable's name as OCI matches it.
fn upper_name(name: &str) -> String {
    name.trim_start_matches(':').to_ascii_uppercase()
}

/// `Doctrine\DBAL\Driver\OCI8\Statement`.
pub(super) struct Statement {
    handle: Handle,
    sql: String,
    /// The bind variables of the statement, upper case.
    names: Vec<String>,
    parameter_map: BTreeMap<i64, String>,
    binds: Vec<(String, Bind)>,
}

impl Statement {
    /// `Connection::prepare()`: the placeholders converted, then
    /// `oci_parse()`.
    pub(super) fn new(handle: Handle, sql: &str) -> Result<Self, Exception> {
        let mut visitor = ConvertPositionalToNamedPlaceholders::new();
        let Ok(()) = Parser::new(false).parse(sql.as_bytes(), &mut visitor);
        let sql = String::from_utf8_lossy(&visitor.get_sql()).into_owned();
        let names = lock(&handle.resource)
            .client
            .prepare(&sql)
            .map_err(|e| error(&e))?
            .names;
        Ok(Self {
            handle,
            sql,
            names,
            parameter_map: visitor.get_parameter_map().clone(),
            binds: Vec::new(),
        })
    }

    pub(super) fn execute_now(&self) -> Result<Oci8Result, Exception> {
        let commit = self.handle.mode().is_auto_commit_enabled();
        let executed = lock(&self.handle.resource)
            .client
            .execute(&self.sql, &self.binds, commit)
            .map_err(|e| error(&e))?;
        Ok(Oci8Result::new(executed))
    }
}

impl DriverStatement for Statement {
    fn bind_value(
        &mut self,
        param: &Key,
        value: Value,
        r#type: ParameterType,
    ) -> Result<(), Exception> {
        let name = match param {
            Key::Int(index) => self
                .parameter_map
                .get(index)
                .cloned()
                .ok_or_else(|| unknown_parameter_index(*index))?,
            Key::Str(name) => name.to_string_lossy().into_owned(),
        };
        let bind = match r#type {
            ParameterType::LargeObject if !value.is_null() => match &value {
                Value::String(bytes) => Bind::Blob(bytes.as_bytes().to_vec()),
                other => {
                    let given = match other {
                        Value::Resource(_) => "resource".to_owned(),
                        other => other.value_name(),
                    };
                    return Err(Exception::new(
                        Exception::TYPE_ERROR,
                        format!(
                            "OCILob::writeTemporary(): Argument #1 ($data) must be of type string, {given} given"
                        ),
                    ));
                }
            },
            _ if value.is_null() => Bind::Null,
            ParameterType::Binary => Bind::Raw(text(&value)),
            // `OCI_B_BOL`: a boolean or the integers 0 and 1 as
            // `SQLT_BOL` (`false` as `NULL`), another value as text; a
            // negative integer is an invalid hex number for a variable in
            // the select list of a cached statement.
            ParameterType::Boolean => match value {
                Value::Bool(true) | Value::Int(1) => Bind::Bool(true),
                Value::Bool(false) => Bind::Null,
                Value::Int(0) => Bind::Bool(false),
                Value::Int(negative)
                    if negative < 0
                        && lock(&self.handle.resource)
                            .client
                            .selects_variable(&self.sql, &upper_name(&name)) =>
                {
                    return Err(error(&OciError::ora(
                        1_465,
                        "ORA-01465: invalid hex number",
                        OciCall::Bind,
                    )));
                }
                other => Bind::Text(text(&other)),
            },
            _ => Bind::Text(text(&value)),
        };
        let upper = upper_name(&name);
        if !self.names.contains(&upper) {
            return Err(error(&OciError::ora(
                1_036,
                &format!(
                    "ORA-01036: unrecognized bind variable {} passed to the bind call",
                    name.trim_start_matches(':')
                ),
                OciCall::Bind,
            )));
        }
        self.binds.retain(|(bound, _)| *bound != upper);
        self.binds.push((upper, bind));
        Ok(())
    }

    fn execute(&mut self) -> BoxFuture<'_, Result<Box<dyn DriverResult>, Exception>> {
        blocking(move || Ok(Box::new(self.execute_now()?) as Box<dyn DriverResult>))
    }
}
