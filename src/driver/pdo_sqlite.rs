//! The `SQLite` driver, on rusqlite.
//!
//! It stands where Doctrine's
//! `Driver\PDO\SQLite\Driver` stands (with its `PDO\Connection`,
//! `PDO\Statement`, `PDO\Result` and `PDO\Exception`), and gives what
//! `pdo_sqlite` gives in PHP 8.4, as recorded from PHP
//! (`tests/data/connection.json`):
//!
//! - Values come back with `SQLite`'s storage class: INTEGER as int, REAL as
//!   float, TEXT and BLOB as strings, NULL as null.
//! - A bound value is converted as PDO does for its type: `NULL` binds
//!   null; `INTEGER` and `BOOLEAN` bind `(int) $value` (`BOOLEAN` makes an
//!   int 0 or 1 first); `STRING` and `ASCII` bind `(string) $value` as
//!   TEXT, `BINARY` and `LARGE_OBJECT` as a BLOB; null binds null for every
//!   type. An array is the string `Array`; an object without
//!   `__toString()` throws `Error`.
//! - Errors read `SQLSTATE[HY000]: General error: <code> <message>`
//!   (`SQLSTATE[23000]: Integrity constraint violation: 19 ...` for a
//!   constraint), with `SQLite`'s primary result code; opening fails with
//!   `SQLSTATE[HY000] [14] unable to open database file`. A parameter
//!   bound past the statement's parameters, or by an unknown name, fails
//!   at execution with `25 column index out of range`.
//! - `prepare()` and `query()` read the first statement of the SQL;
//!   `exec()` runs them all.
//! - `rowCount()` is 0 for a statement that returned rows and otherwise
//!   `SQLite`'s `changes()` (the last INSERT, UPDATE or DELETE on the
//!   connection, as `sqlite3_changes()` gives it); `exec()` gives
//!   `changes()` after the last statement.
//! - `lastInsertId()` is `SQLite`'s `last_insert_rowid()` as a string, and
//!   throws `NoIdentityValue` when it is `0`.
//! - `quote()` stops at the first NUL byte and doubles single quotes.
//! - The database is created when missing; foreign keys stay off and the
//!   busy timeout is 60 seconds, PDO's defaults. Of the `driverOptions`,
//!   `ATTR_TIMEOUT` changes the timeout, `SQLITE_ATTR_OPEN_FLAGS` how the
//!   database opens, and the attributes in `driver/pdo_attributes.rs` what
//!   a result gives.
//! - `SQLite`'s math functions (`sqrt()`, `mod()`, `ln()`, `pi()`, ...) are
//!   there, as in PHP's `SQLite` (`math_functions`).
//!
//! The connection is synchronous, as PHP's: every method does its work
//! when its future is first polled and is then ready. A caller may so run
//! a DBAL call to the end without an async runtime, which the ORM does to
//! load a lazy object where PHP code reads one of its properties
//! (doctrine--orm-rs PLAN.md, D1). A query blocks the thread that polls it,
//! as it blocks PHP.
//!
//! `SQLITE_ATTR_EXTENDED_RESULT_CODES` is refused (README.md, Differences).
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PDO/SQLite/Driver.php src/Driver/PDO/Connection.php
//! Upstream: doctrine/dbal src/Driver/PDO/Statement.php src/Driver/PDO/Result.php
//! Upstream: doctrine/dbal src/Driver/PDO/Exception.php src/Driver/PDO/Exception/InvalidConfiguration.php
//! Upstream: doctrine/dbal src/Driver/PDO/PDOConnect.php

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};
use rusqlite::config::DbConfig;
use rusqlite::fallible_iterator::FallibleIterator as _;
use rusqlite::types::{ToSqlOutput, ValueRef};
use rusqlite::{Batch, OpenFlags, ToSql, TransactionState};

use super::api::ExceptionConverter;
use super::pdo_attributes::{PdoAttributes, driver_option, int_option, int_value};
use super::{
    AbstractSQLiteDriver, BoxFuture, Connection as DriverConnection, Driver as DriverInterface,
    NativeConnection, PlatformBox, Result as DriverResult, Statement as DriverStatement,
};
use crate::driver::blocking::blocking;
use crate::sql::{Parser, Visitor};
use crate::{Exception, ParameterType, ServerVersionProvider};

pub(crate) mod column_names;
pub(crate) mod math_functions;

/// `PDO::ATTR_TIMEOUT`: how long `SQLite` waits for a lock, in seconds.
const ATTR_TIMEOUT: i64 = 2;
/// `PDO::SQLITE_ATTR_OPEN_FLAGS`.
const ATTR_OPEN_FLAGS: i64 = 1000;
/// `PDO::SQLITE_ATTR_EXTENDED_RESULT_CODES`.
const ATTR_EXTENDED_RESULT_CODES: i64 = 1002;

/// `$nativeConnection instanceof \Pdo\Sqlite`: whether a native
/// connection is the one this driver's connections return.
pub fn is_sqlite(native_connection: &NativeConnection) -> bool {
    native_connection.is::<Mutex<Inner>>()
}

/// `Doctrine\DBAL\Driver\PDO\SQLite\Driver`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Driver;

impl Driver {
    pub const CLASS: &'static str = "Doctrine\\DBAL\\Driver\\PDO\\SQLite\\Driver";

    pub fn new() -> Self {
        Self
    }
}

impl AbstractSQLiteDriver for Driver {}

/// PHP's `PDOException` class, as the `previous` of a `PDO\Exception`.
pub const PDO_EXCEPTION_CLASS: &str = "PDOException";

/// `PDO\Exception::new($exception)`.
///
/// `exception` is the `PDOException` (an [`Exception`] of class
/// [`PDO_EXCEPTION_CLASS`]) and `error_info` its
/// `errorInfo` (`[$sqlState, $code]`; `None` when it is `null`). The code
/// and `SQLSTATE` come from `errorInfo` when it is set, otherwise the code
/// is the `PDOException`'s and there is no `SQLSTATE`; the `PDOException`
/// is the previous exception.
pub fn exception(
    exception: Exception,
    error_info: Option<(Option<String>, Option<i64>)>,
) -> Exception {
    let (sql_state, code) = match error_info {
        Some((sql_state, code)) => (sql_state, code.unwrap_or(0)),
        None => (None, exception.code()),
    };

    Exception::driver(
        Exception::PDO_EXCEPTION,
        exception.message().clone(),
        sql_state,
        code,
    )
    .with_previous(exception)
}

/// `InvalidConfiguration::notAStringOrNull($key, $value)`.
fn not_a_string_or_null(key: &str, value: &Value) -> Exception {
    Exception::driver(
        Exception::PDO_INVALID_CONFIGURATION,
        format!(
            "The {key} configuration parameter is expected to be either a string or null, got {}.",
            value.debug_type()
        ),
        None,
        0,
    )
}

/// `isset($params[$key])`.
fn isset<'a>(params: &'a PhpArray, key: &str) -> Option<&'a Value> {
    params.get(&Key::from(key)).filter(|value| !value.is_null())
}

/// The primary result code and message of a `SQLite` error.
fn sqlite_error(error: &rusqlite::Error) -> Option<(i64, String)> {
    let (failure, message) = match error {
        rusqlite::Error::SqliteFailure(failure, message) => (failure, message.clone()),
        // A preparing error, with where in the SQL it is (PDO gives only
        // `sqlite3_errmsg()`).
        rusqlite::Error::SqlInputError { error, msg, .. } => (error, Some(msg.clone())),
        _ => return None,
    };
    let code = i64::from(failure.extended_code & 0xff);
    let message = message.unwrap_or_else(|| failure.to_string());
    Some((code, message))
}

/// The `SQLSTATE` and its description that `pdo_sqlite` gives a result code.
fn sql_state(code: i64) -> (&'static str, &'static str) {
    if code == 19 {
        ("23000", "Integrity constraint violation")
    } else {
        ("HY000", "General error")
    }
}

/// `PDO\Exception::new($pdoException)` for an error of a statement.
fn statement_error(code: i64, message: &str) -> Exception {
    let (state, description) = sql_state(code);
    Exception::driver(
        Exception::PDO_EXCEPTION,
        format!("SQLSTATE[{state}]: {description}: {code} {message}"),
        Some(state.to_owned()),
        code,
    )
}

/// `PDO\Exception::new($pdoException)` for what rusqlite returned.
fn pdo_exception(error: &rusqlite::Error) -> Exception {
    match sqlite_error(error) {
        Some((code, message)) => statement_error(code, &message),
        None => Exception::driver(Exception::PDO_EXCEPTION, error.to_string(), None, 0),
    }
}

/// `PDO\Exception::new($pdoException)` for an error of `new PDO()`.
fn connect_error(error: &rusqlite::Error) -> Exception {
    match sqlite_error(error) {
        Some((code, message)) => sqlite_connect_error(code, &message),
        None => Exception::driver(Exception::PDO_EXCEPTION, error.to_string(), None, 0),
    }
}

/// `connect_error()` for an `SQLite` result code and its message.
fn sqlite_connect_error(code: i64, message: &str) -> Exception {
    let (state, _) = sql_state(code);
    Exception::driver(
        Exception::PDO_EXCEPTION,
        format!("SQLSTATE[{state}] [{code}] {message}"),
        Some(state.to_owned()),
        code,
    )
}

/// A PDO error raised outside `SQLite` (no `SQLSTATE`).
fn pdo_message(message: &str) -> Exception {
    Exception::driver(Exception::PDO_EXCEPTION, message, None, 0)
}

/// `new PDO('sqlite:...')`: opens the database as `pdo_sqlite` does.
///
/// `PDOConnect::doConnect()` picks `PDO::connect()` on PHP 8.4 and
/// `new PDO()` before it. Both open the same connection; they differ only
/// in the PHP class of the object (`Pdo\Sqlite` or `PDO`), which has no
/// Rust form. This function stands for both.
fn open(params: &PhpArray) -> Result<rusqlite::Connection, Exception> {
    for key in ["user", "password"] {
        if let Some(value) = isset(params, key)
            && !matches!(value, Value::String(_))
        {
            return Err(not_a_string_or_null(key, value));
        }
    }
    // `constructPdoDsn()`: the path, else `:memory:` when `memory` is set
    // (whatever its value), else SQLite's temporary database.
    let filename: Vec<u8> = if let Some(path) = isset(params, "path") {
        path.to_php_string()
            .ok_or_else(|| Exception::new(Exception::UNSUPPORTED, "a path that is not a string"))?
            .as_bytes()
            .to_vec()
    } else if isset(params, "memory").is_some() {
        b":memory:".to_vec()
    } else {
        Vec::new()
    };
    let path = php_value::path::to_path(&filename).ok_or_else(|| {
        Exception::new(
            Exception::UNSUPPORTED,
            "a path that this system cannot name",
        )
    })?;
    // `pdo_sqlite`: `sqlite3_open_v2()` with READWRITE | CREATE, or with
    // `SQLITE_ATTR_OPEN_FLAGS`.
    let flags = match int_option(params, ATTR_OPEN_FLAGS) {
        // rusqlite adds flags of its own, but SQLite refuses these.
        Some(flags) if ![1, 2, 6].contains(&(flags & 7)) => {
            return Err(sqlite_connect_error(
                21,
                "bad parameter or other API misuse",
            ));
        }
        Some(flags) => OpenFlags::from_bits_retain(i32::try_from(flags).unwrap_or_default()),
        None => OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    } | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = rusqlite::Connection::open_with_flags(&path, flags).map_err(|e| {
        // rusqlite appends `: <path>` to `sqlite3_errmsg()`; PDO does not.
        let suffix = format!(": {}", path.to_string_lossy());
        match e {
            rusqlite::Error::SqliteFailure(failure, Some(message)) => {
                let message = message.strip_suffix(&suffix).unwrap_or(&message).to_owned();
                connect_error(&rusqlite::Error::SqliteFailure(failure, Some(message)))
            }
            e => connect_error(&e),
        }
    })?;
    let timeout = int_option(params, ATTR_TIMEOUT).unwrap_or(60);
    let timeout = Duration::from_secs(u64::try_from(timeout).unwrap_or_default());
    connection
        .busy_timeout(timeout)
        .map_err(|e| connect_error(&e))?;
    // PDO's SQLite enforces no foreign keys; rusqlite's bundled SQLite is
    // built to enforce them (`SQLITE_DEFAULT_FOREIGN_KEYS=1`).
    connection
        .execute_batch("PRAGMA foreign_keys = OFF")
        .map_err(|e| connect_error(&e))?;
    // Without this, SQLite prepares a kept statement again for each new value
    // of a parameter that its planner looked at.
    connection
        .set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_QPSG, true)
        .map_err(|e| connect_error(&e))?;
    // The math functions of PHP's SQLite (`sqrt()`, `mod()`, ...).
    math_functions::register(&connection)
        .map_err(|(code, message)| sqlite_connect_error(code, &message))?;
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
            let attributes = PdoAttributes::new(params)?;
            for attribute in [ATTR_TIMEOUT, ATTR_EXTENDED_RESULT_CODES] {
                driver_option(params, attribute)
                    .map(int_value)
                    .transpose()?;
            }
            if int_option(params, ATTR_EXTENDED_RESULT_CODES).is_some_and(|on| on != 0) {
                return Err(Exception::new(
                    Exception::UNSUPPORTED,
                    "PDO::SQLITE_ATTR_EXTENDED_RESULT_CODES",
                ));
            }
            let connection = open(params)?;
            Ok(attributes.apply(Arc::new(PdoConnection {
                inner: Arc::new(Mutex::new(Inner::new(connection))),
            })))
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

/// The `SQLite` connection (PHP's `PDO` object).
pub struct Inner {
    connection: rusqlite::Connection,
    kept: RefCell<KeptStatements>,
}

/// What [`Inner::prepare`] found for the last statements. `SQLite` gives the
/// same answer as long as the schema is the same, and a page of an
/// application prepares a few statements again and again.
#[derive(Default)]
struct KeptStatements {
    /// `PRAGMA schema_version` when the statements were prepared, `None` when
    /// the schema can be another one.
    schema_version: Option<i64>,
    statements: HashMap<String, Arc<Prepared>>,
}

impl KeptStatements {
    /// What it keeps for `sql`, if nothing changed the schema since then.
    fn known(&self, sql: &str) -> Option<Arc<Prepared>> {
        self.schema_version?;
        self.statements.get(sql).cloned()
    }
}

/// How many statements a connection keeps.
const KEPT_STATEMENTS: usize = 64;

/// Whether the first word of `sql` tells that it cannot change the schema or
/// how `SQLite` names the columns.
fn keeps_schema(sql: &str) -> bool {
    const WORDS: [&str; 7] = [
        "SELECT", "INSERT", "UPDATE", "DELETE", "REPLACE", "WITH", "VALUES",
    ];
    let sql = sql.trim_ascii_start();
    let end = sql.find(|c: char| !c.is_ascii_alphabetic());
    let word = &sql[..end.unwrap_or(sql.len())];
    WORDS.iter().any(|known| word.eq_ignore_ascii_case(known))
}

impl Inner {
    fn new(connection: rusqlite::Connection) -> Self {
        connection.set_prepared_statement_cache_capacity(KEPT_STATEMENTS);
        Self {
            connection,
            kept: RefCell::default(),
        }
    }

    /// The rusqlite connection.
    pub fn connection(&self) -> &rusqlite::Connection {
        self.forget_schema();
        &self.connection
    }

    /// The next statement is prepared again.
    fn forget_schema(&self) {
        self.kept.borrow_mut().schema_version = None;
    }

    /// The version of the schema, which another connection can change too.
    fn schema_version(&self) -> Option<i64> {
        let statement = self.connection.prepare_cached("PRAGMA schema_version");
        statement.ok()?.query_row([], |row| row.get(0)).ok()
    }

    /// Lets `SQLite` see a change of another connection. It looks for one when
    /// it runs a statement with a table, not when it prepares it. An error,
    /// such as a locked database, comes again with the statement itself.
    fn read_schema(&self) {
        let sql = "SELECT 1 FROM sqlite_master LIMIT 1";
        let row = self.connection.query_row(sql, [], |_| Ok(()));
        drop(row);
    }

    /// Whether a transaction is open that read and wrote nothing. A read would
    /// take its lock too early: if another connection writes, a later write of
    /// this one then fails at once and does not wait.
    fn has_new_transaction(&self) -> bool {
        let state = self.connection.transaction_state(None::<&str>);
        self.in_transaction() && matches!(state, Ok(TransactionState::None))
    }

    /// `sqlite3_prepare_v2()`, or its last answer for this SQL.
    fn prepare(&self, sql: &str) -> Result<Arc<Prepared>, Exception> {
        if self.has_new_transaction() {
            let found = self.kept.borrow().known(sql);
            return found.map_or_else(|| prepare(&self.connection, sql).map(Arc::new), Ok);
        }
        let version = self.schema_version();
        let mut kept = self.kept.borrow_mut();
        if version.is_none() || version != kept.schema_version {
            kept.statements.clear();
            kept.schema_version = version;
            self.connection.flush_prepared_statement_cache();
            self.read_schema();
        }
        if let Some(prepared) = kept.statements.get(sql) {
            return Ok(Arc::clone(prepared));
        }
        let prepared = Arc::new(prepare(&self.connection, sql)?);
        if kept.statements.len() >= KEPT_STATEMENTS {
            kept.statements.clear();
        }
        kept.statements
            .insert(sql.to_owned(), Arc::clone(&prepared));
        Ok(prepared)
    }

    /// `PDO::inTransaction()`: whether `SQLite` has an open transaction. A
    /// `BEGIN` or `COMMIT` that ran as a statement counts too.
    pub fn in_transaction(&self) -> bool {
        !self.connection.is_autocommit()
    }
}

/// The connection, for one call. No lock is held across an await: every
/// call takes it and gives it back when it is first polled.
#[expect(
    clippy::disallowed_methods,
    reason = "keeps the state of a lock poisoned by a panic elsewhere, as before: PHP has no locks to poison"
)]
fn lock(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    inner.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `Doctrine\DBAL\Driver\PDO\Connection` on a `SQLite` database.
struct PdoConnection {
    inner: Arc<Mutex<Inner>>,
}

/// A SQL text with its `:name` placeholders rewritten as `?N`, `N` being
/// the index `SQLite` gives the name (its first occurrence).
#[derive(Default)]
struct Placeholders {
    sql: Vec<u8>,
    names: Vec<(Vec<u8>, usize)>,
    next_index: usize,
}

impl Visitor for Placeholders {
    type Error = std::convert::Infallible;

    fn accept_positional_parameter(&mut self, sql: &[u8]) -> Result<(), Self::Error> {
        self.next_index += 1;
        self.sql.extend_from_slice(sql);
        Ok(())
    }

    fn accept_named_parameter(&mut self, sql: &[u8]) -> Result<(), Self::Error> {
        let index = if let Some((_, index)) = self.names.iter().find(|(name, _)| name == sql) {
            *index
        } else {
            self.next_index += 1;
            self.names.push((sql.to_vec(), self.next_index));
            self.next_index
        };
        self.sql.extend_from_slice(format!("?{index}").as_bytes());
        Ok(())
    }

    fn accept_other(&mut self, sql: &[u8]) -> Result<(), Self::Error> {
        self.sql.extend_from_slice(sql);
        Ok(())
    }
}

/// What preparing a statement gives: the SQL to run, its named parameters,
/// its parameter count and its column names.
struct Prepared {
    sql: String,
    names: Vec<(Vec<u8>, usize)>,
    parameter_count: usize,
    columns: Vec<PhpString>,
}

/// The first statement of `sql`, as `sqlite3_prepare_v2()` reads it for
/// PDO (`None` when there is only whitespace or comments).
fn first_statement<'c>(
    connection: &'c rusqlite::Connection,
    sql: &str,
) -> Result<Option<rusqlite::Statement<'c>>, Exception> {
    Batch::new(connection, sql)
        .next()
        .map_err(|e| pdo_exception(&e))
}

/// The only statement of `sql`, which the connection keeps when it is
/// dropped: [`run`] then takes the statement that [`prepare`] made, as PDO
/// prepares a statement one time. `None` when `sql` is not exactly one
/// correct statement; [`first_statement`] tells what it is.
fn kept_statement<'c>(
    connection: &'c rusqlite::Connection,
    sql: &str,
) -> Option<rusqlite::CachedStatement<'c>> {
    // The cache trims the SQL as Rust does. SQLite refuses the white space
    // that is not ASCII.
    if sql.trim().len() != sql.trim_ascii().len() {
        return None;
    }
    connection.prepare_cached(sql).ok()
}

fn prepare(connection: &rusqlite::Connection, sql: &str) -> Result<Prepared, Exception> {
    let mut placeholders = Placeholders::default();
    let Ok(()) = Parser::new(false).parse(sql.as_bytes(), &mut placeholders);
    let (sql, names) = if placeholders.names.is_empty() {
        (sql.to_owned(), Vec::new())
    } else {
        // The rewrite only replaces ASCII placeholders in UTF-8 text.
        let rewritten = String::from_utf8(placeholders.sql)
            .map_err(|_| Exception::new(Exception::UNSUPPORTED, "SQL that is not UTF-8"))?;
        (rewritten, placeholders.names)
    };
    let describe = |statement: &rusqlite::Statement<'_>| -> Result<_, Exception> {
        let columns = match statement.column_count() {
            0 => Vec::new(),
            _ => column_names::column_names(connection, &sql).map_err(|e| pdo_exception(&e))?,
        };
        Ok((statement.parameter_count(), columns))
    };
    let (parameter_count, columns) = if let Some(statement) = kept_statement(connection, &sql) {
        describe(&statement)?
    } else if let Some(statement) = first_statement(connection, &sql)? {
        describe(&statement)?
    } else {
        (0, Vec::new())
    };
    Ok(Prepared {
        sql,
        names,
        parameter_count,
        columns,
    })
}

/// A value read from `SQLite`, as `pdo_sqlite` gives it.
fn column_value(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => Value::Int(i),
        ValueRef::Real(f) => Value::Float(f),
        ValueRef::Text(bytes) | ValueRef::Blob(bytes) => Value::String(PhpString::from(bytes)),
    }
}

/// `SQLite`'s `changes()`.
pub(crate) fn changes(connection: &rusqlite::Connection) -> i64 {
    i64::try_from(connection.changes()).unwrap_or(i64::MAX)
}

/// Binds the arguments, runs the statement and reads its rows.
fn rows(
    statement: &mut rusqlite::Statement<'_>,
    arguments: &[Bound],
) -> Result<VecDeque<Vec<Value>>, Exception> {
    for (index, argument) in arguments.iter().enumerate() {
        statement
            .raw_bind_parameter(index + 1, argument)
            .map_err(|e| pdo_exception(&e))?;
    }
    let mut values = VecDeque::new();
    let mut rows = statement.raw_query();
    while let Some(row) = rows.next().map_err(|e| pdo_exception(&e))? {
        // The first step prepares the statement again after a change of the
        // schema, so the count is known only here.
        let count = row.as_ref().column_count();
        let mut row_values = Vec::with_capacity(count);
        for index in 0..count {
            row_values.push(column_value(
                row.get_ref(index).map_err(|e| pdo_exception(&e))?,
            ));
        }
        values.push_back(row_values);
    }
    Ok(values)
}

/// Runs the first statement of `sql` with its arguments and reads its rows
/// into a result.
fn run(
    inner: &Inner,
    prepared: &Prepared,
    arguments: &[Bound],
) -> Result<Box<dyn DriverResult>, Exception> {
    let (connection, sql) = (&inner.connection, prepared.sql.as_str());
    if !keeps_schema(sql) {
        inner.forget_schema();
    }
    let values = if let Some(mut statement) = kept_statement(connection, sql) {
        rows(&mut statement, arguments)?
    } else if let Some(mut statement) = first_statement(connection, sql)? {
        rows(&mut statement, arguments)?
    } else {
        VecDeque::new()
    };
    let row_count = if values.is_empty() {
        changes(connection)
    } else {
        0
    };
    Ok(Box::new(PdoResult {
        columns: prepared.columns.clone(),
        rows: values,
        row_count,
        fetched: false,
        freed: false,
    }))
}

/// Executes `BEGIN`, `COMMIT` or `ROLLBACK`.
fn transaction_statement(inner: &Inner, sql: &'static str) -> Result<(), Exception> {
    if sql == "ROLLBACK" {
        inner.forget_schema();
    }
    inner
        .connection
        .execute_batch(sql)
        .map_err(|e| pdo_exception(&e))
}

/// PDO's `ValueError` for an empty statement.
fn empty_statement(method: &str, parameter: &str) -> Exception {
    Exception::new(
        Exception::VALUE_ERROR,
        format!("PDO::{method}(): Argument #1 (${parameter}) must not be empty"),
    )
}

impl DriverConnection for PdoConnection {
    fn prepare<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverStatement>, Exception>> {
        blocking(move || {
            if sql.is_empty() {
                return Err(empty_statement("prepare", "query"));
            }
            let prepared = lock(&self.inner).prepare(sql)?;
            Ok(Box::new(PdoStatement {
                inner: Arc::clone(&self.inner),
                prepared,
                bound: BTreeMap::new(),
                out_of_range: false,
            }) as Box<dyn DriverStatement>)
        })
    }

    fn query<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverResult>, Exception>> {
        blocking(move || {
            if sql.is_empty() {
                return Err(empty_statement("query", "query"));
            }
            let inner = lock(&self.inner);
            let prepared = inner.prepare(sql)?;
            run(&inner, &prepared, &[])
        })
    }

    fn quote(&self, value: &[u8]) -> Result<PhpString, Exception> {
        // sqlite3_mprintf("'%q'"): the text ends at the first NUL byte.
        let end = value.iter().position(|&b| b == 0).unwrap_or(value.len());
        let mut quoted = vec![b'\''];
        for &byte in &value[..end] {
            if byte == b'\'' {
                quoted.push(b'\'');
            }
            quoted.push(byte);
        }
        quoted.push(b'\'');
        Ok(PhpString::from(quoted))
    }

    fn exec<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<i64, Exception>> {
        blocking(move || {
            if sql.is_empty() {
                return Err(empty_statement("exec", "statement"));
            }
            let inner = lock(&self.inner);
            inner.forget_schema();
            // `sqlite3_exec()`: every statement of the SQL.
            inner
                .connection
                .execute_batch(sql)
                .map_err(|e| pdo_exception(&e))?;
            Ok(changes(&inner.connection))
        })
    }

    fn last_insert_id(&self) -> BoxFuture<'_, Result<Value, Exception>> {
        blocking(move || {
            let id = lock(&self.inner).connection.last_insert_rowid();
            // pdo_sqlite returns '0' when there is none.
            if id == 0 {
                return Err(Exception::no_identity_value(None));
            }
            Ok(Value::String(PhpString::from(id.to_string())))
        })
    }

    fn begin_transaction(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            let inner = lock(&self.inner);
            if inner.in_transaction() {
                return Err(pdo_message("There is already an active transaction"));
            }
            transaction_statement(&inner, "BEGIN")
        })
    }

    fn commit(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            let inner = lock(&self.inner);
            if !inner.in_transaction() {
                return Err(pdo_message("There is no active transaction"));
            }
            transaction_statement(&inner, "COMMIT")
        })
    }

    fn roll_back(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            let inner = lock(&self.inner);
            if !inner.in_transaction() {
                return Err(pdo_message("There is no active transaction"));
            }
            transaction_statement(&inner, "ROLLBACK")
        })
    }

    fn get_server_version(&self) -> BoxFuture<'_, Result<String, Exception>> {
        Box::pin(async move { Ok(rusqlite::version().to_owned()) })
    }

    /// The `SQLite` connection (PHP's `PDO` object): the mutex that holds
    /// the rusqlite connection.
    fn get_native_connection(&self) -> NativeConnection {
        Arc::clone(&self.inner) as NativeConnection
    }
}

/// `Doctrine\DBAL\Driver\PDO\Statement`.
struct PdoStatement {
    inner: Arc<Mutex<Inner>>,
    prepared: Arc<Prepared>,
    /// Bound values by `SQLite` parameter index.
    bound: BTreeMap<usize, (Value, ParameterType)>,
    /// A value was bound to a parameter the statement does not have.
    out_of_range: bool,
}

/// What PDO binds for a value of a parameter type (the sqlite3 driver
/// binds the same).
#[derive(Clone)]
pub(crate) enum Bound {
    Null,
    Int(i64),
    Text(Vec<u8>),
    Blob(Vec<u8>),
}

impl ToSql for Bound {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::Borrowed(match self {
            Self::Null => ValueRef::Null,
            Self::Int(i) => ValueRef::Integer(*i),
            // The bytes as they are, UTF-8 or not, as PDO binds them.
            Self::Text(text) => ValueRef::Text(text),
            Self::Blob(blob) => ValueRef::Blob(blob),
        }))
    }
}

/// `(string) $value` as PDO converts a bound value.
pub(crate) fn bound_string(value: &Value) -> Result<Vec<u8>, Exception> {
    if let Value::Array(_) = value {
        // "Array to string conversion" (a warning).
        return Ok(b"Array".to_vec());
    }
    value
        .to_php_string_or_stringable()
        .map(|s| s.as_bytes().to_vec())
        .ok_or_else(|| {
            let class = value
                .as_object()
                .map_or_else(|| value.debug_type(), |o| o.class().to_owned());
            Exception::new(
                Exception::ERROR,
                format!("Object of class {class} could not be converted to string"),
            )
        })
}

fn bind_argument(value: &Value, r#type: ParameterType) -> Result<Bound, Exception> {
    if value.is_null() {
        return Ok(Bound::Null);
    }
    Ok(match r#type {
        ParameterType::Null => Bound::Null,
        ParameterType::Integer => Bound::Int(php_value::numeric::int_cast(value)),
        ParameterType::Boolean => match value {
            Value::Int(i) => Bound::Int(i64::from(*i != 0)),
            other => Bound::Int(php_value::numeric::int_cast(other)),
        },
        ParameterType::String | ParameterType::Ascii => Bound::Text(bound_string(value)?),
        ParameterType::LargeObject => match super::pdo_lob_stream(value)? {
            Some(bytes) => Bound::Blob(bytes),
            None => Bound::Blob(bound_string(value)?),
        },
        ParameterType::Binary => Bound::Blob(bound_string(value)?),
    })
}

impl DriverStatement for PdoStatement {
    fn bind_value(
        &mut self,
        param: &Key,
        value: Value,
        r#type: ParameterType,
    ) -> Result<(), Exception> {
        let index = match param {
            Key::Int(position) => {
                if *position < 1 {
                    return Err(Exception::new(
                        Exception::VALUE_ERROR,
                        "PDOStatement::bindValue(): Argument #1 ($param) must be greater than or equal to 1",
                    ));
                }
                usize::try_from(*position).ok()
            }
            Key::Str(name) => {
                let mut name = name.as_bytes().to_vec();
                if name.first() != Some(&b':') {
                    name.insert(0, b':');
                }
                self.prepared
                    .names
                    .iter()
                    .find(|(known, _)| *known == name)
                    .map(|(_, index)| *index)
            }
        };
        match index.filter(|index| *index <= self.prepared.parameter_count) {
            Some(index) => {
                self.bound.insert(index, (value, r#type));
            }
            None => self.out_of_range = true,
        }
        Ok(())
    }

    fn execute(&mut self) -> BoxFuture<'_, Result<Box<dyn DriverResult>, Exception>> {
        blocking(move || {
            if self.out_of_range {
                return Err(statement_error(25, "column index out of range"));
            }
            let mut arguments = Vec::with_capacity(self.prepared.parameter_count);
            for index in 1..=self.prepared.parameter_count {
                arguments.push(match self.bound.get(&index) {
                    Some((value, r#type)) => bind_argument(value, *r#type)?,
                    None => Bound::Null,
                });
            }
            run(&lock(&self.inner), &self.prepared, &arguments)
        })
    }
}

/// `Doctrine\DBAL\Driver\PDO\Result`: the rows, read when the statement
/// executed.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags of PHP's PDO result state"
)]
struct PdoResult {
    columns: Vec<PhpString>,
    rows: VecDeque<Vec<Value>>,
    row_count: i64,
    /// A row was fetched (or the result freed): `SQLite`'s last result code
    /// is no longer the first step's `SQLITE_ROW`.
    fetched: bool,
    /// `free()` closed the cursor: `getColumnMeta()` gives `false` for
    /// every column (PHP 8.3.18 and 8.4.5 on, php/php-src#17837).
    freed: bool,
}

impl DriverResult for PdoResult {
    fn fetch_numeric(&mut self) -> Result<Option<PhpArray>, Exception> {
        self.fetched = true;
        Ok(self.rows.pop_front().map(PhpArray::list))
    }

    fn fetch_associative(&mut self) -> Result<Option<PhpArray>, Exception> {
        self.fetched = true;
        Ok(self.rows.pop_front().map(|row| {
            let mut array = PhpArray::with_capacity(row.len());
            for (name, value) in self.columns.iter().zip(row) {
                array.insert(Key::from(name.clone()), value);
            }
            array
        }))
    }

    fn row_count(&self) -> Result<i64, Exception> {
        Ok(self.row_count)
    }

    fn column_count(&self) -> Result<usize, Exception> {
        Ok(self.columns.len())
    }

    fn free(&mut self) {
        self.fetched = true;
        self.freed = true;
        self.rows.clear();
    }

    fn get_column_name(&self, index: i64) -> Option<Result<PhpString, Exception>> {
        if index < 0 {
            let value_error = Exception::new(
                Exception::VALUE_ERROR,
                "PDOStatement::getColumnMeta(): Argument #1 ($column) must be greater than or equal to 0",
            );
            return Some(Err(Exception::invalid_column_index(
                index,
                Some(value_error),
            )));
        }
        if self.freed {
            return Some(Err(Exception::invalid_column_index(index, None)));
        }
        Some(
            usize::try_from(index)
                .ok()
                .and_then(|index| self.columns.get(index))
                .cloned()
                .ok_or_else(|| {
                    // `getColumnMeta()` reports SQLite's last result code:
                    // the first step's row when nothing was fetched yet,
                    // otherwise none, and DBAL sees `false`.
                    if !self.fetched && !self.rows.is_empty() {
                        statement_error(100, "another row available")
                    } else {
                        Exception::invalid_column_index(index, None)
                    }
                }),
        )
    }

    fn class(&self) -> &'static str {
        "Doctrine\\DBAL\\Driver\\PDO\\Result"
    }
}
