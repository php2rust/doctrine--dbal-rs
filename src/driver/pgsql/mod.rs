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

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

pub use convert_parameters::ConvertParameters;
use php_value::{Key, PhpArray, Value};

use super::api::ExceptionConverter;
use super::pdo_pgsql::libpq::{ConnInfo, PgConn};
use super::{
    AbstractPostgreSQLDriver, BoxFuture, Connection as DriverConnection, Driver as DriverInterface,
    NativeConnection, PlatformBox,
};
use crate::{Exception, ServerVersionProvider};

/// `$nativeConnection instanceof \PgSql\Connection`: whether a native
/// connection is the one this driver's connections return.
pub fn is_pgsql(native_connection: &NativeConnection) -> bool {
    native_connection.is::<Mutex<PgSql>>()
}

/// PHP's `PgSql\Connection`: the libpq connection, the results that
/// `pg_get_result()` has not taken, and `PQerrorMessage()` of a send that
/// failed.
pub struct PgSql {
    connection: PgConn,
    /// The results of a query that are left on the connection.
    pending: usize,
    /// `PQerrorMessage()` since the last query started.
    error: String,
}

impl PgSql {
    /// What `pg_send_query()`, `pg_send_prepare()` and `pg_send_execute()`
    /// do before they send: take a result that is left, and fail while
    /// libpq is still busy (PHP tries the send twice).
    fn start_send(&mut self) -> Result<(), Exception> {
        if self.pending > 0 {
            self.pending -= 1;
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
        self.pending = 0;
        self.error.clear();
        let _ = self.connection.exec(sql);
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
            let connection = connection::Connection::new(Arc::new(Mutex::new(PgSql {
                connection,
                pending: 0,
                error: String::new(),
            })));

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
