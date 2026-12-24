//! Port of Doctrine\DBAL\Driver\API\OCI\ExceptionConverter.php
//! (`@internal`).
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/API/OCI/ExceptionConverter.php

use php2rs_compatibility_tools::value as php_value;

use super::ExceptionConverter as ExceptionConverterInterface;
use crate::{Exception, Query};

/// The Oracle exception converter: it reads the `ORA-` error number
/// (<http://www.dba-oracle.com/t_error_code_list.htm>).
#[derive(Debug, Clone, Copy, Default)]
pub struct ExceptionConverter;

impl ExceptionConverterInterface for ExceptionConverter {
    fn convert(&self, exception: Exception, query: Option<Query>) -> Exception {
        let class = match exception.code() {
            1 | 2299 | 38911 => Exception::UNIQUE_CONSTRAINT_VIOLATION_EXCEPTION,
            904 => Exception::INVALID_FIELD_NAME_EXCEPTION,
            918 | 960 => Exception::NON_UNIQUE_FIELD_NAME_EXCEPTION,
            923 => Exception::SYNTAX_ERROR_EXCEPTION,
            942 => Exception::TABLE_NOT_FOUND_EXCEPTION,
            955 => Exception::TABLE_EXISTS_EXCEPTION,
            1017 | 12545 => Exception::CONNECTION_EXCEPTION_DRIVER,
            1400 => Exception::NOT_NULL_CONSTRAINT_VIOLATION_EXCEPTION,
            1918 => Exception::DATABASE_DOES_NOT_EXIST,
            2091 => return transaction_rolled_back(*self, exception, query),
            2289 | 2443 | 4080 => Exception::DATABASE_OBJECT_NOT_FOUND_EXCEPTION,
            2266 | 2291 | 2292 => Exception::FOREIGN_KEY_CONSTRAINT_VIOLATION_EXCEPTION,
            _ => Exception::DRIVER_EXCEPTION,
        };
        Exception::driver_exception(class, exception, query)
    }
}

/// `ORA-02091`: the commit failed, and the second line of the message is
/// the error that rolled the transaction back.
fn transaction_rolled_back(
    converter: ExceptionConverter,
    exception: Exception,
    query: Option<Query>,
) -> Exception {
    let message = exception.message().to_string_lossy().into_owned();
    let Some((_, cause_error)) = message.split_once('\n') else {
        return Exception::new("AssertionError", "assert(count($lines) >= 2)").with_code(1);
    };
    let cause_code = cause_error
        .split_once(": ")
        .map_or(cause_error, |(code, _)| code);
    let code = php_value::ops::to_int(&php_value::Value::string(cause_code.replace("ORA-", "")));
    let sql_state = exception.sql_state().map(str::to_owned);
    let class = exception.class();
    let cause = Exception::driver(class, cause_error, sql_state, code).with_previous(exception);
    let why = converter.convert(cause, query.clone());
    Exception::driver_exception(Exception::TRANSACTION_ROLLED_BACK, why, query)
}
