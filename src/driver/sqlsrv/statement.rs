//! `Doctrine\DBAL\Driver\SQLSrv\Statement`: `sqlsrv_prepare()` with the
//! bound values in the parameter array, `sqlsrv_execute()` as ODBC's
//! `sp_prepexec`.
//!
//! A value binds as sqlsrv binds its PHP type: an int as `int` (`bigint`
//! beyond 32 bits), a bool as `int`, a float as `float`, a string as
//! `varchar` (sent as Unicode: what sqlsrv sends with `CharacterSet`
//! `UTF-8`), null as `varchar(max)`. `BINARY` binds a string as
//! `varbinary`, `ASCII` as `varchar`, `LARGE_OBJECT` a stream's contents
//! or a string as `varbinary(max)` (another value fails, `07006`).
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/SQLSrv/Statement.php

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{Key, Value};
use tiberius::ColumnData;

use super::exception::error;
use super::result::Result as SqlSrvResult;
use crate::driver::abstract_sqlserver_driver::odbc::{Diag, Handle, Param};
use crate::driver::abstract_sqlserver_driver::placeholders;
use crate::driver::{BoxFuture, Result as DriverResult, Statement as DriverStatement};
use crate::{Exception, ParameterType};

const LAST_INSERT_ID_SQL: &str = ";SELECT SCOPE_IDENTITY() AS LastInsertId;";

/// `is_resource($value) ? stream_get_contents($value) : $value`.
pub(crate) fn read_stream(value: &Value) -> Result<Value, Exception> {
    Ok(match value {
        Value::Resource(stream) if stream.is_open() => {
            php_value::stream::stream_get_contents(stream, None, -1)?
                .map_or(Value::Bool(false), Value::String)
        }
        other => other.clone(),
    })
}

/// A string parameter, declared as `kind` (`varchar`, `nvarchar` or
/// `varbinary`) up to `limit`.
pub(crate) fn text_param(bytes: &[u8], kind: &str, limit: usize) -> Param {
    let declared = if kind == "nvarchar" {
        bytes.len().min(limit + 1)
    } else {
        bytes.len()
    };
    let declared: Cow<'static, str> = if declared > limit {
        format!("{kind}(max)").into()
    } else {
        format!("{kind}({limit})").into()
    };
    let value = if kind == "varbinary" {
        ColumnData::Binary(Some(Cow::Owned(bytes.to_vec())))
    } else {
        ColumnData::String(Some(Cow::Owned(
            String::from_utf8_lossy(bytes).into_owned(),
        )))
    };
    Param { value, declared }
}

/// A value bound by its PHP type.
pub(crate) fn typed_param(value: &Value) -> Param {
    match value {
        Value::Bool(b) => Param {
            value: ColumnData::I32(Some(i32::from(*b))),
            declared: "int".into(),
        },
        Value::Int(i) => match i32::try_from(*i) {
            Ok(i) => Param {
                value: ColumnData::I32(Some(i)),
                declared: "int".into(),
            },
            Err(_) => Param {
                value: ColumnData::I64(Some(*i)),
                declared: "bigint".into(),
            },
        },
        Value::Float(f) => Param {
            value: ColumnData::F64(Some(*f)),
            declared: "float".into(),
        },
        Value::Null => Param {
            value: ColumnData::String(None),
            declared: "varchar(max)".into(),
        },
        other => {
            let text = other.to_php_string().unwrap_or_default();
            text_param(text.as_bytes(), "varchar", 8000)
        }
    }
}

/// The parameter sqlsrv binds for a value of a DBAL type.
fn param(value: &Value, r#type: ParameterType) -> Result<Param, Diag> {
    Ok(match r#type {
        ParameterType::LargeObject => match read_stream(value).map_err(|_| restricted())? {
            Value::String(bytes) => Param {
                value: ColumnData::Binary(Some(Cow::Owned(bytes.as_bytes().to_vec()))),
                declared: "varbinary(max)".into(),
            },
            Value::Null => Param {
                value: ColumnData::Binary(None),
                declared: "varbinary(max)".into(),
            },
            _ => return Err(restricted()),
        },
        ParameterType::Binary => match value {
            Value::String(bytes) => text_param(bytes.as_bytes(), "varbinary", 8000),
            Value::Null => Param {
                value: ColumnData::Binary(None),
                declared: "varbinary(8000)".into(),
            },
            other => typed_param(other),
        },
        _ => typed_param(value),
    })
}

/// `07006`: a value the `LARGE_OBJECT` binding cannot take.
fn restricted() -> Diag {
    Diag::driver("07006", 0, "Restricted data type attribute violation")
}

/// `07002`: a placeholder without a value.
pub(crate) fn count_field_incorrect() -> Diag {
    Diag::driver("07002", 0, "COUNT field incorrect or syntax error")
}

/// `Doctrine\DBAL\Driver\SQLSrv\Statement`.
pub(super) struct Statement {
    conn: Arc<Handle>,
    sql: String,
    /// The bound values and types, by position.
    variables: BTreeMap<i64, (Value, ParameterType)>,
}

impl Statement {
    /// `sqlsrv_prepare()`: an empty SQL fails (`HY090`).
    pub(super) fn new(conn: Arc<Handle>, sql: &str) -> Result<Self, Exception> {
        if sql.is_empty() {
            return Err(error(&[Diag::manager(
                "HY090",
                "Invalid string or buffer length",
            )]));
        }
        let mut sql = sql.to_owned();
        // stripos($sql, 'INSERT INTO ') === 0
        if sql
            .get(..12)
            .is_some_and(|head| head.eq_ignore_ascii_case("INSERT INTO "))
        {
            sql.push_str(LAST_INSERT_ID_SQL);
        }
        Ok(Self {
            conn,
            sql,
            variables: BTreeMap::new(),
        })
    }

    pub(super) async fn execute_now(&self) -> Result<SqlSrvResult, Exception> {
        let converted = placeholders::convert(&self.sql, false);
        let mut params = Vec::with_capacity(converted.count);
        for position in 1..=converted.count {
            let Some((value, r#type)) = i64::try_from(position)
                .ok()
                .and_then(|position| self.variables.get(&position))
            else {
                return Err(error(&[count_field_incorrect()]));
            };
            params.push(param(value, *r#type).map_err(|diag| error(&[diag]))?);
        }
        let execution = self
            .conn
            .lock()
            .await
            .prep_exec(&converted.sql, params)
            .await
            .map_err(|diags| error(&diags))?;
        Ok(SqlSrvResult::new(execution.outcome))
    }
}

impl DriverStatement for Statement {
    fn bind_value(
        &mut self,
        param: &Key,
        value: Value,
        r#type: ParameterType,
    ) -> Result<(), Exception> {
        let Key::Int(param) = param else {
            return Err(Exception::new("AssertionError", "assert(is_int($param))").with_code(1));
        };
        self.variables.insert(*param, (value, r#type));
        Ok(())
    }

    fn execute(&mut self) -> BoxFuture<'_, Result<Box<dyn DriverResult>, Exception>> {
        self.conn
            .mode()
            .run(async move { Ok(Box::new(self.execute_now().await?) as Box<dyn DriverResult>) })
    }
}
