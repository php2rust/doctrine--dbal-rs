//! The `pdo_mysql` connection with the parameter `async`, on the
//! `mysql_async` crate: a statement that waits for the server gives its
//! thread back. Values, errors and results are those of the blocking
//! connection, on the `mysql` crate; both crates have the types of
//! `mysql_common`.
//!
//! Three things are different:
//!
//! - A result is always buffered: the rows of an unbuffered one would need
//!   the server in a synchronous `fetch`.
//! - `MYSQL_ATTR_SSL_CIPHER` fails, as the crate cannot choose ciphers.
//! - When a caller drops a call that waits, the connection is lost
//!   (mysqlnd's error 2006): the crate cannot skip the rest of the answer.
//!   The server then rolls back an open transaction.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PDO/Connection.php

use std::collections::VecDeque;
use std::mem;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, MutexGuard, PoisonError};

use mysql_async::consts::StatusFlags;
use mysql_async::prelude::{Protocol, Queryable as _};
use mysql_async::{Conn, DriverError, IoError, OptsBuilder, QueryResult, Statement};
use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};
use tokio::sync::{MappedMutexGuard, Mutex};

use super::{
    Bindings, ColumnInfo, Dsn, MAX_ALLOWED_PACKET, Ran, Read, commands_out_of_sync,
    empty_statement, new_pdo_error, os_message, pdo_message, result, row_values, statement_error,
    tls, tls_error,
};
use crate::driver::mode::Mode;
use crate::driver::mysql_charset::Charset;
use crate::driver::mysql_tls::async_connect_problem;
use crate::driver::{
    BoxFuture, Connection as DriverConnection, NativeConnection, Result as DriverResult,
    Statement as DriverStatement,
};
use crate::{Exception, ParameterType};

/// The `MySQL` connection with the parameter `async` (PHP's `PDO` object).
pub struct AsyncConnection {
    state: Mutex<State>,
    /// Statements that were dropped, to close on the server before the next
    /// call.
    unclosed: std::sync::Mutex<Vec<Statement>>,
    /// The SQL mode `NO_BACKSLASH_ESCAPES`, as last seen.
    no_backslash_escapes: AtomicBool,
    /// The character set of the connection, for `quote()`.
    charset: Charset,
}

/// What a call needs for itself.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags of PHP's PDO connection state"
)]
struct State {
    connection: Conn,
    /// A call has started and has not ended. It stays so when the caller
    /// drops the call.
    busy: bool,
    /// PDO's own transaction flag.
    in_transaction: bool,
    /// `mysql_insert_id()`.
    last_insert_id: u64,
    /// `exec()` left a result set unread.
    out_of_sync: bool,
}

/// `new PDO()`.
pub(super) async fn connect(params: &PhpArray) -> Result<Arc<dyn DriverConnection>, Exception> {
    let dsn = Dsn::new(params)?;
    let charset = dsn.charset;
    let set_names = dsn.set_names();
    let mut options = OptsBuilder::default()
        .ip_or_hostname(dsn.host)
        .tcp_port(dsn.port)
        .user(Some(dsn.user))
        .pass(dsn.password)
        .db_name(dsn.dbname)
        .socket(dsn.unix_socket)
        .prefer_socket(false)
        .stmt_cache_size(0)
        .max_allowed_packet(Some(MAX_ALLOWED_PACKET))
        // Only the crate's pool reads it; without a value the crate asks
        // the server.
        .wait_timeout(Some(0))
        .init(vec![set_names]);
    // Until the connection is made: `tls` keeps the file of the authorities.
    let tls = tls(params)?;
    if let Some(tls) = &tls {
        options = options.ssl_opts(Some(tls.async_options.clone().ok_or_else(|| {
            Exception::new(
                Exception::UNSUPPORTED,
                "MYSQL_ATTR_SSL_CIPHER on a connection with the parameter \"async\"",
            )
        })?));
    }
    let failed = |error: mysql_async::Error| {
        if tls.is_some()
            && let Some(problem) = async_connect_problem(&error)
        {
            return tls_error(problem);
        }
        let (_, code, message) = describe(&error, 2002);
        new_pdo_error(code, &message)
    };
    let mut connection = Conn::new(options).await.map_err(failed)?;
    let server_version = connection
        .query_first::<String, _>("SELECT VERSION()")
        .await
        .map_err(failed)?
        .unwrap_or_default();
    let native = AsyncConnection {
        no_backslash_escapes: AtomicBool::new(no_backslash_escapes(&connection)),
        charset,
        state: Mutex::new(State {
            connection,
            busy: false,
            in_transaction: false,
            last_insert_id: 0,
            out_of_sync: false,
        }),
        unclosed: std::sync::Mutex::default(),
    };
    Ok(Arc::new(Connection {
        native: Arc::new(native),
        server_version,
    }))
}

/// The status that the server sent with its last answer.
fn no_backslash_escapes(connection: &Conn) -> bool {
    connection.last_ok_packet().is_some_and(|packet| {
        packet
            .status_flags()
            .contains(StatusFlags::SERVER_STATUS_NO_BACKSLASH_ESCAPES)
    })
}

/// [`super::mysql_error`] for an error of the `mysql_async` crate.
fn describe(error: &mysql_async::Error, network_code: i64) -> (String, i64, String) {
    use mysql_async::Error;

    let general = |code, message: String| ("HY000".to_owned(), code, message);
    let gone_away = || general(2006, "MySQL server has gone away".to_owned());
    match error {
        Error::Server(server) => (
            server.state.clone(),
            i64::from(server.code),
            server.message.clone(),
        ),
        Error::Io(_) | Error::Driver(DriverError::ConnectionClosed) if network_code == 2006 => {
            gone_away()
        }
        Error::Driver(DriverError::ConnectionClosed) => gone_away(),
        Error::Io(IoError::Io(error)) => general(network_code, os_message(&error.to_string())),
        // The server's error 4031, as in `mysql_error()`.
        Error::Driver(DriverError::PacketOutOfOrder) => general(4031, super::INACTIVITY.to_owned()),
        Error::Driver(DriverError::UnknownAuthPlugin { name }) => {
            general(2054, super::unknown_auth_plugin(name))
        }
        other => general(0, other.to_string()),
    }
}

/// `PDO\Exception::new($pdoException)` for an error of a statement.
fn exception(error: &mysql_async::Error) -> Exception {
    let (state, code, message) = describe(error, 2006);
    statement_error(&state, code, &message)
}

impl AsyncConnection {
    /// The connection of the `mysql_async` crate. No statement runs on it
    /// while the caller has it.
    pub async fn connection(&self) -> MappedMutexGuard<'_, Conn> {
        tokio::sync::MutexGuard::map(self.state.lock().await, |state| &mut state.connection)
    }

    /// The statements to close. The lock is held for no other work.
    #[expect(
        clippy::disallowed_methods,
        reason = "keeps the list of a lock poisoned by a panic elsewhere: PHP has no locks to poison"
    )]
    fn unclosed(&self) -> MutexGuard<'_, Vec<Statement>> {
        self.unclosed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The connection for a call that uses the server, until
    /// [`Self::end`].
    async fn start(&self) -> Result<tokio::sync::MutexGuard<'_, State>, Exception> {
        let mut state = self.state.lock().await;
        self.start_on(&mut state).await?;
        Ok(state)
    }

    async fn start_on(&self, state: &mut State) -> Result<(), Exception> {
        if state.busy {
            return Err(exception(&DriverError::ConnectionClosed.into()));
        }
        if state.out_of_sync {
            return Err(commands_out_of_sync());
        }
        state.busy = true;
        let unclosed = mem::take(&mut *self.unclosed());
        for statement in unclosed {
            // As `mysqlnd_stmt_close()`, which has no result.
            let _ = state.connection.close(statement).await;
        }
        Ok(())
    }

    fn end(&self, mut state: tokio::sync::MutexGuard<'_, State>) {
        state.busy = false;
        self.no_backslash_escapes
            .store(no_backslash_escapes(&state.connection), Ordering::Relaxed);
    }

    /// Runs SQL over the text protocol.
    async fn run(&self, sql: &str, read: Read) -> Result<Ran, Exception> {
        let mut state = self.start().await?;
        let ran = state.run(sql, read).await;
        self.end(state);
        ran
    }

    async fn transaction(&self, sql: &str, active: bool) -> Result<(), Exception> {
        let mut state = self.state.lock().await;
        if state.in_transaction == active {
            return Err(pdo_message(if active {
                "There is already an active transaction"
            } else {
                "There is no active transaction"
            }));
        }
        // PDO's flag goes down when `ROLLBACK` fails, and stays when
        // `COMMIT` fails.
        if sql == ROLL_BACK {
            state.in_transaction = false;
        }
        self.start_on(&mut state).await?;
        let result = state.run(sql, Read::First).await.map(drop);
        if result.is_ok() {
            state.in_transaction = active;
        }
        self.end(state);
        result
    }
}

const ROLL_BACK: &str = "ROLLBACK";

impl State {
    async fn run(&mut self, sql: &str, mode: Read) -> Result<Ran, Exception> {
        self.last_insert_id = 0;
        let result = self
            .connection
            .query_iter(sql)
            .await
            .map_err(|e| exception(&e))?;
        if mode == Read::All && !result.columns_ref().is_empty() {
            // The rows are never read: mysqlnd refuses what follows.
            self.out_of_sync = true;
            return Ok(Ran::default());
        }
        let (ran, last_insert_id) = read(result, false, mode).await?;
        self.last_insert_id = last_insert_id;
        Ok(ran)
    }

    async fn execute(
        &mut self,
        statement: &Statement,
        params: mysql_async::Params,
    ) -> Result<Ran, Exception> {
        self.last_insert_id = 0;
        let result = self
            .connection
            .exec_iter(statement, params)
            .await
            .map_err(|e| exception(&e))?;
        let (ran, last_insert_id) = read(result, true, Read::First).await?;
        self.last_insert_id = last_insert_id;
        Ok(ran)
    }
}

/// [`super::read`]: the first result set's columns, rows and affected rows,
/// and the last read one's `AUTO_INCREMENT` value.
async fn read<P: Protocol>(
    mut result: QueryResult<'_, '_, P>,
    binary: bool,
    mode: Read,
) -> Result<(Ran, u64), Exception> {
    let mut first: Option<Ran> = None;
    let mut last_insert_id = 0;
    while let Some(columns) = result.columns() {
        if first.is_some() && mode == Read::First {
            // The errors of the other result sets are not seen.
            let _ = result.drop_result().await;
            break;
        }
        let columns: Vec<ColumnInfo> = columns.iter().map(ColumnInfo::from).collect();
        // The answer of a statement without rows; before the rows it is
        // that of the statement before it.
        let (affected_rows, insert_id) = if columns.is_empty() {
            (result.affected_rows(), result.last_insert_id().unwrap_or(0))
        } else {
            (0, 0)
        };
        last_insert_id = insert_id;
        let mut rows = VecDeque::new();
        while let Some(row) = result.next().await.map_err(|e| exception(&e))? {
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

/// `Doctrine\DBAL\Driver\PDO\Connection`.
struct Connection {
    native: Arc<AsyncConnection>,
    /// `PDO::ATTR_SERVER_VERSION`, read when connecting.
    server_version: String,
}

impl DriverConnection for Connection {
    fn prepare<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverStatement>, Exception>> {
        Mode::Async.run(async move {
            let (sql, bindings) = Bindings::parse(sql)?;
            // A connection that cannot run it fails when it executes, as
            // PDO's (which prepares on the client) does.
            let statement = match self.native.start().await {
                Ok(mut state) => {
                    let statement = state.connection.prep(sql).await;
                    self.native.end(state);
                    Some(statement.map_err(|e| exception(&e))?)
                }
                Err(_) => None,
            };
            Ok(Box::new(PdoStatement {
                native: Arc::clone(&self.native),
                statement,
                bindings,
            }) as Box<dyn DriverStatement>)
        })
    }

    fn query<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverResult>, Exception>> {
        Mode::Async.run(async move {
            if sql.is_empty() {
                return Err(empty_statement("query", "query"));
            }
            self.native.run(sql, Read::First).await.map(result)
        })
    }

    fn quote(&self, value: &[u8]) -> PhpString {
        PhpString::from(self.native.charset.quote(
            value,
            self.native.no_backslash_escapes.load(Ordering::Relaxed),
        ))
    }

    fn exec<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<i64, Exception>> {
        Mode::Async.run(async move {
            if sql.is_empty() {
                return Err(empty_statement("exec", "statement"));
            }
            let ran = self.native.run(sql, Read::All).await?;
            Ok(i64::try_from(ran.affected_rows).unwrap_or(i64::MAX))
        })
    }

    fn last_insert_id(&self) -> BoxFuture<'_, Result<Value, Exception>> {
        Mode::Async.run_locally(async move {
            let last_insert_id = self.native.state.lock().await.last_insert_id;
            match last_insert_id {
                // pdo_mysql returns '0' when there is none.
                0 => Err(Exception::no_identity_value(None)),
                id => Ok(Value::String(PhpString::from(id.to_string()))),
            }
        })
    }

    fn begin_transaction(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Mode::Async.run(self.native.transaction("START TRANSACTION", true))
    }

    fn commit(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Mode::Async.run(self.native.transaction("COMMIT", false))
    }

    fn roll_back(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Mode::Async.run(self.native.transaction(ROLL_BACK, false))
    }

    fn get_server_version(&self) -> BoxFuture<'_, Result<String, Exception>> {
        Box::pin(async move { Ok(self.server_version.clone()) })
    }

    /// The connection (PHP's `PDO` object): an [`AsyncConnection`].
    fn get_native_connection(&self) -> NativeConnection {
        Arc::clone(&self.native) as NativeConnection
    }
}

/// `Doctrine\DBAL\Driver\PDO\Statement`, prepared on the server.
struct PdoStatement {
    native: Arc<AsyncConnection>,
    /// The server's statement, or `None` when the connection could not
    /// prepare it.
    statement: Option<Statement>,
    bindings: Bindings,
}

impl Drop for PdoStatement {
    /// PHP closes the statement on the server when the `PDOStatement` is
    /// destroyed; here the next call on the connection does it.
    fn drop(&mut self) {
        self.native.unclosed().extend(self.statement.take());
    }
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
        Mode::Async.run(async move {
            let params = self.bindings.params()?;
            let mut state = self.native.start().await?;
            let ran = match &self.statement {
                Some(statement) => state.execute(statement, params).await,
                None => Err(commands_out_of_sync()),
            };
            self.native.end(state);
            ran.map(result)
        })
    }
}
