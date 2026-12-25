//! What Microsoft's ODBC Driver 18 for SQL Server gives PHP's sqlsrv and
//! `pdo_sqlsrv` extensions, on tiberius.
//!
//! Tiberius (TDS in Rust) runs over a blocking std socket, so that each call
//! finishes when it is first polled, or over one of Tokio
//! ([`Mode`]). Its streams give the rows and the
//! server's first error only. [`messages`] takes the other messages from
//! its `tracing` events, and a batch's row count comes from `@@ROWCOUNT`.
//!
//! As recorded from PHP 8.4 (`tests/data/sqlsrv.json`, `scripts/record.sh
//! dbal-sqlsrv`):
//!
//! - A statement without parameters runs as a SQL batch
//!   (`SQLExecDirect()`); a prepared statement runs as `sp_prepexec` with
//!   its `?` as `@P1`, `@P2`... (`SQLPrepare()` and `SQLExecute()`), so a
//!   statement that does not compile also reports error 8180 (`Statement(s)
//!   could not be prepared.`). A parameter the SQL has and no value is
//!   bound to fails before anything is sent (`07002`).
//! - Results are read into memory. The first result of the SQL (a result
//!   set, or the row count of a statement; a statement without a row count
//!   and without rows is skipped) is the statement's: an error that the
//!   server reports before that result is complete fails the call, with
//!   every message the server sent up to there; the results after it are
//!   not read (`SQLMoreResults()` is never called).
//! - Each diagnostic record reads `[Microsoft][ODBC Driver 18 for SQL
//!   Server][SQL Server]<message>`, with the `SQLSTATE` ODBC maps the error
//!   number to (`01000` for an informational message).
//!
//! What differs (README.md, Differences): no MARS (several active result
//! sets); a batch that leaves a transaction open outside an API
//! transaction is rolled back and fails with error 3997, as PHP's
//! connection (with MARS on) does; a failed
//! login reports the first error of the server; the row counts and the
//! place of the messages of a batch with several statements are incomplete
//! (issue 70); `MONEY` is exact up to 2^53 ten-thousandths (issue 71). A
//! missing database
//! adds the `Login failed` record ODBC shows after it.
//!
//! Upstream: none

use std::borrow::Cow;
use std::fmt::Write as _;
use std::io;

use futures_util::io::{AllowStdIo, AsyncRead, AsyncWrite};
use futures_util::stream::TryStreamExt as _;
use messages::Message;
use tiberius::numeric::Numeric;
use tiberius::{
    AuthMethod, Client, ColumnData, ColumnType, Command, CommandItem, Config, EncryptionLevel,
    QueryItem, ResultMetadata, Row,
};
use tokio::sync::{Mutex, MutexGuard};
use tokio_util::compat::TokioAsyncReadCompatExt as _;

use crate::driver::mode::Mode;

mod messages;

/// The ODBC driver's prefix of every diagnostic message.
const PREFIX: &str = "[Microsoft][ODBC Driver 18 for SQL Server]";

/// A diagnostic record (`SQLGetDiagRec()`): its `SQLSTATE`, native error
/// number and message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diag {
    /// The `SQLSTATE`.
    pub sql_state: String,
    /// The native error number (the server's, or the driver's own).
    pub code: i64,
    /// The message, with the driver's prefix.
    pub message: String,
}

impl Diag {
    /// A record of the driver itself.
    pub fn driver(sql_state: &str, code: i64, text: &str) -> Self {
        Self {
            sql_state: sql_state.to_owned(),
            code,
            message: format!("{PREFIX}{text}"),
        }
    }

    /// A record of the ODBC driver manager (unixODBC).
    pub fn manager(sql_state: &str, text: &str) -> Self {
        Self {
            sql_state: sql_state.to_owned(),
            code: 0,
            message: format!("[unixODBC][Driver Manager]{text}"),
        }
    }

    /// A message of the server.
    fn server(code: u32, class: u8, text: &str) -> Self {
        Self {
            sql_state: server_state(code, class).to_owned(),
            code: i64::from(code),
            message: format!("{PREFIX}[SQL Server]{text}"),
        }
    }
}

/// The `SQLSTATE` ODBC gives a server message: `01000` for an
/// informational one, else the state of the error number (`42000` for the
/// numbers it does not map).
fn server_state(code: u32, class: u8) -> &'static str {
    if class <= 10 {
        return "01000";
    }
    match code {
        109 | 110 | 120 | 121 | 213 => "21S01",
        207 => "42S22",
        208 | 3701 => "42S02",
        220 | 232 | 244 | 248 | 8115 => "22003",
        206 | 235 | 245 | 8114 => "22018",
        241 | 242 | 295 | 296 => "22007",
        515 | 547 | 2601 | 2627 => "23000",
        1205 => "40001",
        1913 => "42S11",
        2705 => "42S21",
        2714 => "42S01",
        3902 | 3903 => "25000",
        8134 => "22012",
        8152 => "22001",
        18456 => "28000",
        _ => "42000",
    }
}

/// The socket under the TDS client: one of the standard library that blocks,
/// or one of Tokio.
trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<S: AsyncRead + AsyncWrite + Send + Unpin> Stream for S {}

/// Connects a socket to `address` (`host:port`).
async fn open(address: &str, mode: Mode) -> io::Result<Box<dyn Stream>> {
    Ok(match mode {
        Mode::Blocking => {
            let socket = std::net::TcpStream::connect(address)?;
            let _ = socket.set_nodelay(true);
            Box::new(AllowStdIo::new(socket))
        }
        Mode::Async => {
            let socket = tokio::net::TcpStream::connect(address).await?;
            let _ = socket.set_nodelay(true);
            Box::new(socket.compat())
        }
    })
}

/// What `sqlsrv_connect()` and `new PDO('sqlsrv:...')` pass to ODBC.
#[derive(Debug, Clone, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "ODBC's yes/no connection options"
)]
pub struct ConnectOptions {
    /// `Server`: `host`, `host,port` or `host\instance`.
    pub server: String,
    /// `Database`.
    pub database: Option<String>,
    /// `UID`.
    pub user: Option<String>,
    /// `PWD`.
    pub password: Option<String>,
    /// `APP`: the application name.
    pub app: Option<String>,
    /// `Encrypt`: `no` (or `optional`) encrypts the login only.
    pub encrypt: bool,
    /// `TrustServerCertificate`.
    pub trust_server_certificate: bool,
}

/// The value of a yes/no option (`yes`, `true`, `1`...).
pub fn truthy_option(value: &str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "1" | "yes" | "true" | "mandatory" | "strict"
    )
}

/// A column of a result set: its name and type.
#[derive(Debug, Clone)]
pub struct ColumnInfo {
    /// The name (`''` for an unnamed column).
    pub name: String,
    /// The type.
    pub r#type: ColumnType,
}

/// A result set, read into memory.
#[derive(Debug, Default)]
pub struct RowSet {
    /// The columns.
    pub columns: Vec<ColumnInfo>,
    /// The rows.
    pub rows: Vec<Vec<ColumnData<'static>>>,
    /// The row count the server sent after the rows.
    pub count: Option<u64>,
}

/// The first result of a statement.
#[derive(Debug)]
pub enum Outcome {
    /// A result set.
    Rows(RowSet),
    /// The rows affected by a statement without a result set.
    Count(u64),
    /// The SQL gave neither (`SQL_NO_DATA`).
    Nothing,
}

/// A statement's results: the first one, the row count of each statement
/// that has one (for `PDO::exec()`).
#[derive(Debug)]
pub struct Execution {
    /// The first result.
    pub outcome: Outcome,
    /// The results in order: `None` for a result set, the row count
    /// otherwise.
    pub counts: Vec<Option<u64>>,
    /// The messages after the first result (`SQLMoreResults()` reads
    /// them), and whether one of them is an error.
    pub later: Vec<Diag>,
    /// Whether a message after the first result is an error.
    pub later_failed: bool,
}

impl Execution {
    /// The records of the first error of the whole SQL (what moving
    /// through every result meets first), if there is one.
    pub fn later_error(&self) -> Option<&[Diag]> {
        let first = self
            .later
            .iter()
            .position(|diag| diag.sql_state != "01000")?;
        Some(&self.later[first..])
    }
}

/// A parameter of a prepared statement: its value and its declaration.
#[derive(Debug, Clone)]
pub struct Param {
    /// The value, as sent.
    pub value: ColumnData<'static>,
    /// The type it is declared with (`nvarchar(4000)`...).
    pub declared: Cow<'static, str>,
}

/// A connection (`SQLHDBC`).
pub struct OdbcConnection {
    /// `None` after a call whose future was dropped before the end: its
    /// answer is incomplete, so the connection to the server is closed.
    session: Option<Session>,
    /// `Server` as given, for the messages.
    server: String,
}

impl std::fmt::Debug for OdbcConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OdbcConnection")
            .field("server", &self.server)
            .finish_non_exhaustive()
    }
}

/// The native connection of the two drivers: a connection, used by one call
/// at a time, and how its calls wait.
#[derive(Debug)]
pub struct Handle {
    connection: Mutex<OdbcConnection>,
    mode: Mode,
}

impl Handle {
    pub(crate) fn new(connection: OdbcConnection, mode: Mode) -> Self {
        Self {
            connection: Mutex::new(connection),
            mode,
        }
    }

    /// The connection, for one call.
    pub async fn lock(&self) -> MutexGuard<'_, OdbcConnection> {
        self.connection.lock().await
    }

    pub(crate) const fn mode(&self) -> Mode {
        self.mode
    }
}

/// The session with the server.
struct Session {
    client: Client<Box<dyn Stream>>,
    /// Autocommit is off (`SQL_ATTR_AUTOCOMMIT`): a transaction of the API.
    api_transaction: bool,
}

/// The records of a socket that could not connect.
fn unreachable(server: &str) -> Vec<Diag> {
    vec![
        Diag::driver("HYT00", 0, "Login timeout expired"),
        Diag::driver("08001", 10057, "TCP Provider: Error code 0x2749"),
        Diag::driver(
            "08001",
            10057,
            &format!(
                "A network-related or instance-specific error has occurred while establishing a connection to {server}. Server is not found or not accessible. Check if instance name is correct and if SQL Server is configured to allow remote connections. For more information see SQL Server Books Online."
            ),
        ),
    ]
}

/// The records of a lost or broken connection.
fn link_failure(error: &tiberius::error::Error) -> Vec<Diag> {
    vec![Diag::driver(
        "08S01",
        0,
        &format!("Communication link failure: {error}"),
    )]
}

impl OdbcConnection {
    /// `SQLDriverConnect()`.
    pub(crate) async fn connect(options: &ConnectOptions, mode: Mode) -> Result<Self, Vec<Diag>> {
        let (host, port) = match options.server.split_once(',') {
            Some((host, port)) => (host.trim(), port.trim().parse::<u16>().ok()),
            None => (options.server.trim(), None),
        };
        let (host, instance) = match host.split_once('\\') {
            Some((host, instance)) => (host, Some(instance)),
            None => (host, None),
        };
        let mut config = Config::new();
        config.host(host);
        config.port(port.unwrap_or(1433));
        if let Some(instance) = instance {
            config.instance_name(instance);
        }
        if let Some(database) = &options.database {
            config.database(database);
        }
        config.application_name(options.app.as_deref().unwrap_or("PHP"));
        config.authentication(AuthMethod::sql_server(
            options.user.as_deref().unwrap_or(""),
            options.password.as_deref().unwrap_or(""),
        ));
        config.encryption(if options.encrypt {
            EncryptionLevel::Required
        } else {
            EncryptionLevel::Off
        });
        if options.trust_server_certificate {
            config.trust_cert();
        }

        let address = config.get_addr();
        let Ok(socket) = open(&address, mode).await else {
            return Err(unreachable(&options.server));
        };
        let client = match Client::connect(config, socket).await {
            Ok(client) => client,
            Err(tiberius::error::Error::Server(error)) => {
                let mut diags = vec![Diag::server(error.code(), error.class(), error.message())];
                if error.code() == 4060 {
                    diags.push(Diag::server(
                        18456,
                        14,
                        &format!(
                            "Login failed for user '{}'.",
                            options.user.as_deref().unwrap_or("")
                        ),
                    ));
                }
                return Err(diags);
            }
            Err(tiberius::error::Error::Tls(_)) => {
                return Err(vec![
                    Diag::driver(
                        "08001",
                        -1,
                        "SSL Provider: [error:0A000086:SSL routines::certificate verify failed:self-signed certificate]",
                    ),
                    Diag::driver(
                        "08001",
                        -1,
                        "Client unable to establish connection. For solutions related to encryption errors, see https://go.microsoft.com/fwlink/?linkid=2226722",
                    ),
                ]);
            }
            Err(_) => return Err(unreachable(&options.server)),
        };
        let mut session = Session {
            client,
            api_transaction: false,
        };
        // The session ODBC sets up after the login.
        session.exec_direct("SET TEXTSIZE -1").await?;
        Ok(Self {
            session: Some(session),
            server: options.server.clone(),
        })
    }

    /// The session, for a call that gives it back at its end.
    fn take_session(&mut self) -> Result<Session, Vec<Diag>> {
        self.session
            .take()
            .ok_or_else(|| vec![Diag::driver("08S01", 0, "Communication link failure")])
    }

    /// `SQLExecDirect()`: the SQL as a batch.
    pub async fn exec_direct(&mut self, sql: &str) -> Result<Execution, Vec<Diag>> {
        let mut session = self.take_session()?;
        let result = session.exec_direct(sql).await;
        self.session = Some(session);
        result
    }

    /// `SQLPrepare()` and `SQLExecute()`.
    pub async fn prep_exec(
        &mut self,
        sql: &str,
        params: Vec<Param>,
    ) -> Result<Execution, Vec<Diag>> {
        let mut session = self.take_session()?;
        let result = session.prep_exec(sql, params).await;
        self.session = Some(session);
        result
    }

    /// `SQL_ATTR_AUTOCOMMIT` off: `BEGIN TRANSACTION`.
    pub async fn begin(&mut self) -> Result<(), Vec<Diag>> {
        let mut session = self.take_session()?;
        let result = session.client.begin_transaction().await;
        session.api_transaction |= result.is_ok();
        self.session = Some(session);
        result.map_err(|error| server_error(&error))
    }

    /// `SQLEndTran(SQL_COMMIT)`.
    pub async fn commit(&mut self) -> Result<(), Vec<Diag>> {
        let mut session = self.take_session()?;
        session.api_transaction = false;
        let result = session.client.commit_transaction().await;
        self.session = Some(session);
        result.map_err(|error| server_error(&error))
    }

    /// `SQLEndTran(SQL_ROLLBACK)`.
    pub async fn rollback(&mut self) -> Result<(), Vec<Diag>> {
        let mut session = self.take_session()?;
        session.api_transaction = false;
        let result = session.client.rollback_transaction().await;
        self.session = Some(session);
        result.map_err(|error| server_error(&error))
    }

    /// `SQL_DBMS_VER`: the server's version as `major.minor.build` with two,
    /// two and four digits.
    pub async fn server_version(&mut self) -> Result<String, Vec<Diag>> {
        let execution = self
            .exec_direct("SELECT CAST(SERVERPROPERTY('ProductVersion') AS NVARCHAR(128))")
            .await?;
        let text = match execution.outcome {
            Outcome::Rows(rows) => match rows.rows.first().and_then(|row| row.first()) {
                Some(ColumnData::String(Some(text))) => text.to_string(),
                _ => String::new(),
            },
            _ => String::new(),
        };
        let mut parts = text.split('.').map(|part| part.parse::<u32>().unwrap_or(0));
        let (major, minor, build) = (
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
        );
        Ok(format!("{major:02}.{minor:02}.{build:04}"))
    }
}

impl Session {
    async fn exec_direct(&mut self, sql: &str) -> Result<Execution, Vec<Diag>> {
        let mut execution = self.batch(sql).await;
        if let Ok(done) = &mut execution
            && matches!(done.outcome, Outcome::Nothing)
        {
            // The stream has no row counts; the session still has that of
            // the last statement.
            let first = counts_rows(sql);
            if first || changes_rows(sql) {
                let count = self.session_number("SELECT ROWCOUNT_BIG()").await?;
                if first || count > 0 {
                    done.outcome = Outcome::Count(count);
                    done.counts.push(Some(count));
                }
            }
        }
        self.end_of_batch(sql, execution).await
    }

    /// Sends a batch and reads its result sets and messages.
    async fn batch(&mut self, sql: &str) -> Result<Execution, Vec<Diag>> {
        let client = &mut self.client;
        messages::capture(async {
            let mut reading = Reading::default();
            let mut stream = match client.simple_query(sql).await {
                Ok(stream) => stream,
                Err(error) => return reading.finish(Some(&error)),
            };
            loop {
                match stream.try_next().await {
                    Ok(Some(QueryItem::Metadata(metadata))) => {
                        // A new result set: the one before it is complete.
                        reading.end_of_set();
                        reading.messages();
                        reading.metadata(&metadata);
                    }
                    Ok(Some(QueryItem::Row(row))) => reading.row(row),
                    // Where a message stands after the last set's rows is
                    // not known: an error may have ended the set.
                    Ok(None) => return reading.finish(None),
                    Err(error) => return reading.finish(Some(&error)),
                }
            }
        })
        .await
    }

    /// The number a query of the session's state gives.
    async fn session_number(&mut self, sql: &str) -> Result<u64, Vec<Diag>> {
        let execution = self.batch(sql).await?;
        Ok(match &execution.outcome {
            Outcome::Rows(set) => match set.rows.first().and_then(|row| row.first()) {
                Some(ColumnData::I64(Some(number))) => u64::try_from(*number).unwrap_or(0),
                Some(ColumnData::I32(Some(number))) => u64::try_from(*number).unwrap_or(0),
                _ => 0,
            },
            Outcome::Count(_) | Outcome::Nothing => 0,
        })
    }

    /// The driver's session is a MARS one: the server rolls back a
    /// transaction that a batch began outside a transaction of the API and
    /// left open, and fails the batch (`3997`). Only SQL that names a
    /// transaction is checked, so that other statements need no second
    /// request.
    async fn end_of_batch(
        &mut self,
        sql: &str,
        execution: Result<Execution, Vec<Diag>>,
    ) -> Result<Execution, Vec<Diag>> {
        if self.api_transaction
            || !sql.to_ascii_uppercase().contains("TRAN")
            || self.session_number("SELECT @@TRANCOUNT").await.unwrap_or(0) == 0
        {
            return execution;
        }
        let _ = self.batch("IF @@TRANCOUNT > 0 ROLLBACK TRANSACTION").await;
        execution?;
        Err(vec![Diag::server(
            3997,
            16,
            "A transaction that was started in a MARS batch is still active at the end of the batch. The transaction is rolled back.",
        )])
    }

    /// `SQLPrepare()` and `SQLExecute()`: `sp_prepexec` of the SQL (with its
    /// placeholders as `@P1`, `@P2`...), then `sp_unprepare` of its handle.
    async fn prep_exec(&mut self, sql: &str, params: Vec<Param>) -> Result<Execution, Vec<Diag>> {
        let declarations = params
            .iter()
            .enumerate()
            .map(|(i, param)| format!("@P{} {}", i + 1, param.declared))
            .collect::<Vec<_>>()
            .join(",");
        let mut command = Command::new("sp_prepexec");
        command.bind_out_param("@handle", ColumnData::I32(None));
        // As ODBC sends it: null without parameters.
        command.bind_param(
            "@params",
            ColumnData::String((!declarations.is_empty()).then_some(Cow::Owned(declarations))),
        );
        command.bind_param("@stmt", ColumnData::String(Some(Cow::Borrowed(sql))));
        for (i, param) in params.into_iter().enumerate() {
            command.bind_param(format!("@P{}", i + 1), param.value);
        }
        let mut handle = None;
        let execution = self.command(command, counts_rows(sql), &mut handle).await;
        if let Some(handle) = handle {
            let mut command = Command::new("sp_unprepare");
            command.bind_param("@handle", ColumnData::I32(Some(handle)));
            let _ = self.command(command, false, &mut None).await;
        }
        self.end_of_batch(sql, execution).await
    }

    /// Runs a procedure and reads its results in order. `zero` tells
    /// whether a row count of 0 is one: the client also gives 0 for a
    /// statement without a row count.
    async fn command(
        &mut self,
        command: Command<'_>,
        zero: bool,
        handle: &mut Option<i32>,
    ) -> Result<Execution, Vec<Diag>> {
        let client = &mut self.client;
        messages::capture(async {
            let mut reading = Reading::default();
            let mut stream = match command.exec(client).await {
                Ok(stream) => stream,
                Err(error) => return reading.finish(Some(&error)),
            };
            loop {
                match stream.try_next().await {
                    Ok(Some(item)) => {
                        reading.messages();
                        match item {
                            CommandItem::Metadata(metadata) => reading.metadata(&metadata),
                            CommandItem::Row(row) => reading.row(row),
                            CommandItem::RowsAffected(count) => reading.count(count, zero),
                            CommandItem::ReturnValue(value) => {
                                if let ColumnData::I32(Some(value)) = value.data() {
                                    *handle = Some(*value);
                                }
                            }
                            CommandItem::ReturnStatus(_) => {}
                        }
                    }
                    Ok(None) => return reading.finish(None),
                    Err(error) => return reading.finish(Some(&error)),
                }
            }
        })
        .await
    }
}

/// The records of a failed transaction request.
fn server_error(error: &tiberius::error::Error) -> Vec<Diag> {
    match error {
        tiberius::error::Error::Server(error) => {
            vec![Diag::server(error.code(), error.class(), error.message())]
        }
        other => link_failure(other),
    }
}

/// Whether the SQL's first statement is one that reports a row count even
/// when it is 0.
fn counts_rows(sql: &str) -> bool {
    let mut rest = sql.trim_start();
    loop {
        rest = if let Some(comment) = rest.strip_prefix("--") {
            comment.split_once('\n').map_or("", |(_, rest)| rest)
        } else if let Some(comment) = rest.strip_prefix("/*") {
            comment.split_once("*/").map_or("", |(_, rest)| rest)
        } else {
            break;
        }
        .trim_start();
    }
    let word = rest
        .split(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or_default();
    ["INSERT", "UPDATE", "DELETE", "MERGE", "WITH", "SELECT"]
        .iter()
        .any(|keyword| word.eq_ignore_ascii_case(keyword))
}

/// Whether the SQL may change rows after its first statement.
fn changes_rows(sql: &str) -> bool {
    sql.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|word| {
            ["INSERT", "UPDATE", "DELETE", "MERGE", "EXEC", "EXECUTE"]
                .iter()
                .any(|keyword| word.eq_ignore_ascii_case(keyword))
        })
}

/// The value as ODBC gives it: `MONEY` as a decimal with 4 digits, which
/// tiberius gives as a float.
fn odbc_value(r#type: ColumnType, data: ColumnData<'static>) -> ColumnData<'static> {
    match (r#type, data) {
        (ColumnType::Money | ColumnType::Money4, ColumnData::F64(value)) => {
            ColumnData::Numeric(value.map(|value| {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "MONEY is a 64-bit number of ten-thousandths"
                )]
                let scaled = (value * 10_000.0).round() as i128;
                Numeric::new_with_scale(scaled, 4)
            }))
        }
        (_, data) => data,
    }
}

/// A statement's response as it is read: its results and the messages.
#[derive(Default)]
struct Reading {
    first: Option<Outcome>,
    counts: Vec<Option<u64>>,
    current: Option<RowSet>,
    /// The messages up to the end of the first result.
    messages: Messages,
    /// The messages after it.
    later: Messages,
}

/// Messages, and whether one of them is an error.
#[derive(Default)]
struct Messages {
    diags: Vec<Diag>,
    failed: bool,
}

impl Reading {
    /// The start of a result set.
    fn metadata(&mut self, metadata: &ResultMetadata) {
        self.current = Some(RowSet {
            columns: metadata
                .columns()
                .iter()
                .map(|column| ColumnInfo {
                    name: column.name().to_owned(),
                    r#type: column.column_type(),
                })
                .collect(),
            rows: Vec::new(),
            count: None,
        });
    }

    fn row(&mut self, row: Row) {
        if let Some(set) = self.current.as_mut() {
            let values = set
                .columns
                .iter()
                .zip(row)
                .map(|(column, data)| odbc_value(column.r#type, data))
                .collect();
            set.rows.push(values);
        }
    }

    /// The end of the result set being read, if there is one.
    fn end_of_set(&mut self) -> bool {
        let Some(mut set) = self.current.take() else {
            return false;
        };
        set.count = u64::try_from(set.rows.len()).ok();
        self.counts.push(None);
        self.first.get_or_insert(Outcome::Rows(set));
        true
    }

    /// The end of a statement, with its row count.
    fn count(&mut self, count: u64, zero: bool) {
        if !self.end_of_set() && (count > 0 || (zero && !self.messages.failed)) {
            self.counts.push(Some(count));
            self.first.get_or_insert(Outcome::Count(count));
        }
    }

    /// Takes the messages that came since the last call.
    fn messages(&mut self) {
        for message in messages::take() {
            match message {
                Message::Error { code, text } => self.push(Diag::server(code, 16, &text), true),
                Message::Terminated => {
                    self.push(Diag::server(3621, 0, messages::TERMINATED), false);
                }
            }
        }
    }

    fn push(&mut self, diag: Diag, error: bool) {
        let messages = if self.first.is_some() {
            &mut self.later
        } else {
            &mut self.messages
        };
        messages.diags.push(diag);
        messages.failed |= error;
    }

    /// The end of the response, and the error the stream ended with.
    fn finish(mut self, error: Option<&tiberius::error::Error>) -> Result<Execution, Vec<Diag>> {
        self.messages();
        match error {
            // The first error the server sent. It is already a message,
            // unless the program was built without `tracing`'s events.
            Some(tiberius::error::Error::Server(error)) => {
                if !self.messages.failed && !self.later.failed {
                    self.push(
                        Diag::server(error.code(), error.class(), error.message()),
                        true,
                    );
                }
            }
            Some(error) => return Err(link_failure(error)),
            None => {}
        }
        if self.messages.failed {
            return Err(self.messages.diags);
        }
        self.end_of_set();
        Ok(Execution {
            outcome: self.first.unwrap_or(Outcome::Nothing),
            counts: self.counts,
            later: self.later.diags,
            later_failed: self.later.failed,
        })
    }
}

// ---- values ------------------------------------------------------------

/// Days from 0001-01-01 to the date: `(year, month, day)`.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    // Howard Hinnant's algorithm, from 1970-01-01.
    let z = days - 719_162 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (
        y,
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

fn date_text(days_since_0001: i64) -> String {
    let (y, m, d) = civil_from_days(days_since_0001);
    format!("{y:04}-{m:02}-{d:02}")
}

/// `HH:MM:SS` and the fraction with `scale` digits (none for 0).
fn time_text(increments: u64, scale: u8) -> String {
    let unit = 10u64.pow(u32::from(scale));
    let seconds = increments / unit;
    let fraction = increments % unit;
    let mut text = format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    );
    if scale > 0 {
        let _ = write!(text, ".{fraction:0width$}", width = usize::from(scale));
    }
    text
}

/// 1900-01-01 in days from 0001-01-01.
const DAYS_TO_1900: i64 = 693_595;

/// The text ODBC gives a date or time value, or `None` for another one.
#[expect(
    clippy::option_option,
    reason = "a temporal type's value or null, or not a temporal type"
)]
fn temporal_text(data: &ColumnData<'_>) -> Option<Option<String>> {
    Some(match data {
        ColumnData::Date(value) => value.map(|date| date_text(i64::from(date.days()))),
        ColumnData::Time(value) => value.map(|time| time_text(time.increments(), time.scale())),
        ColumnData::DateTime2(value) => value.map(|dt| {
            format!(
                "{} {}",
                date_text(i64::from(dt.date().days())),
                time_text(dt.time().increments(), dt.time().scale())
            )
        }),
        ColumnData::DateTimeOffset(value) => value.map(|dto| {
            let dt = dto.datetime2();
            let scale = dt.time().scale();
            let unit = 10i64.pow(u32::from(scale));
            let offset = i64::from(dto.offset());
            // The value is UTC; ODBC shows it at its offset.
            let total = i64::from(dt.date().days()) * 86_400 * unit
                + i64::try_from(dt.time().increments()).unwrap_or(0)
                + offset * 60 * unit;
            let days = total.div_euclid(86_400 * unit);
            let increments = u64::try_from(total.rem_euclid(86_400 * unit)).unwrap_or(0);
            let sign = if offset < 0 { '-' } else { '+' };
            let offset = offset.abs();
            format!(
                "{} {} {sign}{:02}:{:02}",
                date_text(days),
                time_text(increments, scale),
                offset / 60,
                offset % 60
            )
        }),
        ColumnData::DateTime(value) => value.map(|dt| {
            // 1/300 of a second, to milliseconds.
            let millis = (u64::from(dt.seconds_fragments()) * 10 + 1) / 3;
            format!(
                "{} {}",
                date_text(DAYS_TO_1900 + i64::from(dt.days())),
                time_text(millis, 3)
            )
        }),
        ColumnData::SmallDateTime(value) => value.map(|dt| {
            format!(
                "{} {}",
                date_text(DAYS_TO_1900 + i64::from(dt.days())),
                time_text(u64::from(dt.seconds_fragments()) * 60, 0)
            )
        }),
        _ => return None,
    })
}

/// A `DECIMAL`, `NUMERIC` or `MONEY` as ODBC writes it: no `0` before the
/// point, the scale's digits after it.
pub fn numeric_text(value: i128, scale: u8) -> String {
    let negative = value < 0;
    let digits = value.unsigned_abs().to_string();
    let scale = usize::from(scale);
    let mut text = String::new();
    if negative {
        text.push('-');
    }
    if scale == 0 {
        text.push_str(&digits);
        return text;
    }
    if digits.len() > scale {
        text.push_str(&digits[..digits.len() - scale]);
        text.push('.');
        text.push_str(&digits[digits.len() - scale..]);
    } else {
        text.push('.');
        text.push_str(&"0".repeat(scale - digits.len()));
        text.push_str(&digits);
    }
    text
}

/// A `FLOAT` (17 significant digits) or `REAL` (7) as ODBC writes it:
/// `0.10000000000000001`, `1.0E+100`, `9.9999999999999995E-7`.
pub fn float_text(value: f64, digits: usize) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0.0"
        } else {
            "0.0"
        }
        .to_owned();
    }
    let formatted = format!("{:.*e}", digits - 1, value);
    let (mantissa, exponent) = formatted.split_once('e').unwrap_or((&formatted, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let negative = mantissa.starts_with('-');
    let mantissa_digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let significant = mantissa_digits.trim_end_matches('0');
    let significant = if significant.is_empty() {
        "0"
    } else {
        significant
    };
    let mut text = String::new();
    if negative {
        text.push('-');
    }
    let digit_count = i32::try_from(digits).unwrap_or(17);
    if exponent < -4 || exponent >= digit_count {
        text.push_str(&significant[..1]);
        text.push('.');
        text.push_str(if significant.len() > 1 {
            &significant[1..]
        } else {
            "0"
        });
        text.push('E');
        text.push(if exponent < 0 { '-' } else { '+' });
        text.push_str(&exponent.abs().to_string());
    } else if exponent < 0 {
        text.push_str("0.");
        text.push_str(&"0".repeat(usize::try_from(-exponent - 1).unwrap_or(0)));
        text.push_str(significant);
    } else {
        let int_len = usize::try_from(exponent + 1).unwrap_or(1);
        if significant.len() > int_len {
            text.push_str(&significant[..int_len]);
            text.push('.');
            text.push_str(&significant[int_len..]);
        } else {
            text.push_str(significant);
            text.push_str(&"0".repeat(int_len - significant.len()));
            text.push_str(".0");
        }
    }
    text
}

/// A value as `SQL_C_CHAR` text (what `pdo_sqlsrv` gives for every column,
/// and sqlsrv for those it does not convert): `None` for `NULL`, the
/// bytes otherwise.
pub fn char_value(data: &ColumnData<'_>) -> Option<Vec<u8>> {
    if let Some(text) = temporal_text(data) {
        return text.map(String::into_bytes);
    }
    Some(match data {
        ColumnData::U8(value) => (*value)?.to_string().into_bytes(),
        ColumnData::I16(value) => (*value)?.to_string().into_bytes(),
        ColumnData::I32(value) => (*value)?.to_string().into_bytes(),
        ColumnData::I64(value) => (*value)?.to_string().into_bytes(),
        ColumnData::F32(value) => float_text(f64::from((*value)?), 7).into_bytes(),
        ColumnData::F64(value) => float_text((*value)?, 17).into_bytes(),
        ColumnData::Bit(value) => {
            if (*value)? {
                b"1".to_vec()
            } else {
                b"0".to_vec()
            }
        }
        ColumnData::String(value) => value.as_ref()?.as_bytes().to_vec(),
        ColumnData::Guid(value) => (*value)?.to_string().to_ascii_uppercase().into_bytes(),
        ColumnData::Binary(value) => value.as_ref()?.to_vec(),
        ColumnData::Numeric(value) => {
            let value = (*value)?;
            numeric_text(value.value(), value.scale()).into_bytes()
        }
        ColumnData::Xml(value) => value.as_ref()?.to_string().into_bytes(),
        _ => return None,
    })
}
