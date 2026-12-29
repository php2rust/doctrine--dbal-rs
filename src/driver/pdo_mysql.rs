//! The `MySQL` driver, on the `mysql` crate (rust-mysql-simple; the
//! `pdo_mysql` cargo feature).
//!
//! It stands where Doctrine's
//! `Driver\PDO\MySQL\Driver` stands (with its `PDO\Connection`,
//! `PDO\Statement` and `PDO\Result`), and gives what `pdo_mysql`
//! (mysqlnd) gives in PHP 8.4 with its defaults:
//!
//! - The server prepares the statements and the values are bound, as this
//!   repository binds every value (PDO writes them into the SQL). As with
//!   PDO's `ATTR_EMULATE_PREPARES` (on by default), `prepare()` sends
//!   nothing and the errors come from `execute()`; a statement without
//!   values runs over the text protocol; and one `prepare()` can hold
//!   several statements (`pdo_mysql/several.rs`). With the attribute off,
//!   `prepare()` prepares at once. The statement is closed on the server when it is
//!   dropped; a named placeholder becomes a `?` (one name used twice
//!   binds its value twice). A value converts as PDO converts it for its
//!   type: `NULL` (or a null value) binds null; `INTEGER` binds
//!   `(int) $value` and `BOOLEAN` `(int) (bool) $value`; the other types
//!   bind `(string) $value`. A name the SQL does not have fails when the
//!   statement executes, as PDO's. `query()` and `exec()` send the SQL
//!   over the text protocol.
//! - Of several result sets, `query()` and `execute()` read the first
//!   (the errors of the others are not seen). `exec()` of a statement
//!   that returns rows gives `0` and leaves them unread, as PDO does:
//!   every later statement on the connection then fails with mysqlnd's
//!   error 2014 (commands out of sync).
//! - Values come back as mysqlnd gives them in PHP 8.1 and later: integer
//!   columns (`BIT` included; `YEAR` aside) as ints (an unsigned `BIGINT`
//!   above `PHP_INT_MAX` as a string), `FLOAT` and `DOUBLE` as floats
//!   (a `FLOAT` with 6 significant digits, or the digits after the point of
//!   a `FLOAT(M,D)`), `NULL` as null and everything else
//!   (`DECIMAL`, dates and times too) as strings. A date or time shows
//!   its fraction of a second with the column's number of digits.
//! - Errors read `SQLSTATE[<state>]: <description>: <code> <message>`, and
//!   for a failed connection `SQLSTATE[HY000] [<code>] <message>`; the
//!   code is `MySQL`'s error number, which the exception converter reads.
//! - With `PDO::MYSQL_ATTR_USE_BUFFERED_QUERY` off (a `driverOptions` key,
//!   or [`Inner::set_attribute`]), a result reads its rows from the server
//!   one by one. The connection runs no other statement (error 2014) until
//!   the last row is read or the result is freed or dropped. An error in
//!   the middle of the rows is thrown; PDO ends the rows without a word.
//! - `rowCount()` is the number of rows of a buffered result set (0 of an
//!   unbuffered one), and otherwise the affected rows. `lastInsertId()` is the
//!   `AUTO_INCREMENT` value of the last statement, and throws
//!   `NoIdentityValue` when it is `0`.
//! - `quote()` is `mysql_real_escape_string()` in single quotes, for the
//!   character set of the connection. A quoted string that is not UTF-8
//!   is a hexadecimal literal with the same bytes, because the SQL of
//!   this crate is `&str` (`mysql_charset.rs`).
//! - The connection uses `utf8mb4` with the server's default collation
//!   for it, as mysqlnd's does (`SET NAMES utf8mb4`), or the `charset`
//!   parameter (`SET NAMES <charset>`). The name ends at a `;`, as the
//!   value of the DSN does, and a name mysqlnd does not know fails with
//!   its error 2019 before a connection is made. `filename`, which
//!   mysqlnd knows and the server refuses, fails with the server's error
//!   (PDO connects with the server's default set).
//!
//! The connection is synchronous, as PHP's: every method does its work
//! when its future is first polled and is then ready. A caller may so run
//! a DBAL call to the end without an async runtime, which the ORM does to
//! load a lazy object where PHP code reads one of its properties
//! (doctrine--orm-rs PLAN.md, D1 and D4). A query blocks the thread that
//! polls it, as it blocks PHP.
//!
//! The `driverOptions` are PDO's attributes (`pdo_mysql/attributes.rs`), and
//! the state of the transaction is the server's
//! (`pdo_mysql/transaction.rs`).
//!
//! What PDO does that this driver does not (README.md, Differences):
//! `persistent` is only
//! what `getAttribute()` gives ([`Inner::get_attribute`]); without a
//! `host` (or with `localhost`) PDO uses the Unix socket, this driver
//! connects over TCP to `localhost` unless `unix_socket` is given;
//! the messages of network errors are the
//! operating system's.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PDO/MySQL/Driver.php

mod async_connection;
mod attributes;
mod several;
mod transaction;

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::{future, mem};

use mysql::consts::ColumnType;
use mysql::prelude::{BinQuery as _, Queryable as _, TextQuery as _};
use mysql::{
    Binary, Column, Conn, OptsBuilder, Params, Pool, PoolConstraints, PoolOpts, PooledConn,
    QueryResult, QueryWithParams, Row, Text,
};
use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};

pub use self::async_connection::AsyncConnection;
use self::attributes::{Attributes, LocalInfile, Statements};
use self::transaction::Transaction;
use super::api::ExceptionConverter;
use super::mode::Mode;
use super::mysql_charset::Charset;
use super::mysql_tls::{self, CANNOT_CONNECT, Files, Tls};
use super::pdo_attributes::{PdoAttributes, driver_option};
use super::{
    AbstractMySQLDriver, BoxFuture, Connection as DriverConnection, Driver as DriverInterface,
    NativeConnection, PlatformBox, Result as DriverResult, Statement as DriverStatement,
};
use crate::driver::blocking::blocking;
use crate::sql::{Parser, Visitor};
use crate::{Exception, ParameterType, ServerVersionProvider};

/// `$nativeConnection instanceof \Pdo\Mysql`: whether a native
/// connection is the one this driver's connections return.
pub fn is_mysql(native_connection: &NativeConnection) -> bool {
    native_connection.is::<Mutex<Inner>>() || native_connection.is::<AsyncConnection>()
}

/// `Doctrine\DBAL\Driver\PDO\MySQL\Driver`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Driver;

impl Driver {
    pub const CLASS: &'static str = "Doctrine\\DBAL\\Driver\\PDO\\MySQL\\Driver";

    pub fn new() -> Self {
        Self
    }
}

impl AbstractMySQLDriver for Driver {}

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
pub(crate) fn isset<'a>(params: &'a PhpArray, key: &str) -> Option<&'a Value> {
    params.get(&Key::from(key)).filter(|value| !value.is_null())
}

/// `(string) $params[$key]` as the DSN writes it.
pub(crate) fn param_text(params: &PhpArray, key: &str) -> Option<String> {
    isset(params, key).map(|value| {
        value
            .to_php_string()
            .map_or_default(|s| s.to_string_lossy().into_owned())
    })
}

/// The `charset` of the DSN (`charset=<name>;`), which PDO gives to
/// mysqlnd before it connects: the name ends at a `;` or at a NUL byte.
/// PDO reads `;;` as a `;` of the name, and no name has one. A name
/// mysqlnd does not know is its error 2019.
fn dsn_charset(text: &str) -> Result<Charset, Exception> {
    let end = text.find([';', '\0']).unwrap_or(text.len());
    let name = if text[end..].starts_with(";;") {
        text
    } else {
        &text[..end]
    };
    Charset::find(name).ok_or_else(|| new_pdo_error(2019, "Unknown character set"))
}

/// The `SQLSTATE` descriptions of `pdo_sqlstate_state_to_description()`.
fn sql_state_description(state: &str) -> &'static str {
    match state {
        "00000" => "No error",
        "01000" => "Warning",
        "07001" => "Wrong number of parameters",
        "08001" => "Client unable to establish connection",
        "08003" => "Connection does not exist",
        "08004" => "Server rejected the connection",
        "08S01" => "Communication link failure",
        "0A000" => "Feature not supported",
        "21000" => "Cardinality violation",
        "21S01" => "Insert value list does not match column list",
        "21S02" => "Degree of derived table does not match column list",
        "01004" | "22001" => "String data, right truncated",
        "22003" => "Numeric value out of range",
        "22007" => "Invalid datetime format",
        "22008" => "Datetime field overflow",
        "22012" => "Division by zero",
        "22018" => "Invalid character value for cast specification",
        "23000" => "Integrity constraint violation",
        "24000" => "Invalid cursor state",
        "25000" => "Invalid transaction state",
        "28000" => "Invalid authorization specification",
        "3D000" => "Invalid catalog name",
        "3F000" => "Invalid schema name",
        "40001" => "Serialization failure",
        "42000" => "Syntax error or access violation",
        "42S01" => "Base table or view already exists",
        "42S02" => "Base table or view not found",
        "42S11" => "Index already exists",
        "42S12" => "Index not found",
        "42S21" => "Column already exists",
        "42S22" => "Column not found",
        "44000" => "WITH CHECK OPTION violation",
        "HY000" => "General error",
        "HY001" => "Memory allocation error",
        "HY093" => "Invalid parameter number",
        "HYT00" => "Timeout expired",
        "IM001" => "Driver does not support this function",
        _ => "<<Unknown error>>",
    }
}

/// The operating system's message, without Rust's "(os error N)".
fn os_message(message: &str) -> String {
    match message.find(" (os error ") {
        Some(end) => message[..end].to_owned(),
        None => message.to_owned(),
    }
}

/// The `SQLSTATE`, error number and message of what the `mysql` crate
/// returned: a server error as `MySQL` gives it, a network error as
/// mysqlnd's client error `network_code`.
pub(crate) fn mysql_error(error: &mysql::Error, network_code: i64) -> (String, i64, String) {
    // A lost connection reaches the packet codec on Windows: its source
    // is the I/O error.
    if let mysql::Error::CodecError(codec) = error
        && let Some(io) = std::error::Error::source(codec)
            .and_then(|source| source.downcast_ref::<std::io::Error>())
    {
        return mysql_error(
            &mysql::Error::IoError(std::io::Error::new(io.kind(), io.to_string())),
            network_code,
        );
    }
    match error {
        // The server's error 4031, which it sends before it closes an idle
        // connection: its sequence number is that of no command, and the
        // client drops the message (issue 69).
        // The crate does not export the error's type.
        mysql::Error::CodecError(codec) if codec.to_string() == "Packets out of sync" => {
            ("HY000".to_owned(), 4031, INACTIVITY.to_owned())
        }
        mysql::Error::MySqlError(server) => (
            server.state.clone(),
            i64::from(server.code),
            server.message.clone(),
        ),
        mysql::Error::IoError(io) => {
            let message = if network_code == 2006 {
                "MySQL server has gone away".to_owned()
            } else {
                os_message(&io.to_string())
            };
            ("HY000".to_owned(), network_code, message)
        }
        mysql::Error::DriverError(mysql::DriverError::CouldNotConnect(Some((
            _,
            description,
            _,
        )))) => ("HY000".to_owned(), 2002, os_message(description)),
        // An account with a plugin the client does not speak:
        // `sha256_password` (issue 68). The server also names it for some
        // users that do not exist.
        mysql::Error::DriverError(mysql::DriverError::UnknownAuthPlugin(plugin)) => {
            ("HY000".to_owned(), 2054, unknown_auth_plugin(plugin))
        }
        mysql::Error::DriverError(mysql::DriverError::ConnectTimeout) => {
            ("HY000".to_owned(), 2002, "Connection timed out".to_owned())
        }
        other => ("HY000".to_owned(), 0, other.to_string()),
    }
}

/// The message of the server's error 4031.
const INACTIVITY: &str = "The client was disconnected by the server because of inactivity. See wait_timeout and interactive_timeout for configuring this behavior.";

/// The message of mysqlnd's error 2054.
fn unknown_auth_plugin(plugin: &str) -> String {
    format!("The server requested authentication method unknown to the client [{plugin}]")
}

/// `PDO\Exception::new($pdoException)` for an error of a statement.
fn statement_error(state: &str, code: i64, message: &str) -> Exception {
    Exception::driver(
        Exception::PDO_EXCEPTION,
        format!(
            "SQLSTATE[{state}]: {}: {code} {message}",
            sql_state_description(state)
        ),
        Some(state.to_owned()),
        code,
    )
}

/// `PDO\Exception::new($pdoException)` for what the `mysql` crate
/// returned.
fn pdo_exception(error: &mysql::Error) -> Exception {
    let (state, code, message) = mysql_error(error, 2006);
    statement_error(&state, code, &message)
}

/// `PDO\Exception::new($pdoException)` for an error of `new PDO()`.
fn connect_error(error: &mysql::Error, tls: Option<&Tls>) -> Exception {
    if let Some(problem) = tls.and_then(|_| mysql_tls::connect_problem(error)) {
        return tls_error(problem);
    }
    // mysqlnd reports every connection error under `HY000`, whatever the
    // server's own `SQLSTATE`.
    let (_, code, message) = mysql_error(error, 2002);
    new_pdo_error(code, &message)
}

fn tls_error((code, message): mysql_tls::Problem) -> Exception {
    new_pdo_error(code, message)
}

fn new_pdo_error(code: i64, message: &str) -> Exception {
    command_error(&("HY000".to_owned(), code, message.to_owned()))
}

/// The error of `new PDO()` for a statement that runs while it connects
/// (`MYSQL_ATTR_INIT_COMMAND`).
fn command_error((state, code, message): &(String, i64, String)) -> Exception {
    Exception::driver(
        Exception::PDO_EXCEPTION,
        format!("SQLSTATE[{state}] [{code}] {message}"),
        Some(state.clone()),
        *code,
    )
}

/// mysqlnd's `CR_COMMANDS_OUT_OF_SYNC`, as PDO words it: what every
/// statement gives after `exec()` left a result set unread, and while an
/// unbuffered result has rows to read.
fn commands_out_of_sync() -> Exception {
    statement_error(
        "HY000",
        2014,
        "Cannot execute queries while other unbuffered queries are active.  Consider using PDOStatement::fetchAll().  Alternatively, if your code is only ever going to run against mysql, you may enable query buffering by setting the PDO::MYSQL_ATTR_USE_BUFFERED_QUERY attribute.",
    )
}

/// An error PDO raises itself, with an `SQLSTATE` and no driver code.
fn pdo_error(state: &str, detail: &str) -> Exception {
    Exception::driver(
        Exception::PDO_EXCEPTION,
        format!(
            "SQLSTATE[{state}]: {}: {detail}",
            sql_state_description(state)
        ),
        Some(state.to_owned()),
        0,
    )
}

/// A PDO error raised outside `MySQL` (no `SQLSTATE`).
fn pdo_message(message: &str) -> Exception {
    Exception::driver(Exception::PDO_EXCEPTION, message, None, 0)
}

/// The largest packet `MySQL` sends or accepts (`max_allowed_packet`'s
/// maximum). Giving it keeps the `mysql` crate from asking the server.
pub(crate) const MAX_ALLOWED_PACKET: usize = 1 << 30;

impl DriverInterface for Driver {
    fn class(&self) -> &str {
        Self::CLASS
    }

    fn connect<'a>(
        &'a self,
        params: &'a PhpArray,
    ) -> BoxFuture<'a, Result<Arc<dyn DriverConnection>, Exception>> {
        for key in ["user", "password"] {
            if let Some(value) = isset(params, key)
                && !matches!(value, Value::String(_))
            {
                return Box::pin(future::ready(Err(not_a_string_or_null(key, value))));
            }
        }
        match Mode::of(params) {
            Ok(Mode::Blocking) => {}
            Ok(mode @ Mode::Async) => return mode.run(async_connection::connect(params)),
            Err(error) => return Box::pin(future::ready(Err(error))),
        }
        blocking(move || {
            let results = PdoAttributes::new(params)?;
            let attributes = Attributes::new(params)?;
            let dsn = Dsn::new(params)?;
            let charset = dsn.charset;
            let set_names = dsn.set_names();
            let mut options = OptsBuilder::new()
                .ip_or_hostname(Some(dsn.host))
                .tcp_port(dsn.port)
                .user(Some(dsn.user))
                .pass(dsn.password)
                .db_name(dsn.dbname)
                .socket(dsn.unix_socket)
                .prefer_socket(false)
                .stmt_cache_size(0)
                .max_allowed_packet(Some(MAX_ALLOWED_PACKET))
                .pool_opts(
                    PoolOpts::default()
                        .with_constraints(PoolConstraints::new_const::<1, 1>())
                        .with_reset_connection(false)
                        .with_check_health(false),
                )
                .init(vec![set_names]);
            let tls = tls(params)?;
            options = attributes.blocking(options);
            options = options.ssl_opts(tls.as_ref().map(|tls| tls.options.clone()));
            let failed = |e: mysql::Error| connect_error(&e, tls.as_ref());
            let pool = Pool::new(options).map_err(failed)?;
            let mut connection = pool.get_conn().map_err(failed)?;
            let server_version = connection
                .query_first::<String, _>("SELECT VERSION()")
                .map_err(failed)?
                .unwrap_or_default();
            for command in &attributes.commands {
                connection
                    .query_drop(command)
                    .map_err(|e| command_error(&mysql_error(&e, 2006)))?;
            }
            Ok(results.apply(Arc::new(PdoConnection {
                inner: Arc::new(Mutex::new(Inner {
                    charset,
                    no_backslash_escapes: connection.no_backslash_escape(),
                    pool,
                    transaction: Transaction::new(connection.as_mut()),
                    connection: Some(connection),
                    statements: attributes.statements,
                    local_infile: attributes.local_infile,
                    unclosed: Vec::new(),
                    last_insert_id: 0,
                    out_of_sync: false,
                    persistent: is_persistent(params),
                    buffered: driver_option(params, Inner::ATTR_USE_BUFFERED_QUERY)
                        .is_none_or(Value::is_truthy),
                })),
                server_version,
            })))
        })
    }

    fn get_database_platform<'a>(
        &'a self,
        version_provider: &'a dyn ServerVersionProvider,
    ) -> BoxFuture<'a, Result<PlatformBox, Exception>> {
        self.mysql_database_platform(version_provider)
    }

    fn get_exception_converter(&self) -> Arc<dyn ExceptionConverter> {
        self.mysql_exception_converter()
    }
}

/// `constructPdoDsn()`, as the options of the client.
struct Dsn {
    host: String,
    port: u16,
    user: String,
    password: Option<String>,
    dbname: Option<String>,
    unix_socket: Option<String>,
    /// The character set of the connection: `utf8mb4`, or the `charset`
    /// parameter.
    charset: Charset,
}

impl Dsn {
    /// Fails as `new PDO()` does for a `charset` that mysqlnd does not
    /// know, before the client connects.
    fn new(params: &PhpArray) -> Result<Self, Exception> {
        let charset = match param_text(params, "charset") {
            Some(name) => dsn_charset(&name)?,
            None => Charset::default(),
        };
        Ok(Self {
            host: param_text(params, "host")
                .filter(|host| !host.is_empty())
                .unwrap_or_else(|| "localhost".to_owned()),
            port: param_text(params, "port").map_or(3306, |port| {
                // The DSN's `port=` is read with `atoi()`.
                let digits: String = port
                    .trim()
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                digits.parse().unwrap_or(3306)
            }),
            user: param_text(params, "user").unwrap_or_default(),
            password: param_text(params, "password").filter(|p| !p.is_empty()),
            dbname: param_text(params, "dbname"),
            unix_socket: param_text(params, "unix_socket"),
            charset,
        })
    }

    /// What the client sends after the handshake. The client asks for
    /// `utf8mb4_general_ci` there; mysqlnd's `utf8mb4` gets the server's
    /// default collation for it (`utf8mb4_0900_ai_ci` on `MySQL` 8), as
    /// `SET NAMES` does.
    fn set_names(&self) -> String {
        format!("SET NAMES {}", self.charset.name())
    }
}

/// `! empty($params['persistent'])`, or the `PDO::ATTR_PERSISTENT` driver
/// option.
fn is_persistent(params: &PhpArray) -> bool {
    params
        .get(&Key::from("persistent"))
        .is_some_and(Value::is_truthy)
        || driver_option(params, Inner::ATTR_PERSISTENT).is_some_and(Value::is_truthy)
}

/// TLS, when one of the `PDO::MYSQL_ATTR_SSL_*` driver options asks for it.
fn tls(params: &PhpArray) -> Result<Option<Tls>, Exception> {
    let text = |attribute| {
        driver_option(params, attribute).map(|value| {
            value
                .to_php_string()
                .map_or_default(|s| s.to_string_lossy().into_owned())
        })
    };
    let files = Files {
        key: text(Inner::ATTR_SSL_KEY),
        cert: text(Inner::ATTR_SSL_CERT),
        ca: text(Inner::ATTR_SSL_CA),
        capath: text(Inner::ATTR_SSL_CAPATH),
        cipher: text(Inner::ATTR_SSL_CIPHER),
    };
    if !files.any() {
        return Ok(None);
    }
    let verify =
        driver_option(params, Inner::ATTR_SSL_VERIFY_SERVER_CERT).is_none_or(Value::is_truthy);
    if param_text(params, "unix_socket").is_some_and(|socket| !socket.is_empty()) {
        return Err(tls_error(CANNOT_CONNECT));
    }
    Tls::new(&files, verify).map(Some).map_err(tls_error)
}

/// The `MySQL` connection (PHP's `PDO` object).
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags of PHP's PDO connection state"
)]
pub struct Inner {
    /// The home of the one connection. A `QueryResult` that reads its rows
    /// later must own the connection, and gives it back here when it is
    /// dropped.
    pool: Pool,
    /// `None` while an unbuffered result reads its rows.
    connection: Option<PooledConn>,
    /// Statements dropped while the connection was away, to close on the
    /// server.
    unclosed: Vec<mysql::Statement>,
    /// The character set the connection was made with: `quote()` escapes
    /// for it.
    charset: Charset,
    /// The SQL mode `NO_BACKSLASH_ESCAPES`, as last seen: `quote()` works
    /// while the connection is away.
    no_backslash_escapes: bool,
    transaction: Transaction,
    statements: Statements,
    local_infile: LocalInfile,
    /// `mysql_insert_id()`: the `AUTO_INCREMENT` value of the last
    /// statement.
    last_insert_id: u64,
    /// `exec()` ran a statement that returned a result set: PDO leaves it
    /// unread, and mysqlnd refuses every later statement on the
    /// connection (`CR_COMMANDS_OUT_OF_SYNC`).
    out_of_sync: bool,
    /// `PDO::ATTR_PERSISTENT`.
    persistent: bool,
    /// `PDO::MYSQL_ATTR_USE_BUFFERED_QUERY`.
    buffered: bool,
}

impl Inner {
    /// `PDO::MYSQL_ATTR_USE_BUFFERED_QUERY` (`Pdo\Mysql::ATTR_USE_BUFFERED_QUERY`).
    pub const ATTR_USE_BUFFERED_QUERY: i64 = 1000;

    /// `PDO::ATTR_PERSISTENT`.
    pub const ATTR_PERSISTENT: i64 = 12;

    /// `PDO::MYSQL_ATTR_SSL_KEY` (`Pdo\Mysql::ATTR_SSL_KEY`): the file of the
    /// client's private key.
    pub const ATTR_SSL_KEY: i64 = 1007;
    /// `PDO::MYSQL_ATTR_SSL_CERT`: the file of the client's certificate.
    pub const ATTR_SSL_CERT: i64 = 1008;
    /// `PDO::MYSQL_ATTR_SSL_CA`: the file of the authorities to trust.
    pub const ATTR_SSL_CA: i64 = 1009;
    /// `PDO::MYSQL_ATTR_SSL_CAPATH`: the directory of the authorities to
    /// trust.
    pub const ATTR_SSL_CAPATH: i64 = 1010;
    /// `PDO::MYSQL_ATTR_SSL_CIPHER`: OpenSSL's list of ciphers.
    pub const ATTR_SSL_CIPHER: i64 = 1011;
    /// `PDO::MYSQL_ATTR_SSL_VERIFY_SERVER_CERT`: whether the certificate of
    /// the server is checked, `true` by default.
    pub const ATTR_SSL_VERIFY_SERVER_CERT: i64 = 1014;

    /// `PDO::getAttribute($attribute)` of `ATTR_PERSISTENT` and
    /// `MYSQL_ATTR_USE_BUFFERED_QUERY`, or `None` for an attribute this
    /// driver does not have.
    pub fn get_attribute(&self, attribute: i64) -> Option<Value> {
        match attribute {
            Self::ATTR_PERSISTENT => Some(Value::Bool(self.persistent)),
            Self::ATTR_USE_BUFFERED_QUERY => Some(Value::Bool(self.buffered)),
            _ => None,
        }
    }

    /// `PDO::setAttribute($attribute, $value)` of
    /// `MYSQL_ATTR_USE_BUFFERED_QUERY`: whether the next results read all
    /// their rows at once. `false` for an attribute this driver cannot set.
    ///
    /// # Errors
    ///
    /// PDO's `TypeError` for a value that is not a bool or an int.
    pub fn set_attribute(&mut self, attribute: i64, value: &Value) -> Result<bool, Exception> {
        if attribute != Self::ATTR_USE_BUFFERED_QUERY {
            return Ok(false);
        }
        if !matches!(value, Value::Bool(_) | Value::Int(_)) {
            return Err(Exception::new(
                Exception::TYPE_ERROR,
                format!(
                    "Attribute value must be of type bool for selected attribute, {} given",
                    value.debug_type()
                ),
            ));
        }
        self.buffered = value.is_truthy();
        Ok(true)
    }

    /// `PDO::inTransaction()`: whether the server has an active transaction.
    /// A `START TRANSACTION`, `COMMIT` or implicit commit that ran as a
    /// statement counts too.
    pub fn in_transaction(&mut self) -> bool {
        let connection = self.connection.as_mut().filter(|_| !self.out_of_sync);
        self.transaction.is_active(connection.map(AsMut::as_mut))
    }

    /// What PDO does after a statement: reads the state of the transaction,
    /// and throws the error of a `LOAD DATA LOCAL INFILE`.
    #[expect(clippy::fn_params_excessive_bools, reason = "two facts about the SQL")]
    fn ran(&mut self, rows: bool, several: bool) -> Result<(), Exception> {
        if let Some(connection) = &self.connection {
            self.transaction.read(connection.as_ref(), rows, several);
        }
        self.local_infile.failure().map_or(Ok(()), Err)
    }

    /// Refuses SQL with several statements when
    /// `MYSQL_ATTR_MULTI_STATEMENTS` is off: the client asks for them
    /// always, but the server prepares only one, and gives the error.
    fn check_several(&mut self, sql: &str) -> Result<(), Exception> {
        if self.statements.several || !self.has_several(sql) {
            return Ok(());
        }
        let connection = self.ready()?;
        let statement = connection.prep(sql).map_err(|e| pdo_exception(&e))?;
        let _ = connection.close(statement);
        Ok(())
    }

    fn has_several(&self, sql: &str) -> bool {
        several::statements(sql, self.no_backslash_escapes()).len() > 1
    }

    fn no_backslash_escapes(&self) -> bool {
        self.connection
            .as_ref()
            .map_or(self.no_backslash_escapes, |c| c.no_backslash_escape())
    }

    /// The `mysql` crate's connection, or `None` while an unbuffered result
    /// reads its rows from it.
    pub fn connection(&mut self) -> Option<&mut Conn> {
        self.connection.as_mut().map(AsMut::as_mut)
    }

    /// The connection for a statement, or error 2014.
    fn ready(&mut self) -> Result<&mut PooledConn, Exception> {
        self.connection
            .as_mut()
            .filter(|_| !self.out_of_sync)
            .ok_or_else(commands_out_of_sync)
    }

    /// The connection, for an unbuffered result to own.
    fn take(&mut self) -> Result<PooledConn, Exception> {
        self.no_backslash_escapes = self.ready()?.no_backslash_escape();
        self.connection.take().ok_or_else(commands_out_of_sync)
    }

    /// Takes the connection back after the `QueryResult` that owned it was
    /// dropped.
    fn take_back(&mut self) {
        self.connection = self.pool.get_conn().ok();
        if let Some(connection) = &mut self.connection {
            for statement in self.unclosed.drain(..) {
                let _ = connection.close(statement);
            }
        }
    }

    /// Closes a statement on the server, now or when the connection is back.
    fn close(&mut self, statement: mysql::Statement) {
        match &mut self.connection {
            Some(connection) => {
                let _ = connection.close(statement);
            }
            None => self.unclosed.push(statement),
        }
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

/// `Doctrine\DBAL\Driver\PDO\Connection` on a `MySQL` database.
struct PdoConnection {
    inner: Arc<Mutex<Inner>>,
    /// `PDO::ATTR_SERVER_VERSION`, read when connecting.
    server_version: String,
}

/// A `?` of the SQL sent to the server: the parameter it binds.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Placeholder {
    /// A `?`, by its position (from 1).
    Positional(i64),
    /// A `:name` (with its colon), rewritten as `?`.
    Named(Vec<u8>),
}

/// The SQL with its named placeholders rewritten as `?`, as PDO rewrites
/// them for the server.
#[derive(Default)]
struct Placeholders {
    sql: Vec<u8>,
    list: Vec<Placeholder>,
    /// Where each `?` is in `sql`.
    offsets: Vec<usize>,
    positional: i64,
    named: bool,
}

impl Visitor for Placeholders {
    type Error = std::convert::Infallible;

    fn accept_positional_parameter(&mut self, sql: &[u8]) -> Result<(), Self::Error> {
        self.positional += 1;
        self.list.push(Placeholder::Positional(self.positional));
        self.offsets.push(self.sql.len());
        self.sql.extend_from_slice(sql);
        Ok(())
    }

    fn accept_named_parameter(&mut self, sql: &[u8]) -> Result<(), Self::Error> {
        self.named = true;
        self.list.push(Placeholder::Named(sql.to_vec()));
        self.offsets.push(self.sql.len());
        self.sql.push(b'?');
        Ok(())
    }

    fn accept_other(&mut self, sql: &[u8]) -> Result<(), Self::Error> {
        self.sql.extend_from_slice(sql);
        Ok(())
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

/// A bound value, converted as PDO converts it for its type.
fn argument(value: &Value, r#type: ParameterType) -> Result<mysql::Value, Exception> {
    if value.is_null() || r#type == ParameterType::Null {
        return Ok(mysql::Value::NULL);
    }
    Ok(match r#type {
        ParameterType::Null => mysql::Value::NULL,
        ParameterType::Integer => mysql::Value::Int(php_value::numeric::int_cast(value)),
        // PDO binds `(bool) $value` for `PARAM_BOOL`.
        ParameterType::Boolean => mysql::Value::Int(i64::from(value.is_truthy())),
        ParameterType::LargeObject => match super::pdo_lob_stream(value)? {
            Some(bytes) => mysql::Value::Bytes(bytes),
            None => mysql::Value::Bytes(bound_string(value)?),
        },
        ParameterType::String | ParameterType::Ascii | ParameterType::Binary => {
            mysql::Value::Bytes(bound_string(value)?)
        }
    })
}

/// What running a statement gives: the first result set (or none), the
/// affected rows, and the columns.
#[derive(Default)]
struct Ran {
    columns: Vec<PhpString>,
    rows: VecDeque<Vec<Value>>,
    affected_rows: u64,
}

/// What mysqlnd needs to know of a column to give its values.
#[derive(Clone)]
pub(crate) struct ColumnInfo {
    pub(crate) name: PhpString,
    r#type: ColumnType,
    decimals: u8,
}

impl From<&Column> for ColumnInfo {
    fn from(column: &Column) -> Self {
        Self {
            name: PhpString::from(column.name_ref().to_vec()),
            r#type: column.column_type(),
            decimals: column.decimals(),
        }
    }
}

/// The columns of a result. With `ATTR_FETCH_TABLE_NAMES` a name starts
/// with the one of its table.
fn column_infos(columns: &[Column], table_names: bool) -> Vec<ColumnInfo> {
    let mut infos: Vec<ColumnInfo> = columns.iter().map(ColumnInfo::from).collect();
    if table_names {
        for (info, column) in infos.iter_mut().zip(columns) {
            info.name = PhpString::from([column.table_ref(), column.name_ref()].join(&b'.'));
        }
    }
    infos
}

/// `NOT_FIXED_DEC`: the `decimals` of a `FLOAT` without a number of digits.
const NOT_FIXED_DECIMALS: u8 = 31;

/// An integer column type (`BIT` aside).
fn is_integer(r#type: ColumnType) -> bool {
    matches!(
        r#type,
        ColumnType::MYSQL_TYPE_TINY
            | ColumnType::MYSQL_TYPE_SHORT
            | ColumnType::MYSQL_TYPE_INT24
            | ColumnType::MYSQL_TYPE_LONG
            | ColumnType::MYSQL_TYPE_LONGLONG
    )
}

/// A value of the text protocol (`query()`, `exec()`), as mysqlnd gives
/// it.
fn text_value(bytes: Vec<u8>, column: &ColumnInfo) -> Value {
    match column.r#type {
        t if is_integer(t) => integer(String::from_utf8_lossy(&bytes).into_owned()),
        ColumnType::MYSQL_TYPE_FLOAT | ColumnType::MYSQL_TYPE_DOUBLE => {
            match String::from_utf8_lossy(&bytes).parse::<f64>() {
                Ok(f) => Value::Float(f),
                Err(_) => Value::String(PhpString::from(bytes)),
            }
        }
        ColumnType::MYSQL_TYPE_BIT => integer(big_endian(&bytes).to_string()),
        _ => Value::String(PhpString::from(bytes)),
    }
}

/// The fraction of a second as mysqlnd writes it: with the column's
/// number of digits (none for 0 or more than 6).
fn fraction(text: &mut String, micro: u32, decimals: u8) {
    if (1..=6).contains(&decimals) {
        let digits = usize::from(decimals);
        let value = micro / 10u32.pow(6 - u32::from(decimals));
        let _ = write!(text, ".{value:0digits$}");
    }
}

/// A value of the binary protocol (a prepared statement), as mysqlnd's
/// `ps_fetch_*()` gives it.
fn binary_value(value: mysql::Value, column: &ColumnInfo) -> Value {
    match value {
        mysql::Value::NULL => Value::Null,
        // PDO prepares on the client by default, so a `YEAR` comes back
        // as the text protocol gives it: a string.
        mysql::Value::Int(i) if column.r#type == ColumnType::MYSQL_TYPE_YEAR => {
            Value::String(PhpString::from(i.to_string()))
        }
        mysql::Value::Int(i) => Value::Int(i),
        mysql::Value::UInt(u) => integer(u.to_string()),
        mysql::Value::Float(f) => {
            // `mysql_float_to_double()`: the digits after the point of a
            // `FLOAT(M,D)`, or else `FLT_DIG` (6) digits.
            let text = match column.decimals {
                decimals @ 0..NOT_FIXED_DECIMALS => format!("{f:.*}", usize::from(decimals)),
                _ => format!("{f:.5e}"),
            };
            Value::Float(text.parse().unwrap_or_else(|_| f64::from(f)))
        }
        mysql::Value::Double(d) => Value::Float(d),
        mysql::Value::Date(year, month, day, hour, minute, second, micro) => {
            let mut text = format!("{year:04}-{month:02}-{day:02}");
            if column.r#type != ColumnType::MYSQL_TYPE_DATE
                && column.r#type != ColumnType::MYSQL_TYPE_NEWDATE
            {
                let _ = write!(text, " {hour:02}:{minute:02}:{second:02}");
                fraction(&mut text, micro, column.decimals);
            }
            Value::String(PhpString::from(text))
        }
        mysql::Value::Time(negative, days, hours, minutes, seconds, micro) => {
            let hours = days * 24 + u32::from(hours);
            let mut text = format!(
                "{}{hours:02}:{minutes:02}:{seconds:02}",
                if negative { "-" } else { "" }
            );
            fraction(&mut text, micro, column.decimals);
            Value::String(PhpString::from(text))
        }
        mysql::Value::Bytes(bytes) => match column.r#type {
            ColumnType::MYSQL_TYPE_BIT => integer(big_endian(&bytes).to_string()),
            t if is_integer(t) => integer(String::from_utf8_lossy(&bytes).into_owned()),
            _ => Value::String(PhpString::from(bytes)),
        },
    }
}

/// The values of a row.
pub(crate) fn row_values(row: Row, columns: &[ColumnInfo], binary: bool) -> Vec<Value> {
    row.unwrap_raw()
        .into_iter()
        .zip(columns)
        .map(|(value, column)| match value {
            None | Some(mysql::Value::NULL) => Value::Null,
            Some(mysql::Value::Bytes(bytes)) if !binary => text_value(bytes, column),
            Some(value) => binary_value(value, column),
        })
        .collect()
}

/// How a statement's result sets are read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Read {
    /// `query()` and `execute()`: PDO reads the first result set; the
    /// others (and their errors) are only seen by `nextRowset()`, which
    /// DBAL does not call.
    First,
    /// `exec()`: a first result set with columns is left unread (and the
    /// connection out of sync); otherwise every result set is read, and
    /// an error of any of them is the statement's.
    All,
}

/// Reads the result sets of a statement: the first one's columns, rows
/// and affected rows, and the last read one's `AUTO_INCREMENT` value.
#[expect(clippy::fn_params_excessive_bools, reason = "two facts about the SQL")]
fn read<T: mysql::prelude::Protocol>(
    mut result: mysql::QueryResult<'_, '_, '_, T>,
    binary: bool,
    mode: Read,
    table_names: bool,
) -> Result<(Ran, u64), Exception> {
    let mut first: Option<Ran> = None;
    let mut last_insert_id = 0;
    while let Some(set) = result.iter() {
        if first.is_some() && mode == Read::First {
            break;
        }
        let columns = column_infos(set.columns().as_ref(), table_names);
        let affected_rows = set.affected_rows();
        last_insert_id = set.last_insert_id().unwrap_or(0);
        let mut rows = VecDeque::new();
        for row in set {
            let row = row.map_err(|e| pdo_exception(&e))?;
            if first.is_none() {
                rows.push_back(row_values(row, &columns, binary));
            }
        }
        if first.is_none() {
            first = Some(Ran {
                columns: columns.into_iter().map(|c| c.name).collect(),
                rows,
                affected_rows,
            });
        }
    }
    Ok((first.unwrap_or_default(), last_insert_id))
}

/// Runs SQL over the text protocol and reads its first result set.
fn run(inner: &mut Inner, sql: &str) -> Result<Ran, Exception> {
    run_with(inner, sql, Read::First)
}

/// Runs SQL over the text protocol and reads its result sets.
fn run_with(inner: &mut Inner, sql: &str, mode: Read) -> Result<Ran, Exception> {
    inner.ready()?;
    inner.check_several(sql)?;
    let table_names = inner.statements.table_names;
    let several = inner.has_several(sql);
    inner.last_insert_id = 0;
    let result = inner
        .ready()?
        .query_iter(sql)
        .map_err(|e| pdo_exception(&e))?;
    if mode == Read::All && !result.columns().as_ref().is_empty() {
        // The rows are never read: mysqlnd refuses what follows.
        drop(result);
        inner.out_of_sync = true;
        return Ok(Ran::default());
    }
    let (ran, last_insert_id) = read(result, false, mode, table_names)?;
    inner.last_insert_id = last_insert_id;
    inner.ran(!ran.columns.is_empty(), several)?;
    Ok(ran)
}

/// Executes a prepared statement and reads its first result set.
fn execute(
    inner: &mut Inner,
    statement: &mysql::Statement,
    params: Params,
) -> Result<Ran, Exception> {
    inner.ready()?;
    let table_names = inner.statements.table_names;
    inner.last_insert_id = 0;
    let result = inner
        .ready()?
        .exec_iter(statement, params)
        .map_err(|e| pdo_exception(&e))?;
    let (ran, last_insert_id) = read(result, true, Read::First, table_names)?;
    inner.last_insert_id = last_insert_id;
    inner.ran(!ran.columns.is_empty(), false)?;
    Ok(ran)
}

/// The result of a statement that took the connection
/// ([`Inner::take`]): its rows stay on the server. A statement without
/// columns gives the connection back at once.
#[expect(clippy::fn_params_excessive_bools, reason = "two facts about the SQL")]
fn unbuffered<T: mysql::prelude::Protocol>(
    shared: &Arc<Mutex<Inner>>,
    inner: &mut Inner,
    result: mysql::Result<QueryResult<'static, 'static, 'static, T>>,
    binary: bool,
    several: bool,
    unread: fn(QueryResult<'static, 'static, 'static, T>) -> Unread,
) -> Result<Box<dyn DriverResult>, Exception> {
    inner.last_insert_id = 0;
    let ran = match result {
        Ok(result) if !result.columns().as_ref().is_empty() => {
            let columns = column_infos(result.columns().as_ref(), inner.statements.table_names);
            return Ok(Box::new(PdoResult {
                columns: columns.iter().map(|c| c.name.clone()).collect(),
                rows: Rows::Unbuffered(UnbufferedRows {
                    inner: Arc::clone(shared),
                    columns,
                    unread: Some(unread(result)),
                    several,
                }),
                row_count: 0,
                freed: false,
            }));
        }
        Ok(result) => read(result, binary, Read::First, false),
        Err(error) => Err(pdo_exception(&error)),
    };
    inner.take_back();
    let (ran, last_insert_id) = ran?;
    inner.last_insert_id = last_insert_id;
    inner.ran(false, several)?;
    Ok(self::result(ran))
}

/// Runs SQL over the text protocol and leaves its rows on the server.
fn unbuffered_text(
    shared: &Arc<Mutex<Inner>>,
    inner: &mut Inner,
    sql: &str,
) -> Result<Box<dyn DriverResult>, Exception> {
    inner.ready()?;
    inner.check_several(sql)?;
    let several = inner.has_several(sql);
    let ran = sql.run(inner.take()?);
    unbuffered(shared, inner, ran, false, several, Unread::Text)
}

/// An integer, or its text when it does not fit (an unsigned `BIGINT`).
fn integer(text: String) -> Value {
    match text.parse::<i64>() {
        Ok(i) => Value::Int(i),
        Err(_) => Value::String(PhpString::from(text)),
    }
}

/// A `BIT` value's bytes as a number.
fn big_endian(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0u64, |n, &b| (n << 8) | u64::from(b))
}

/// A result of what `run()` read.
fn result(ran: Ran) -> Box<dyn DriverResult> {
    let row_count = if ran.columns.is_empty() {
        i64::try_from(ran.affected_rows).unwrap_or(i64::MAX)
    } else {
        i64::try_from(ran.rows.len()).unwrap_or(i64::MAX)
    };
    Box::new(PdoResult {
        columns: ran.columns,
        rows: Rows::Buffered(ran.rows),
        row_count,
        freed: false,
    })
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
            let (server_sql, bindings) = Bindings::parse(sql)?;
            let mut inner = lock(&self.inner);
            let mut prepared = Prepared::No;
            // Out of sync, the statement is prepared (or fails) when it
            // executes.
            if !inner.statements.emulated
                && let Ok(connection) = inner.ready()
            {
                prepared = match connection.prep(&server_sql) {
                    Ok(statement) => Prepared::One(statement),
                    Err(error) if is_not_preparable(&error) => Prepared::Text,
                    Err(error) => return Err(pdo_exception(&error)),
                };
            } else if inner.statements.emulated && bindings.placeholders.is_empty() {
                prepared = Prepared::Text;
            }
            drop(inner);
            Ok(Box::new(PdoStatement {
                inner: Arc::clone(&self.inner),
                prepared,
                sql: server_sql,
                bindings,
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
            let mut inner = lock(&self.inner);
            if inner.buffered {
                return Ok(result(run(&mut inner, sql)?));
            }
            unbuffered_text(&self.inner, &mut inner, sql)
        })
    }

    fn quote(&self, value: &[u8]) -> Result<PhpString, Exception> {
        let inner = lock(&self.inner);
        Ok(PhpString::from(
            inner.charset.quote(value, inner.no_backslash_escapes()),
        ))
    }

    fn exec<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<i64, Exception>> {
        blocking(move || {
            if sql.is_empty() {
                return Err(empty_statement("exec", "statement"));
            }
            let ran = run_with(&mut lock(&self.inner), sql, Read::All)?;
            Ok(i64::try_from(ran.affected_rows).unwrap_or(i64::MAX))
        })
    }

    fn last_insert_id(&self) -> BoxFuture<'_, Result<Value, Exception>> {
        blocking(move || {
            let last_insert_id = lock(&self.inner).last_insert_id;
            // pdo_mysql returns '0' when there is none.
            if last_insert_id == 0 {
                return Err(Exception::no_identity_value(None));
            }
            Ok(Value::String(PhpString::from(last_insert_id.to_string())))
        })
    }

    fn begin_transaction(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            let mut inner = lock(&self.inner);
            if inner.in_transaction() {
                return Err(pdo_message("There is already an active transaction"));
            }
            run(&mut inner, "START TRANSACTION")?;
            inner.transaction.set(true);
            Ok(())
        })
    }

    fn commit(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            let mut inner = lock(&self.inner);
            if !inner.in_transaction() {
                return Err(pdo_message("There is no active transaction"));
            }
            run(&mut inner, "COMMIT")?;
            inner.transaction.set(false);
            Ok(())
        })
    }

    fn roll_back(&self) -> BoxFuture<'_, Result<(), Exception>> {
        blocking(move || {
            let mut inner = lock(&self.inner);
            if !inner.in_transaction() {
                return Err(pdo_message("There is no active transaction"));
            }
            inner.transaction.set(false);
            run(&mut inner, "ROLLBACK")?;
            Ok(())
        })
    }

    fn get_server_version(&self) -> BoxFuture<'_, Result<String, Exception>> {
        Box::pin(async move { Ok(self.server_version.clone()) })
    }

    /// The `MySQL` connection (PHP's `PDO` object): the mutex that holds
    /// the `mysql` crate's connection and PDO's state.
    fn get_native_connection(&self) -> NativeConnection {
        Arc::clone(&self.inner) as NativeConnection
    }
}

/// What the server has of a statement.
enum Prepared<T = mysql::Statement> {
    /// Nothing yet: the first `execute()` prepares it.
    No,
    /// The server's statement, to close on drop.
    One(T),
    /// Several statements: each `execute()` prepares them one by one,
    /// because a statement can use what the one before it made.
    Several(Vec<Part>),
    /// SQL without values, for the text protocol.
    Text,
}

/// One of several statements.
#[derive(Clone)]
struct Part {
    sql: String,
    /// Its values, of those of the whole SQL.
    values: Range<usize>,
}

/// The server's error 1295: the statement cannot be prepared.
fn is_not_preparable(error: &mysql::Error) -> bool {
    matches!(error, mysql::Error::MySqlError(server) if server.code == 1295)
}

/// The server's error 1064, which it gives when it prepares several
/// statements.
fn is_syntax_error(error: &mysql::Error) -> bool {
    matches!(error, mysql::Error::MySqlError(server) if server.code == 1064)
}

/// `Doctrine\DBAL\Driver\PDO\Statement`.
struct PdoStatement {
    inner: Arc<Mutex<Inner>>,
    prepared: Prepared,
    /// The SQL as the server gets it.
    sql: String,
    bindings: Bindings,
}

/// The values bound to the placeholders of a statement.
struct Bindings {
    placeholders: Vec<Placeholder>,
    /// Where each `?` is in the server's SQL.
    offsets: Vec<usize>,
    /// Bound values by parameter.
    bound: BTreeMap<Key, (Value, ParameterType)>,
    /// A name was bound that the SQL does not have: PDO fails when the
    /// statement executes.
    undefined: bool,
}

impl Bindings {
    /// The SQL of `PDO::prepare()` as the server gets it, and its
    /// placeholders.
    fn parse(sql: &str) -> Result<(String, Self), Exception> {
        if sql.is_empty() {
            return Err(empty_statement("prepare", "query"));
        }
        let mut placeholders = Placeholders::default();
        let Ok(()) = Parser::new(true).parse(sql.as_bytes(), &mut placeholders);
        if placeholders.named && placeholders.positional > 0 {
            return Err(pdo_error("HY093", "mixed named and positional parameters"));
        }
        let server_sql = String::from_utf8(placeholders.sql)
            .map_err(|_| Exception::new(Exception::UNSUPPORTED, "SQL that is not UTF-8"))?;
        Ok((
            server_sql,
            Self {
                placeholders: placeholders.list,
                offsets: placeholders.offsets,
                bound: BTreeMap::new(),
                undefined: false,
            },
        ))
    }

    /// `PDOStatement::bindValue()`.
    fn bind(&mut self, param: &Key, value: Value, r#type: ParameterType) -> Result<(), Exception> {
        let key = match param {
            Key::Int(position) => {
                if *position < 1 {
                    return Err(Exception::new(
                        Exception::VALUE_ERROR,
                        "PDOStatement::bindValue(): Argument #1 ($param) must be greater than or equal to 1",
                    ));
                }
                Key::Int(*position)
            }
            Key::Str(name) => {
                let mut name = name.as_bytes().to_vec();
                if name.first() != Some(&b':') {
                    name.insert(0, b':');
                }
                if !self
                    .placeholders
                    .contains(&Placeholder::Named(name.clone()))
                {
                    self.undefined = true;
                    return Ok(());
                }
                Key::from(PhpString::from(name))
            }
        };
        self.bound.insert(key, (value, r#type));
        Ok(())
    }

    /// The statements of the server's SQL.
    fn parts(&self, sql: &str, no_backslash_escapes: bool) -> Vec<Part> {
        let before = |end| self.offsets.partition_point(|offset| *offset < end);
        several::statements(sql, no_backslash_escapes)
            .into_iter()
            .map(|range| Part {
                values: before(range.start)..before(range.end),
                sql: sql[range].to_owned(),
            })
            .collect()
    }

    /// The values to execute the statement with.
    fn arguments(&self) -> Result<Vec<mysql::Value>, Exception> {
        if self.undefined {
            return Err(pdo_error("HY093", "parameter was not defined"));
        }
        let positional = self
            .placeholders
            .iter()
            .filter(|p| matches!(p, Placeholder::Positional(_)))
            .count();
        let past_the_end = self.bound.keys().any(|key| {
            matches!(key, Key::Int(i) if usize::try_from(*i).map_or(true, |i| i > positional))
        });
        if past_the_end {
            // With no placeholder at all PDO counts the parameters.
            return Err(if self.placeholders.is_empty() {
                parameter_mismatch()
            } else {
                pdo_error("HY093", "parameter was not defined")
            });
        }
        let mut arguments = Vec::with_capacity(self.placeholders.len());
        for placeholder in &self.placeholders {
            let key = match placeholder {
                Placeholder::Positional(position) => Key::Int(*position),
                Placeholder::Named(name) => Key::from(PhpString::from(name.clone())),
            };
            let Some((value, r#type)) = self.bound.get(&key) else {
                return Err(parameter_mismatch());
            };
            arguments.push(argument(value, *r#type)?);
        }
        Ok(arguments)
    }
}

fn params(arguments: Vec<mysql::Value>) -> Params {
    if arguments.is_empty() {
        Params::Empty
    } else {
        Params::Positional(arguments)
    }
}

impl Drop for PdoStatement {
    /// `mysqlnd_stmt_close()`: PHP closes the statement on the server
    /// when the `PDOStatement` is destroyed.
    fn drop(&mut self) {
        if let Prepared::One(statement) = mem::replace(&mut self.prepared, Prepared::No) {
            lock(&self.inner).close(statement);
        }
    }
}

/// PDO's error for parameters that do not match the placeholders.
fn parameter_mismatch() -> Exception {
    pdo_error(
        "HY093",
        "number of bound variables does not match number of tokens",
    )
}

impl DriverStatement for PdoStatement {
    fn bind_value(
        &mut self,
        param: &Key,
        value: Value,
        r#type: ParameterType,
    ) -> Result<(), Exception> {
        self.bindings.bind(param, value, r#type)
    }

    fn execute(&mut self) -> BoxFuture<'_, Result<Box<dyn DriverResult>, Exception>> {
        blocking(move || {
            let arguments = self.bindings.arguments()?;
            let mut inner = lock(&self.inner);
            inner.ready()?;
            if matches!(self.prepared, Prepared::No) {
                self.prepared = prepare(&mut inner, &self.sql, &self.bindings)?;
            }
            match &self.prepared {
                Prepared::One(statement) if inner.buffered => {
                    execute(&mut inner, statement, params(arguments)).map(result)
                }
                Prepared::One(statement) => {
                    let query = QueryWithParams {
                        query: statement,
                        params: params(arguments),
                    };
                    let ran = query.run(inner.take()?);
                    unbuffered(&self.inner, &mut inner, ran, true, false, Unread::Binary)
                }
                Prepared::Several(parts) => {
                    execute_several(&mut inner, parts, &arguments).map(result)
                }
                Prepared::No | Prepared::Text if inner.buffered => {
                    run(&mut inner, &self.sql).map(result)
                }
                Prepared::No | Prepared::Text => {
                    unbuffered_text(&self.inner, &mut inner, &self.sql)
                }
            }
        })
    }
}

/// Prepares SQL with values at its first `execute()`.
fn prepare(inner: &mut Inner, sql: &str, bindings: &Bindings) -> Result<Prepared, Exception> {
    let error = match inner.ready()?.prep(sql) {
        Ok(statement) => return Ok(Prepared::One(statement)),
        Err(error) => error,
    };
    if inner.statements.emulated && inner.statements.several && is_syntax_error(&error) {
        let parts = bindings.parts(sql, inner.no_backslash_escapes());
        if parts.len() > 1 {
            return Ok(Prepared::Several(parts));
        }
    }
    Err(pdo_exception(&error))
}

/// Runs several statements. The result is the first one's; an error in a
/// later one stops the rest and is not seen.
fn execute_several(
    inner: &mut Inner,
    parts: &[Part],
    arguments: &[mysql::Value],
) -> Result<Ran, Exception> {
    let mut one = |part: &Part| {
        let statement = inner
            .ready()?
            .prep(&part.sql)
            .map_err(|e| pdo_exception(&e))?;
        let values = arguments[part.values.clone()].to_vec();
        let ran = execute(inner, &statement, params(values));
        let last_insert_id = inner.last_insert_id;
        inner.close(statement);
        Ok((ran?, last_insert_id))
    };
    let Some((first, others)) = parts.split_first() else {
        return Ok(Ran::default());
    };
    let (ran, last_insert_id) = one(first)?;
    for part in others {
        let other: Result<_, Exception> = one(part);
        if other.is_err() {
            break;
        }
    }
    inner.last_insert_id = last_insert_id;
    Ok(ran)
}

/// A result whose rows are still on the server. It owns the connection.
enum Unread {
    Text(QueryResult<'static, 'static, 'static, Text>),
    Binary(QueryResult<'static, 'static, 'static, Binary>),
}

/// The rows of an unbuffered result.
struct UnbufferedRows {
    inner: Arc<Mutex<Inner>>,
    columns: Vec<ColumnInfo>,
    /// `None` after the last row.
    unread: Option<Unread>,
    /// The SQL can hold more than one statement.
    several: bool,
}

impl UnbufferedRows {
    fn next(&mut self) -> Result<Option<Vec<Value>>, Exception> {
        let (row, binary) = match &mut self.unread {
            Some(Unread::Text(result)) => (result.next(), false),
            Some(Unread::Binary(result)) => (result.next(), true),
            None => return Ok(None),
        };
        match row {
            Some(Ok(row)) => Ok(Some(row_values(row, &self.columns, binary))),
            Some(Err(error)) => {
                self.close();
                Err(pdo_exception(&error))
            }
            None => {
                self.close();
                Ok(None)
            }
        }
    }

    /// Skips the rows that are left and gives the connection back.
    fn close(&mut self) {
        if let Some(unread) = self.unread.take() {
            drop(unread);
            let mut inner = lock(&self.inner);
            inner.take_back();
            let Inner {
                connection,
                transaction,
                ..
            } = &mut *inner;
            if let Some(connection) = connection {
                transaction.read(connection.as_ref(), true, self.several);
            }
        }
    }
}

impl Drop for UnbufferedRows {
    fn drop(&mut self) {
        self.close();
    }
}

/// The rows of a result, from the next one on.
enum Rows {
    /// mysqlnd's default: read when the statement executed.
    Buffered(VecDeque<Vec<Value>>),
    Unbuffered(UnbufferedRows),
}

impl Rows {
    fn next(&mut self) -> Result<Option<Vec<Value>>, Exception> {
        match self {
            Self::Buffered(rows) => Ok(rows.pop_front()),
            Self::Unbuffered(rows) => rows.next(),
        }
    }
}

/// `Doctrine\DBAL\Driver\PDO\Result`.
struct PdoResult {
    columns: Vec<PhpString>,
    rows: Rows,
    row_count: i64,
    /// `free()` closed the cursor.
    freed: bool,
}

impl DriverResult for PdoResult {
    fn fetch_numeric(&mut self) -> Result<Option<PhpArray>, Exception> {
        Ok(self.rows.next()?.map(PhpArray::list))
    }

    fn fetch_associative(&mut self) -> Result<Option<PhpArray>, Exception> {
        Ok(self.rows.next()?.map(|row| {
            let mut array = PhpArray::new();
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
        self.freed = true;
        match &mut self.rows {
            Rows::Buffered(rows) => rows.clear(),
            Rows::Unbuffered(rows) => rows.close(),
        }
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
                .ok_or_else(|| Exception::invalid_column_index(index, None)),
        )
    }

    fn class(&self) -> &'static str {
        "Doctrine\\DBAL\\Driver\\PDO\\Result"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(r#type: ColumnType, decimals: u8) -> ColumnInfo {
        ColumnInfo {
            name: PhpString::from("c"),
            r#type,
            decimals,
        }
    }

    #[test]
    fn reads_binary_values_as_mysqlnd() {
        let int = column(ColumnType::MYSQL_TYPE_LONGLONG, 0);
        assert!(Value::Int(-2).identical(&binary_value(mysql::Value::Int(-2), &int)));
        assert!(
            Value::string("18446744073709551615")
                .identical(&binary_value(mysql::Value::UInt(u64::MAX), &int))
        );
        let float = column(ColumnType::MYSQL_TYPE_FLOAT, 31);
        assert!(Value::Float(1.1).identical(&binary_value(mysql::Value::Float(1.1), &float)));
        let fixed = column(ColumnType::MYSQL_TYPE_FLOAT, 2);
        assert!(
            Value::Float(12345.67).identical(&binary_value(mysql::Value::Float(12345.67), &fixed))
        );
        let bit = column(ColumnType::MYSQL_TYPE_BIT, 0);
        assert!(Value::Int(5).identical(&binary_value(mysql::Value::Bytes(vec![0, 5]), &bit)));
        let date = column(ColumnType::MYSQL_TYPE_DATE, 0);
        assert!(Value::string("2012-12-12").identical(&binary_value(
            mysql::Value::Date(2012, 12, 12, 0, 0, 0, 0),
            &date
        )));
        let datetime = column(ColumnType::MYSQL_TYPE_DATETIME, 0);
        assert!(
            Value::string("2012-12-12 01:02:03").identical(&binary_value(
                mysql::Value::Date(2012, 12, 12, 1, 2, 3, 120_000),
                &datetime
            ))
        );
        let datetime3 = column(ColumnType::MYSQL_TYPE_DATETIME, 3);
        assert!(
            Value::string("2012-12-12 01:02:03.120").identical(&binary_value(
                mysql::Value::Date(2012, 12, 12, 1, 2, 3, 120_000),
                &datetime3
            ))
        );
        let time2 = column(ColumnType::MYSQL_TYPE_TIME, 2);
        assert!(Value::string("-25:02:03.50").identical(&binary_value(
            mysql::Value::Time(true, 1, 1, 2, 3, 500_000),
            &time2
        )));
        let decimal = column(ColumnType::MYSQL_TYPE_NEWDECIMAL, 3);
        assert!(Value::string("-2.300").identical(&binary_value(
            mysql::Value::Bytes(b"-2.300".to_vec()),
            &decimal
        )));
    }

    #[test]
    fn reads_text_values_as_mysqlnd() {
        let int = column(ColumnType::MYSQL_TYPE_LONGLONG, 0);
        assert!(Value::Int(-2).identical(&text_value(b"-2".to_vec(), &int)));
        assert!(
            Value::string("18446744073709551615")
                .identical(&text_value(b"18446744073709551615".to_vec(), &int))
        );
        let double = column(ColumnType::MYSQL_TYPE_DOUBLE, 31);
        assert!(Value::Float(0.5).identical(&text_value(b"0.5".to_vec(), &double)));
        let bit = column(ColumnType::MYSQL_TYPE_BIT, 0);
        assert!(Value::Int(5).identical(&text_value(vec![0, 5], &bit)));
    }

    #[test]
    fn rewrites_named_placeholders() {
        let mut placeholders = Placeholders::default();
        let Ok(()) = Parser::new(true).parse(b"SELECT :a, ':b', :a", &mut placeholders);
        assert_eq!(b"SELECT ?, ':b', ?".to_vec(), placeholders.sql);
        assert_eq!(
            vec![
                Placeholder::Named(b":a".to_vec()),
                Placeholder::Named(b":a".to_vec())
            ],
            placeholders.list
        );
    }

    /// The values of the DSN's `charset` that PHP recorded
    /// (`tests/data/mysql_charset.json`, `dsn`): the character set the
    /// server reports, or mysqlnd's error 2019.
    #[test]
    fn reads_the_charset_as_the_dsn_of_pdo() {
        let recording: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/data/mysql_charset.json")).unwrap();
        let wrong: Vec<String> = recording["dsn"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|case| {
                let hex = case[0].as_str().unwrap();
                let text: String = (0..hex.len())
                    .step_by(2)
                    .map(|at| char::from(u8::from_str_radix(&hex[at..at + 2], 16).unwrap()))
                    .collect();
                let read = match dsn_charset(&text) {
                    Ok(charset) => serde_json::json!(["ok", charset.name()]),
                    Err(error) => serde_json::json!([error.code(), null]),
                };
                let recorded = serde_json::json!([case[1], case[2]]);
                (read != recorded).then(|| format!("{text:?}: {read}, PHP {recorded}"))
            })
            .collect();
        assert_eq!(Vec::<String>::new(), wrong);
    }

    #[test]
    fn quotes_as_mysql_real_escape_string() {
        let charset = Charset::default();
        assert_eq!(
            b"'a\\'b\\\\c\\0\\n'".to_vec(),
            charset.quote(b"a'b\\c\0\n", false)
        );
        assert_eq!(b"'a''b\\c'".to_vec(), charset.quote(b"a'b\\c", true));
    }
}
