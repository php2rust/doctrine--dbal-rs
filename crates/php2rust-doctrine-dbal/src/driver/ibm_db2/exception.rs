//! `Doctrine\DBAL\Driver\IBMDB2\Exception\*`.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/IBMDB2/Exception/CannotCopyStreamToStream.php src/Driver/IBMDB2/Exception/CannotCreateTemporaryFile.php src/Driver/IBMDB2/Exception/ConnectionError.php src/Driver/IBMDB2/Exception/ConnectionFailed.php src/Driver/IBMDB2/Exception/Factory.php src/Driver/IBMDB2/Exception/PrepareFailed.php src/Driver/IBMDB2/Exception/StatementError.php

use super::cli::CliError;
use crate::Exception;

/// `Factory::create($message, ...)`: the code is the negated number of
/// the message's ` SQL<number>N `, or 0.
pub(crate) fn code(message: &str) -> i64 {
    let bytes = message.as_bytes();
    let mut start = 0;
    while let Some(found) = message[start..].find(" SQL") {
        let digits_from = start + found + 4;
        let digits = bytes[digits_from..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        let after = digits_from + digits;
        if digits > 0 && bytes.get(after) == Some(&b'N') && bytes.get(after + 1) == Some(&b' ') {
            // `(int) $matches[1]` saturates as PHP's integer conversion does.
            let number = message[digits_from..after]
                .parse::<i64>()
                .unwrap_or(i64::MAX);
            return -number;
        }
        start = start + found + 1;
    }
    0
}

fn create(class: &'static str, message: String, sql_state: String) -> Exception {
    let code = code(&message);
    Exception::driver(class, message, Some(sql_state), code)
}

/// `ConnectionError::new($connection)`: `db2_conn_errormsg()` and
/// `db2_conn_error()` of the connection.
pub(crate) fn connection_error(error: &CliError) -> Exception {
    create(
        Exception::IBMDB2_CONNECTION_ERROR,
        error.message.clone(),
        error.state.clone(),
    )
}

/// `ConnectionFailed::new()`: the latest connection error, with its
/// `SQLCODE`.
pub(crate) fn connection_failed(error: &CliError) -> Exception {
    create(
        Exception::IBMDB2_CONNECTION_FAILED,
        error.with_sqlcode(),
        error.state.clone(),
    )
}

/// `StatementError::new($stmt)`: `db2_stmt_errormsg($stmt)` and
/// `db2_stmt_error($stmt)`.
pub(crate) fn statement_error(message: String, sql_state: String) -> Exception {
    create(Exception::IBMDB2_STATEMENT_ERROR, message, sql_state)
}

/// `StatementError::new()` (after `db2_exec()`): the latest statement
/// error, with its `SQLCODE`.
pub(crate) fn last_statement_error(error: &CliError) -> Exception {
    statement_error(error.with_sqlcode(), error.state.clone())
}

/// `PrepareFailed::new(error_get_last())`: the warning of `db2_prepare()`.
pub(crate) fn prepare_failed() -> Exception {
    Exception::driver(
        Exception::IBMDB2_PREPARE_FAILED,
        "db2_prepare(): Statement Prepare Failed",
        None,
        0,
    )
}

/// `CannotCopyStreamToStream::new(error_get_last())`. (The value of a
/// stream is read into memory, not copied to a temporary file, so there is
/// no `CannotCreateTemporaryFile`.)
pub(crate) fn cannot_copy_stream_to_stream(error: Option<&str>) -> Exception {
    let mut message = "Could not copy source stream to temporary file".to_owned();
    if let Some(error) = error {
        message.push_str(": ");
        message.push_str(error);
    }
    Exception::driver(
        Exception::IBMDB2_CANNOT_COPY_STREAM_TO_STREAM,
        message,
        None,
        0,
    )
}

#[cfg(test)]
mod tests {
    use super::code;

    #[test]
    fn factory_reads_the_sqlcode() {
        assert_eq!(
            code(
                "[IBM][CLI Driver][DB2/LINUXX8664] SQL0204N  \"X\" is an undefined name.  SQLSTATE=42704"
            ),
            -204
        );
        assert_eq!(
            code("[IBM][CLI Driver] CLI0125E  Function sequence error."),
            0
        );
        assert_eq!(code("SQL0204N at the start"), 0);
        assert_eq!(code(""), 0);
    }
}
