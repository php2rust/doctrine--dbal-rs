//! `Doctrine\DBAL\Driver\Mysqli\Statement`, over PHP's `mysqli_stmt`: a
//! statement prepared on the server, closed when it is dropped.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/Mysqli/Statement.php

use std::sync::{Arc, Mutex};

use mysql::Params;
use mysql::prelude::Queryable as _;
use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{Key, Value};

use super::exception::{self, SqlException};
use super::result::Result;
use super::{Mysqli, lock};
use crate::driver::blocking::blocking;
use crate::driver::pdo_mysql::{ColumnInfo, bound_string, row_values};
use crate::driver::{BoxFuture, Result as DriverResult, Statement as DriverStatement};
use crate::{Exception, ParameterType};

const PARAMETER_TYPE_STRING: u8 = b's';
const PARAMETER_TYPE_INTEGER: u8 = b'i';
const PARAMETER_TYPE_BINARY: u8 = b'b';

/// `Doctrine\DBAL\Driver\Mysqli\Statement`.
pub(super) struct Statement {
    connection: Arc<Mutex<Mysqli>>,
    /// The server's statement (closed on drop).
    stmt: Option<mysql::Statement>,
    /// `mysqli_stmt::$param_count`.
    param_count: usize,
    /// The types string of `bind_param()`, one character per parameter
    /// (PHP pads a string written past its end with spaces).
    types: Vec<u8>,
    /// `$boundValues`: the parameters from 1 to the parameter count, then
    /// the others in the order they were bound.
    bound_values: Vec<(i64, Value)>,
}

impl Statement {
    /// The statement can be only instantiated by its driver connection.
    pub(super) fn new(connection: Arc<Mutex<Mysqli>>, stmt: mysql::Statement) -> Self {
        let param_count = usize::from(stmt.num_params());
        let bound_values = (1..=i64::from(stmt.num_params()))
            .map(|parameter| (parameter, Value::Null))
            .collect();
        Self {
            connection,
            stmt: Some(stmt),
            param_count,
            types: vec![PARAMETER_TYPE_STRING; param_count],
            bound_values,
        }
    }

    /// `bindParameters()`: the values `bind_param()` binds, converted as
    /// mysqli converts them for their types.
    fn bind_parameters(&self) -> std::result::Result<Vec<mysql::Value>, Exception> {
        // `bindValue()` padded the types to every bound parameter, so
        // `$types[$parameter - 1]` is set for each.
        let types = &self.types;
        // `mysqli_stmt::bind_param($types, ...$values)`.
        if types.len() != self.bound_values.len() {
            return Err(Exception::new(
                "ArgumentCountError",
                "The number of elements in the type definition string must match the number of bind variables",
            ));
        }
        if types.len() != self.param_count {
            return Err(Exception::new(
                "ArgumentCountError",
                "The number of variables must match the number of parameters in the prepared statement",
            ));
        }
        let mut values = Vec::with_capacity(self.bound_values.len());
        for (index, (parameter, value)) in self.bound_values.iter().enumerate() {
            values.push(
                if types[index] == PARAMETER_TYPE_BINARY
                    && let Value::Resource(stream) = value
                {
                    // `bindParameters()` keeps a stream for `sendLongData()`,
                    // which sends it in chunks of 8192 bytes.
                    if php_value::stream::get_resource_type(stream) != "stream" {
                        return Err(exception::non_stream_resource_used_as_large_object(
                            *parameter,
                        ));
                    }
                    let mut data = Vec::new();
                    while !php_value::stream::feof(stream)? {
                        let Some(chunk) = php_value::stream::fread(stream, 8192)? else {
                            return Err(exception::failed_reading_stream_offset(*parameter));
                        };
                        data.extend_from_slice(chunk.as_bytes());
                    }
                    mysql::Value::Bytes(data)
                } else if value.is_null() {
                    mysql::Value::NULL
                } else if types[index] == PARAMETER_TYPE_INTEGER {
                    match value {
                        // mysqlnd sends a float that does not fit an int as
                        // its string.
                        Value::Float(f) if !fits_int(*f) => mysql::Value::Bytes(
                            php_value::numeric::float_to_string(*f).into_bytes(),
                        ),
                        _ => mysql::Value::Int(php_value::numeric::int_cast(value)),
                    }
                } else {
                    // A `LARGE_OBJECT` that is not a stream resource binds as
                    // a string (`PARAMETER_TYPE_BINARY` becomes `'s'`).
                    mysql::Value::Bytes(bound_string(value)?)
                },
            );
        }
        Ok(values)
    }

    /// `execute()`: runs the statement and reads its result
    /// (`mysqli_stmt::get_result()`).
    pub(super) fn execute_now(&self) -> std::result::Result<Box<dyn DriverResult>, Exception> {
        let values = if self.bound_values.is_empty() {
            Vec::new()
        } else {
            self.bind_parameters()?
        };
        let params = if values.is_empty() {
            Params::Empty
        } else {
            Params::Positional(values)
        };
        let Some(stmt) = &self.stmt else {
            return Err(Exception::new(Exception::UNSUPPORTED, "a closed statement"));
        };
        let mut native = lock(&self.connection);
        native.insert_id = 0;
        let mut result = native
            .connection
            .exec_iter(stmt, params)
            .map_err(|e| exception::statement_error(SqlException::from_mysql(&e, 2006)))?;
        let mut read = None;
        let mut insert_id = 0;
        while let Some(set) = result.iter() {
            let columns: Vec<ColumnInfo> = set
                .columns()
                .as_ref()
                .iter()
                .map(ColumnInfo::from)
                .collect();
            let affected_rows = set.affected_rows();
            let set_insert_id = set.last_insert_id().unwrap_or(0);
            let mut rows = std::collections::VecDeque::new();
            for row in set {
                let row = row
                    .map_err(|e| exception::statement_error(SqlException::from_mysql(&e, 2006)))?;
                if read.is_none() {
                    rows.push_back(row_values(row, &columns, true));
                }
            }
            if read.is_none() {
                insert_id = set_insert_id;
                read = Some((columns, rows, affected_rows));
            }
        }
        drop(result);
        native.insert_id = insert_id;
        drop(native);
        let (columns, rows, affected_rows) =
            read.unwrap_or((Vec::new(), std::collections::VecDeque::new(), 0));
        Ok(Box::new(Result::new(
            (!columns.is_empty()).then(|| columns.into_iter().map(|c| c.name).collect()),
            rows,
            i64::try_from(affected_rows).unwrap_or(i64::MAX),
        )))
    }
}

impl Drop for Statement {
    /// `__destruct()`: `mysqli_stmt::close()`.
    fn drop(&mut self) {
        if let Some(stmt) = self.stmt.take() {
            let _ = lock(&self.connection).connection.close(stmt);
        }
    }
}

/// `ZEND_DOUBLE_FITS_LONG()`.
#[expect(
    clippy::cast_precision_loss,
    reason = "PHP compares the float with the int limits as floats"
)]
fn fits_int(f: f64) -> bool {
    !(f >= i64::MAX as f64 || f < i64::MIN as f64)
}

/// `convertParameterType()`.
fn convert_parameter_type(r#type: ParameterType) -> u8 {
    match r#type {
        ParameterType::Null
        | ParameterType::String
        | ParameterType::Ascii
        | ParameterType::Binary => PARAMETER_TYPE_STRING,
        ParameterType::Integer | ParameterType::Boolean => PARAMETER_TYPE_INTEGER,
        ParameterType::LargeObject => PARAMETER_TYPE_BINARY,
    }
}

impl DriverStatement for Statement {
    fn bind_value(
        &mut self,
        param: &Key,
        value: Value,
        r#type: ParameterType,
    ) -> std::result::Result<(), Exception> {
        // `assert(is_int($param))` is off (`zend.assertions`, as in the
        // PHP the vectors come from): `$param - 1` refuses a name.
        let Key::Int(param) = param else {
            return Err(Exception::new(
                Exception::TYPE_ERROR,
                "Unsupported operand types: string - int",
            ));
        };
        let param = *param;
        // `$this->types[$param - 1] = ...`: PHP pads the string with
        // spaces up to the offset.
        if let Ok(index) = usize::try_from(param - 1) {
            if index >= self.types.len() {
                self.types.resize(index + 1, b' ');
            }
            self.types[index] = convert_parameter_type(r#type);
        }
        match self.bound_values.iter_mut().find(|(p, _)| *p == param) {
            Some((_, bound)) => *bound = value,
            None => self.bound_values.push((param, value)),
        }
        Ok(())
    }

    fn execute(&mut self) -> BoxFuture<'_, std::result::Result<Box<dyn DriverResult>, Exception>> {
        blocking(move || self.execute_now())
    }
}
