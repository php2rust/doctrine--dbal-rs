//! `Doctrine\DBAL\Driver\SQLSrv\Exception\Error`.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/SQLSrv/Exception/Error.php

use std::fmt::Write as _;

use crate::Exception;
use crate::driver::abstract_sqlserver_driver::odbc::Diag;

/// `Error::new()`: each record of `sqlsrv_errors(SQLSRV_ERR_ERRORS)` as
/// `SQLSTATE [<state>, <code>]: <message>`, one per line; the `SQLSTATE`
/// of the first record and the first code that is not 0.
pub(crate) fn error(diags: &[Diag]) -> Exception {
    let mut message = String::new();
    let mut sql_state = None;
    let mut code = 0;
    for diag in diags {
        let _ = writeln!(
            message,
            "SQLSTATE [{}, {}]: {}",
            diag.sql_state, diag.code, diag.message
        );
        sql_state.get_or_insert_with(|| diag.sql_state.clone());
        if code == 0 {
            code = diag.code;
        }
    }
    if message.is_empty() {
        "SQL Server error occurred but no error message was retrieved from driver."
            .clone_into(&mut message);
    }
    Exception::driver(Exception::SQLSRV_ERROR, message.trim_end(), sql_state, code)
}
