//! The sqlite3 driver (`Doctrine\DBAL\Driver\SQLite3\Driver`), on
//! rusqlite: what PHP 8.4's `SQLite3` extension gives DBAL, as recorded
//! from PHP (`tests/data/sqlite3.json`, `scripts/record.sh dbal-sqlite3`).
//!
//! - `SQLite3::query()` and `SQLite3Stmt::execute()` step the first
//!   statement of the SQL once and reset it; each fetch steps it again
//!   from the start, so a fetch on a statement that changes data runs it
//!   again, and a fetch after the last row (`false`) starts the rows over.
//!   The port reads all rows of a run on the first fetch after a reset.
//! - Errors are `SQLite3Exception`s with `sqlite3_errcode()` as their code:
//!   `Unable to prepare statement: <message>`, `Unable to execute
//!   statement: <message>`, `Unable to bind parameter number <n>` (bound
//!   when the statement executes), and the bare message for `exec()`. The
//!   driver wraps them in its `Exception`, except an error of a fetch.
//! - Text values are read as C strings (to the first NUL byte); blobs in
//!   full.
//! - `lastInsertId()` is an int; `rowCount()` is `changes()` after the
//!   first step.
//! - Foreign keys are off, defensive mode is on (`sqlite3.defensive`), and
//!   there is no busy timeout, as in PHP. `SQLite`'s math functions are
//!   there, as in PHP's `SQLite`.
//!
//! What the port does not do: an empty or whitespace-only statement
//! prepares nothing (PHP: `false` for an empty one, which fails DBAL's
//! `assert()`); a fetch reads the rows of a run all at once, so an error
//! after the first rows of a run comes on the first fetch.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/SQLite3/Driver.php

mod connection;
mod exception;
mod result;
mod statement;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};
use rusqlite::config::DbConfig;
use rusqlite::fallible_iterator::FallibleIterator as _;
use rusqlite::types::ValueRef;
use rusqlite::{Batch, OpenFlags};

use super::api::ExceptionConverter;
use super::pdo_sqlite::{Bound, column_names, math_functions};
use super::{
    AbstractSQLiteDriver, BoxFuture, Connection as DriverConnection, Driver as DriverInterface,
    NativeConnection, PlatformBox,
};
use crate::driver::blocking::blocking;
use crate::{Exception, ServerVersionProvider};

/// `$nativeConnection instanceof \SQLite3`: whether a native connection
/// is the one this driver's connections return.
pub fn is_sqlite3(native_connection: &NativeConnection) -> bool {
    native_connection.is::<Mutex<Sqlite3>>()
}

/// PHP's `SQLite3` object: the `SQLite` connection.
pub struct Sqlite3 {
    connection: rusqlite::Connection,
}

impl Sqlite3 {
    /// The rusqlite connection.
    pub fn connection(&self) -> &rusqlite::Connection {
        &self.connection
    }
}

/// The connection, for one call. No lock is held across an await.
#[expect(
    clippy::disallowed_methods,
    reason = "keeps the state of a lock poisoned by a panic elsewhere: PHP has no locks to poison"
)]
fn lock(native: &Mutex<Sqlite3>) -> MutexGuard<'_, Sqlite3> {
    native.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `Doctrine\DBAL\Driver\SQLite3\Driver`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Driver;

impl Driver {
    pub const CLASS: &'static str = "Doctrine\\DBAL\\Driver\\SQLite3\\Driver";

    pub fn new() -> Self {
        Self
    }
}

impl AbstractSQLiteDriver for Driver {}

/// `$params[$key] ?? null`, when it is not null.
fn isset<'a>(params: &'a PhpArray, key: &str) -> Option<&'a Value> {
    params.get(&Key::from(key)).filter(|value| !value.is_null())
}

/// `new SQLite3($filename)` and `enableExceptions(true)`.
fn open(filename: &[u8]) -> Result<rusqlite::Connection, Exception> {
    let path = php_value::path::to_path(filename).ok_or_else(|| {
        Exception::new(
            Exception::UNSUPPORTED,
            "a path that this system cannot name",
        )
    })?;
    // `new SQLite3()`: READWRITE | CREATE; a failure is a plain
    // `\Exception` with code 0.
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let open_error = |e: &rusqlite::Error| {
        let (_, message) = exception::sqlite_error(e);
        // rusqlite appends `: <path>` to `sqlite3_errmsg()`; PHP does not.
        let suffix = format!(": {}", path.to_string_lossy());
        let message = message.strip_suffix(&suffix).unwrap_or(&message);
        exception::new(Exception::new(
            "Exception",
            format!("Unable to open database: {message}"),
        ))
    };
    let connection =
        rusqlite::Connection::open_with_flags(&path, flags).map_err(|e| open_error(&e))?;
    // No busy timeout (rusqlite sets 5 seconds).
    connection
        .busy_timeout(Duration::ZERO)
        .map_err(|e| open_error(&e))?;
    // `sqlite3.defensive` is on by default.
    connection
        .set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)
        .map_err(|e| open_error(&e))?;
    // PHP's SQLite enforces no foreign keys; rusqlite's bundled SQLite is
    // built to enforce them (`SQLITE_DEFAULT_FOREIGN_KEYS=1`).
    connection
        .execute_batch("PRAGMA foreign_keys = OFF")
        .map_err(|e| open_error(&e))?;
    math_functions::register(&connection)
        .map_err(|(code, message)| exception::new(exception::sqlite3_exception(code, message)))?;
    Ok(connection)
}

impl DriverInterface for Driver {
    fn class(&self) -> &str {
        Self::CLASS
    }

    fn connect<'a>(
        &'a self,
        params: &'a PhpArray,
    ) -> BoxFuture<'a, Result<Arc<dyn DriverConnection>, Exception>> {
        blocking(move || {
            let is_memory = isset(params, "memory").is_some_and(Value::is_truthy);

            let filename: Vec<u8> = if let Some(path) = isset(params, "path") {
                if is_memory {
                    return Err(exception::message(
                        "Invalid connection settings: specifying both parameters \"path\" and \"memory\" is ambiguous.",
                    ));
                }
                path.to_php_string()
                    .ok_or_else(|| {
                        Exception::new(Exception::UNSUPPORTED, "a path that is not a string")
                    })?
                    .as_bytes()
                    .to_vec()
            } else if is_memory {
                b":memory:".to_vec()
            } else {
                return Err(exception::message(
                    "Invalid connection settings: specify either the \"path\" or the \"memory\" parameter for SQLite3.",
                ));
            };

            let connection = open(&filename)?;

            Ok(
                Arc::new(connection::Connection::new(Arc::new(Mutex::new(Sqlite3 {
                    connection,
                })))) as Arc<dyn DriverConnection>,
            )
        })
    }

    fn get_database_platform<'a>(
        &'a self,
        _version_provider: &'a dyn ServerVersionProvider,
    ) -> BoxFuture<'a, Result<PlatformBox, Exception>> {
        Box::pin(async move { Ok(self.sqlite_database_platform()) })
    }

    fn get_exception_converter(&self) -> Arc<dyn ExceptionConverter> {
        self.sqlite_exception_converter()
    }
}

/// A statement as `SQLite3::prepare()` gives it: the SQL, and what the
/// first statement of it has.
#[derive(Clone)]
struct Prepared {
    sql: String,
    parameter_count: usize,
    /// The named parameters (`:name`) and their indexes.
    names: Vec<(Vec<u8>, usize)>,
    columns: Vec<PhpString>,
}

/// `sqlite3_prepare_v2()` of the first statement of `sql`.
fn first_statement<'c>(
    connection: &'c rusqlite::Connection,
    sql: &str,
) -> Result<Option<rusqlite::Statement<'c>>, rusqlite::Error> {
    Batch::new(connection, sql).next()
}

/// `SQLite3::prepare($sql)`: `None` for an empty SQL (`false`).
fn prepare(connection: &rusqlite::Connection, sql: &str) -> Result<Option<Prepared>, Exception> {
    if sql.is_empty() {
        return Ok(None);
    }
    let statement = first_statement(connection, sql)
        .map_err(|e| exception::failed(Some("Unable to prepare statement"), &e))?;
    let prepared = match statement {
        Some(statement) => {
            let parameter_count = statement.parameter_count();
            let names = (1..=parameter_count)
                .filter_map(|index| {
                    statement
                        .parameter_name(index)
                        .map(|name| (name.as_bytes().to_vec(), index))
                })
                .collect();
            Prepared {
                sql: sql.to_owned(),
                parameter_count,
                names,
                columns: match statement.column_count() {
                    0 => Vec::new(),
                    _ => column_names::column_names(connection, sql)
                        .map_err(|e| exception::failed(Some("Unable to prepare statement"), &e))?,
                },
            }
        }
        None => Prepared {
            sql: sql.to_owned(),
            parameter_count: 0,
            names: Vec::new(),
            columns: Vec::new(),
        },
    };
    Ok(Some(prepared))
}

/// A value read from `SQLite`, as the `SQLite3` extension gives it: text
/// to its first NUL byte.
fn column_value(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => Value::Int(i),
        ValueRef::Real(f) => Value::Float(f),
        ValueRef::Text(bytes) => {
            let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
            Value::String(PhpString::from(&bytes[..end]))
        }
        ValueRef::Blob(bytes) => Value::String(PhpString::from(bytes)),
    }
}

/// Binds the arguments (by index) to a fresh statement of the prepared
/// SQL.
fn bound_statement<'c>(
    connection: &'c rusqlite::Connection,
    prepared: &Prepared,
    arguments: &[(usize, Bound)],
) -> Result<Option<rusqlite::Statement<'c>>, rusqlite::Error> {
    let Some(mut statement) = first_statement(connection, &prepared.sql)? else {
        return Ok(None);
    };
    for (index, argument) in arguments {
        statement.raw_bind_parameter(*index, argument)?;
    }
    Ok(Some(statement))
}

/// One step of the statement, then a reset: what `query()` and
/// `execute()` do.
fn step_once(
    connection: &rusqlite::Connection,
    prepared: &Prepared,
    arguments: &[(usize, Bound)],
) -> Result<(), rusqlite::Error> {
    if let Some(mut statement) = bound_statement(connection, prepared, arguments)? {
        let mut rows = statement.raw_query();
        rows.next()?;
    }
    Ok(())
}

/// The steps of the statement from its start to its end: the rows.
fn run_all(
    connection: &rusqlite::Connection,
    prepared: &Prepared,
    arguments: &[(usize, Bound)],
) -> Result<Vec<Vec<Value>>, rusqlite::Error> {
    let mut values = Vec::new();
    if let Some(mut statement) = bound_statement(connection, prepared, arguments)? {
        let count = statement.column_count();
        let mut rows = statement.raw_query();
        while let Some(row) = rows.next()? {
            let mut row_values = Vec::with_capacity(count);
            for index in 0..count {
                row_values.push(column_value(row.get_ref(index)?));
            }
            values.push(row_values);
        }
    }
    Ok(values)
}

/// `assert($x !== false)` failing.
fn assertion_error(expression: &str) -> Exception {
    Exception::new("AssertionError", format!("assert({expression})")).with_code(1)
}
