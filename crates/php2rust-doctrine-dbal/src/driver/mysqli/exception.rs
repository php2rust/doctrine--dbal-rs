//! The exceptions of the mysqli driver (`Doctrine\DBAL\Driver\Mysqli\Exception\*`).
//!
//! PHP's `mysqli_sql_exception` is here as mysqli throws it
//! (`MYSQLI_REPORT_ERROR | MYSQLI_REPORT_STRICT`, PHP's default): the
//! message, `SQLSTATE` and error number of the server or of mysqlnd.
//!
//! `NonStreamResourceUsedAsLargeObject` and `FailedReadingStreamOffset`
//! are raised for a stream bound as a `LARGE_OBJECT`. Rust values have no
//! PHP resources, so the driver binds every `LARGE_OBJECT` value as the
//! string it converts to (upstream's path for a value that is not a
//! resource) and never raises them; they are here for their messages.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/Mysqli/Exception/ConnectionError.php
//! Upstream: doctrine/dbal src/Driver/Mysqli/Exception/ConnectionFailed.php
//! Upstream: doctrine/dbal src/Driver/Mysqli/Exception/FailedReadingStreamOffset.php
//! Upstream: doctrine/dbal src/Driver/Mysqli/Exception/HostRequired.php
//! Upstream: doctrine/dbal src/Driver/Mysqli/Exception/InvalidCharset.php
//! Upstream: doctrine/dbal src/Driver/Mysqli/Exception/InvalidOption.php
//! Upstream: doctrine/dbal src/Driver/Mysqli/Exception/NonStreamResourceUsedAsLargeObject.php
//! Upstream: doctrine/dbal src/Driver/Mysqli/Exception/StatementError.php

use crate::Exception;

/// A `mysqli_sql_exception`: what mysqli reports for an error of the
/// server or of mysqlnd.
#[derive(Debug, Clone)]
pub struct SqlException {
    pub message: String,
    pub sqlstate: String,
    pub code: i64,
}

impl SqlException {
    /// The PHP exception itself, which becomes the driver exception's
    /// previous one.
    fn into_exception(self) -> Exception {
        Exception::driver(
            Exception::PHP_MYSQLI_SQL_EXCEPTION,
            self.message,
            Some(self.sqlstate),
            self.code,
        )
    }

    /// The `SQLSTATE`, error number and message of what the `mysql` crate
    /// returned, as mysqli reports them (`network_code` for a lost
    /// connection).
    pub(crate) fn from_mysql(error: &mysql::Error, network_code: i64) -> Self {
        let (sqlstate, code, message) = crate::driver::pdo_mysql::mysql_error(error, network_code);
        Self {
            message,
            sqlstate,
            code,
        }
    }
}

/// `upcast($exception)` of the classes that keep the exception's message,
/// `SQLSTATE` and code.
fn upcast(class: &'static str, exception: SqlException) -> Exception {
    Exception::driver(
        class,
        exception.message.clone(),
        Some(exception.sqlstate.clone()),
        exception.code,
    )
    .with_previous(exception.into_exception())
}

/// `ConnectionError::upcast($exception)`.
pub fn connection_error(exception: SqlException) -> Exception {
    upcast(Exception::MYSQLI_CONNECTION_ERROR, exception)
}

/// `ConnectionFailed::upcast($exception)`.
pub fn connection_failed(exception: SqlException) -> Exception {
    upcast(Exception::MYSQLI_CONNECTION_FAILED, exception)
}

/// `StatementError::upcast($exception)`.
pub fn statement_error(exception: SqlException) -> Exception {
    upcast(Exception::MYSQLI_STATEMENT_ERROR, exception)
}

/// `InvalidCharset::upcast($exception, $charset)`.
pub fn invalid_charset(exception: SqlException, charset: &str) -> Exception {
    Exception::driver(
        Exception::MYSQLI_INVALID_CHARSET,
        format!("Failed to set charset \"{charset}\": {}", exception.message),
        Some(exception.sqlstate.clone()),
        exception.code,
    )
    .with_previous(exception.into_exception())
}

/// `InvalidOption::fromOption($option, $value)`.
pub fn invalid_option(option: i64, value: &str) -> Exception {
    Exception::driver(
        Exception::MYSQLI_INVALID_OPTION,
        format!("Failed to set option {option} with value \"{value}\""),
        None,
        0,
    )
}

/// `HostRequired::forPersistentConnection()`.
pub fn host_required() -> Exception {
    Exception::driver(
        Exception::MYSQLI_HOST_REQUIRED,
        "The \"host\" parameter is required for a persistent connection",
        None,
        0,
    )
}

/// `NonStreamResourceUsedAsLargeObject::new($parameter)`.
pub fn non_stream_resource_used_as_large_object(parameter: i64) -> Exception {
    Exception::driver(
        Exception::MYSQLI_NON_STREAM_RESOURCE_USED_AS_LARGE_OBJECT,
        format!(
            "The resource passed as a LARGE_OBJECT parameter #{parameter} must be of type \"stream\""
        ),
        None,
        0,
    )
}

/// `FailedReadingStreamOffset::new($parameter)`.
pub fn failed_reading_stream_offset(parameter: i64) -> Exception {
    Exception::driver(
        Exception::MYSQLI_FAILED_READING_STREAM_OFFSET,
        format!("Failed reading the stream resource for parameter #{parameter}."),
        None,
        0,
    )
}
