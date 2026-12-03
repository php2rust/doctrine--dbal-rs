//! Port of Doctrine\DBAL\Driver\API\SQLSrv\ExceptionConverter.php
//! (`@internal`).
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/API/SQLSrv/ExceptionConverter.php

use super::ExceptionConverter as ExceptionConverterInterface;
use crate::{Exception, Query};

/// The SQL Server exception converter: it reads the error number
/// (<https://docs.microsoft.com/en-us/sql/relational-databases/errors-events/database-engine-events-and-errors>).
#[derive(Debug, Clone, Copy, Default)]
pub struct ExceptionConverter;

impl ExceptionConverterInterface for ExceptionConverter {
    fn convert(&self, exception: Exception, query: Option<Query>) -> Exception {
        let class = match exception.code() {
            102 => Exception::SYNTAX_ERROR_EXCEPTION,
            207 => Exception::INVALID_FIELD_NAME_EXCEPTION,
            208 => Exception::TABLE_NOT_FOUND_EXCEPTION,
            209 => Exception::NON_UNIQUE_FIELD_NAME_EXCEPTION,
            515 => Exception::NOT_NULL_CONSTRAINT_VIOLATION_EXCEPTION,
            547 | 4712 => Exception::FOREIGN_KEY_CONSTRAINT_VIOLATION_EXCEPTION,
            2601 | 2627 => Exception::UNIQUE_CONSTRAINT_VIOLATION_EXCEPTION,
            2714 => Exception::TABLE_EXISTS_EXCEPTION,
            3701 | 15151 => Exception::DATABASE_OBJECT_NOT_FOUND_EXCEPTION,
            11001 | 18456 => Exception::CONNECTION_EXCEPTION_DRIVER,
            _ => Exception::DRIVER_EXCEPTION,
        };
        Exception::driver_exception(class, exception, query)
    }
}
