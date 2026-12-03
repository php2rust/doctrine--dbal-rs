//! `Doctrine\DBAL\Driver\OCI8\Exception\*`.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/OCI8/Exception/ConnectionFailed.php src/Driver/OCI8/Exception/Error.php src/Driver/OCI8/Exception/InvalidConfiguration.php src/Driver/OCI8/Exception/NonTerminatedStringLiteral.php src/Driver/OCI8/Exception/UnknownParameterIndex.php

use crate::Exception;
use crate::driver::abstract_oracle_driver::oci_client::OciError;

/// `ConnectionFailed::new()`: `oci_error()` after `oci_connect()` failed.
pub(crate) fn connection_failed(error: &OciError) -> Exception {
    Exception::driver(
        Exception::OCI8_CONNECTION_FAILED,
        error.message.as_str(),
        None,
        error.code,
    )
}

/// `Error::new($resource)`: `oci_error()` of the connection or statement.
pub(crate) fn error(error: &OciError) -> Exception {
    Exception::driver(
        Exception::OCI8_ERROR,
        error.message.as_str(),
        None,
        error.code,
    )
}

/// `InvalidConfiguration::forPersistentAndExclusive()`.
pub(crate) fn for_persistent_and_exclusive() -> Exception {
    Exception::driver(
        Exception::OCI8_INVALID_CONFIGURATION,
        "The \"persistent\" parameter and the \"exclusive\" driver option are mutually exclusive",
        None,
        0,
    )
}

/// `NonTerminatedStringLiteral::new($offset)`.
pub fn non_terminated_string_literal(offset: i64) -> Exception {
    Exception::driver(
        Exception::OCI8_NON_TERMINATED_STRING_LITERAL,
        format!(
            "The statement contains non-terminated string literal starting at offset {offset}."
        ),
        None,
        0,
    )
}

/// `UnknownParameterIndex::new($index)`.
pub(crate) fn unknown_parameter_index(index: i64) -> Exception {
    Exception::driver(
        Exception::OCI8_UNKNOWN_PARAMETER_INDEX,
        format!("Could not find variable mapping with index {index}, in the SQL statement"),
        None,
        0,
    )
}
