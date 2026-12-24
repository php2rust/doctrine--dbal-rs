//! The pgsql driver (`Doctrine\DBAL\Driver\PgSQL\Driver`, the `pgsql`
//! cargo feature), on the libpq calls of the `pdo_pgsql` driver.
//!
//! It gives what PHP 8.4's `pgsql` extension gives DBAL, as recorded from
//! PHP (`tests/data/pgsql.json`, `scripts/record.sh dbal-pgsql`).
//!
//! - `query()` is `pg_send_query()` and one `pg_get_result()`: the result
//!   of the first statement of the SQL. The results of the other
//!   statements stay on the connection: the next `pg_send_*()` takes one
//!   of them and fails while more are left (`another command is already in
//!   progress`, twice, as PHP sends twice). `pg_query()` (the `DEALLOCATE`
//!   of a statement that goes away) takes them all first.
//! - `prepare()` turns `?` and `:name` into `$1`, `$2`... and prepares a
//!   named statement (`uniqid('dbal', true)`); `execute()` sends the
//!   bound values as text, in the order of their positions.
//! - Errors are `Doctrine\DBAL\Driver\PgSQL\Exception`: the primary
//!   message of the server and its `SQLSTATE`, code 0; an error of libpq
//!   itself is `pg_last_error()` with no `SQLSTATE`. Connecting fails with
//!   `pg_connect(): Unable to connect to PostgreSQL server: <message>`,
//!   `SQLSTATE` 08006, after an `ErrorException`.
//! - Values come back as the driver maps their type: `bool` as a bool,
//!   `bytea` as its bytes, `float4` and `float8` as `(float)` of the text
//!   (`NaN` and `Infinity` give 0.0), `int2`, `int4` and `int8` as `(int)`,
//!   the others as strings.
//!
//! - The native connection (`get_native_connection()`, a
//!   `Mutex<PgSql>`) has the `pg_*()` functions that LISTEN/NOTIFY and an
//!   asynchronous query need, as recorded from PHP
//!   (`tests/data/pgsql_notify.json`, `scripts/record.sh
//!   dbal-pgsql-notify`): `pg_get_notify()`, `pg_consume_input()`,
//!   `pg_connection_status()`, `pg_get_pid()`, a wait on `pg_socket()`,
//!   `pg_send_query()`, `pg_get_result()` and `pg_close()`.
//!
//! What the port does not do (README.md, Differences): TLS, so `sslmode`
//! `require` and stricter fail; `gssencmode` is ignored; `quote()` does not
//! check the encoding of the value.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PgSQL/Driver.php

mod connection;
mod convert_parameters;
mod exception;
mod result;
mod statement;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub use convert_parameters::ConvertParameters;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};

use super::api::ExceptionConverter;
use super::pdo_pgsql::libpq::{ConnInfo, Notify, PgConn, PgError, PgResult};
use super::{
    AbstractPostgreSQLDriver, BoxFuture, Connection as DriverConnection, Driver as DriverInterface,
    NativeConnection, PlatformBox, Result as DriverResult,
};
use crate::{Exception, ServerVersionProvider};

/// `$nativeConnection instanceof \PgSql\Connection`: whether a native
/// connection is the one this driver's connections return.
pub fn is_pgsql(native_connection: &NativeConnection) -> bool {
    native_connection.is::<Mutex<PgSql>>()
}

/// `PGSQL_ASSOC`: `pg_get_notify()`'s array by field name.
pub const PGSQL_ASSOC: i64 = 1;
/// `PGSQL_NUM`: `pg_get_notify()`'s array by position.
pub const PGSQL_NUM: i64 = 2;
/// `PGSQL_BOTH`: `pg_get_notify()`'s array by position and by name.
pub const PGSQL_BOTH: i64 = 3;
/// `PGSQL_CONNECTION_OK`.
pub const PGSQL_CONNECTION_OK: i64 = 0;
/// `PGSQL_CONNECTION_BAD`.
pub const PGSQL_CONNECTION_BAD: i64 = 1;

/// PHP's `PgSql\Connection`: the libpq connection, the results that
/// `pg_get_result()` has not taken, and `PQerrorMessage()` of a send that
/// failed.
pub struct PgSql {
    connection: PgConn,
    /// The results of a query that are left on the connection.
    pending: VecDeque<Result<PgResult, PgError>>,
    /// `PQerrorMessage()` since the last query started.
    error: String,
    /// `pg_close()` has closed it.
    closed: bool,
}

/// The `Error` of a function called on a closed connection.
fn closed_error() -> Exception {
    Exception::new("Error", "PostgreSQL connection has already been closed")
}

impl PgSql {
    fn new(connection: PgConn) -> Self {
        Self {
            connection,
            pending: VecDeque::new(),
            error: String::new(),
            closed: false,
        }
    }

    /// The `Error` of a closed connection.
    fn check_open(&self) -> Result<(), Exception> {
        if self.closed {
            return Err(closed_error());
        }
        Ok(())
    }

    /// What `pg_send_query()`, `pg_send_prepare()` and `pg_send_execute()`
    /// do before they send: take a result that is left, and fail while
    /// libpq is still busy (PHP tries the send twice).
    fn start_send(&mut self) -> Result<(), Exception> {
        self.check_open()?;
        let left = if self.pending.pop_front().is_some() {
            true
        } else if self.connection.is_busy() {
            let _ = self.connection.get_result();
            true
        } else {
            false
        };
        if left {
            for _ in 0..2 {
                self.error
                    .push_str("another command is already in progress\n");
            }
            return Err(exception::last_error(&self.error));
        }
        self.error.clear();
        Ok(())
    }

    /// `pg_query()`: takes the results that are left, then runs the SQL.
    fn query(&mut self, sql: &str) {
        if self.closed {
            return;
        }
        self.pending.clear();
        while let Ok(Some(_)) = self.connection.get_result() {}
        self.error.clear();
        let _ = self.connection.exec(sql);
    }

    /// `pg_get_notify($connection, $mode)`: the oldest notification not
    /// yet taken (`message`, `pid` and `payload`, by name with
    /// `PGSQL_ASSOC`, by position with `PGSQL_NUM`, both with
    /// `PGSQL_BOTH`), reading what the server has sent first; `None` for
    /// `false`.
    ///
    /// # Errors
    ///
    /// An `Error` when the connection is closed, a `ValueError` for
    /// another mode.
    pub fn get_notify(&mut self, mode: i64) -> Result<Option<PhpArray>, Exception> {
        self.check_open()?;
        if !matches!(mode, PGSQL_ASSOC | PGSQL_NUM | PGSQL_BOTH) {
            return Err(Exception::new(
                "ValueError",
                "pg_get_notify(): Argument #2 ($mode) must be one of PGSQL_ASSOC, PGSQL_NUM, or PGSQL_BOTH",
            ));
        }
        self.connection.consume_input();
        let Some(Notify {
            relname,
            be_pid,
            extra,
        }) = self.connection.notifies()
        else {
            return Ok(None);
        };
        let fields = [
            ("message", Value::string(relname)),
            ("pid", Value::Int(i64::from(be_pid))),
            ("payload", Value::string(extra)),
        ];
        let mut notification = PhpArray::new();
        if mode & PGSQL_NUM != 0 {
            for (index, (_, value)) in (0_i64..).zip(&fields) {
                notification.insert(index, value.clone());
            }
        }
        if mode & PGSQL_ASSOC != 0 {
            for (name, value) in fields {
                notification.insert(name, value);
            }
        }
        Ok(Some(notification))
    }

    /// `pg_consume_input()`: takes what the server has sent, without
    /// waiting; `false` once the connection is lost.
    ///
    /// # Errors
    ///
    /// An `Error` when the connection is closed.
    pub fn consume_input(&mut self) -> Result<bool, Exception> {
        self.check_open()?;
        Ok(self.connection.consume_input())
    }

    /// `pg_connection_status()`: [`PGSQL_CONNECTION_OK`] or
    /// [`PGSQL_CONNECTION_BAD`].
    ///
    /// # Errors
    ///
    /// An `Error` when the connection is closed.
    pub fn connection_status(&self) -> Result<i64, Exception> {
        self.check_open()?;
        Ok(if self.connection.status_ok() {
            PGSQL_CONNECTION_OK
        } else {
            PGSQL_CONNECTION_BAD
        })
    }

    /// `pg_get_pid()`: the process ID of the server process.
    ///
    /// # Errors
    ///
    /// An `Error` when the connection is closed.
    pub fn get_pid(&self) -> Result<i64, Exception> {
        self.check_open()?;
        Ok(i64::from(self.connection.backend_pid()))
    }

    /// `stream_select()` on `pg_socket($connection)` with a timeout:
    /// whether the server sent something (or closed the connection)
    /// within it.
    ///
    /// # Errors
    ///
    /// An `Error` when the connection is closed.
    pub fn wait_for_socket(&mut self, timeout: Duration) -> Result<bool, Exception> {
        self.check_open()?;
        Ok(self.connection.wait_readable(timeout))
    }

    /// `pg_send_query()`: sends the SQL (several statements allowed)
    /// without waiting for it; `false` when the send fails (a result that
    /// is left is taken first, as [`Self::get_result`] would).
    ///
    /// # Errors
    ///
    /// An `Error` when the connection is closed.
    pub fn send_query(&mut self, sql: &str) -> Result<bool, Exception> {
        self.check_open()?;
        if self.start_send().is_err() {
            return Ok(false);
        }
        match self.connection.send_query(sql) {
            Ok(()) => Ok(true),
            Err(error) => {
                self.error.push_str(&error.message);
                Ok(false)
            }
        }
    }

    /// `pg_get_result()`: the result of the next statement of a query,
    /// waiting for it (an error is a result too); `None` for `false` when
    /// they are all taken.
    ///
    /// # Errors
    ///
    /// An `Error` when the connection is closed.
    pub fn get_result(&mut self) -> Result<Option<Box<dyn DriverResult>>, Exception> {
        self.check_open()?;
        let next = match self.pending.pop_front() {
            Some(result) => Some(result),
            None => self.connection.get_result().unwrap_or(None),
        };
        Ok(next.map(|result| {
            Box::new(result::Result::new(result.unwrap_or_default())) as Box<dyn DriverResult>
        }))
    }

    /// `pg_close()`: ends the connection; every `pg_*()` call on it then
    /// throws an `Error`.
    ///
    /// # Errors
    ///
    /// An `Error` when the connection is already closed.
    pub fn close(&mut self) -> Result<bool, Exception> {
        self.check_open()?;
        self.closed = true;
        self.pending.clear();
        self.connection.finish();
        Ok(true)
    }
}

/// The connection, for one call. No lock is held across an await.
#[expect(
    clippy::disallowed_methods,
    reason = "keeps the state of a lock poisoned by a panic elsewhere: PHP has no locks to poison"
)]
fn lock(native: &Mutex<PgSql>) -> MutexGuard<'_, PgSql> {
    native.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `Doctrine\DBAL\Driver\PgSQL\Driver`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Driver;

impl Driver {
    pub const CLASS: &'static str = "Doctrine\\DBAL\\Driver\\PgSQL\\Driver";

    pub fn new() -> Self {
        Self
    }
}

impl AbstractPostgreSQLDriver for Driver {}

/// `$params[$key] ?? null`, as the `string|int|null` of the connection
/// string: `None` for null and `''`.
fn component(params: &PhpArray, key: &str) -> Result<Option<String>, Exception> {
    let value = match params.get(&Key::from(key)) {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Int(i)) => i.to_string(),
        Some(Value::String(s)) => s.to_string_lossy().into_owned(),
        Some(other) => {
            return Err(Exception::new(
                "TypeError",
                format!(
                    "{{closure:{}::constructConnectionString():89}}(): Argument #1 ($value) must be of type string|int|null, {} given",
                    Driver::CLASS,
                    other.debug_type()
                ),
            ));
        }
    };
    Ok(Some(value).filter(|value| !value.is_empty()))
}

/// `constructConnectionString($params)`, as the libpq parameters.
fn conn_info(params: &PhpArray) -> Result<ConnInfo, Exception> {
    let mut host = component(params, "host")?;
    let mut hostaddr = component(params, "hostaddr")?;
    // pg_connect used by Doctrine DBAL does not support [...] notation,
    // but requires the host address in plain form like `aa:bb:99...`
    if let Some(Value::String(raw)) = params.get(&Key::from("host")) {
        let raw = raw.as_bytes();
        if raw.len() > 2 && raw.first() == Some(&b'[') && raw.last() == Some(&b']') {
            hostaddr = Some(String::from_utf8_lossy(&raw[1..raw.len() - 1]).into_owned());
            host = None;
        }
    }
    let _gssencmode = component(params, "gssencmode")?;
    Ok(ConnInfo {
        // libpq connects to `hostaddr` and names the server by `host`;
        // the port connects to the address when it is given.
        host: hostaddr.or(host),
        port: component(params, "port")?,
        dbname: Some(component(params, "dbname")?.unwrap_or_else(|| "postgres".to_owned())),
        user: component(params, "user")?.unwrap_or_default(),
        password: component(params, "password")?.unwrap_or_default(),
        sslmode: component(params, "sslmode")?,
        application_name: None,
        connect_timeout: 0,
    })
}

impl DriverInterface for Driver {
    fn class(&self) -> &str {
        Self::CLASS
    }

    fn connect<'a>(
        &'a self,
        params: &'a PhpArray,
    ) -> BoxFuture<'a, Result<Arc<dyn DriverConnection>, Exception>> {
        Box::pin(async move {
            let info = conn_info(params)?;
            let connection = PgConn::connect(&info).map_err(|e| exception::connect_failed(&e))?;
            let connection =
                connection::Connection::new(Arc::new(Mutex::new(PgSql::new(connection))));

            if let Some(name) = params
                .get(&Key::from("application_name"))
                .filter(|value| !value.is_null())
            {
                let name = statement::text(name)?;
                let mut sql = b"SET application_name = ".to_vec();
                sql.extend(connection::escape_literal(&name));
                connection.exec_now(&String::from_utf8_lossy(&sql))?;
            }

            Ok(Arc::new(connection) as Arc<dyn DriverConnection>)
        })
    }

    fn get_database_platform<'a>(
        &'a self,
        version_provider: &'a dyn ServerVersionProvider,
    ) -> BoxFuture<'a, Result<PlatformBox, Exception>> {
        self.postgresql_database_platform(version_provider)
    }

    fn get_exception_converter(&self) -> Arc<dyn ExceptionConverter> {
        self.postgresql_exception_converter()
    }
}

/// The last microsecond a statement name used.
static LAST_UNIQID: AtomicU64 = AtomicU64::new(0);

/// `uniqid('dbal', true)`: `dbal`, the seconds and microseconds in hex
/// (one name per microsecond, as `uniqid()` waits for the next one), and a
/// fraction.
fn uniqid() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_micros()).unwrap_or(u64::MAX));
    let mut last = LAST_UNIQID.load(Ordering::Relaxed);
    let micros = loop {
        let next = now.max(last + 1);
        match LAST_UNIQID.compare_exchange_weak(last, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break next,
            Err(seen) => last = seen,
        }
    };
    let (seconds, usec) = (micros / 1_000_000, micros % 1_000_000);
    // The `lcg_value() * 10` part: any digits will do.
    let fraction = micros.wrapping_mul(6_364_136_223_846_793_005) % 1_000_000_000;
    format!(
        "dbal{seconds:08x}{usec:05x}{}.{:08}",
        fraction / 100_000_000,
        fraction % 100_000_000
    )
}

#[cfg(test)]
mod tests {
    use super::uniqid;

    #[test]
    fn statement_names_differ() {
        let first = uniqid();
        let second = uniqid();
        assert_ne!(first, second);
        assert!(first.starts_with("dbal"));
        assert_eq!(first.find('.'), Some(4 + 13 + 1));
    }
}
