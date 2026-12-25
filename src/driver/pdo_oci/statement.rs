//! `Doctrine\DBAL\Driver\PDO\Statement` on a `pdo_oci` `PDOStatement`.
//!
//! PDO names each positional placeholder (`:pdo1`...). A value binds as
//! text by its `PDO::PARAM_*` type: `PARAM_NULL` and `PARAM_STR` PHP's
//! string of the value, `PARAM_INT` a bool as `1` or `0`, `PARAM_BOOL` the
//! value's truth as `1` or `0`; `''` is `NULL`. `PARAM_LOB` (`BINARY`,
//! `LARGE_OBJECT`) binds an empty `BLOB` locator: a query fails
//! (`ORA-24374`), another statement stores the empty `BLOB` and then reads
//! a stream bound to it; a value that is neither a stream nor null is a
//! `TypeError` once the statement ran.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PDO/Statement.php

use std::convert::Infallible;
use std::sync::Arc;

use php2rs_compatibility_tools::value::{Key, Value};

use super::result::Result as PdoResult;
use super::{Pdo, pdo_error, statement_error};
use crate::driver::abstract_oracle_driver::oci_client::{Bind, OciCall, OciError, Prepared};
use crate::driver::blocking::blocking;
use crate::driver::{BoxFuture, Result as DriverResult, Statement as DriverStatement};
use crate::sql::{Parser, Visitor};
use crate::{Exception, ParameterType};

/// PDO's rewrite of positional placeholders to `:pdo<n>`.
#[derive(Default)]
struct NamePositional {
    sql: Vec<u8>,
    count: usize,
}

impl Visitor for NamePositional {
    type Error = Infallible;

    fn accept_positional_parameter(&mut self, _sql: &[u8]) -> Result<(), Self::Error> {
        self.count += 1;
        self.sql
            .extend_from_slice(format!(":pdo{}", self.count).as_bytes());
        Ok(())
    }

    fn accept_named_parameter(&mut self, sql: &[u8]) -> Result<(), Self::Error> {
        self.sql.extend_from_slice(sql);
        Ok(())
    }

    fn accept_other(&mut self, sql: &[u8]) -> Result<(), Self::Error> {
        self.sql.extend_from_slice(sql);
        Ok(())
    }
}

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

/// The value `pdo_oci` binds for a value of a DBAL type.
fn bind(value: &Value, r#type: ParameterType) -> Result<Bind, Exception> {
    let flag = |truth: bool| Bind::Text(if truth { b"1" } else { b"0" }.to_vec());
    Ok(match r#type {
        ParameterType::Binary | ParameterType::LargeObject => Bind::EmptyLob,
        _ if value.is_null() => Bind::Null,
        ParameterType::Boolean => flag(value.is_truthy()),
        ParameterType::Integer => match value {
            Value::Bool(truth) => flag(*truth),
            other => Bind::Text(bound_string(other)?),
        },
        _ => Bind::Text(bound_string(value)?),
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

/// `ORA-01036` of binding an unknown variable.
fn unrecognized(variable: &str) -> OciError {
    OciError::ora(
        1_036,
        &format!("ORA-01036: unrecognized bind variable {variable} passed to the bind call"),
        OciCall::Bind,
    )
}

/// A bound parameter: its upper-case name, what binds, and the value of a
/// `PDO::PARAM_LOB`.
struct Bound {
    name: String,
    bind: Bind,
    lob: Option<Value>,
}

/// `Doctrine\DBAL\Driver\PDO\Statement`.
pub(super) struct Statement {
    pdo: Arc<Pdo>,
    sql: String,
    prepared: Prepared,
    /// The positional placeholders PDO named.
    positional: usize,
    bound: Vec<Bound>,
}

impl Statement {
    /// `PDO::prepare()`: the placeholders named, then `OCIStmtPrepare`.
    pub(super) fn new(pdo: Arc<Pdo>, sql: &str) -> Result<Self, Exception> {
        let mut visitor = NamePositional::default();
        let Ok(()) = Parser::new(false).parse(sql.as_bytes(), &mut visitor);
        let sql = String::from_utf8_lossy(&visitor.sql).into_owned();
        let prepared = pdo
            .lock()
            .client
            .prepare(&sql)
            .map_err(|e| pdo_error(&e, "OCIStmtPrepare", "oci_driver.c:276"))?;
        Ok(Self {
            pdo,
            sql,
            prepared,
            positional: visitor.count,
            bound: Vec::new(),
        })
    }

    pub(super) fn execute_now(&self) -> Result<PdoResult, Exception> {
        let has_lob = self.bound.iter().any(|bound| bound.lob.is_some());
        if has_lob && self.prepared.is_query {
            return Err(statement_error(&OciError::ora(
                24_374,
                "ORA-24374: define not done before fetch or execute and fetch",
                OciCall::Execute,
            )));
        }
        let binds: Vec<(String, Bind)> = self
            .bound
            .iter()
            .map(|bound| (bound.name.clone(), bound.bind.clone()))
            .collect();
        let executed = {
            let mut state = self.pdo.lock();
            let commit = !state.in_transaction;
            state
                .client
                .execute(&self.sql, &binds, commit)
                .map_err(|e| statement_error(&e))?
        };
        // The statement ran: a stream is written to the bound locator, any
        // other value is refused.
        for value in self.bound.iter().filter_map(|bound| bound.lob.as_ref()) {
            match value {
                Value::Null => {}
                Value::Resource(_) => {
                    crate::driver::pdo_lob_stream(value)?;
                }
                _ => {
                    return Err(Exception::new(
                        Exception::TYPE_ERROR,
                        "PDOStatement::execute(): supplied argument is not a valid stream resource",
                    ));
                }
            }
        }
        Ok(PdoResult::new(executed, self.pdo.case()))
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
            Key::Int(position) => {
                if *position < 1 {
                    return Err(Exception::new(
                        Exception::VALUE_ERROR,
                        "PDOStatement::bindValue(): Argument #1 ($param) must be greater than or equal to 1",
                    ));
                }
                let index = usize::try_from(*position - 1).unwrap_or(usize::MAX);
                if self.positional > 0 {
                    if index >= self.positional {
                        return Err(not_defined());
                    }
                    format!("PDO{position}")
                } else {
                    match self.prepared.names.get(index) {
                        Some(name) => name.clone(),
                        None => {
                            return Err(pdo_error(
                                &unrecognized(&position.to_string()),
                                "OCIBindByPos",
                                "oci_statement.c:363",
                            ));
                        }
                    }
                }
            }
            Key::Str(name) => {
                if self.positional > 0 {
                    return Err(not_defined());
                }
                let mut name = name.to_string_lossy().into_owned();
                if !name.starts_with(':') {
                    name.insert(0, ':');
                }
                let upper = name[1..].to_ascii_uppercase();
                if !self.prepared.names.contains(&upper) {
                    return Err(pdo_error(
                        &unrecognized(&name),
                        "OCIBindByName",
                        "oci_statement.c:357",
                    ));
                }
                upper
            }
        };
        let lob = matches!(r#type, ParameterType::Binary | ParameterType::LargeObject)
            .then(|| value.clone());
        let bind = self::bind(&value, r#type)?;
        self.bound.retain(|bound| bound.name != name);
        self.bound.push(Bound { name, bind, lob });
        Ok(())
    }

    fn execute(&mut self) -> BoxFuture<'_, Result<Box<dyn DriverResult>, Exception>> {
        blocking(move || Ok(Box::new(self.execute_now()?) as Box<dyn DriverResult>))
    }
}
