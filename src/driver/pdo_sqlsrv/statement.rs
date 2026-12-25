//! `Doctrine\DBAL\Driver\PDO\SQLSrv\Statement`: a `PDOStatement` of
//! `pdo_sqlsrv`, `execute()` as ODBC's `sp_prepexec`.
//!
//! PDO turns each `:name` into a `?`; a value binds as `pdo_sqlsrv` binds
//! it: `NULL` (or a null value) as `varchar(max)`, `INTEGER` and `BOOLEAN`
//! by the PHP type (`BOOLEAN` an int as `(bool)`), a string as `nvarchar`
//! (UTF-8), `STRING` its `(string)` as `nvarchar`, `ASCII` as `varchar`;
//! `BINARY` and `LARGE_OBJECT` (`SQLSRV_ENCODING_BINARY`) a string or a
//! stream's contents as `varbinary` and null as a `varbinary` null.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PDO/SQLSrv/Statement.php

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use php2rs_compatibility_tools::value::{Key, Value};
use tiberius::ColumnData;

use super::result::Result as PdoResult;
use super::{Pdo, imssp, pdo_exception};
use crate::driver::abstract_sqlserver_driver::odbc::Param;
use crate::driver::abstract_sqlserver_driver::placeholders::{self, Converted};
use crate::driver::sqlsrv::statement::{count_field_incorrect, text_param, typed_param};
use crate::driver::{BoxFuture, Result as DriverResult, Statement as DriverStatement};
use crate::{Exception, ParameterType};

/// `(string) $value` as PDO converts a bound value.
fn bound_string(value: &Value) -> Result<Vec<u8>, Exception> {
    if let Value::Array(_) = value {
        // "Array to string conversion" (a warning).
        return Ok(b"Array".to_vec());
    }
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
        })
}

/// A value bound by its PHP type: a string as `nvarchar`.
fn scalar(value: &Value) -> Result<Param, Exception> {
    Ok(match value {
        Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Null => typed_param(value),
        other => text_param(&bound_string(other)?, "nvarchar", 4000),
    })
}

/// `SQLSRV_ENCODING_BINARY`: a string as `varbinary`.
fn binary(value: &Value) -> Result<Param, Exception> {
    Ok(match value {
        Value::String(bytes) => text_param(bytes.as_bytes(), "varbinary", 8000),
        Value::Null => Param {
            value: ColumnData::Binary(None),
            declared: "varbinary(8000)".into(),
        },
        other => scalar(other)?,
    })
}

/// The parameter `pdo_sqlsrv` binds for a value of a DBAL type.
fn param(value: &Value, r#type: ParameterType) -> Result<Param, Exception> {
    let null = || Param {
        value: ColumnData::String(None),
        declared: "varchar(max)".into(),
    };
    Ok(match r#type {
        ParameterType::Null => null(),
        ParameterType::LargeObject => match crate::driver::pdo_lob_stream(value)? {
            Some(bytes) => Param {
                value: ColumnData::Binary(Some(Cow::Owned(bytes))),
                declared: "varbinary(max)".into(),
            },
            None => binary(value)?,
        },
        ParameterType::Binary => binary(value)?,
        _ if value.is_null() => null(),
        ParameterType::String => text_param(&bound_string(value)?, "nvarchar", 4000),
        ParameterType::Ascii => text_param(&bound_string(value)?, "varchar", 8000),
        ParameterType::Boolean => match value {
            Value::Int(i) => typed_param(&Value::Bool(*i != 0)),
            other => scalar(other)?,
        },
        ParameterType::Integer => match value {
            Value::Bool(b) => typed_param(&Value::Int(i64::from(*b))),
            other => scalar(other)?,
        },
    })
}

/// `pdo_raise_impl_error(..., "HY093", "parameter was not defined")`.
fn not_defined() -> Exception {
    Exception::driver(
        Exception::PDO_EXCEPTION,
        "SQLSTATE[HY093]: Invalid parameter number: parameter was not defined",
        Some("HY093".to_owned()),
        0,
    )
}

/// `Doctrine\DBAL\Driver\PDO\SQLSrv\Statement`.
pub(super) struct Statement {
    pdo: Arc<Pdo>,
    converted: Converted,
    /// The bound parameters, by position.
    bound: BTreeMap<usize, Param>,
}

impl Statement {
    pub(super) fn new(pdo: Arc<Pdo>, sql: &str) -> Self {
        Self {
            pdo,
            converted: placeholders::convert(sql, true),
            bound: BTreeMap::new(),
        }
    }

    pub(super) async fn execute_now(&self) -> Result<PdoResult, Exception> {
        let mut params = Vec::with_capacity(self.converted.count);
        for position in 1..=self.converted.count {
            let Some(param) = self.bound.get(&position) else {
                return Err(pdo_exception(&[count_field_incorrect()]));
            };
            params.push(param.clone());
        }
        let execution = self
            .pdo
            .handle
            .lock()
            .await
            .prep_exec(&self.converted.sql, params)
            .await
            .map_err(|diags| pdo_exception(&diags))?;
        Ok(PdoResult::new(execution.outcome, self.pdo.case()))
    }
}

impl DriverStatement for Statement {
    fn bind_value(
        &mut self,
        param: &Key,
        value: Value,
        r#type: ParameterType,
    ) -> Result<(), Exception> {
        let named = !self.converted.names.is_empty();
        let position = match param {
            Key::Int(position) => {
                if *position < 1 {
                    return Err(Exception::new(
                        Exception::VALUE_ERROR,
                        "PDOStatement::bindValue(): Argument #1 ($param) must be greater than or equal to 1",
                    ));
                }
                let position = usize::try_from(*position).unwrap_or(usize::MAX);
                if named && position > self.converted.count {
                    return Err(not_defined());
                }
                position
            }
            Key::Str(name) => {
                if !named {
                    return Err(imssp(
                        -16,
                        "Tried to bind parameter number 65536.  SQL Server supports a maximum of 2100 parameters.",
                    ));
                }
                let mut name = name.as_bytes().to_vec();
                if name.first() != Some(&b':') {
                    name.insert(0, b':');
                }
                match self
                    .converted
                    .names
                    .iter()
                    .find(|(known, _)| *known == name)
                {
                    Some((_, position)) => *position,
                    None => return Err(not_defined()),
                }
            }
        };
        self.bound.insert(position, self::param(&value, r#type)?);
        Ok(())
    }

    fn execute(&mut self) -> BoxFuture<'_, Result<Box<dyn DriverResult>, Exception>> {
        self.pdo
            .handle
            .mode()
            .run(async move { Ok(Box::new(self.execute_now().await?) as Box<dyn DriverResult>) })
    }
}
