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
    Attributes, Bindings, Dsn, LocalInfile, MAX_ALLOWED_PACKET, Part, Prepared, Ran, Read,
    Statements, column_infos, command_error, commands_out_of_sync, empty_statement, new_pdo_error,
    os_message, params, pdo_message, result, row_values, several, statement_error, tls, tls_error,
};
use crate::driver::mode::Mode;
use crate::driver::mysql_charset::Charset;
use crate::driver::mysql_tls::async_connect_problem;
use crate::driver::pdo_attributes::PdoAttributes;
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
    /// The server's status, as last seen.
    in_transaction: bool,
    statements: Statements,
    local_infile: LocalInfile,
    /// `mysql_insert_id()`.
    last_insert_id: u64,
    /// `exec()` left a result set unread.
    out_of_sync: bool,
}

/// `new PDO()`.
pub(super) async fn connect(params: &PhpArray) -> Result<Arc<dyn DriverConnection>, Exception> {
    let results = PdoAttributes::new(params)?;
    let attributes = Attributes::new(params)?;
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
    options = attributes.asynchronous(options);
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
    let connecting = Conn::new(options);
    let connected = match attributes.timeout() {
        Some(timeout) => tokio::time::timeout(timeout, connecting)
            .await
            .map_err(|_| new_pdo_error(2002, "Connection timed out"))?,
        None => connecting.await,
    };
    let mut connection = connected.map_err(failed)?;
    let server_version = connection
        .query_first::<String, _>("SELECT VERSION()")
        .await
        .map_err(failed)?
        .unwrap_or_default();
    for command in &attributes.commands {
        connection
            .query_drop(command)
            .await
            .map_err(|error| command_error(&describe(&error, 2006)))?;
    }
    let native = AsyncConnection {
        no_backslash_escapes: AtomicBool::new(no_backslash_escapes(&connection)),
        charset,
        state: Mutex::new(State {
            busy: false,
            in_transaction: status(&connection)
                .is_some_and(|status| status.contains(StatusFlags::SERVER_STATUS_IN_TRANS)),
            statements: attributes.statements,
            local_infile: attributes.local_infile,
            last_insert_id: 0,
            out_of_sync: false,
            connection,
        }),
        unclosed: std::sync::Mutex::default(),
    };
    Ok(results.apply(Arc::new(Connection {
        native: Arc::new(native),
        server_version,
    })))
}

/// The status that the server sent with its last answer. An error has none.
fn status(connection: &Conn) -> Option<StatusFlags> {
    connection
        .last_ok_packet()
        .map(mysql_async::OkPacket::status_flags)
}

fn no_backslash_escapes(connection: &Conn) -> bool {
    status(connection)
        .is_some_and(|status| status.contains(StatusFlags::SERVER_STATUS_NO_BACKSLASH_ESCAPES))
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

/// The number of a server's error.
const fn server_code(error: &mysql_async::Error) -> Option<u16> {
    match error {
        mysql_async::Error::Server(server) => Some(server.code),
        _ => None,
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

    /// `PDO::inTransaction()`: whether the server has an active transaction.
    /// A `START TRANSACTION`, `COMMIT` or implicit commit that ran as a
    /// statement counts too.
    pub async fn in_transaction(&self) -> bool {
        self.state.lock().await.in_transaction
    }

    fn end(&self, mut state: tokio::sync::MutexGuard<'_, State>) {
        state.busy = false;
        if let Some(status) = status(&state.connection) {
            state.in_transaction = status.contains(StatusFlags::SERVER_STATUS_IN_TRANS);
        }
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
        self.end(state);
        result
    }
}

const ROLL_BACK: &str = "ROLLBACK";

impl State {
    async fn run(&mut self, sql: &str, mode: Read) -> Result<Ran, Exception> {
        self.check_several(sql).await?;
        self.last_insert_id = 0;
        let table_names = self.statements.table_names;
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
        let (ran, last_insert_id) = read(result, false, mode, table_names).await?;
        self.last_insert_id = last_insert_id;
        self.local_infile.failure().map_or(Ok(ran), Err)
    }

    /// [`super::Inner::check_several`].
    async fn check_several(&mut self, sql: &str) -> Result<(), Exception> {
        let escapes = no_backslash_escapes(&self.connection);
        if self.statements.several || several::statements(sql, escapes).len() < 2 {
            return Ok(());
        }
        let statement = self.connection.prep(sql).await;
        let statement = statement.map_err(|e| exception(&e))?;
        let _ = self.connection.close(statement).await;
        Ok(())
    }

    /// [`super::prepare`].
    async fn prepare(
        &mut self,
        sql: &str,
        bindings: &Bindings,
    ) -> Result<Prepared<Statement>, Exception> {
        let error = match self.connection.prep(sql).await {
            Ok(statement) => return Ok(Prepared::One(statement)),
            Err(error) => error,
        };
        if self.statements.emulated && self.statements.several && server_code(&error) == Some(1064)
        {
            let parts = bindings.parts(sql, no_backslash_escapes(&self.connection));
            if parts.len() > 1 {
                return Ok(Prepared::Several(parts));
            }
        }
        Err(exception(&error))
    }

    /// [`super::execute_several`].
    async fn execute_several(
        &mut self,
        parts: &[Part],
        arguments: &[mysql_async::Value],
    ) -> Result<Ran, Exception> {
        let mut first = None;
        for part in parts {
            let ran = self.execute_part(part, arguments).await;
            match (&first, ran) {
                (None, ran) => first = Some((ran?, self.last_insert_id)),
                (Some(_), Ok(_)) => {}
                (Some(_), Err(_)) => break,
            }
        }
        let (ran, last_insert_id) = first.unwrap_or_default();
        self.last_insert_id = last_insert_id;
        Ok(ran)
    }

    async fn execute_part(
        &mut self,
        part: &Part,
        arguments: &[mysql_async::Value],
    ) -> Result<Ran, Exception> {
        let statement = self.connection.prep(part.sql.as_str()).await;
        let statement = statement.map_err(|e| exception(&e))?;
        let values = arguments[part.values.clone()].to_vec();
        let ran = self.execute(&statement, params(values)).await;
        let _ = self.connection.close(statement).await;
        ran
    }

    async fn execute(
        &mut self,
        statement: &Statement,
        params: mysql_async::Params,
    ) -> Result<Ran, Exception> {
        self.last_insert_id = 0;
        let table_names = self.statements.table_names;
        let result = self
            .connection
            .exec_iter(statement, params)
            .await
            .map_err(|e| exception(&e))?;
        let (ran, last_insert_id) = read(result, true, Read::First, table_names).await?;
        self.last_insert_id = last_insert_id;
        Ok(ran)
    }
}

/// [`super::read`]: the first result set's columns, rows and affected rows,
/// and the last read one's `AUTO_INCREMENT` value.
#[expect(clippy::fn_params_excessive_bools, reason = "two facts about the SQL")]
async fn read<P: Protocol>(
    mut result: QueryResult<'_, '_, P>,
    binary: bool,
    mode: Read,
    table_names: bool,
) -> Result<(Ran, u64), Exception> {
    let mut first: Option<Ran> = None;
    let mut last_insert_id = 0;
    while let Some(columns) = result.columns() {
        if first.is_some() && mode == Read::First {
            // The errors of the other result sets are not seen.
            let _ = result.drop_result().await;
            break;
        }
        let columns = column_infos(&columns, table_names);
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
            let emulated = self.native.state.lock().await.statements.emulated;
            let mut prepared = Prepared::No;
            if emulated && bindings.placeholders.is_empty() {
                prepared = Prepared::Text;
            } else if !emulated
                // A connection that cannot run it fails when it executes.
                && let Ok(mut state) = self.native.start().await
            {
                let statement = state.connection.prep(sql.as_str()).await;
                self.native.end(state);
                prepared = match statement {
                    Ok(statement) => Prepared::One(statement),
                    Err(error) if server_code(&error) == Some(1295) => Prepared::Text,
                    Err(error) => return Err(exception(&error)),
                };
            }
            Ok(Box::new(PdoStatement {
                native: Arc::clone(&self.native),
                prepared,
                sql,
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

    fn quote(&self, value: &[u8]) -> Result<PhpString, Exception> {
        Ok(PhpString::from(self.native.charset.quote(
            value,
            self.native.no_backslash_escapes.load(Ordering::Relaxed),
        )))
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

/// `Doctrine\DBAL\Driver\PDO\Statement`.
struct PdoStatement {
    native: Arc<AsyncConnection>,
    prepared: Prepared<Statement>,
    /// The SQL as the server gets it.
    sql: String,
    bindings: Bindings,
}

impl Drop for PdoStatement {
    /// PHP closes the statement on the server when the `PDOStatement` is
    /// destroyed; here the next call on the connection does it.
    fn drop(&mut self) {
        if let Prepared::One(statement) = mem::replace(&mut self.prepared, Prepared::No) {
            self.native.unclosed().push(statement);
        }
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
            let arguments = self.bindings.arguments()?;
            let mut state = self.native.start().await?;
            if matches!(self.prepared, Prepared::No) {
                match state.prepare(&self.sql, &self.bindings).await {
                    Ok(prepared) => self.prepared = prepared,
                    Err(error) => {
                        self.native.end(state);
                        return Err(error);
                    }
                }
            }
            let ran = match &self.prepared {
                Prepared::One(statement) => state.execute(statement, params(arguments)).await,
                Prepared::Several(parts) => state.execute_several(parts, &arguments).await,
                Prepared::No | Prepared::Text => state.run(&self.sql, Read::First).await,
            };
            self.native.end(state);
            ran.map(result)
        })
    }
}
