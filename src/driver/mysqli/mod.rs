//! The mysqli driver (`Doctrine\DBAL\Driver\Mysqli\Driver`), on the `mysql` crate.
//!
//! It gives what PHP 8.4's mysqli (mysqlnd) gives DBAL, as recorded from
//! PHP on `MySQL` 8.4 and `MariaDB` 11.4 (the `mysqli` cargo feature;
//! `tests/data/mysqli.json`, `scripts/record.sh dbal-mysqli`).
//!
//! - Errors are `mysqli_sql_exception`s (PHP's default report mode) with
//!   the server's or mysqlnd's message, `SQLSTATE` and error number; the
//!   driver wraps them in its exceptions. A connection error has the
//!   `SQLSTATE` `HY000`, whatever the server's.
//! - `query()` and `execute()` run prepared statements (the binary
//!   protocol); `exec()` sends the SQL as text and gives the affected
//!   rows (the number of rows for a statement that returns rows). Values
//!   come back as mysqlnd's prepared statements give them (the
//!   `pdo_mysql` driver's binary values).
//! - SQL of several statements fails with the server's syntax error, as
//!   mysqli does not enable them. The `mysql` crate always does, so
//!   `exec()` first asks the server to prepare SQL with a `;` inside it,
//!   and gives that syntax error. The crate also reads `:name` as a
//!   named parameter, which the server refuses: `prepare()` asks the
//!   server to prepare such SQL as text first (`PREPARE ... FROM`), and
//!   gives its syntax error.
//! - `lastInsertId()` is an int: the `AUTO_INCREMENT` value of the last
//!   statement, `NoIdentityValue` when it is 0.
//! - The connection uses `utf8mb4` with the server's default collation
//!   for it, or the `charset` parameter (`set_charset()`; a name mysqlnd
//!   does not know fails with its error 2019).
//!
//! What the port does not do (README.md, Differences): `persistent`
//! connections are not kept between connections (the `host` check is
//! kept); of the `driverOptions` only `MYSQLI_OPT_CONNECT_TIMEOUT`,
//! `MYSQLI_INIT_COMMAND`, `MYSQLI_OPT_READ_TIMEOUT`,
//! `MYSQLI_OPT_WRITE_TIMEOUT`, `MYSQLI_OPT_SSL_VERIFY_SERVER_CERT` and
//! `MYSQLI_OPT_INT_AND_FLOAT_NATIVE` are
//! read, the other options mysqlnd knows are refused; without a `host`
//! (or with `localhost`) mysqlnd uses the Unix socket, this driver
//! connects over TCP to `localhost` unless `unix_socket` is given.
//!
//! The connection is synchronous, as PHP's: every method does its work
//! when its future is first polled and is then ready.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/Mysqli/Driver.php
//! Upstream: doctrine/dbal src/Driver/Mysqli/Initializer.php
//! Upstream: doctrine/dbal src/Driver/Mysqli/Initializer/Charset.php
//! Upstream: doctrine/dbal src/Driver/Mysqli/Initializer/Options.php
//! Upstream: doctrine/dbal src/Driver/Mysqli/Initializer/Secure.php

mod connection;
pub mod exception;
mod result;
mod statement;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use mysql::consts::CapabilityFlags;
use mysql::prelude::Queryable as _;
use mysql::{Conn, OptsBuilder};
use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};

use self::exception::SqlException;
use super::api::ExceptionConverter;
use super::mysql_tls::{self, CANNOT_CONNECT, Files, Tls};
use super::pdo_mysql::{MAX_ALLOWED_PACKET, isset};
use super::{
    AbstractMySQLDriver, BoxFuture, Connection as DriverConnection, Driver as DriverInterface,
    NativeConnection, PlatformBox,
};
use crate::driver::blocking::blocking;
use crate::{Exception, ServerVersionProvider};

/// `$nativeConnection instanceof \mysqli`: whether a native connection
/// is the one this driver's connections return.
pub fn is_mysqli(native_connection: &NativeConnection) -> bool {
    native_connection.is::<Mutex<Mysqli>>()
}

/// PHP's `mysqli` object: the `mysql` crate's connection and what mysqli
/// keeps of the last statement.
pub struct Mysqli {
    connection: Conn,
    /// `mysqli::$insert_id`: the `AUTO_INCREMENT` value of the last
    /// statement.
    insert_id: u64,
}

impl Mysqli {
    /// The `mysql` crate's connection.
    pub fn connection(&mut self) -> &mut Conn {
        &mut self.connection
    }
}

/// The connection, for one call. No lock is held across an await.
#[expect(
    clippy::disallowed_methods,
    reason = "keeps the state of a lock poisoned by a panic elsewhere: PHP has no locks to poison"
)]
fn lock(native: &Mutex<Mysqli>) -> MutexGuard<'_, Mysqli> {
    native.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `Doctrine\DBAL\Driver\Mysqli\Driver`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Driver;

impl Driver {
    pub const CLASS: &'static str = "Doctrine\\DBAL\\Driver\\Mysqli\\Driver";

    pub fn new() -> Self {
        Self
    }
}

impl AbstractMySQLDriver for Driver {}

/// `Connection::OPTION_FLAGS`: the `driverOptions` key of the connection
/// flags.
pub const OPTION_FLAGS: &str = "flags";

/// mysqli's option constants that this driver reads.
const MYSQLI_OPT_CONNECT_TIMEOUT: i64 = 0;
const MYSQLI_INIT_COMMAND: i64 = 3;
const MYSQLI_OPT_READ_TIMEOUT: i64 = 11;
const MYSQLI_OPT_WRITE_TIMEOUT: i64 = 12;
const MYSQLI_OPT_SSL_VERIFY_SERVER_CERT: i64 = 21;
const MYSQLI_OPT_INT_AND_FLOAT_NATIVE: i64 = 201;

/// The connection flags of TLS.
const MYSQLI_CLIENT_SSL_DONT_VERIFY_SERVER_CERT: i64 = 64;
const MYSQLI_CLIENT_SSL: i64 = 2048;

/// The other options mysqlnd knows (`mysqli_options()` sets them).
const KNOWN_OPTIONS: &[i64] = &[1, 2, 4, 5, 6, 7, 8, 9, 10, 35, 202, 203, 204, 205, 206];

/// The character sets mysqlnd knows (`set_charset()` refuses others with
/// its error 2019).
const CHARSETS: &[&str] = &[
    "armscii8", "ascii", "big5", "binary", "cp1250", "cp1251", "cp1256", "cp1257", "cp850",
    "cp852", "cp866", "cp932", "dec8", "eucjpms", "euckr", "gb18030", "gb2312", "gbk", "geostd8",
    "greek", "hebrew", "hp8", "keybcs2", "koi8r", "koi8u", "latin1", "latin2", "latin5", "latin7",
    "macce", "macroman", "sjis", "swe7", "tis620", "ucs2", "ujis", "utf16", "utf16le", "utf32",
    "utf8", "utf8mb3", "utf8mb4",
];

/// A `TypeError` of an argument of a PHP function under
/// `strict_types=1`.
fn type_error(
    function: &str,
    position: usize,
    name: &str,
    r#type: &str,
    value: &Value,
) -> Exception {
    Exception::new(
        Exception::TYPE_ERROR,
        format!(
            "{function}(): Argument #{position} (${name}) must be of type {type}, {} given",
            value.value_name()
        ),
    )
}

/// A `?string` argument of `mysqli::real_connect()`.
fn string_argument(
    position: usize,
    name: &str,
    value: Option<&Value>,
) -> Result<String, Exception> {
    match value {
        None => Ok(String::new()),
        Some(Value::String(s)) => Ok(s.to_string_lossy().into_owned()),
        Some(other) => Err(type_error(
            "mysqli::real_connect",
            position,
            name,
            "?string",
            other,
        )),
    }
}

/// What `compilePreInitializers()` and the `driverOptions` give: the
/// connection's options and its init commands.
struct PreInitialized {
    init: Vec<String>,
    connect_timeout: Option<Duration>,
    read_timeout: Option<Duration>,
    write_timeout: Option<Duration>,
    files: Files,
}

/// A timeout option's value, in seconds (`(int) $value`).
fn seconds(value: &Value) -> Option<Duration> {
    u64::try_from(php_value::numeric::int_cast(value))
        .ok()
        .filter(|&s| s > 0)
        .map(Duration::from_secs)
}

/// `Initializer\Options::initialize()`: `mysqli_options()` for each
/// option; one it refuses is `InvalidOption`.
fn options(driver_options: &PhpArray, into: &mut PreInitialized) -> Result<(), Exception> {
    for (key, value) in driver_options {
        let option = match key {
            Key::Int(option) => *option,
            Key::Str(name) => {
                return Err(type_error(
                    "mysqli_options",
                    2,
                    "option",
                    "int",
                    &Value::String(name.clone()),
                ));
            }
        };
        match option {
            MYSQLI_OPT_CONNECT_TIMEOUT => into.connect_timeout = seconds(value),
            MYSQLI_INIT_COMMAND => into.init.push(
                value
                    .to_php_string()
                    .map_or_default(|s| s.to_string_lossy().into_owned()),
            ),
            MYSQLI_OPT_READ_TIMEOUT => into.read_timeout = seconds(value),
            MYSQLI_OPT_WRITE_TIMEOUT => into.write_timeout = seconds(value),
            // The first changes nothing in PHP either: the flags do. The
            // second is about reads of the text protocol only, which DBAL
            // does not fetch from with this driver.
            MYSQLI_OPT_SSL_VERIFY_SERVER_CERT | MYSQLI_OPT_INT_AND_FLOAT_NATIVE => {}
            known if KNOWN_OPTIONS.contains(&known) => {
                return Err(Exception::new(
                    Exception::UNSUPPORTED,
                    format!("the mysqli driver does not support the option {known}"),
                ));
            }
            unknown => {
                let text = if let Value::Array(_) = value {
                    "Array".to_owned()
                } else {
                    value
                        .to_php_string_or_stringable()
                        .map_or_default(|s| s.to_string_lossy().into_owned())
                };
                return Err(exception::invalid_option(unknown, &text));
            }
        }
    }
    Ok(())
}

/// `compilePreInitializers()`.
fn pre_initializers(params: &PhpArray) -> Result<PreInitialized, Exception> {
    let mut pre = PreInitialized {
        init: Vec::new(),
        connect_timeout: None,
        read_timeout: None,
        write_timeout: None,
        files: Files::default(),
    };
    if let Some(Value::Array(driver_options)) = isset(params, "driverOptions") {
        let mut driver_options = driver_options.clone();
        driver_options.remove(&Key::from(OPTION_FLAGS));
        if !driver_options.is_empty() {
            options(&driver_options, &mut pre)?;
        }
    }
    // `Initializer\Secure`: `mysqli::ssl_set()`, which takes an empty
    // string for one that is not given.
    let file = |position, key: &str, name| match isset(params, key) {
        None => Ok(None),
        Some(Value::String(file)) => {
            Ok(Some(file.to_string_lossy().into_owned()).filter(|file| !file.is_empty()))
        }
        Some(other) => Err(type_error(
            "Doctrine\\DBAL\\Driver\\Mysqli\\Initializer\\Secure::__construct",
            position,
            name,
            "string",
            other,
        )),
    };
    pre.files = Files {
        key: file(1, "ssl_key", "key")?,
        cert: file(2, "ssl_cert", "cert")?,
        ca: file(3, "ssl_ca", "ca")?,
        capath: file(4, "ssl_capath", "capath")?,
        cipher: file(5, "ssl_cipher", "cipher")?,
    };
    Ok(pre)
}

/// `Initializer\Charset::initialize()`: `mysqli::set_charset()`.
fn set_charset(native: &mut Mysqli, charset: &Value) -> Result<(), Exception> {
    let Value::String(charset) = charset else {
        return Err(Exception::new(
            Exception::TYPE_ERROR,
            format!(
                "Doctrine\\DBAL\\Driver\\Mysqli\\Initializer\\Charset::__construct(): Argument #1 ($charset) must be of type string, {} given",
                charset.value_name()
            ),
        ));
    };
    let charset = charset.to_string_lossy().into_owned();
    if !CHARSETS.contains(&charset.to_ascii_lowercase().as_str()) {
        return Err(exception::invalid_charset(
            SqlException {
                message: "Invalid character set was provided".to_owned(),
                sqlstate: "HY000".to_owned(),
                code: 2019,
            },
            &charset,
        ));
    }
    native
        .connection
        .query_drop(format!("SET NAMES {charset}"))
        .map_err(|e| exception::invalid_charset(SqlException::from_mysql(&e, 2006), &charset))
}

/// `mysqli::real_connect()` and its errors (`ConnectionFailed`), with
/// mysqlnd's `SQLSTATE` `HY000`.
fn connect_error(error: &mysql::Error, tls: Option<&Tls>) -> Exception {
    if let Some(problem) = tls.and_then(|_| mysql_tls::connect_problem(error)) {
        return tls_error(problem);
    }
    let mut exception = SqlException::from_mysql(error, 2002);
    "HY000".clone_into(&mut exception.sqlstate);
    exception::connection_failed(exception)
}

fn tls_error((code, message): mysql_tls::Problem) -> Exception {
    exception::connection_failed(SqlException {
        message: message.to_owned(),
        sqlstate: "HY000".to_owned(),
        code,
    })
}

/// TLS, when a file or `MYSQLI_CLIENT_SSL` asks for it. That flag alone
/// checks no certificate.
fn tls(files: &Files, flags: i64, socket: &str) -> Result<Option<Tls>, Exception> {
    if !files.any() && flags & MYSQLI_CLIENT_SSL == 0 {
        return Ok(None);
    }
    let verify = files.any() && flags & MYSQLI_CLIENT_SSL_DONT_VERIFY_SERVER_CERT == 0;
    if !socket.is_empty() {
        return Err(tls_error(CANNOT_CONNECT));
    }
    Tls::new(files, verify).map(Some).map_err(tls_error)
}

impl DriverInterface for Driver {
    fn class(&self) -> &'static str {
        Self::CLASS
    }

    fn connect<'a>(
        &'a self,
        params: &'a PhpArray,
    ) -> BoxFuture<'a, Result<Arc<dyn DriverConnection>, Exception>> {
        blocking(move || {
            let persistent = params
                .get(&Key::from("persistent"))
                .is_some_and(Value::is_truthy);
            if persistent && isset(params, "host").is_none() {
                return Err(exception::host_required());
            }
            let pre = pre_initializers(params)?;
            // The arguments of `real_connect()`, checked in their order.
            let host = match isset(params, "host") {
                // `'p:' . $params['host']`: a persistent connection is
                // not kept here, the host is the same.
                Some(host) if persistent => host
                    .to_php_string()
                    .map_or_default(|s| s.to_string_lossy().into_owned()),
                host => string_argument(1, "hostname", host)?,
            };
            let user = string_argument(2, "username", isset(params, "user"))?;
            let password = string_argument(3, "password", isset(params, "password"))?;
            let dbname = string_argument(4, "database", isset(params, "dbname"))?;
            let port = match isset(params, "port") {
                None => 0,
                Some(Value::Int(port)) => *port,
                Some(other) => {
                    return Err(type_error("mysqli::real_connect", 5, "port", "?int", other));
                }
            };
            let socket = string_argument(6, "socket", isset(params, "unix_socket"))?;
            let flags = match params
                .get(&Key::from("driverOptions"))
                .and_then(Value::as_array)
                .and_then(|options| options.get(&Key::from(OPTION_FLAGS)))
                .filter(|flags| !flags.is_null())
            {
                None => 0,
                Some(Value::Int(flags)) => *flags,
                Some(other) => {
                    return Err(type_error("mysqli::real_connect", 7, "flags", "int", other));
                }
            };
            let host = if host.is_empty() {
                "localhost".to_owned()
            } else {
                host
            };
            let port = u16::try_from(port).ok().filter(|&p| p != 0).unwrap_or(3306);
            // mysqlnd connects with `utf8mb4`, which gets the server's
            // default collation for it, as `SET NAMES` does; the init
            // commands run after it.
            let mut init = vec!["SET NAMES utf8mb4".to_owned()];
            init.extend(pre.init);
            let tls = tls(&pre.files, flags, &socket)?;
            let options = OptsBuilder::new()
                .ip_or_hostname(Some(host))
                .tcp_port(port)
                .user(Some(user))
                .pass(Some(password).filter(|p| !p.is_empty()))
                .db_name(Some(dbname).filter(|d| !d.is_empty()))
                .socket(Some(socket).filter(|s| !s.is_empty()))
                .prefer_socket(false)
                .stmt_cache_size(0)
                .max_allowed_packet(Some(MAX_ALLOWED_PACKET))
                .tcp_connect_timeout(pre.connect_timeout)
                .read_timeout(pre.read_timeout)
                .write_timeout(pre.write_timeout)
                .additional_capabilities(CapabilityFlags::from_bits_truncate(
                    u32::try_from(flags).unwrap_or(0),
                ))
                .ssl_opts(tls.as_ref().map(|tls| tls.options.clone()))
                .init(init);
            let connection = Conn::new(options).map_err(|e| connect_error(&e, tls.as_ref()))?;
            let mut native = Mysqli {
                connection,
                insert_id: 0,
            };
            // `compilePostInitializers()`.
            if let Some(charset) = isset(params, "charset") {
                set_charset(&mut native, charset)?;
            }
            // `mysqli::get_server_info()`.
            let server_version = native
                .connection
                .query_first::<String, _>("SELECT VERSION()")
                .map_err(|e| connect_error(&e, tls.as_ref()))?
                .unwrap_or_default();
            Ok(Arc::new(connection::Connection::new(
                Arc::new(Mutex::new(native)),
                server_version,
            )) as Arc<dyn DriverConnection>)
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
