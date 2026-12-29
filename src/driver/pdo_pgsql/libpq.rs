//! What `pdo_pgsql` asks of libpq, on the `PostgreSQL` frontend/backend
//! protocol (version 3.0, the messages of the `postgres-protocol` crate):
//!
//! - `PQconnectdb()`: a TCP connection to each address of the host (or
//!   the Unix socket of a host that starts with `/`), the startup message
//!   (`user`, `database`, `application_name`), cleartext, MD5 and
//!   SCRAM-SHA-256 authentication, and the server's parameters
//!   (`server_version`, `standard_conforming_strings`, ...). TLS is in
//!   [`super::tls`]: with `sslmode` `prefer` (the default) and `allow`, an
//!   attempt that the server refuses is made again the other way.
//! - `PQexec()`: the simple query protocol, several statements allowed;
//!   the last result is kept.
//! - `PQexecParams()`: the extended protocol on the unnamed statement:
//!   parameters of unknown type (OID 0), sent as text (format 0) or as
//!   bytes (format 1), and results as text.
//! - `PQerrorMessage()`: libpq's message of an error (`ERROR:  ...`, the
//!   `LINE n:` cursor display of the statement position, `DETAIL:`,
//!   `HINT:`, `QUERY:`, `CONTEXT:`), and its connection messages.
//! - `PQtransactionStatus()`, `PQcmdTuples()`, `PQunescapeBytea()` and
//!   `PQescapeStringConn()`.
//! - `PQsendQuery()` and `PQgetResult()`: a query that runs while the
//!   connection does something else, its results taken one at a time.
//! - LISTEN/NOTIFY: `PQconsumeInput()`, `PQnotifies()`, `PQstatus()`,
//!   `PQbackendPID()`, and a wait on `PQsocket()` (`poll()`). A
//!   notification that arrives while a query runs is kept for
//!   `PQnotifies()`, as libpq keeps it.
//!
//! Each of these works in both modes of a connection ([`Mode`]). The
//! functions of LISTEN/NOTIFY that do not wait for a whole message are
//! for a blocking connection.
//!
//! Upstream: none

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use bytes::BytesMut;
use fallible_iterator::FallibleIterator;
use postgres_protocol::authentication::md5_hash;
use postgres_protocol::authentication::sasl::{
    ChannelBinding, SCRAM_SHA_256, SCRAM_SHA_256_PLUS, ScramSha256,
};
use postgres_protocol::message::backend::{
    AuthenticationSaslBody, ErrorResponseBody, Message, RowDescriptionBody,
};
use postgres_protocol::message::frontend;
use tokio::io::{AsyncRead as _, AsyncReadExt as _, AsyncWriteExt as _, ReadBuf};

use super::encoding;
use super::environment::{self, Variables};
use super::socket::{Blocking, Stream, remaining, timed_out};
use super::tls::{self, HandshakeError, Settings};
use crate::driver::mode::Mode;

/// `PGRES_EMPTY_QUERY`.
pub(crate) const PGRES_EMPTY_QUERY: i64 = 0;
/// `PGRES_FATAL_ERROR`.
pub(crate) const PGRES_FATAL_ERROR: i64 = 7;

/// An error as libpq reports it: the `ExecStatusType` of the failed
/// result, the `SQLSTATE` (none for an error of libpq itself) and
/// `PQerrorMessage()`.
#[derive(Debug, Clone)]
pub(crate) struct PgError {
    pub status: i64,
    pub sql_state: Option<String>,
    pub message: String,
    /// `PG_DIAG_MESSAGE_PRIMARY` of an error the server sent.
    pub primary: Option<String>,
}

impl PgError {
    pub(super) fn libpq(message: impl Into<String>) -> Self {
        Self {
            status: PGRES_FATAL_ERROR,
            sql_state: None,
            message: message.into(),
            primary: None,
        }
    }
}

/// libpq's message for an I/O error: what `strerror()` says.
pub(super) fn strerror(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::ConnectionRefused => "Connection refused".to_owned(),
        io::ErrorKind::NotFound => "No such file or directory".to_owned(),
        io::ErrorKind::PermissionDenied => "Permission denied".to_owned(),
        io::ErrorKind::TimedOut => "Connection timed out".to_owned(),
        io::ErrorKind::ConnectionReset => "Connection reset by peer".to_owned(),
        _ => {
            let text = error.to_string();
            match text.find(" (os error") {
                Some(end) => text[..end].to_owned(),
                None => text,
            }
        }
    }
}

const SERVER_CLOSED: &str = "server closed the connection unexpectedly\n\tThis probably means the server terminated abnormally\n\tbefore or while processing the request.\n";

/// An error while reading from or writing to the server.
fn io_error(error: &io::Error, receiving: bool) -> PgError {
    if error.kind() == io::ErrorKind::UnexpectedEof {
        return PgError::libpq(SERVER_CLOSED);
    }
    if let Some(error) = tls::of_io(error) {
        return error;
    }
    let what = if receiving {
        "could not receive data from server"
    } else {
        "could not send data to server"
    };
    PgError::libpq(format!("{what}: {}\n", strerror(error)))
}

/// The connection parameters `pdo_pgsql` gives `PQconnectdb()`.
#[derive(Debug, Clone, Default)]
pub(crate) struct ConnInfo {
    pub host: Option<String>,
    /// The address to connect to, in the place of `host`.
    pub hostaddr: Option<String>,
    pub port: Option<String>,
    pub dbname: Option<String>,
    /// `None` when it is not given: libpq then reads `PGUSER`. With an
    /// empty name it takes the user of the operating system.
    pub user: Option<String>,
    /// `None` when it is not given: libpq then reads `PGPASSWORD`. With an
    /// empty one it goes on to the password file.
    pub password: Option<String>,
    pub passfile: Option<String>,
    pub channel_binding: Option<String>,
    pub sslmode: Option<String>,
    pub sslrootcert: Option<String>,
    pub sslcert: Option<String>,
    pub sslkey: Option<String>,
    pub sslcrl: Option<String>,
    pub application_name: Option<String>,
    pub fallback_application_name: Option<String>,
    /// `options`: command line options for the server process.
    pub options: Option<String>,
    pub client_encoding: Option<String>,
    /// `connect_timeout` in seconds (PDO's `ATTR_TIMEOUT`, 30 by default);
    /// 0 waits with no limit (`pg_connect()` sets none).
    pub connect_timeout: Option<String>,
}

/// A result column: `PQfname()` and `PQftype()`.
#[derive(Debug, Clone)]
pub(crate) struct Field {
    pub name: Vec<u8>,
    pub type_oid: u32,
}

/// A successful result.
#[derive(Debug, Clone, Default)]
pub(crate) struct PgResult {
    /// `PGRES_TUPLES_OK` (rows) rather than `PGRES_COMMAND_OK`.
    pub tuples: bool,
    pub fields: Vec<Field>,
    pub rows: Vec<Vec<Option<Vec<u8>>>>,
    /// The command tag (`INSERT 0 1`, `UPDATE 3`, ...).
    pub command_tag: String,
}

impl PgResult {
    /// `PQcmdTuples()`: the row count of the command tag, or an empty
    /// string.
    pub fn cmd_tuples(&self) -> &str {
        let tag = self.command_tag.as_str();
        let count = if let Some(rest) = tag.strip_prefix("INSERT ") {
            rest.split_once(' ').map(|(_, rows)| rows)
        } else {
            [
                "DELETE ", "UPDATE ", "SELECT ", "MOVE ", "FETCH ", "COPY ", "MERGE ",
            ]
            .iter()
            .find_map(|command| tag.strip_prefix(command))
        };
        count
            .filter(|count| !count.is_empty() && count.bytes().all(|b| b.is_ascii_digit()))
            .unwrap_or("")
    }
}

/// A parameter of `PQexecParams()`: `None` is SQL NULL; the bytes are
/// sent as text (`binary` false) or as bytes.
#[derive(Debug, Clone)]
pub(crate) struct Param {
    pub value: Option<Vec<u8>>,
    pub binary: bool,
}

/// A notification (libpq's `PGnotify`): the channel, the process ID of
/// the server process that sent it, and its payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notify {
    pub relname: String,
    pub be_pid: i32,
    pub extra: String,
}

/// A connection to the server (libpq's `PGconn`).
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags of libpq's connection state"
)]
pub(crate) struct PgConn {
    stream: Box<dyn Stream>,
    buffer: BytesMut,
    /// The `tls-server-end-point` data of an encrypted connection.
    channel_binding: Option<Vec<u8>>,
    /// The server has accepted the user.
    authenticated: bool,
    parameters: Vec<(String, String)>,
    /// The status of the last `ReadyForQuery` (`I`, `T` or `E`).
    transaction_status: u8,
    /// The connection is lost.
    bad: bool,
    /// A read or a write timed out (while connecting).
    timed_out: bool,
    /// A query of `send_query()` whose results `get_result()` has not
    /// all taken.
    busy: bool,
    /// The SQL of `send_query()`, for the position of an error in it.
    query: String,
    /// `PQbackendPID()`: the process ID of the server process.
    backend_pid: i32,
    /// The notifications `PQnotifies()` has not taken, oldest first.
    notifies: VecDeque<Notify>,
    /// A wait found the end of the stream (or an error) that the next
    /// read reports.
    eof: bool,
    /// A message is being written. It stays so when the caller drops the
    /// call in the middle of it, and the server then has a part of it.
    sending: bool,
    /// The server has not answered the last query to its end
    /// (`ReadyForQuery`).
    unanswered: bool,
    /// `BEGIN` was started. It stays so when the caller drops the call,
    /// whose transaction nobody ends then.
    beginning: bool,
}

impl std::fmt::Debug for PgConn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PgConn")
            .field("parameters", &self.parameters)
            .field("transaction_status", &self.transaction_status)
            .finish_non_exhaustive()
    }
}

/// A field of an error or notice.
fn error_fields(body: &ErrorResponseBody) -> Vec<(u8, String)> {
    let mut fields = Vec::new();
    let mut iterator = body.fields();
    while let Ok(Some(field)) = iterator.next() {
        fields.push((
            field.type_(),
            String::from_utf8_lossy(field.value_bytes()).into_owned(),
        ));
    }
    fields
}

fn field(fields: &[(u8, String)], code: u8) -> Option<&str> {
    fields
        .iter()
        .find(|(type_, _)| *type_ == code)
        .map(|(_, value)| value.as_str())
}

/// The screen width of a character (`pg_encoding_dsplen()` in UTF-8):
/// 2 for the East Asian wide ranges, else 1.
fn display_width(c: char) -> usize {
    let c = u32::from(c);
    let wide = (0x1100..=0x115f).contains(&c)
        || (0x2e80..=0xa4cf).contains(&c) && c != 0x303f
        || (0xac00..=0xd7a3).contains(&c)
        || (0xf900..=0xfaff).contains(&c)
        || (0xfe30..=0xfe6f).contains(&c)
        || (0xff00..=0xff5f).contains(&c)
        || (0xffe0..=0xffe6).contains(&c)
        || (0x20000..=0x2fffd).contains(&c)
        || (0x30000..=0x3fffd).contains(&c);
    if wide { 2 } else { 1 }
}

/// libpq's `reportErrorPosition()`: the line of `query` that holds the
/// 1-based character position `loc`, cut to about 60 screen columns, and
/// a caret under the position.
fn report_error_position(message: &mut String, query: &str, loc: usize) {
    const DISPLAY_SIZE: usize = 60;
    const MIN_RIGHT_CUT: usize = 10;

    let Some(loc) = loc.checked_sub(1) else {
        return;
    };

    // Tabs become spaces.
    let chars: Vec<char> = query
        .chars()
        .map(|c| if c == '\t' { ' ' } else { c })
        .collect();
    let mut scridx: Vec<usize> = Vec::with_capacity(chars.len() + 1);
    let mut scroffset = 0;
    let mut loc_line = 1;
    let mut ibeg = 0;
    let mut iend = None;

    let mut cno = 0;
    while cno < chars.len() {
        let ch = chars[cno];
        scridx.push(scroffset);
        if ch == '\r' || ch == '\n' {
            if cno < loc {
                if ch == '\r' || cno == 0 || chars[cno - 1] != '\r' {
                    loc_line += 1;
                }
                ibeg = cno + 1;
            } else {
                iend = Some(cno);
                break;
            }
        }
        scroffset += display_width(ch);
        cno += 1;
    }
    let mut iend = iend.unwrap_or_else(|| {
        scridx.push(scroffset);
        cno
    });

    if loc > cno {
        return;
    }

    let mut beg_trunc = false;
    let mut end_trunc = false;
    if scridx[iend] - scridx[ibeg] > DISPLAY_SIZE {
        if scridx[ibeg] + DISPLAY_SIZE >= scridx[loc] + MIN_RIGHT_CUT {
            while scridx[iend] - scridx[ibeg] > DISPLAY_SIZE {
                iend -= 1;
            }
            end_trunc = true;
        } else {
            while scridx[loc] + MIN_RIGHT_CUT < scridx[iend] {
                iend -= 1;
                end_trunc = true;
            }
            while scridx[iend] - scridx[ibeg] > DISPLAY_SIZE {
                ibeg += 1;
                beg_trunc = true;
            }
        }
    }

    let mut prefix = format!("LINE {loc_line}: ");
    if beg_trunc {
        prefix.push_str("...");
    }
    let prefix_width: usize = prefix.chars().map(display_width).sum();
    message.push_str(&prefix);
    message.extend(&chars[ibeg..iend]);
    if end_trunc {
        message.push_str("...");
    }
    message.push('\n');
    let caret = prefix_width + scridx[loc] - scridx[ibeg];
    message.push_str(&" ".repeat(caret));
    message.push_str("^\n");
}

/// `pqBuildErrorMessage3()` with the default verbosity and context
/// display: the message of an error the server sent for `query`.
fn build_error_message(fields: &[(u8, String)], query: Option<&str>) -> String {
    let mut message = String::new();
    if let Some(severity) = field(fields, b'S') {
        let _ = write!(message, "{severity}:  ");
    }
    if let Some(primary) = field(fields, b'M') {
        message.push_str(primary);
    }
    let mut cursor: Option<(String, usize)> = None;
    if let Some(position) = field(fields, b'P') {
        if let Some(query) = query {
            cursor = Some((query.to_owned(), position.parse().unwrap_or(0)));
        } else {
            let _ = write!(message, " at character {position}");
        }
    } else if let Some(position) = field(fields, b'p') {
        if let Some(internal_query) = field(fields, b'q') {
            cursor = Some((internal_query.to_owned(), position.parse().unwrap_or(0)));
        } else {
            let _ = write!(message, " at character {position}");
        }
    }
    message.push('\n');
    if let Some((query, position)) = cursor
        && position > 0
    {
        report_error_position(&mut message, &query, position);
    }
    if let Some(detail) = field(fields, b'D') {
        let _ = writeln!(message, "DETAIL:  {detail}");
    }
    if let Some(hint) = field(fields, b'H') {
        let _ = writeln!(message, "HINT:  {hint}");
    }
    if let Some(internal_query) = field(fields, b'q') {
        let _ = writeln!(message, "QUERY:  {internal_query}");
    }
    if let Some(context) = field(fields, b'W') {
        let _ = writeln!(message, "CONTEXT:  {context}");
    }
    message
}

/// The error of an `ErrorResponse` to `query`.
fn server_error(body: &ErrorResponseBody, query: Option<&str>) -> PgError {
    let fields = error_fields(body);
    PgError {
        status: PGRES_FATAL_ERROR,
        sql_state: field(&fields, b'C').map(str::to_owned),
        message: build_error_message(&fields, query),
        primary: field(&fields, b'M').map(str::to_owned),
    }
}

fn protocol_error(error: &io::Error) -> PgError {
    PgError::libpq(format!("invalid message format: {error}\n"))
}

fn columns(body: &RowDescriptionBody) -> Result<Vec<Field>, PgError> {
    let mut fields = Vec::new();
    let mut iterator = body.fields();
    while let Some(field) = iterator.next().map_err(|e| protocol_error(&e))? {
        fields.push(Field {
            name: field.name().as_bytes().to_vec(),
            type_oid: field.type_oid(),
        });
    }
    Ok(fields)
}

impl PgConn {
    /// `PQconnectdb()`: on failure, the error has libpq's message.
    pub async fn connect(info: &ConnInfo, mode: Mode) -> Result<Self, PgError> {
        Self::connect_with(info, mode, &|name| std::env::var(name).ok()).await
    }

    /// [`connect()`](Self::connect) with other environment variables than
    /// those of the process.
    pub(super) async fn connect_with(
        info: &ConnInfo,
        mode: Mode,
        variables: Variables<'_>,
    ) -> Result<Self, PgError> {
        let info = environment::complete(info, variables)?;
        let user = info
            .user
            .clone()
            .filter(|user| !user.is_empty())
            .unwrap_or_else(environment::operating_system_user);
        let dbname = info
            .dbname
            .clone()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| user.clone());
        let hosts = Host::list(&info, &dbname, &user)?;
        let login = Login {
            parameters: startup_parameters(&info, user, dbname, variables),
            channel_binding: ChannelBindingMode::parse(info.channel_binding.as_deref())?,
            settings: Settings::resolve(&info, variables)?,
            timeout: info
                .connect_timeout
                .as_deref()
                .map_or(Ok(None), connect_timeout),
            mode,
        };

        let mut errors = String::new();
        for host in &hosts {
            if let Some(connection) = login.connect_to(host, &mut errors).await? {
                return Ok(connection);
            }
        }
        Err(PgError::libpq(errors))
    }

    /// One attempt to connect to one address, up to the deadline.
    async fn attempt_in_time(
        target: &Target,
        encrypt: bool,
        host: &Host,
        deadline: Option<Instant>,
        login: &Login,
    ) -> Result<Self, Failure> {
        let attempt = Self::attempt(target, encrypt, host, deadline, login);
        match (login.mode, deadline) {
            (Mode::Async, Some(deadline)) => tokio::time::timeout_at(deadline.into(), attempt)
                .await
                .unwrap_or_else(|_| Err(Failure::timeout())),
            // The blocking socket has the deadline.
            _ => attempt.await,
        }
    }

    /// One attempt to connect to one address.
    async fn attempt(
        target: &Target,
        encrypt: bool,
        host: &Host,
        deadline: Option<Instant>,
        login: &Login,
    ) -> Result<Self, Failure> {
        let mut stream = target
            .open(login.mode, deadline)
            .await
            .map_err(Failure::NextAddress)?;
        // A blocking socket ends the startup at the deadline. The connection
        // then waits as long as the server takes.
        stream
            .set_deadline(deadline)
            .map_err(|e| Failure::Fatal(io_error(&e, false)))?;
        let mut encrypted = false;
        let mut channel_binding = None;
        if encrypt {
            if server_agrees_to_tls(&mut *stream).await? {
                encrypted = true;
                (stream, channel_binding) =
                    tls::open_client(stream, &login.settings, host.name.as_deref())
                        .await
                        .map_err(|e| match e {
                            HandshakeError::TimedOut => Failure::timeout(),
                            HandshakeError::Failed(error) => Failure::Refused { error, encrypted },
                        })?;
            } else if login.settings.mode.requires_tls() {
                return Err(Failure::Fatal(PgError::libpq(
                    "server does not support SSL, but SSL was required\n",
                )));
            }
        }

        let mut connection = Self {
            stream,
            buffer: BytesMut::with_capacity(8192),
            channel_binding,
            authenticated: false,
            parameters: Vec::new(),
            transaction_status: b'I',
            bad: false,
            timed_out: false,
            busy: false,
            query: String::new(),
            backend_pid: 0,
            notifies: VecDeque::new(),
            eof: false,
            sending: false,
            unanswered: false,
            beginning: false,
        };
        match connection.startup(host, login).await {
            Ok(()) => {}
            Err(_) if connection.timed_out => return Err(Failure::timeout()),
            // The server starts or stops.
            Err(error) if error.sql_state.as_deref() == Some("57P03") => {
                return Err(Failure::NextHost(error));
            }
            // The server's own error, before it accepted the user.
            Err(error) if error.sql_state.is_some() && !connection.authenticated => {
                return Err(Failure::Refused { error, encrypted });
            }
            Err(error) => return Err(Failure::Fatal(error)),
        }
        connection
            .stream
            .set_deadline(None)
            .map_err(|e| Failure::Fatal(io_error(&e, false)))?;
        Ok(connection)
    }

    async fn send(&mut self, buffer: &[u8]) -> Result<(), PgError> {
        self.sending = true;
        let written = self.stream.write_all(buffer).await;
        let flushed = match written {
            Ok(()) => self.stream.flush().await,
            Err(e) => Err(e),
        };
        self.sending = false;
        flushed.map_err(|e| {
            self.bad = true;
            self.timed_out = timed_out(&e);
            io_error(&e, false)
        })
    }

    /// The next message of the server, waiting for it. A notification is
    /// kept for `PQnotifies()` and not returned.
    async fn read_message(&mut self) -> Result<Message, PgError> {
        loop {
            match Message::parse(&mut self.buffer) {
                Ok(Some(Message::NotificationResponse(body))) => {
                    self.keep_notify(&body)?;
                    continue;
                }
                Ok(Some(message)) => {
                    if matches!(message, Message::ReadyForQuery(_)) {
                        self.unanswered = false;
                    }
                    return Ok(message);
                }
                Ok(None) => {}
                Err(e) => {
                    self.bad = true;
                    return Err(protocol_error(&e));
                }
            }
            if self.eof {
                self.bad = true;
                return Err(PgError::libpq(SERVER_CLOSED));
            }
            let mut chunk = [0; 8192];
            match self.stream.read(&mut chunk).await {
                Ok(0) => {
                    self.bad = true;
                    return Err(PgError::libpq(SERVER_CLOSED));
                }
                Ok(read) => self.buffer.extend_from_slice(&chunk[..read]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => {
                    self.bad = true;
                    self.timed_out = timed_out(&e);
                    return Err(io_error(&e, true));
                }
            }
        }
    }

    async fn startup(&mut self, host: &Host, login: &Login) -> Result<(), PgError> {
        let parameters = login.parameters.iter();
        let parameters = parameters.map(|(name, value)| (*name, value.as_str()));
        let mut buffer = BytesMut::new();
        frontend::startup_message(parameters, &mut buffer).map_err(|e| protocol_error(&e))?;
        self.send(&buffer).await?;
        let required = login.channel_binding == ChannelBindingMode::Require;
        let mut is_bound = false;

        let mut scram: Option<ScramSha256> = None;
        loop {
            match self.read_message().await? {
                Message::AuthenticationOk if required && !is_bound => {
                    return Err(PgError::libpq(
                        "channel binding required, but server authenticated client without channel binding\n",
                    ));
                }
                Message::AuthenticationOk => self.authenticated = true,
                Message::AuthenticationCleartextPassword
                | Message::AuthenticationMd5Password(_)
                    if required =>
                {
                    return Err(PgError::libpq(
                        "channel binding required but not supported by server's authentication request\n",
                    ));
                }
                Message::NoticeResponse(_) => {}
                Message::BackendKeyData(body) => self.backend_pid = body.process_id(),
                Message::AuthenticationCleartextPassword => {
                    let password = host.password()?;
                    let mut buffer = BytesMut::new();
                    frontend::password_message(password.as_bytes(), &mut buffer)
                        .map_err(|e| protocol_error(&e))?;
                    self.send(&buffer).await?;
                }
                Message::AuthenticationMd5Password(body) => {
                    let password = host.password()?;
                    let hash = md5_hash(login.user().as_bytes(), password.as_bytes(), body.salt());
                    let mut buffer = BytesMut::new();
                    frontend::password_message(hash.as_bytes(), &mut buffer)
                        .map_err(|e| protocol_error(&e))?;
                    self.send(&buffer).await?;
                }
                Message::AuthenticationSasl(body) => {
                    let state;
                    (state, is_bound) = self.start_scram(host, login, &body).await?;
                    scram = Some(state);
                }
                Message::AuthenticationSaslContinue(body) => {
                    let Some(state) = scram.as_mut() else {
                        return Err(PgError::libpq("unexpected SASL message\n"));
                    };
                    state
                        .update(body.data())
                        .map_err(|e| PgError::libpq(format!("{e}\n")))?;
                    let mut buffer = BytesMut::new();
                    frontend::sasl_response(state.message(), &mut buffer)
                        .map_err(|e| protocol_error(&e))?;
                    self.send(&buffer).await?;
                }
                Message::AuthenticationSaslFinal(body) => {
                    let Some(state) = scram.as_mut() else {
                        return Err(PgError::libpq("unexpected SASL message\n"));
                    };
                    state
                        .finish(body.data())
                        .map_err(|e| PgError::libpq(format!("{e}\n")))?;
                }
                Message::ParameterStatus(body) => {
                    let name = body.name().map_err(|e| protocol_error(&e))?.to_owned();
                    let value = body.value().map_err(|e| protocol_error(&e))?.to_owned();
                    self.set_parameter(name, value);
                }
                Message::ReadyForQuery(body) => {
                    self.transaction_status = body.status();
                    return Ok(());
                }
                Message::ErrorResponse(body) => return Err(server_error(&body, None)),
                _ => {
                    return Err(PgError::libpq(
                        "authentication method requested by the server is not supported\n",
                    ));
                }
            }
        }
    }

    /// Answers the server's list of SASL mechanisms. Also gives whether the
    /// answer has the channel binding.
    async fn start_scram(
        &mut self,
        host: &Host,
        login: &Login,
        body: &AuthenticationSaslBody,
    ) -> Result<(ScramSha256, bool), PgError> {
        let mut mechanisms = body.mechanisms();
        let mut supported = false;
        let mut plus = false;
        while let Some(mechanism) = mechanisms.next().map_err(|e| protocol_error(&e))? {
            supported |= mechanism == SCRAM_SHA_256;
            plus |= mechanism == SCRAM_SHA_256_PLUS;
        }
        let data = match login.channel_binding {
            ChannelBindingMode::Disable => None,
            _ => self.channel_binding.take(),
        };
        let required = login.channel_binding == ChannelBindingMode::Require;
        if required && !(plus && data.is_some()) {
            return Err(PgError::libpq(
                "channel binding is required, but server did not offer an authentication method that supports channel binding\n",
            ));
        }
        let (mechanism, binding) = match data {
            Some(data) if plus => (
                SCRAM_SHA_256_PLUS,
                ChannelBinding::tls_server_end_point(data),
            ),
            Some(_) => (SCRAM_SHA_256, ChannelBinding::unrequested()),
            None => (SCRAM_SHA_256, ChannelBinding::unsupported()),
        };
        if !supported && mechanism == SCRAM_SHA_256 {
            return Err(PgError::libpq(
                "none of the server's SASL authentication mechanisms are supported\n",
            ));
        }
        let password = host.password()?;
        let state = ScramSha256::new(password.as_bytes(), binding);
        let mut buffer = BytesMut::new();
        frontend::sasl_initial_response(mechanism, state.message(), &mut buffer)
            .map_err(|e| protocol_error(&e))?;
        self.send(&buffer).await?;
        Ok((state, mechanism == SCRAM_SHA_256_PLUS))
    }

    fn set_parameter(&mut self, name: String, value: String) {
        if let Some(entry) = self.parameters.iter_mut().find(|(n, _)| *n == name) {
            entry.1 = value;
        } else {
            self.parameters.push((name, value));
        }
    }

    /// `PQparameterStatus()`.
    pub fn parameter_status(&self, name: &str) -> Option<&str> {
        self.parameters
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// `PQtransactionStatus() > PQTRANS_IDLE`.
    pub fn in_transaction(&self) -> bool {
        !self.bad && self.transaction_status != b'I'
    }

    /// Starts a transaction. When the caller drops this call, the next
    /// query first rolls back the transaction that the server may have
    /// started.
    pub async fn begin(&mut self) -> Result<(), PgError> {
        self.ready().await?;
        self.beginning = true;
        let result = self.exec_ready("BEGIN").await;
        self.beginning = false;
        result.map(|_| ())
    }

    /// `PQexec()`: the simple query protocol; the result of the last
    /// statement, or the first error.
    pub async fn exec(&mut self, sql: &str) -> Result<PgResult, PgError> {
        self.ready().await?;
        self.exec_ready(sql).await
    }

    /// [`Self::exec`] after [`Self::ready`].
    async fn exec_ready(&mut self, sql: &str) -> Result<PgResult, PgError> {
        let mut buffer = BytesMut::new();
        frontend::query(sql, &mut buffer).map_err(|e| protocol_error(&e))?;
        self.send(&buffer).await?;
        self.read_results(sql).await
    }

    /// `PQexecParams()`: the unnamed statement, its parameters of unknown
    /// type, text results.
    pub async fn exec_params(&mut self, sql: &str, params: &[Param]) -> Result<PgResult, PgError> {
        self.ready().await?;
        let mut buffer = BytesMut::new();
        frontend::parse("", sql, params.iter().map(|_| 0), &mut buffer)
            .map_err(|e| protocol_error(&e))?;
        let bound = frontend::bind(
            "",
            "",
            params.iter().map(|p| i16::from(p.binary)),
            params.iter(),
            |param, buffer| {
                Ok(match &param.value {
                    Some(value) => {
                        buffer.extend_from_slice(value);
                        postgres_protocol::IsNull::No
                    }
                    None => postgres_protocol::IsNull::Yes,
                })
            },
            Some(0),
            &mut buffer,
        );
        if let Err(error) = bound {
            let message = match error {
                frontend::BindError::Conversion(e) => e.to_string(),
                frontend::BindError::Serialization(e) => e.to_string(),
            };
            return Err(PgError::libpq(format!("{message}\n")));
        }
        frontend::describe(b'P', "", &mut buffer).map_err(|e| protocol_error(&e))?;
        frontend::execute("", 0, &mut buffer).map_err(|e| protocol_error(&e))?;
        frontend::sync(&mut buffer);
        self.send(&buffer).await?;
        self.read_results(sql).await
    }

    /// Reads up to `ReadyForQuery`: the last result, or the first error.
    async fn read_results(&mut self, query: &str) -> Result<PgResult, PgError> {
        let mut error: Option<PgError> = None;
        let mut last: Option<Result<PgResult, PgError>> = None;
        let mut current = PgResult::default();
        loop {
            let message = match self.read_message().await {
                Ok(message) => message,
                Err(e) => return Err(error.unwrap_or(e)),
            };
            match message {
                Message::ParseComplete
                | Message::BindComplete
                | Message::NoData
                | Message::NoticeResponse(_)
                | Message::ParameterDescription(_)
                | Message::BackendKeyData(_)
                | Message::PortalSuspended
                | Message::CopyData(_)
                | Message::CopyDone
                | Message::CloseComplete => {}
                Message::ParameterStatus(body) => {
                    if let (Ok(name), Ok(value)) = (body.name(), body.value()) {
                        self.set_parameter(name.to_owned(), value.to_owned());
                    }
                }
                Message::RowDescription(body) => {
                    current.fields = columns(&body)?;
                    current.tuples = true;
                }
                Message::DataRow(body) => {
                    let mut row = Vec::with_capacity(current.fields.len());
                    let mut ranges = body.ranges();
                    while let Some(range) = ranges.next().map_err(|e| protocol_error(&e))? {
                        row.push(
                            range.and_then(|range| body.buffer().get(range).map(<[u8]>::to_vec)),
                        );
                    }
                    current.rows.push(row);
                }
                Message::CommandComplete(body) => {
                    body.tag()
                        .map_err(|e| protocol_error(&e))?
                        .clone_into(&mut current.command_tag);
                    last = Some(Ok(std::mem::take(&mut current)));
                }
                Message::EmptyQueryResponse => {
                    current = PgResult::default();
                    last = Some(Err(PgError {
                        status: PGRES_EMPTY_QUERY,
                        sql_state: None,
                        message: String::new(),
                        primary: None,
                    }));
                }
                Message::ErrorResponse(body) => {
                    let failure = server_error(&body, Some(query));
                    if field(&error_fields(&body), b'V') == Some("FATAL") {
                        self.bad = true;
                    }
                    if error.is_none() {
                        error = Some(failure);
                    }
                    current = PgResult::default();
                }
                Message::ReadyForQuery(body) => {
                    self.transaction_status = body.status();
                    if let Some(error) = error {
                        return Err(error);
                    }
                    return last.unwrap_or_else(|| {
                        Err(PgError {
                            status: PGRES_EMPTY_QUERY,
                            sql_state: None,
                            message: String::new(),
                            primary: None,
                        })
                    });
                }
                Message::CopyInResponse(_) | Message::CopyOutResponse(_) => {
                    self.bad = true;
                    return Err(PgError::libpq("COPY is not supported by this driver\n"));
                }
                _ => {
                    self.bad = true;
                    return Err(PgError::libpq("unexpected message from the server\n"));
                }
            }
        }
    }

    /// `PQsendQuery()` and `PQgetResult()` until it returns null: the
    /// result of each statement in order (the server stops at the first
    /// error), an empty query as an empty result.
    pub async fn exec_all(&mut self, sql: &str) -> Result<Vec<Result<PgResult, PgError>>, PgError> {
        self.send_query(sql).await?;
        let mut results = Vec::new();
        while let Some(result) = self.get_result().await? {
            results.push(result);
        }
        Ok(results)
    }

    /// `PQsendQuery()`: sends the SQL (several statements allowed) and
    /// returns without waiting; `get_result()` takes its results.
    pub async fn send_query(&mut self, sql: &str) -> Result<(), PgError> {
        self.ready().await?;
        let mut buffer = BytesMut::new();
        frontend::query(sql, &mut buffer).map_err(|e| protocol_error(&e))?;
        self.send(&buffer).await?;
        self.busy = true;
        sql.clone_into(&mut self.query);
        Ok(())
    }

    /// `PQgetResult()`: the result of the next statement of the query of
    /// `send_query()`, waiting for it (an empty query as an empty
    /// result), or `None` once they are all taken. The outer error is a
    /// lost connection.
    pub async fn get_result(&mut self) -> Result<Option<Result<PgResult, PgError>>, PgError> {
        if !self.busy {
            return Ok(None);
        }
        let mut current = PgResult::default();
        loop {
            let message = match self.read_message().await {
                Ok(message) => message,
                Err(e) => {
                    self.busy = false;
                    return Err(e);
                }
            };
            match message {
                Message::ParameterStatus(body) => {
                    if let (Ok(name), Ok(value)) = (body.name(), body.value()) {
                        self.set_parameter(name.to_owned(), value.to_owned());
                    }
                }
                Message::RowDescription(body) => {
                    current.fields = columns(&body)?;
                    current.tuples = true;
                }
                Message::DataRow(body) => {
                    let mut row = Vec::with_capacity(current.fields.len());
                    let mut ranges = body.ranges();
                    while let Some(range) = ranges.next().map_err(|e| protocol_error(&e))? {
                        row.push(
                            range.and_then(|range| body.buffer().get(range).map(<[u8]>::to_vec)),
                        );
                    }
                    current.rows.push(row);
                }
                Message::CommandComplete(body) => {
                    body.tag()
                        .map_err(|e| protocol_error(&e))?
                        .clone_into(&mut current.command_tag);
                    return Ok(Some(Ok(current)));
                }
                Message::EmptyQueryResponse => return Ok(Some(Ok(current))),
                Message::ErrorResponse(body) => {
                    if field(&error_fields(&body), b'V') == Some("FATAL") {
                        self.bad = true;
                    }
                    return Ok(Some(Err(server_error(&body, Some(&self.query)))));
                }
                Message::ReadyForQuery(body) => {
                    self.transaction_status = body.status();
                    self.busy = false;
                    return Ok(None);
                }
                Message::CopyInResponse(_) | Message::CopyOutResponse(_) => {
                    self.bad = true;
                    self.busy = false;
                    return Err(PgError::libpq("COPY is not supported by this driver\n"));
                }
                Message::NoticeResponse(_) => {}
                _ => {
                    self.bad = true;
                    self.busy = false;
                    return Err(PgError::libpq("unexpected message from the server\n"));
                }
            }
        }
    }

    /// `PQsendPrepare()` and its result: the named statement, its
    /// parameters of unknown type.
    pub async fn prepare(&mut self, name: &str, sql: &str) -> Result<(), PgError> {
        self.ready().await?;
        let mut buffer = BytesMut::new();
        frontend::parse(name, sql, std::iter::empty(), &mut buffer)
            .map_err(|e| protocol_error(&e))?;
        frontend::sync(&mut buffer);
        self.send(&buffer).await?;
        let mut error = None;
        loop {
            match self.read_message().await? {
                Message::ErrorResponse(body) => {
                    if error.is_none() {
                        error = Some(server_error(&body, Some(sql)));
                    }
                }
                Message::ReadyForQuery(body) => {
                    self.transaction_status = body.status();
                    return error.map_or(Ok(()), Err);
                }
                Message::ParameterStatus(body) => {
                    if let (Ok(name), Ok(value)) = (body.name(), body.value()) {
                        self.set_parameter(name.to_owned(), value.to_owned());
                    }
                }
                _ => {}
            }
        }
    }

    /// `PQsendQueryPrepared()` and its result: the named statement with
    /// text parameters, text results.
    pub async fn exec_prepared(
        &mut self,
        name: &str,
        params: &[Option<Vec<u8>>],
    ) -> Result<PgResult, PgError> {
        self.ready().await?;
        let mut buffer = BytesMut::new();
        let bound = frontend::bind(
            "",
            name,
            std::iter::empty(),
            params.iter(),
            |param, buffer| {
                Ok(match param {
                    Some(value) => {
                        buffer.extend_from_slice(value);
                        postgres_protocol::IsNull::No
                    }
                    None => postgres_protocol::IsNull::Yes,
                })
            },
            Some(0),
            &mut buffer,
        );
        if let Err(error) = bound {
            let message = match error {
                frontend::BindError::Conversion(e) => e.to_string(),
                frontend::BindError::Serialization(e) => e.to_string(),
            };
            return Err(PgError::libpq(format!("{message}\n")));
        }
        frontend::describe(b'P', "", &mut buffer).map_err(|e| protocol_error(&e))?;
        frontend::execute("", 0, &mut buffer).map_err(|e| protocol_error(&e))?;
        frontend::sync(&mut buffer);
        self.send(&buffer).await?;
        self.read_results("").await
    }

    /// What a query does before it is sent: it fails on a lost connection
    /// and while there are results that are not all taken, and reads what
    /// the server still sends for a query whose caller stopped to wait.
    async fn ready(&mut self) -> Result<(), PgError> {
        self.take_answer().await?;
        if self.beginning {
            if self.in_transaction() {
                self.unanswered = true;
                self.exec_ready("ROLLBACK").await?;
            }
            self.beginning = false;
        }
        self.unanswered = true;
        Ok(())
    }

    /// Reads the rest of the answer to a query whose caller stopped to
    /// wait, and fails when the connection cannot take another query.
    async fn take_answer(&mut self) -> Result<(), PgError> {
        // The rest of a message that was cut off cannot follow any more.
        self.bad |= self.sending;
        if self.bad {
            return Err(PgError::libpq("no connection to the server\n"));
        }
        if self.busy {
            return Err(PgError::libpq("another command is already in progress\n"));
        }
        while self.unanswered {
            match self.read_message().await? {
                Message::ReadyForQuery(body) => self.transaction_status = body.status(),
                Message::ParameterStatus(body) => {
                    if let (Ok(name), Ok(value)) = (body.name(), body.value()) {
                        self.set_parameter(name.to_owned(), value.to_owned());
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Keeps a notification for `PQnotifies()`.
    fn keep_notify(
        &mut self,
        body: &postgres_protocol::message::backend::NotificationResponseBody,
    ) -> Result<(), PgError> {
        self.notifies.push_back(Notify {
            relname: body.channel().map_err(|e| protocol_error(&e))?.to_owned(),
            be_pid: body.process_id(),
            extra: body.message().map_err(|e| protocol_error(&e))?.to_owned(),
        });
        Ok(())
    }

    /// A query of `send_query()` has results `get_result()` has not
    /// taken (`PQisBusy()`, or results not yet read).
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// `PQfinish()`: sends `Terminate`; the connection is then lost.
    pub async fn finish(&mut self) {
        if !self.bad {
            let mut buffer = BytesMut::new();
            frontend::terminate(&mut buffer);
            let _ = self.send(&buffer).await;
        }
        self.bad = true;
        self.busy = false;
        self.notifies.clear();
    }

    /// `PQstatus() == CONNECTION_OK`.
    pub fn status_ok(&self) -> bool {
        !self.bad
    }

    /// `PQbackendPID()`.
    pub fn backend_pid(&self) -> i32 {
        self.backend_pid
    }

    /// `PQconsumeInput()`: takes what the server has sent, without
    /// waiting. `false` when the connection is lost (or was already).
    pub fn consume_input(&mut self) -> bool {
        if self.eof {
            self.bad = true;
        }
        if self.bad {
            return false;
        }
        if self.stream.set_polling(Some(Duration::ZERO)).is_err() {
            self.bad = true;
            return false;
        }
        let mut ok = true;
        let mut chunk = [0; 8192];
        loop {
            match self.read_arrived(&mut chunk) {
                // Nothing more has arrived.
                None => break,
                // The end of the stream: the server closed the connection.
                Some(Ok(0)) => {
                    self.bad = true;
                    ok = false;
                    break;
                }
                Some(Ok(read)) => {
                    self.buffer.extend_from_slice(&chunk[..read]);
                    // libpq reads again only when the read filled its buffer.
                    if read < chunk.len() {
                        break;
                    }
                }
                Some(Err(e)) if e.kind() == io::ErrorKind::Interrupted => {}
                Some(Err(_)) => {
                    self.bad = true;
                    ok = false;
                    break;
                }
            }
        }
        if self.stream.set_polling(None).is_err() {
            self.bad = true;
            ok = false;
        }
        ok
    }

    /// One read of a stream in `set_polling()`: `None` when nothing has
    /// arrived.
    fn read_arrived(&mut self, chunk: &mut [u8]) -> Option<io::Result<usize>> {
        let mut read = ReadBuf::new(chunk);
        let outcome = Pin::new(&mut self.stream)
            .poll_read(&mut Context::from_waker(Waker::noop()), &mut read);
        match outcome {
            Poll::Ready(outcome) => Some(outcome.map(|()| read.filled().len())),
            Poll::Pending => None,
        }
    }

    /// `PQnotifies()`: the oldest notification not yet taken. While no
    /// query runs, the messages that have arrived are read first: a
    /// notification is kept, the other messages the server may send at
    /// any time (a notice, a parameter, the error before it closes the
    /// connection) are taken.
    pub fn notifies(&mut self) -> Option<Notify> {
        if !self.busy {
            loop {
                match Message::parse(&mut self.buffer) {
                    Ok(Some(Message::NotificationResponse(body))) => {
                        if self.keep_notify(&body).is_err() {
                            self.bad = true;
                            break;
                        }
                    }
                    Ok(Some(Message::ParameterStatus(body))) => {
                        if let (Ok(name), Ok(value)) = (body.name(), body.value()) {
                            self.set_parameter(name.to_owned(), value.to_owned());
                        }
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => break,
                    Err(_) => {
                        self.bad = true;
                        break;
                    }
                }
            }
        }
        self.notifies.pop_front()
    }

    /// Waits up to `timeout` for the server to send something, or to
    /// close the connection (`poll()` on `PQsocket()`): whether it did.
    /// What arrives is kept for the next read; the end of the stream is
    /// reported by it.
    pub fn wait_readable(&mut self, timeout: Duration) -> bool {
        if self.eof {
            return true;
        }
        if self.stream.set_polling(Some(timeout)).is_err() {
            self.eof = true;
            return true;
        }
        let mut chunk = [0; 8192];
        let ready = match self.read_arrived(&mut chunk) {
            None => false,
            Some(Ok(0)) => {
                self.eof = true;
                true
            }
            Some(Ok(read)) => {
                self.buffer.extend_from_slice(&chunk[..read]);
                true
            }
            // A signal ends the wait, as it ends `poll()`.
            Some(Err(e)) if e.kind() == io::ErrorKind::Interrupted => false,
            Some(Err(_)) => {
                self.eof = true;
                true
            }
        };
        if self.stream.set_polling(None).is_err() {
            self.eof = true;
        }
        ready
    }

    /// `PQclientEncoding()`.
    pub fn client_encoding(&self) -> &str {
        self.parameter_status("client_encoding").unwrap_or("UTF8")
    }

    /// `PQescapeStringConn()` inside single quotes ([`encoding::quote()`]).
    pub fn quote(&self, value: &[u8]) -> Option<Vec<u8>> {
        let conforming = self.parameter_status("standard_conforming_strings") != Some("off");
        encoding::quote(value, self.client_encoding(), conforming)
    }

    /// `PQescapeLiteral()` ([`encoding::escape_literal()`]).
    pub fn escape_literal(&self, value: &[u8]) -> Option<Vec<u8>> {
        encoding::escape_literal(value, self.client_encoding())
    }
}

/// `channel_binding`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChannelBindingMode {
    Disable,
    Prefer,
    Require,
}

impl ChannelBindingMode {
    fn parse(value: Option<&str>) -> Result<Self, PgError> {
        match value {
            Some("disable") => Ok(Self::Disable),
            None | Some("prefer") => Ok(Self::Prefer),
            Some("require") => Ok(Self::Require),
            Some(other) => Err(PgError::libpq(format!(
                "invalid channel_binding value: \"{other}\"\n"
            ))),
        }
    }
}

/// `connect_timeout`: `None` waits with no limit. The shortest limit is 2
/// seconds.
fn connect_timeout(value: &str) -> Result<Option<Duration>, PgError> {
    let seconds = environment::integer(value, "connect_timeout")?;
    Ok(u64::try_from(seconds)
        .ok()
        .filter(|&seconds| seconds > 0)
        .map(|seconds| Duration::from_secs(seconds.max(2))))
}

/// `build_startup_packet()`.
fn startup_parameters(
    info: &ConnInfo,
    user: String,
    dbname: String,
    variables: Variables<'_>,
) -> Vec<(&'static str, String)> {
    let set = |option: &Option<String>| option.clone().filter(|value| !value.is_empty());
    let mut parameters = vec![("user", user), ("database", dbname)];
    let optional = [
        ("options", set(&info.options)),
        (
            "application_name",
            // An empty name has no fallback.
            info.application_name
                .clone()
                .or_else(|| info.fallback_application_name.clone())
                .filter(|name| !name.is_empty()),
        ),
        ("client_encoding", set(&info.client_encoding)),
    ];
    parameters.extend(
        optional
            .into_iter()
            .filter_map(|(name, value)| Some((name, value?))),
    );
    parameters.extend(environment::session_parameters(variables));
    parameters
}

/// One of the servers of `host` and `port` (libpq's `pg_conn_host`).
struct Host {
    /// The parameter `host`, which the server's certificate must name.
    name: Option<String>,
    /// The host, address or socket directory to connect to.
    address: Option<String>,
    port: String,
    password: Option<String>,
    /// The file that the password comes from.
    password_file: Option<String>,
}

impl Host {
    /// The servers of the comma-separated lists `host`, `hostaddr` and
    /// `port`.
    fn list(info: &ConnInfo, dbname: &str, user: &str) -> Result<Vec<Self>, PgError> {
        let split = |list: &Option<String>| -> Vec<Option<String>> {
            list.iter()
                .filter(|list| !list.is_empty())
                .flat_map(|list| list.split(','))
                .map(|item| Some(item.to_owned()).filter(|item| !item.is_empty()))
                .collect()
        };
        let names = split(&info.host);
        let addresses = split(&info.hostaddr);
        let ports = split(&info.port);
        if !names.is_empty() && !addresses.is_empty() && names.len() != addresses.len() {
            return Err(PgError::libpq(format!(
                "could not match {} host names to {} hostaddr values\n",
                names.len(),
                addresses.len()
            )));
        }
        let count = names.len().max(addresses.len()).max(1);
        if ports.len() > 1 && ports.len() != count {
            return Err(PgError::libpq(format!(
                "could not match {} port numbers to {count} hosts\n",
                ports.len()
            )));
        }
        let hosts = (0..count).map(|i| {
            let item = |list: &[Option<String>]| list.get(i).cloned().flatten();
            let name = item(&names);
            let address = item(&addresses).or_else(|| name.clone());
            let port = if ports.len() == 1 {
                item(&ports[..1]).or_else(|| ports[0].clone())
            } else {
                item(&ports)
            };
            let mut host = Self {
                port: port.unwrap_or_else(|| "5432".to_owned()),
                password: info.password.clone().filter(|word| !word.is_empty()),
                password_file: None,
                name,
                address,
            };
            if host.password.is_none()
                && let Some(file) = &info.passfile
            {
                let name = host.name.as_ref().or(host.address.as_ref());
                let server = environment::Server {
                    host: name
                        .map(String::as_str)
                        .filter(|name| *name != default_socket_directory())
                        .unwrap_or("localhost"),
                    port: &host.port,
                    dbname,
                    user,
                };
                host.password = environment::password_from_file(file, &server)
                    .filter(|password| !password.is_empty());
                host.password_file = host.password.is_some().then(|| file.clone());
            }
            host
        });
        Ok(hosts.collect())
    }

    fn password(&self) -> Result<&str, PgError> {
        self.password
            .as_deref()
            .ok_or_else(|| PgError::libpq("fe_sendauth: no password supplied\n"))
    }

    /// `pgpassfileWarning()`: the message of an error, with the file that
    /// has a wrong password.
    fn message(&self, error: &PgError) -> String {
        let mut message = error.message.clone();
        if let Some(file) = &self.password_file
            && error.sql_state.as_deref() == Some("28P01")
        {
            let _ = writeln!(message, "password retrieved from file \"{file}\"");
        }
        message
    }
}

/// What every attempt to connect uses.
struct Login {
    /// The parameters of the startup message; the first is `user`.
    parameters: Vec<(&'static str, String)>,
    channel_binding: ChannelBindingMode,
    settings: Settings,
    /// `connect_timeout`, or the error in it, which libpq reports for the
    /// first address.
    timeout: Result<Option<Duration>, PgError>,
    mode: Mode,
}

impl Login {
    fn user(&self) -> &str {
        &self.parameters[0].1
    }

    /// Tries the addresses of a host. `None` when the next host is to be
    /// tried; `errors` then has the reasons.
    async fn connect_to(
        &self,
        host: &Host,
        errors: &mut String,
    ) -> Result<Option<PgConn>, PgError> {
        let port = environment::integer(&host.port, "port")?;
        let Some(port) = u16::try_from(port).ok().filter(|&port| port > 0) else {
            return Err(PgError::libpq(format!(
                "invalid port number: \"{}\"\n",
                host.port
            )));
        };
        let found = targets(host.address.as_deref(), &host.port, port, self.mode).await;
        let targets = match found {
            Ok(targets) => targets,
            Err(message) => {
                errors.push_str(&message);
                return Ok(None);
            }
        };
        for target in targets {
            let fatal = |errors: &str, message: &str| {
                PgError::libpq(format!("{errors}{} failed: {message}", target.name))
            };
            let timeout = match &self.timeout {
                Ok(timeout) => *timeout,
                Err(error) => return Err(fatal(errors, &error.message)),
            };
            // One limit for all that happens with an address.
            let deadline = timeout.map(|timeout| Instant::now() + timeout);
            // libpq uses no TLS on a Unix socket.
            let tcp = matches!(target.address, Address::Tcp(_));
            let mut encrypt = tcp && self.settings.mode.starts_encrypted();
            let mut retried = false;
            loop {
                match PgConn::attempt_in_time(&target, encrypt, host, deadline, self).await {
                    Ok(connection) => return Ok(Some(connection)),
                    Err(Failure::NextAddress(message)) => {
                        let _ = write!(errors, "{} failed: {message}", target.name);
                        break;
                    }
                    Err(Failure::NextHost(error)) => {
                        let _ = write!(errors, "{} failed: {}", target.name, error.message);
                        return Ok(None);
                    }
                    Err(Failure::Refused { error, encrypted }) => {
                        let message = host.message(&error);
                        if !tcp || retried || !self.settings.mode.retries(encrypted) {
                            return Err(fatal(errors, &message));
                        }
                        let _ = write!(errors, "{} failed: {message}", target.name);
                        retried = true;
                        encrypt = !encrypt;
                    }
                    Err(Failure::Fatal(error)) => {
                        return Err(fatal(errors, &host.message(&error)));
                    }
                }
            }
        }
        Ok(None)
    }
}

/// Why an attempt to connect failed.
enum Failure {
    /// The address does not answer: the next one is tried.
    NextAddress(String),
    /// The server takes no connections now: the next host is tried.
    NextHost(PgError),
    /// The TLS handshake failed, or the server refused the user, over an
    /// encrypted connection or not: `sslmode` may allow another attempt.
    Refused {
        error: PgError,
        encrypted: bool,
    },
    Fatal(PgError),
}

impl Failure {
    fn timeout() -> Self {
        Self::NextAddress("timeout expired\n".to_owned())
    }
}

/// libpq's `SSLRequest`: whether the server answers that it has TLS.
async fn server_agrees_to_tls(stream: &mut dyn Stream) -> Result<bool, Failure> {
    let failure = |e: &io::Error, receiving| {
        if timed_out(e) {
            Failure::timeout()
        } else {
            Failure::Fatal(io_error(e, receiving))
        }
    };
    let mut buffer = BytesMut::new();
    frontend::ssl_request(&mut buffer);
    stream
        .write_all(&buffer)
        .await
        .map_err(|e| failure(&e, false))?;
    stream.flush().await.map_err(|e| failure(&e, false))?;
    // One byte alone: what follows it belongs to the handshake.
    let mut answer = [0_u8; 1];
    stream
        .read_exact(&mut answer)
        .await
        .map_err(|e| failure(&e, true))?;
    match answer[0] {
        b'S' => Ok(true),
        b'N' => Ok(false),
        other => Err(Failure::Fatal(PgError::libpq(format!(
            "received invalid response to SSL negotiation: {}\n",
            char::from(other)
        )))),
    }
}

/// An address of the server.
enum Address {
    Tcp(std::net::SocketAddr),
    /// The path of a Unix socket.
    Socket(String),
}

/// An address `PQconnectdb()` tries, with the text that names it in its
/// messages (`connection to server at "host" (address), port N`).
struct Target {
    name: String,
    address: Address,
}

impl Target {
    /// A stream to the address, or the reason there is none.
    async fn open(&self, mode: Mode, deadline: Option<Instant>) -> Result<Box<dyn Stream>, String> {
        let address = match &self.address {
            Address::Tcp(address) => address,
            Address::Socket(path) => return connect_socket(path, mode).await,
        };
        let opened: io::Result<Box<dyn Stream>> = match mode {
            Mode::Async => tokio::net::TcpStream::connect(address).await.map(|stream| {
                let _ = stream.set_nodelay(true);
                Box::new(stream) as Box<dyn Stream>
            }),
            Mode::Blocking => deadline
                .map_or_else(
                    || std::net::TcpStream::connect(address),
                    |deadline| std::net::TcpStream::connect_timeout(address, remaining(deadline)?),
                )
                .map(|stream| {
                    let _ = stream.set_nodelay(true);
                    Box::new(Blocking::new(stream)) as Box<dyn Stream>
                }),
        };
        opened.map_err(|e| {
            if timed_out(&e) {
                return "timeout expired\n".to_owned();
            }
            format!(
                "{}\n\tIs the server running on that host and accepting TCP/IP connections?\n",
                strerror(&e)
            )
        })
    }
}

/// The addresses of a host, or the Unix socket in a directory. Without an
/// address, the message of libpq.
async fn targets(
    host: Option<&str>,
    port: &str,
    port_number: u16,
    mode: Mode,
) -> Result<Vec<Target>, String> {
    let host = match host {
        Some(host) => host.to_owned(),
        None => default_socket_directory(),
    };

    if host.starts_with('/') {
        let path = format!("{host}/.s.PGSQL.{port}");
        return Ok(vec![Target {
            name: format!("connection to server on socket \"{path}\""),
            address: Address::Socket(path),
        }]);
    }

    let is_address = host.parse::<std::net::IpAddr>().is_ok();
    let server = (host.as_str(), port_number);
    let addresses: io::Result<Vec<std::net::SocketAddr>> = match mode {
        Mode::Async => tokio::net::lookup_host(server).await.map(Iterator::collect),
        Mode::Blocking => std::net::ToSocketAddrs::to_socket_addrs(&server).map(Iterator::collect),
    };
    let addresses = addresses.map_err(|e| {
        format!(
            "could not translate host name \"{host}\" to address: {}\n",
            strerror(&e)
        )
    })?;
    Ok(addresses
        .into_iter()
        .map(|address| Target {
            name: if is_address {
                format!("connection to server at \"{host}\", port {port}")
            } else {
                format!(
                    "connection to server at \"{host}\" ({}), port {port}",
                    address.ip()
                )
            },
            address: Address::Tcp(address),
        })
        .collect())
}

/// libpq's default socket directory (Debian's, as in the PHP image).
fn default_socket_directory() -> String {
    if cfg!(unix) {
        "/var/run/postgresql".to_owned()
    } else {
        "localhost".to_owned()
    }
}

#[cfg(unix)]
async fn connect_socket(path: &str, mode: Mode) -> Result<Box<dyn Stream>, String> {
    // A local socket connects at once or fails: there is nothing to time.
    let opened: io::Result<Box<dyn Stream>> = match mode {
        Mode::Async => tokio::net::UnixStream::connect(path)
            .await
            .map(|stream| Box::new(stream) as Box<dyn Stream>),
        Mode::Blocking => std::os::unix::net::UnixStream::connect(path)
            .map(|stream| Box::new(Blocking::new(stream)) as Box<dyn Stream>),
    };
    opened.map_err(|e| {
        format!(
            "{}\n\tIs the server running locally and accepting connections on that socket?\n",
            strerror(&e)
        )
    })
}

#[cfg(not(unix))]
#[expect(clippy::unused_async, reason = "the function for Unix waits")]
async fn connect_socket(_path: &str, _mode: Mode) -> Result<Box<dyn Stream>, String> {
    Err("Unix-domain sockets are not supported on this platform\n".to_owned())
}

/// `PQunescapeBytea()`: the bytes of a `bytea` text, in the hex format
/// (`\x...`) or the escape format (`\\` and `\nnn` octal escapes).
pub(crate) fn unescape_bytea(text: &[u8]) -> Vec<u8> {
    if let Some(hex) = text.strip_prefix(b"\\x") {
        let digit = |b: u8| match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        };
        let mut bytes = Vec::with_capacity(hex.len() / 2);
        let mut high: Option<u8> = None;
        for &b in hex {
            // Bad characters are skipped, as libpq does.
            let Some(value) = digit(b) else { continue };
            match high.take() {
                Some(h) => bytes.push((h << 4) | value),
                None => high = Some(value),
            }
        }
        return bytes;
    }

    let mut bytes = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text[i] == b'\\' {
            if text.get(i + 1) == Some(&b'\\') {
                bytes.push(b'\\');
                i += 2;
                continue;
            }
            let octal = text.get(i + 1..i + 4).filter(|digits| {
                digits[0] >= b'0'
                    && digits[0] <= b'3'
                    && (b'0'..=b'7').contains(&digits[1])
                    && (b'0'..=b'7').contains(&digits[2])
            });
            if let Some(digits) = octal {
                bytes.push(
                    ((digits[0] - b'0') << 6) | ((digits[1] - b'0') << 3) | (digits[2] - b'0'),
                );
                i += 4;
                continue;
            }
        }
        bytes.push(text[i]);
        i += 1;
    }
    bytes
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};

    use super::*;
    use crate::driver::mode::complete;

    #[test]
    fn error_position_is_shown_under_the_line() {
        let fields = vec![
            (b'S', "ERROR".to_owned()),
            (b'C', "42601".to_owned()),
            (b'M', "syntax error at or near \"SELEC\"".to_owned()),
            (b'P', "1".to_owned()),
        ];
        assert_eq!(
            build_error_message(&fields, Some("SELEC 1")),
            "ERROR:  syntax error at or near \"SELEC\"\nLINE 1: SELEC 1\n        ^\n"
        );
    }

    #[test]
    fn error_position_on_a_later_line() {
        let mut message = String::new();
        report_error_position(&mut message, "SELECT 1,\n  FROM t", 13);
        assert_eq!(message, "LINE 2:   FROM t\n          ^\n");
    }

    #[test]
    fn detail_and_hint_follow() {
        let fields = vec![
            (b'S', "ERROR".to_owned()),
            (
                b'M',
                "duplicate key value violates unique constraint \"t_pkey\"".to_owned(),
            ),
            (b'D', "Key (id)=(1) already exists.".to_owned()),
        ];
        assert_eq!(
            build_error_message(&fields, Some("INSERT INTO t VALUES (1)")),
            "ERROR:  duplicate key value violates unique constraint \"t_pkey\"\nDETAIL:  Key (id)=(1) already exists.\n"
        );
    }

    #[test]
    fn command_tuples() {
        let result = |tag: &str| PgResult {
            command_tag: tag.to_owned(),
            ..PgResult::default()
        };
        assert_eq!(result("INSERT 0 3").cmd_tuples(), "3");
        assert_eq!(result("UPDATE 2").cmd_tuples(), "2");
        assert_eq!(result("CREATE TABLE").cmd_tuples(), "");
    }

    #[test]
    fn bytea_formats() {
        assert_eq!(unescape_bytea(b"\\x00ff41"), vec![0, 255, b'A']);
        assert_eq!(unescape_bytea(b"a\\\\b\\001"), b"a\\b\x01".to_vec());
    }

    /// A backend message: its tag and body.
    fn backend(tag: u8, body: &[u8]) -> Vec<u8> {
        let mut message = vec![tag];
        let length = u32::try_from(body.len() + 4).unwrap();
        message.extend_from_slice(&length.to_be_bytes());
        message.extend_from_slice(body);
        message
    }

    fn cstr(s: &str) -> Vec<u8> {
        let mut bytes = s.as_bytes().to_vec();
        bytes.push(0);
        bytes
    }

    /// Reads one frontend message (tag and body) from the mock's socket.
    fn read_u32(socket: &mut std::net::TcpStream) -> u32 {
        let mut bytes = [0; 4];
        socket.read_exact(&mut bytes).unwrap();
        u32::from_be_bytes(bytes)
    }

    fn frontend_message(socket: &mut std::net::TcpStream) -> (u8, Vec<u8>) {
        let mut tag = [0; 1];
        socket.read_exact(&mut tag).unwrap();
        let tag = tag[0];
        let length = read_u32(socket);
        let mut body = vec![0; usize::try_from(length - 4).unwrap()];
        socket.read_exact(&mut body).unwrap();
        (tag, body)
    }

    /// What runs the calls of a test on a connection in one mode.
    struct Driven {
        mode: Mode,
        runtime: tokio::runtime::Runtime,
    }

    impl Driven {
        fn both() -> [Self; 2] {
            [Mode::Blocking, Mode::Async].map(|mode| Self {
                mode,
                runtime: tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap(),
            })
        }

        fn run<T>(&self, call: impl Future<Output = T>) -> T {
            match self.mode {
                // A blocking connection needs no runtime.
                Mode::Blocking => complete(call),
                Mode::Async => self.runtime.block_on(call),
            }
        }
    }

    /// A mock backend: MD5 authentication, then one extended-protocol
    /// query answered with a row, then a simple query answered with an
    /// error.
    #[test]
    fn speaks_the_protocol_with_a_mock_backend() {
        for driven in Driven::both() {
            speaks_the_protocol(&driven);
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the mock's script and the client's calls"
    )]
    fn speaks_the_protocol(driven: &Driven) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let backend = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            // The startup message has no tag.
            let length = read_u32(&mut socket);
            let mut startup = vec![0; usize::try_from(length - 4).unwrap()];
            socket.read_exact(&mut startup).unwrap();
            assert!(startup.windows(4).any(|w| w == b"user"));

            let mut md5 = 5u32.to_be_bytes().to_vec();
            md5.extend_from_slice(&[1, 2, 3, 4]);
            socket.write_all(&backend(b'R', &md5)).unwrap();
            let (tag, body) = frontend_message(&mut socket);
            assert_eq!(tag, b'p');
            assert_eq!(body, cstr(&md5_hash(b"u", b"secret", [1, 2, 3, 4])));

            let mut reply = backend(b'R', &0u32.to_be_bytes());
            let mut status = cstr("server_version");
            status.extend(cstr("17.2 (Debian 17.2-1.pgdg120+1)"));
            reply.extend(backend(b'S', &status));
            reply.extend(backend(b'Z', b"I"));
            socket.write_all(&reply).unwrap();

            // Parse, Bind, Describe, Execute, Sync.
            let mut tags = Vec::new();
            loop {
                let (tag, _) = frontend_message(&mut socket);
                tags.push(tag);
                if tag == b'S' {
                    break;
                }
            }
            assert_eq!(tags, b"PBDES");
            let mut reply = backend(b'1', b"");
            reply.extend(backend(b'2', b""));
            let mut description = 2u16.to_be_bytes().to_vec();
            for (name, oid) in [("id", 23u32), ("name", 25u32)] {
                description.extend(cstr(name));
                description.extend_from_slice(&0u32.to_be_bytes());
                description.extend_from_slice(&0u16.to_be_bytes());
                description.extend_from_slice(&oid.to_be_bytes());
                description.extend_from_slice(&4i16.to_be_bytes());
                description.extend_from_slice(&(-1i32).to_be_bytes());
                description.extend_from_slice(&0i16.to_be_bytes());
            }
            reply.extend(backend(b'T', &description));
            let mut row = 2u16.to_be_bytes().to_vec();
            row.extend_from_slice(&1i32.to_be_bytes());
            row.extend_from_slice(b"7");
            row.extend_from_slice(&(-1i32).to_be_bytes());
            reply.extend(backend(b'D', &row));
            reply.extend(backend(b'C', &cstr("SELECT 1")));
            reply.extend(backend(b'Z', b"T"));
            socket.write_all(&reply).unwrap();

            let (tag, body) = frontend_message(&mut socket);
            assert_eq!(tag, b'Q');
            assert_eq!(body, cstr("SELEC 1"));
            let mut error = Vec::new();
            for (code, value) in [
                (b'S', "ERROR"),
                (b'V', "ERROR"),
                (b'C', "42601"),
                (b'M', "syntax error at or near \"SELEC\""),
                (b'P', "1"),
            ] {
                error.push(code);
                error.extend(cstr(value));
            }
            error.push(0);
            let mut reply = backend(b'E', &error);
            reply.extend(backend(b'Z', b"E"));
            socket.write_all(&reply).unwrap();
        });

        let info = ConnInfo {
            host: Some("127.0.0.1".to_owned()),
            port: Some(port.to_string()),
            dbname: Some("db".to_owned()),
            user: Some("u".to_owned()),
            password: Some("secret".to_owned()),
            sslmode: Some("disable".to_owned()),
            connect_timeout: Some("5".to_owned()),
            ..ConnInfo::default()
        };
        let mut connection = driven.run(PgConn::connect(&info, driven.mode)).unwrap();
        assert_eq!(
            connection.parameter_status("server_version"),
            Some("17.2 (Debian 17.2-1.pgdg120+1)")
        );
        assert!(!connection.in_transaction());

        let result = driven
            .run(connection.exec_params(
                "SELECT $1",
                &[Param {
                    value: Some(b"7".to_vec()),
                    binary: false,
                }],
            ))
            .unwrap();
        assert!(result.tuples);
        assert_eq!(result.fields.len(), 2);
        assert_eq!(result.fields[1].type_oid, 25);
        assert_eq!(result.rows, vec![vec![Some(b"7".to_vec()), None]]);
        assert_eq!(result.cmd_tuples(), "1");
        assert!(connection.in_transaction());

        let error = driven.run(connection.exec("SELEC 1")).unwrap_err();
        assert_eq!(error.sql_state.as_deref(), Some("42601"));
        assert_eq!(
            error.message,
            "ERROR:  syntax error at or near \"SELEC\"\nLINE 1: SELEC 1\n        ^\n"
        );
        backend.join().unwrap();
    }

    /// A caller that stops to wait for a query leaves its answer on the
    /// connection: the next query does not take it for its own.
    #[test]
    fn the_answer_of_a_dropped_query_is_not_the_next_ones() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let backend = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let length = read_u32(&mut socket);
            let mut startup = vec![0; usize::try_from(length - 4).unwrap()];
            socket.read_exact(&mut startup).unwrap();
            let mut reply = backend(b'R', &0u32.to_be_bytes());
            reply.extend(backend(b'Z', b"I"));
            socket.write_all(&reply).unwrap();

            assert_eq!(frontend_message(&mut socket).1, cstr("FIRST"));
            // Half of the answer, before the caller goes.
            socket.write_all(&backend(b'C', &cstr("FIRST"))).unwrap();
            std::thread::sleep(Duration::from_millis(100));
            socket.write_all(&backend(b'Z', b"T")).unwrap();

            assert_eq!(frontend_message(&mut socket).1, cstr("SECOND"));
            let mut reply = backend(b'C', &cstr("SECOND"));
            reply.extend(backend(b'Z', b"I"));
            socket.write_all(&reply).unwrap();
        });

        let [_, driven] = Driven::both();
        let info = ConnInfo {
            host: Some("127.0.0.1".to_owned()),
            port: Some(port.to_string()),
            user: Some("u".to_owned()),
            sslmode: Some("disable".to_owned()),
            connect_timeout: Some("5".to_owned()),
            ..ConnInfo::default()
        };
        driven.run(async {
            let mut connection = PgConn::connect(&info, Mode::Async).await.unwrap();
            let dropped =
                tokio::time::timeout(Duration::from_millis(20), connection.exec("FIRST")).await;
            assert!(dropped.is_err());
            let second = connection.exec("SECOND").await.unwrap();
            assert_eq!(second.command_tag, "SECOND");
        });
        backend.join().unwrap();
    }

    /// A `NotificationResponse` message.
    fn notification(pid: i32, channel: &str, payload: &str) -> Vec<u8> {
        let mut body = pid.to_be_bytes().to_vec();
        body.extend(cstr(channel));
        body.extend(cstr(payload));
        backend(b'A', &body)
    }

    /// A mock backend that trusts the client, then sends notifications:
    /// while the client waits, in the middle of the results of a query
    /// of `send_query()`, and before it closes the connection.
    #[test]
    fn keeps_notifications_and_takes_results_one_at_a_time() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let backend = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let length = read_u32(&mut socket);
            let mut startup = vec![0; usize::try_from(length - 4).unwrap()];
            socket.read_exact(&mut startup).unwrap();
            let mut reply = backend(b'R', &0u32.to_be_bytes());
            let mut key = 4242i32.to_be_bytes().to_vec();
            key.extend_from_slice(&7i32.to_be_bytes());
            reply.extend(backend(b'K', &key));
            reply.extend(backend(b'Z', b"I"));
            socket.write_all(&reply).unwrap();

            // While the client waits.
            wait.recv().unwrap();
            socket
                .write_all(&notification(99, "queue_table", "default"))
                .unwrap();

            // Two statements, a notification between their results.
            let (tag, body) = frontend_message(&mut socket);
            assert_eq!(tag, b'Q');
            assert_eq!(body, cstr("SELECT 1; SELECT 2"));
            let mut reply = backend(b'C', &cstr("SELECT 0"));
            reply.extend(notification(98, "other", ""));
            reply.extend(backend(b'C', &cstr("SELECT 0")));
            reply.extend(backend(b'Z', b"I"));
            socket.write_all(&reply).unwrap();

            // The error of a terminated backend, then the end.
            wait.recv().unwrap();
            let mut error = Vec::new();
            for (code, value) in [
                (b'S', "FATAL"),
                (b'V', "FATAL"),
                (b'C', "57P01"),
                (b'M', "terminating connection due to administrator command"),
            ] {
                error.push(code);
                error.extend(cstr(value));
            }
            error.push(0);
            socket.write_all(&backend(b'E', &error)).unwrap();
        });

        let info = ConnInfo {
            host: Some("127.0.0.1".to_owned()),
            port: Some(port.to_string()),
            user: Some("u".to_owned()),
            sslmode: Some("disable".to_owned()),
            connect_timeout: Some("5".to_owned()),
            ..ConnInfo::default()
        };
        let mut connection = complete(PgConn::connect(&info, Mode::Blocking)).unwrap();
        assert_eq!(connection.backend_pid(), 4242);
        assert!(connection.status_ok());

        assert!(connection.consume_input());
        assert_eq!(connection.notifies(), None);
        assert!(!connection.wait_readable(Duration::ZERO));
        assert!(!connection.wait_readable(Duration::from_millis(50)));

        go.send(()).unwrap();
        assert!(connection.wait_readable(Duration::from_secs(10)));
        assert!(connection.consume_input());
        let first = Notify {
            relname: "queue_table".to_owned(),
            be_pid: 99,
            extra: "default".to_owned(),
        };
        assert_eq!(connection.notifies(), Some(first));
        assert_eq!(connection.notifies(), None);

        complete(connection.send_query("SELECT 1; SELECT 2")).unwrap();
        let busy = complete(connection.exec("SELECT 3")).unwrap_err();
        assert_eq!(busy.message, "another command is already in progress\n");
        let result = complete(connection.get_result()).unwrap().unwrap().unwrap();
        assert_eq!(result.command_tag, "SELECT 0");
        assert!(complete(connection.get_result()).unwrap().unwrap().is_ok());
        assert!(complete(connection.get_result()).unwrap().is_none());
        assert!(complete(connection.get_result()).unwrap().is_none());
        let second = Notify {
            relname: "other".to_owned(),
            be_pid: 98,
            extra: String::new(),
        };
        assert_eq!(connection.notifies(), Some(second));

        go.send(()).unwrap();
        backend.join().unwrap();
        // The error and the end of the stream: the error is taken, the
        // connection is lost.
        while connection.consume_input() {
            assert_eq!(connection.notifies(), None);
        }
        assert!(!connection.status_ok());
        // The end of the stream can be read.
        assert!(connection.wait_readable(Duration::from_secs(10)));
        assert_eq!(connection.notifies(), None);
        let lost = complete(connection.exec("SELECT 1")).unwrap_err();
        assert_eq!(lost.message, "no connection to the server\n");
    }

    #[test]
    fn a_refused_connection_names_the_server() {
        // A port nothing listens on: bind one and drop it.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let info = ConnInfo {
            host: Some("127.0.0.1".to_owned()),
            port: Some(port.to_string()),
            user: Some("u".to_owned()),
            sslmode: Some("disable".to_owned()),
            connect_timeout: Some("5".to_owned()),
            ..ConnInfo::default()
        };
        for driven in Driven::both() {
            let error = driven.run(PgConn::connect(&info, driven.mode)).unwrap_err();
            assert_eq!(
                error.message,
                format!(
                    "connection to server at \"127.0.0.1\", port {port} failed: Connection refused\n\tIs the server running on that host and accepting TCP/IP connections?\n"
                )
            );
        }
    }

    /// `connect_timeout` limits the whole startup, not each message of it.
    #[test]
    fn a_slow_startup_ends_at_the_time_limit() {
        for driven in Driven::both() {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let backend = std::thread::spawn(move || {
                let (mut socket, _) = listener.accept().unwrap();
                let notice = backend(b'N', b"SNOTICE\0Mwait\0\0");
                while socket.write_all(&notice).is_ok() {
                    std::thread::sleep(Duration::from_millis(100));
                }
            });
            let info = ConnInfo {
                host: Some("127.0.0.1".to_owned()),
                port: Some(port.to_string()),
                user: Some("u".to_owned()),
                sslmode: Some("disable".to_owned()),
                // libpq makes it 2.
                connect_timeout: Some("1".to_owned()),
                ..ConnInfo::default()
            };
            let start = Instant::now();
            let error = driven.run(PgConn::connect(&info, driven.mode)).unwrap_err();
            assert!((2..5).contains(&start.elapsed().as_secs()));
            assert!(error.message.ends_with("failed: timeout expired\n"));
            backend.join().unwrap();
        }
    }

    /// The certificate of the mock server, for `names`, signed by a new
    /// authority: the authority in PEM, and the configuration of rustls.
    fn mock_tls(names: &[&str]) -> (String, std::sync::Arc<rustls::ServerConfig>) {
        let authority_key = rcgen::KeyPair::generate().unwrap();
        let mut authority = rcgen::CertificateParams::default();
        authority.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let pem = authority.self_signed(&authority_key).unwrap().pem();
        let issuer = rcgen::Issuer::new(authority, authority_key);
        let key = rcgen::KeyPair::generate().unwrap();
        let names: Vec<String> = names.iter().map(|&name| name.to_owned()).collect();
        let mut certificate = rcgen::CertificateParams::new(names).unwrap();
        // No common name, which libpq would count as one more name.
        certificate.distinguished_name = rcgen::DistinguishedName::new();
        let certificate = certificate.signed_by(&key, &issuer).unwrap();
        let provider = std::sync::Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![certificate.der().clone()],
                rustls::pki_types::PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
            )
            .unwrap();
        (pem, std::sync::Arc::new(config))
    }

    /// A server that trusts every client: over TLS, and for a client that
    /// comes back without it, in plain text. It ends after `connections`.
    fn tls_backend(
        config: std::sync::Arc<rustls::ServerConfig>,
        connections: usize,
    ) -> (u16, std::thread::JoinHandle<()>) {
        fn log_in(socket: &mut (impl io::Read + io::Write)) -> io::Result<()> {
            let mut length = [0; 4];
            socket.read_exact(&mut length)?;
            let length = usize::try_from(u32::from_be_bytes(length)).unwrap();
            socket.read_exact(&mut vec![0; length - 4])?;
            let mut reply = backend(b'R', &0u32.to_be_bytes());
            reply.extend(backend(b'Z', b"I"));
            socket.write_all(&reply)?;
            socket.flush()?;
            // Until the client leaves.
            let _ = socket.read(&mut [0; 1]);
            Ok(())
        }

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for _ in 0..connections {
                let (mut socket, _) = listener.accept().unwrap();
                let mut start = [0; 8];
                socket.peek(&mut start).unwrap();
                // `SSLRequest`: its length and its code.
                if start == [0, 0, 0, 8, 4, 210, 22, 47] {
                    socket.read_exact(&mut start).unwrap();
                    socket.write_all(b"S").unwrap();
                    let tls = rustls::ServerConnection::new(config.clone()).unwrap();
                    // The client may refuse the certificate.
                    let _ = log_in(&mut rustls::StreamOwned::new(tls, socket));
                } else {
                    log_in(&mut socket).unwrap();
                }
            }
        });
        (port, server)
    }

    #[test]
    fn checks_the_certificate_of_a_mock_backend() {
        for driven in Driven::both() {
            checks_the_certificate(&driven);
        }
    }

    fn checks_the_certificate(driven: &Driven) {
        let refused = "SSL error: certificate verify failed\n";
        let other_host =
            "server certificate for \"db.example\" does not match host name \"127.0.0.1\"\n";
        for (sslmode, name, trusted, connections, expected) in [
            ("verify-full", "127.0.0.1", true, 1, Ok(true)),
            ("verify-full", "db.example", true, 1, Err(other_host)),
            ("verify-ca", "db.example", true, 1, Ok(true)),
            ("verify-ca", "127.0.0.1", false, 1, Err(refused)),
            ("require", "127.0.0.1", false, 1, Err(refused)),
            // Again, without TLS.
            ("prefer", "127.0.0.1", false, 2, Ok(false)),
            ("prefer", "db.example", true, 1, Ok(true)),
            ("disable", "127.0.0.1", true, 1, Ok(false)),
        ] {
            let (authority, config) = mock_tls(&[name]);
            let authority = if trusted {
                authority
            } else {
                mock_tls(&[name]).0
            };
            let mut file = tempfile::NamedTempFile::new().unwrap();
            file.write_all(authority.as_bytes()).unwrap();
            let (port, server) = tls_backend(config, connections);
            let info = ConnInfo {
                host: Some("127.0.0.1".to_owned()),
                port: Some(port.to_string()),
                user: Some("u".to_owned()),
                sslmode: Some(sslmode.to_owned()),
                sslrootcert: Some(file.path().to_str().unwrap().to_owned()),
                // Not those of the user who runs the tests.
                sslcert: Some("missing.crt".to_owned()),
                sslcrl: Some("missing.crl".to_owned()),
                connect_timeout: Some("5".to_owned()),
                ..ConnInfo::default()
            };
            let connection = driven.run(PgConn::connect(&info, driven.mode));
            // An ECDSA certificate with SHA-256 gives data for the channel
            // binding: the mark of a connection with TLS.
            let actual = connection
                .map(|connection| connection.channel_binding.is_some())
                .map_err(|error| error.message);
            let expected = expected.map_err(|message| {
                format!("connection to server at \"127.0.0.1\", port {port} failed: {message}")
            });
            assert_eq!(actual, expected, "{sslmode} {name} {trusted}");
            server.join().unwrap();
        }
    }
}
