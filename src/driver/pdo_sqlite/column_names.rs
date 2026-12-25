//! The column names of a statement as `SQLite` has them: bytes. SQL is
//! UTF-8 here, but a database file of another program can have names that
//! are not, and rusqlite, which gives them as `&str`, panics on such a name.
//!
//! This is `unsafe` code: the `SQLite` C API through `rusqlite::ffi`, the
//! bindings that rusqlite itself uses. rusqlite does not give the pointer of
//! its statement, so the names are read from a second one.
//!
//! Upstream: none

#![allow(unsafe_code)]

use std::ffi::{CStr, c_int};
use std::ptr;

use php2rs_compatibility_tools::value::PhpString;
use rusqlite::ffi;

/// A prepared statement, finalized when it is dropped.
struct Statement(*mut ffi::sqlite3_stmt);

impl Drop for Statement {
    fn drop(&mut self) {
        // SAFETY: the pointer is from `sqlite3_prepare_v2()` (null is
        // allowed), and nothing uses it after this.
        unsafe { ffi::sqlite3_finalize(self.0) };
    }
}

/// `sqlite3_column_name()` of each column of the first statement of `sql`.
pub(crate) fn column_names(
    connection: &rusqlite::Connection,
    sql: &str,
) -> Result<Vec<PhpString>, rusqlite::Error> {
    let mut rest = sql;
    while !rest.is_empty() {
        let length = c_int::try_from(rest.len()).map_err(|_| {
            rusqlite::Error::SqliteFailure(ffi::Error::new(ffi::SQLITE_TOOBIG), None)
        })?;
        let mut statement = Statement(ptr::null_mut());
        let mut tail = ptr::null();
        // SAFETY: the connection is open while it is borrowed and stays on
        // this thread, `rest` is `length` bytes long, and both results are
        // written to live variables.
        let (code, read) = unsafe {
            let start = rest.as_ptr().cast();
            let code = ffi::sqlite3_prepare_v2(
                connection.handle(),
                start,
                length,
                &raw mut statement.0,
                &raw mut tail,
            );
            // SQLite sets the tail inside the text, or leaves it null.
            let read = if tail.is_null() {
                0
            } else {
                usize::try_from(tail.offset_from(start)).unwrap_or(0)
            };
            (code, read)
        };
        if code != ffi::SQLITE_OK {
            return Err(rusqlite::Error::SqliteFailure(ffi::Error::new(code), None));
        }
        if !statement.0.is_null() {
            return names(&statement);
        }
        // Only a comment or white space: the next statement.
        rest = match rest.get(read..) {
            Some(next) if read > 0 => next,
            _ => "",
        };
    }
    Ok(Vec::new())
}

fn names(statement: &Statement) -> Result<Vec<PhpString>, rusqlite::Error> {
    // SAFETY: the statement is prepared and not null.
    let count = unsafe { ffi::sqlite3_column_count(statement.0) };
    (0..count)
        .map(|index| {
            // SAFETY: the index is below the column count. The name is null
            // or a C string that is valid until the next call for this
            // statement; it is copied before that.
            unsafe {
                let name = ffi::sqlite3_column_name(statement.0, index);
                if name.is_null() {
                    // Out of memory.
                    let error = ffi::Error::new(ffi::SQLITE_NOMEM);
                    return Err(rusqlite::Error::SqliteFailure(error, None));
                }
                Ok(PhpString::from(CStr::from_ptr(name).to_bytes()))
            }
        })
        .collect()
}
