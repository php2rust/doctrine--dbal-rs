//! Port of Doctrine\DBAL\Driver\API\IBMDB2\ExceptionConverter.php
//! (`@internal`).
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/API/IBMDB2/ExceptionConverter.php

use super::ExceptionConverter as ExceptionConverterInterface;
use crate::{Exception, Query};

/// The Db2 exception converter: it reads the `SQLCODE` of the error
/// (<https://www.ibm.com/docs/en/db2/11.5?topic=messages-sql>).
#[derive(Debug, Clone, Copy, Default)]
pub struct ExceptionConverter;

impl ExceptionConverterInterface for ExceptionConverter {
    fn convert(&self, exception: Exception, query: Option<Query>) -> Exception {
        let class = match exception.code() {
            -104 => Exception::SYNTAX_ERROR_EXCEPTION,
            -203 => Exception::NON_UNIQUE_FIELD_NAME_EXCEPTION,
            -204 => Exception::TABLE_NOT_FOUND_EXCEPTION,
            -206 => Exception::INVALID_FIELD_NAME_EXCEPTION,
            -407 => Exception::NOT_NULL_CONSTRAINT_VIOLATION_EXCEPTION,
            -530 | -531 | -532 | -20356 => Exception::FOREIGN_KEY_CONSTRAINT_VIOLATION_EXCEPTION,
            -601 => Exception::TABLE_EXISTS_EXCEPTION,
            -803 => Exception::UNIQUE_CONSTRAINT_VIOLATION_EXCEPTION,
            -1336 | -30082 => Exception::CONNECTION_EXCEPTION_DRIVER,
            _ => Exception::DRIVER_EXCEPTION,
        };
        Exception::driver_exception(class, exception, query)
    }
}
