//! `Doctrine\DBAL\Driver\SQLite3\Exception`, and PHP's `SQLite3Exception`
//! as the `SQLite3` extension throws it (exceptions enabled): the result
//! code of `sqlite3_errcode()` (the primary one) and a message.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/SQLite3/Exception.php

use crate::Exception;

/// `new \SQLite3Exception($message, $code)`.
pub(super) fn sqlite3_exception(code: i64, message: impl Into<String>) -> Exception {
    Exception::new(Exception::PHP_SQLITE3_EXCEPTION, message.into()).with_code(code)
}

/// `Exception::new($exception)`: the message and code of the exception,
/// which becomes the previous one.
pub(super) fn new(exception: Exception) -> Exception {
    Exception::driver(
        Exception::SQLITE3_EXCEPTION,
        exception.message().clone(),
        None,
        exception.code(),
    )
    .with_previous(exception)
}

/// `new Exception($message)`.
pub(super) fn message(message: &str) -> Exception {
    Exception::driver(Exception::SQLITE3_EXCEPTION, message, None, 0)
}

/// The primary result code and the message of a `SQLite` error
/// (`sqlite3_errcode()` and `sqlite3_errmsg()`).
pub(super) fn sqlite_error(error: &rusqlite::Error) -> (i64, String) {
    match error {
        rusqlite::Error::SqliteFailure(failure, message) => (
            i64::from(failure.extended_code & 0xff),
            message.clone().unwrap_or_else(|| failure.to_string()),
        ),
        rusqlite::Error::SqlInputError { error, msg, .. } => {
            (i64::from(error.extended_code & 0xff), msg.clone())
        }
        other => (1, other.to_string()),
    }
}

/// The `SQLite3Exception` of a failed call: `"<prefix>: <message>"`, or
/// only the message without a prefix (`exec()`).
pub(super) fn failed(prefix: Option<&str>, error: &rusqlite::Error) -> Exception {
    let (code, message) = sqlite_error(error);
    match prefix {
        Some(prefix) => sqlite3_exception(code, format!("{prefix}: {message}")),
        None => sqlite3_exception(code, message),
    }
}
