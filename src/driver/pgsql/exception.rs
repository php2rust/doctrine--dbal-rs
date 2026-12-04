//! `Doctrine\DBAL\Driver\PgSQL\Exception` and its `UnexpectedValue` and
//! `UnknownParameter` exceptions.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PgSQL/Exception.php src/Driver/PgSQL/Exception/UnexpectedValue.php src/Driver/PgSQL/Exception/UnknownParameter.php

use crate::Exception;
use crate::driver::pdo_pgsql::libpq::PgError;
use crate::driver::pdo_pgsql::trim_message;

/// `Exception::fromResult($result)`: the primary message of the error and
/// its `SQLSTATE`. An error of libpq itself has no result:
/// `new Exception(pg_last_error())`.
pub(super) fn from_error(error: &PgError) -> Exception {
    match &error.primary {
        Some(primary) => Exception::driver(
            Exception::PGSQL_EXCEPTION,
            primary.clone(),
            error.sql_state.clone(),
            0,
        ),
        None => last_error(&error.message),
    }
}

/// `new Exception(pg_last_error($connection))`.
pub(super) fn last_error(message: &str) -> Exception {
    Exception::driver(Exception::PGSQL_EXCEPTION, trim_message(message), None, 0)
}

/// `pg_connect()` failing: the `ErrorException` of its warning, wrapped
/// with `SQLSTATE` 08006.
pub(super) fn connect_failed(error: &PgError) -> Exception {
    let message = format!(
        "pg_connect(): Unable to connect to PostgreSQL server: {}",
        trim_message(&error.message)
    );
    let warning = Exception::new("ErrorException", message.clone());
    Exception::driver(
        Exception::PGSQL_EXCEPTION,
        message,
        Some("08006".to_owned()),
        0,
    )
    .with_previous(warning)
}

/// `UnexpectedValue::new($value, $type)`.
pub(super) fn unexpected_value(value: &[u8], r#type: &str) -> Exception {
    Exception::driver(
        Exception::PGSQL_UNEXPECTED_VALUE,
        format!(
            "Unexpected value \"{}\" of type \"{type}\" returned by Postgres",
            String::from_utf8_lossy(value)
        ),
        None,
        0,
    )
}

/// `UnknownParameter::new($param)`.
pub(super) fn unknown_parameter(param: &str) -> Exception {
    Exception::driver(
        Exception::PGSQL_UNKNOWN_PARAMETER,
        format!("Could not find parameter {param} in the SQL statement"),
        None,
        0,
    )
}
