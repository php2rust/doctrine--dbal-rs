//! What the Oracle Call Interface (Instant Client 23) gives PHP's `oci8`
//! and `pdo_oci` extensions, over Oracle's pure-Rust thin client
//! (`oracledb`).
//!
//! Both extensions define each column as text (`SQLT_CHR`), so OCI
//! converts a value to text on the client with the session's NLS
//! settings. This layer does the same: it reads `NLS_DATE_FORMAT`,
//! `NLS_TIMESTAMP_FORMAT`, `NLS_TIMESTAMP_TZ_FORMAT` and
//! `NLS_NUMERIC_CHARACTERS` from `nls_session_parameters` when it
//! connects and after each `ALTER SESSION`, and formats `NUMBER` as its
//! exact decimal (`.5`, `-.25`, all the digits of `1e100`),
//! `BINARY_FLOAT` and `BINARY_DOUBLE` as `1.5E+000` (9 and 17 significant
//! digits; `Inf`, `Nan`; `0` below `NUMBER`'s range), dates and
//! timestamps by the format models and intervals as `+01 02:03:04.500000`
//! and `+01-02`. An error message is the server's, with the `Help:` line
//! the client adds (`Help: https://docs.oracle.com/error-help/db/ora-00942/`)
//! for an error that is not an application's (`ORA-20000` to
//! `ORA-20999`).
//!
//! The connection always speaks UTF-8 (the thin client's only character
//! set): `charset` `AL32UTF8`, what upstream's CI and the oracle use.
//!
//! Upstream: none

use std::fmt::Write as _;
use std::net::ToSocketAddrs;

use oracledb::{
    Connection, Metadata, OracleIntervalDS, OracleIntervalYM, OracleNumber, OracleTimestamp, Row,
    Statement, ToDbValue,
};

/// An OCI error: `oci_error()`'s `code` and `message`, and the OCI call
/// that failed (`pdo_oci` names it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OciError {
    pub(crate) code: i64,
    pub(crate) message: String,
    pub(crate) call: OciCall,
}

/// The OCI call an error came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OciCall {
    /// `OCISessionBegin`, `OCIServerAttach`: connecting.
    Connect,
    /// `OCIStmtPrepare`.
    Prepare,
    /// `OCIBindByName`.
    Bind,
    /// `OCIStmtExecute`.
    Execute,
    /// `OCIStmtFetch`.
    Fetch,
    /// `OCITransCommit`.
    Commit,
    /// `OCITransRollback`.
    Rollback,
}

impl OciError {
    /// An error with the client's `Help:` line.
    pub(crate) fn ora(code: i64, message: &str, call: OciCall) -> Self {
        let mut message = message.to_owned();
        if !(20_000..=20_999).contains(&code) {
            let _ = write!(
                message,
                "\nHelp: https://docs.oracle.com/error-help/db/ora-{code:05}/"
            );
        }
        Self {
            code,
            message,
            call,
        }
    }

    fn from_client(error: &oracledb::Error, call: OciCall) -> Self {
        match error.kind() {
            oracledb::ErrorKind::DbError(db) => {
                let code = i64::try_from(db.code()).unwrap_or(i64::MAX);
                Self::ora(code, db.message(), call)
            }
            // The Instant Client of PHP reports a service or SID the
            // listener does not know as an unreachable host, as it reports
            // a closed port.
            _ if call == OciCall::Connect => {
                Self::ora(12_543, "ORA-12543: TNS:destination host unreachable", call)
            }
            _ => Self::ora(
                3_113,
                &format!("ORA-03113: end-of-file on communication channel ({error})"),
                call,
            ),
        }
    }
}

/// The error of a connect string whose host has no address: the Instant
/// Client names the host of an Easy Connect string only.
fn unknown_host(connect_string: &str) -> Option<OciError> {
    let upper = connect_string.to_ascii_uppercase();
    let descriptor = upper.trim_start().starts_with('(');
    let host = if descriptor {
        let start = upper.find("(HOST=")? + "(HOST=".len();
        connect_string[start..].split(')').next()?
    } else {
        let address = connect_string
            .split_once("//")
            .map_or(connect_string, |(_, address)| address);
        address.split([':', '/', '?']).next()?
    };
    if host.is_empty() || (host, 0).to_socket_addrs().is_ok() {
        return None;
    }
    Some(if descriptor {
        OciError::ora(
            12_545,
            "ORA-12545: Connect failed because target host or object does not exist",
            OciCall::Connect,
        )
    } else {
        OciError::ora(
            12_262,
            &format!(
                "ORA-12262: Cannot connect to database. Could not resolve hostname {host} in \
                 Easy Connect connection string {connect_string}"
            ),
            OciCall::Connect,
        )
    })
}

/// `oci_error()` of the client.
pub(crate) type OciResult<T> = Result<T, OciError>;

/// The session's NLS settings that text conversion follows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Nls {
    pub(crate) date_format: String,
    pub(crate) timestamp_format: String,
    pub(crate) timestamp_tz_format: String,
    pub(crate) decimal: char,
}

impl Default for Nls {
    /// The settings of an `AMERICAN_AMERICA` session.
    fn default() -> Self {
        Self {
            date_format: "DD-MON-RR".to_owned(),
            timestamp_format: "DD-MON-RR HH.MI.SSXFF AM".to_owned(),
            timestamp_tz_format: "DD-MON-RR HH.MI.SSXFF AM TZR".to_owned(),
            decimal: '.',
        }
    }
}

/// A bound value: OCI's `SQLT_CHR` (text), `SQLT_BIN` (`RAW`),
/// `SQLT_BOL` (sent as `1` or `0`), a temporary `BLOB` or an empty `BLOB`
/// locator (`pdo_oci`'s `PDO::PARAM_LOB`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Bind {
    Null,
    Text(Vec<u8>),
    Raw(Vec<u8>),
    Bool(bool),
    Blob(Vec<u8>),
    EmptyLob,
}

impl Bind {
    fn is_lob(&self) -> bool {
        matches!(self, Self::Blob(_) | Self::EmptyLob)
    }

    /// How a select-list variable bound with this value is described.
    fn described(&self) -> Described {
        match self {
            Self::Raw(_) => Described::Raw,
            Self::Blob(_) | Self::EmptyLob => Described::Lob,
            _ => Described::Text,
        }
    }
}

/// How OCI described a select-list bind variable (`SELECT :param1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Described {
    Text,
    Raw,
    Lob,
}

/// The characters of the text a select-list bind variable is described
/// as: a `RAW` bound to it shows the hex digits of its first 16 bytes.
const DESCRIBED_TEXT_SIZE: usize = 32;

/// A prepared statement: its bind variables, upper case, and whether it
/// is a query (`OCI_STMT_SELECT`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Prepared {
    pub(crate) names: Vec<String>,
    pub(crate) is_query: bool,
}

/// A fetched column.
#[derive(Debug, Clone)]
pub(crate) struct Column {
    /// The name as the server describes it (`oci_field_name()`).
    pub(crate) name: String,
}

/// A fetched value, converted as OCI's text define converts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Cell {
    Null,
    /// Text: characters, or a number, date or interval as text.
    Text(Vec<u8>),
    /// The bytes of a `RAW`.
    Raw(Vec<u8>),
    /// The contents of a `CLOB`, `NCLOB` or `BLOB`.
    Lob(Vec<u8>),
}

/// The rows OCI fetches in one round trip (`oci8.default_prefetch`,
/// `pdo_oci`'s `PDO::ATTR_PREFETCH`): the execution reads the first ones,
/// the rest come as they are fetched.
const PREFETCH: u32 = 100;

/// What an execution gives.
#[derive(Debug, Default)]
pub(crate) struct Executed {
    /// The columns of a query (none for another statement).
    pub(crate) columns: Vec<Column>,
    /// The rows read so far.
    rows: Vec<Vec<Cell>>,
    /// The rows of a query still to read from the server.
    pending: Option<Pending>,
    pub(crate) is_query: bool,
    /// The rows a statement changed (`oci_num_rows()` after execute).
    pub(crate) rows_affected: u64,
}

/// A query's cursor with rows still to fetch.
struct Pending {
    cursor: oracledb::Cursor,
    reader: Reader,
    /// The select-list variables, as `OciConnection::cells` takes them.
    variables: Vec<Option<(Bind, Described)>>,
}

impl std::fmt::Debug for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pending").finish_non_exhaustive()
    }
}

impl Pending {
    /// The next row from the server, `None` at the end.
    fn next(&mut self) -> OciResult<Option<Vec<Cell>>> {
        let Some(row) = self.cursor.next() else {
            return Ok(None);
        };
        let mut row = row.map_err(|e| OciError::from_client(&e, OciCall::Fetch))?;
        let variables: Vec<Option<(&Bind, Described)>> = self
            .variables
            .iter()
            .map(|variable| {
                variable
                    .as_ref()
                    .map(|(bind, described)| (bind, *described))
            })
            .collect();
        self.reader.cells(&mut row, &variables).map(Some)
    }
}

impl Pending {
    /// Reads the rows of the first round trip into the execution, and
    /// leaves itself there when there may be more.
    fn first_round_trip(mut self, executed: &mut Executed) -> OciResult<()> {
        while executed.rows.len() < PREFETCH as usize {
            match self.next()? {
                Some(row) => executed.rows.push(row),
                None => return Ok(()),
            }
        }
        executed.pending = Some(self);
        Ok(())
    }
}

impl Executed {
    /// The row at the index (from 0), fetched from the server when it is not
    /// read yet; `None` past the last. An error ends the rows.
    pub(crate) fn row(&mut self, index: usize) -> OciResult<Option<&[Cell]>> {
        while self.rows.len() <= index {
            let Some(pending) = &mut self.pending else {
                break;
            };
            match pending.next() {
                Ok(Some(row)) => self.rows.push(row),
                Ok(None) => self.pending = None,
                Err(e) => {
                    self.pending = None;
                    return Err(e);
                }
            }
        }
        Ok(self.rows.get(index).map(Vec::as_slice))
    }
}

/// An OCI connection.
pub(crate) struct OciConnection {
    connection: Connection,
    nls: Nls,
    /// The client speaks `US7ASCII` (no `charset`): a byte or a character
    /// outside ASCII is `?`.
    ascii: bool,
    /// OCI's statement cache, as far as it shows: by statement, the bind
    /// variables in its select list as the execution that cached it
    /// described them. Oldest first.
    described: Vec<(String, Vec<(String, Described)>)>,
}

/// The statements OCI's cache keeps (`oci8.statement_cache_size`).
const STATEMENT_CACHE_SIZE: usize = 20;

impl std::fmt::Debug for OciConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OciConnection")
            .field("nls", &self.nls)
            .finish_non_exhaustive()
    }
}

/// The parameters of `oci_connect()`.
#[derive(Debug, Clone, Default)]
pub(crate) struct ConnectOptions {
    pub(crate) user: String,
    pub(crate) password: String,
    /// The connection string (an Easy Connect string, a connect
    /// descriptor or a TNS alias).
    pub(crate) connect_string: String,
    /// The client character set (`charset`); none is `US7ASCII`, the
    /// client's default without `NLS_LANG`. Any other is spoken as UTF-8.
    pub(crate) charset: String,
}

impl OciConnection {
    /// `oci_connect()`.
    pub(crate) fn connect(options: &ConnectOptions) -> OciResult<Self> {
        let config = oracledb::Config::default()
            .set_credentials(&options.user, &options.password)
            .set_connect_string(&options.connect_string)
            .map_err(|e| OciError::from_client(&e, OciCall::Connect))?;
        let connection = oracledb::connect(config).map_err(|e| {
            unknown_host(&options.connect_string)
                .unwrap_or_else(|| OciError::from_client(&e, OciCall::Connect))
        })?;
        let mut connection = Self {
            connection,
            nls: Nls::default(),
            ascii: options.charset.is_empty(),
            described: Vec::new(),
        };
        connection.load_nls()?;
        Ok(connection)
    }

    fn load_nls(&mut self) -> OciResult<()> {
        let error = |e: oracledb::Error| OciError::from_client(&e, OciCall::Execute);
        let rows = self
            .connection
            .query(
                "SELECT parameter, value FROM nls_session_parameters WHERE parameter IN \
                 ('NLS_DATE_FORMAT', 'NLS_TIMESTAMP_FORMAT', 'NLS_TIMESTAMP_TZ_FORMAT', \
                 'NLS_NUMERIC_CHARACTERS')",
                &[],
            )
            .map_err(error)?;
        for row in rows {
            let row = row.map_err(error)?;
            let parameter: String = row.get(0).map_err(error)?;
            let value: Option<String> = row.get(1).map_err(error)?;
            let value = value.unwrap_or_default();
            match parameter.as_str() {
                "NLS_DATE_FORMAT" => self.nls.date_format = value,
                "NLS_TIMESTAMP_FORMAT" => self.nls.timestamp_format = value,
                "NLS_TIMESTAMP_TZ_FORMAT" => self.nls.timestamp_tz_format = value,
                "NLS_NUMERIC_CHARACTERS" => {
                    self.nls.decimal = value.chars().next().unwrap_or('.');
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// `oci_server_version()`'s release: `23.26.4.0.0`.
    pub(crate) fn server_version(&self) -> OciResult<String> {
        let version = self
            .connection
            .version()
            .map_err(|e| OciError::from_client(&e, OciCall::Execute))?;
        Ok(version.to_string())
    }

    /// `oci_commit()`.
    pub(crate) fn commit(&self) -> OciResult<()> {
        self.connection
            .commit()
            .map_err(|e| OciError::from_client(&e, OciCall::Commit))
    }

    /// `oci_rollback()`.
    pub(crate) fn rollback(&self) -> OciResult<()> {
        self.connection
            .rollback()
            .map_err(|e| OciError::from_client(&e, OciCall::Rollback))
    }

    /// The bind variables of a statement, upper case, in order of first
    /// appearance, and whether it is a query, or the error `OCIStmtPrepare`
    /// gives.
    pub(crate) fn prepare(&self, sql: &str) -> OciResult<Prepared> {
        if unterminated_literal(sql) {
            return Err(OciError::ora(
                1_756,
                "ORA-01756: quoted string not properly terminated",
                OciCall::Prepare,
            ));
        }
        if sql.trim().is_empty() {
            return Ok(Prepared::default());
        }
        let statement = self
            .connection
            .statement(sql)
            .and_then(oracledb::StatementBuilder::build)
            .map_err(|e| OciError::from_client(&e, OciCall::Prepare))?;
        Ok(Prepared {
            names: statement
                .bind_names()
                .iter()
                .map(|name| name.to_ascii_uppercase())
                .collect(),
            is_query: statement.is_query(),
        })
    }

    /// Whether a cached statement has the bind variable (upper case) in
    /// its select list.
    pub(crate) fn selects_variable(&self, sql: &str, name: &str) -> bool {
        self.described
            .iter()
            .any(|(cached, variables)| cached == sql && variables.iter().any(|(n, _)| n == name))
    }

    /// `oci_execute()` with the bound values (by upper-case name), and the
    /// rows of a query read; `commit` is `OCI_COMMIT_ON_SUCCESS`.
    /// The client's statement for the SQL: LOBs as locators, the prefetch
    /// of OCI's.
    fn statement(&self, sql: &str, binds: &[(String, Bind)]) -> Result<Statement, oracledb::Error> {
        // The client describes these statements afresh; the cache mirror
        // stands for OCI's.
        let uncached = binds
            .iter()
            .any(|(_, bind)| matches!(bind.described(), Described::Raw | Described::Lob));
        let sent = self.sent(sql.as_bytes());
        let builder = self
            .connection
            .statement(&sent)?
            .fetch_lobs()
            .prefetch_rows(PREFETCH)
            .fetch_array_size(PREFETCH);
        if uncached {
            builder.exclude_from_cache().build()
        } else {
            builder.build()
        }
    }

    pub(crate) fn execute(
        &mut self,
        sql: &str,
        binds: &[(String, Bind)],
        commit: bool,
    ) -> OciResult<Executed> {
        if sql.is_empty() {
            return Ok(Executed::default());
        }
        if sql.trim().is_empty() {
            return Err(OciError::ora(
                900,
                "ORA-00900: invalid SQL statement",
                OciCall::Execute,
            ));
        }
        let error = |e: oracledb::Error| OciError::from_client(&e, OciCall::Execute);
        let bound = |name: &str| {
            binds
                .iter()
                .find(|(bound, _)| bound == name)
                .map(|(_, bind)| bind)
        };
        let cached: Option<Vec<(String, Described)>> = self
            .described
            .iter()
            .find(|(cached, _)| cached == sql)
            .map(|(_, variables)| variables.clone());
        // A LOB bound to a select-list variable that the cached statement
        // described as another type: the client fails, and the statement
        // leaves the cache.
        if let Some(variables) = &cached
            && variables.iter().any(|(name, described)| {
                *described != Described::Lob && bound(name).is_some_and(Bind::is_lob)
            })
        {
            self.described.retain(|(cached, _)| cached != sql);
            return Err(OciError::ora(
                3_106,
                "ORA-03106: fatal two-task communication protocol error",
                OciCall::Execute,
            ));
        }
        let (sent, empty) = with_blobs(sql, binds);
        let mut statement = self.statement(&sent, binds).map_err(error)?;
        let values = self.bind_values(statement.bind_names(), binds)?;
        let by_name: Vec<(&str, &dyn ToDbValue)> = values
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_dyn()))
            .collect();

        let mut executed = Executed {
            is_query: statement.is_query(),
            ..Executed::default()
        };
        if executed.is_query {
            let cursor = statement.query_named(&by_name).map_err(error)?;
            let mut empty = empty.into_iter();
            executed.columns = cursor
                .columns()
                .iter()
                .map(|metadata| Column {
                    name: column_name(metadata.name(), &mut empty),
                })
                .collect();
            // The select-list variables (`SELECT :param1`): what each was
            // bound with, and how the cached statement describes it.
            let variables: Vec<Option<(&Bind, Described)>> = executed
                .columns
                .iter()
                .map(|column| {
                    let name = column.name.strip_prefix(':')?;
                    let bind = bound(name)?;
                    let described = cached
                        .as_ref()
                        .and_then(|variables| variables.iter().find(|(n, _)| n == name))
                        .map_or_else(|| bind.described(), |(_, described)| *described);
                    Some((bind, described))
                })
                .collect();
            Pending {
                cursor,
                reader: self.reader(),
                variables: variables
                    .iter()
                    .map(|variable| variable.map(|(bind, described)| (bind.clone(), described)))
                    .collect(),
            }
            .first_round_trip(&mut executed)?;
            self.cache(sql, &executed.columns, &variables);
        } else {
            let result = statement.execute_named(&by_name).map_err(error)?;
            // OCI counts a PL/SQL block as one row.
            executed.rows_affected = if statement.is_plsql() {
                1
            } else {
                result.rows_affected()
            };
        }
        drop(by_name);
        drop(values);
        if commit {
            self.commit()?;
        }
        if is_alter_session(sql) {
            self.load_nls()?;
        }
        Ok(executed)
    }

    /// The values of the statement's bind variables, by their names, or
    /// `ORA-01008` for one without a value.
    fn bind_values(
        &self,
        names: &[String],
        binds: &[(String, Bind)],
    ) -> OciResult<Vec<(String, BindValue)>> {
        let mut values = Vec::with_capacity(names.len());
        for (position, name) in names.iter().enumerate() {
            let upper = name.to_ascii_uppercase();
            let Some((_, bind)) = binds.iter().find(|(bound, _)| *bound == upper) else {
                return Err(OciError::ora(
                    1_008,
                    &format!(
                        "ORA-01008: value for bind variable placeholder :{upper} (position {}) was not provided",
                        position + 1
                    ),
                    OciCall::Execute,
                ));
            };
            values.push((name.clone(), self.bind_value(bind)));
        }
        Ok(values)
    }

    /// The cache mirror after a query ran: a statement stays described as
    /// it was when cached, and the least recently used leaves a full cache.
    fn cache(&mut self, sql: &str, columns: &[Column], variables: &[Option<(&Bind, Described)>]) {
        let described: Vec<(String, Described)> = columns
            .iter()
            .zip(variables)
            .filter_map(|(column, variable)| {
                let name = column.name.strip_prefix(':')?;
                Some((
                    name.to_owned(),
                    variable.map_or(Described::Text, |(_, d)| d),
                ))
            })
            .collect();
        let position = self.described.iter().position(|(cached, _)| cached == sql);
        let entry = match position {
            Some(index) => self.described.remove(index),
            None => (sql.to_owned(), described),
        };
        if self.described.len() >= STATEMENT_CACHE_SIZE {
            self.described.remove(0);
        }
        self.described.push(entry);
    }

    /// How the rows of a statement run now read.
    fn reader(&self) -> Reader {
        Reader {
            nls: self.nls.clone(),
            ascii: self.ascii,
        }
    }

    /// Text the client sends: in `US7ASCII` each byte outside ASCII is `?`.
    fn sent(&self, text: &[u8]) -> String {
        if self.ascii {
            text.iter()
                .map(|&byte| {
                    if byte.is_ascii() {
                        char::from(byte)
                    } else {
                        '?'
                    }
                })
                .collect()
        } else {
            String::from_utf8_lossy(text).into_owned()
        }
    }

    fn bind_value(&self, bind: &Bind) -> BindValue {
        match bind {
            // OCI binds an empty string as NULL.
            Bind::Null => BindValue::Null,
            Bind::Text(text) if text.is_empty() => BindValue::Null,
            Bind::Text(text) => BindValue::Text(self.sent(text)),
            Bind::Bool(truth) => BindValue::Text(if *truth { "1" } else { "0" }.to_owned()),
            Bind::Raw(bytes) | Bind::Blob(bytes) if bytes.is_empty() => BindValue::NullRaw,
            // The server converts the bytes to a `BLOB`.
            Bind::Raw(bytes) | Bind::Blob(bytes) => BindValue::Raw(bytes.clone()),
            // An empty `BLOB` is in the SQL already (`with_blobs()`).
            Bind::EmptyLob => BindValue::NullRaw,
        }
    }
}

/// How the values of a row read: the session's NLS settings and the
/// client's character set when the statement ran.
#[derive(Debug, Clone)]
struct Reader {
    nls: Nls,
    ascii: bool,
}

impl Reader {
    /// Text the client receives: in `US7ASCII` each character outside
    /// ASCII is `?`.
    fn received(&self, text: String) -> String {
        if self.ascii && !text.is_ascii() {
            text.chars()
                .map(|c| if c.is_ascii() { c } else { '?' })
                .collect()
        } else {
            text
        }
    }

    /// The values of a row as OCI's text define converts them. A
    /// select-list variable bound as `SQLT_BOL` comes as the byte `1` or
    /// `0`; a `RAW` comes as its bytes, or as hex digits where the cached
    /// statement described text.
    fn cells(
        &self,
        row: &mut Row,
        variables: &[Option<(&Bind, Described)>],
    ) -> OciResult<Vec<Cell>> {
        let error = |e: oracledb::Error| OciError::from_client(&e, OciCall::Fetch);
        let columns = row.columns().to_vec();
        let mut cells = Vec::with_capacity(columns.len());
        for (index, metadata) in columns.iter().enumerate() {
            let cell = match variables.get(index) {
                Some(Some((Bind::Bool(truth), _))) => Cell::Text(vec![u8::from(*truth)]),
                Some(Some((Bind::Raw(bytes), described)))
                    if *described != Described::Raw && !bytes.is_empty() =>
                {
                    let mut hex = String::with_capacity(bytes.len() * 2);
                    for byte in bytes {
                        let _ = write!(hex, "{byte:02X}");
                    }
                    hex.truncate(DESCRIBED_TEXT_SIZE);
                    Cell::Text(hex.into_bytes())
                }
                // The value bound, as the client gets it back from a
                // variable described as `RAW`.
                Some(Some((Bind::Raw(bytes), _))) if !bytes.is_empty() => Cell::Raw(bytes.clone()),
                // A bound `BLOB`: it was sent as `RAW` or as `EMPTY_BLOB()`.
                Some(Some((Bind::Blob(bytes), _))) => Cell::Lob(bytes.clone()),
                Some(Some((Bind::EmptyLob, _))) => Cell::Lob(Vec::new()),
                _ => self.cell(row, index, metadata).map_err(error)?,
            };
            cells.push(cell);
        }
        Ok(cells)
    }

    /// The contents of a LOB locator (a character LOB as UTF-8).
    fn lob_bytes(lob: Option<oracledb::Lob>) -> Result<Option<Vec<u8>>, oracledb::Error> {
        let Some(mut lob) = lob else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut lob, &mut bytes)?;
        Ok(Some(bytes))
    }

    fn cell(
        &self,
        row: &mut Row,
        index: usize,
        metadata: &Metadata,
    ) -> Result<Cell, oracledb::Error> {
        let db_type = metadata.db_type();
        let text = |text: String| Cell::Text(self.received(text).into_bytes());
        Ok(
            if db_type == oracledb::DB_TYPE_NUMBER || db_type == oracledb::DB_TYPE_BINARY_INTEGER {
                row.get::<Option<OracleNumber>>(index)?
                    .map_or(Cell::Null, |n| text(number_text(&n, self.nls.decimal)))
            } else if db_type == oracledb::DB_TYPE_BINARY_FLOAT {
                row.get::<Option<f32>>(index)?.map_or(Cell::Null, |f| {
                    text(binary_float_text(f64::from(f), 9, self.nls.decimal))
                })
            } else if db_type == oracledb::DB_TYPE_BINARY_DOUBLE {
                row.get::<Option<f64>>(index)?.map_or(Cell::Null, |f| {
                    text(binary_float_text(f, 17, self.nls.decimal))
                })
            } else if db_type == oracledb::DB_TYPE_DATE {
                row.get::<Option<OracleTimestamp>>(index)?
                    .map_or(Cell::Null, |t| {
                        text(format_datetime(
                            &self.nls.date_format,
                            &DateTime::from(&t, 0),
                            &self.nls,
                        ))
                    })
            } else if db_type == oracledb::DB_TYPE_TIMESTAMP
                || db_type == oracledb::DB_TYPE_TIMESTAMP_LTZ
            {
                let precision = u8::try_from(metadata.scale()).unwrap_or(6);
                row.get::<Option<OracleTimestamp>>(index)?
                    .map_or(Cell::Null, |t| {
                        text(format_datetime(
                            &self.nls.timestamp_format,
                            &DateTime::from(&t, precision),
                            &self.nls,
                        ))
                    })
            } else if db_type == oracledb::DB_TYPE_TIMESTAMP_TZ {
                let precision = u8::try_from(metadata.scale()).unwrap_or(6);
                row.get::<Option<OracleTimestamp>>(index)?
                    .map_or(Cell::Null, |t| {
                        text(format_datetime(
                            &self.nls.timestamp_tz_format,
                            &DateTime::from(&t, precision),
                            &self.nls,
                        ))
                    })
            } else if db_type == oracledb::DB_TYPE_INTERVAL_DS {
                row.get::<Option<OracleIntervalDS>>(index)?
                    .map_or(Cell::Null, |i| {
                        text(interval_ds_text(&i, metadata, self.nls.decimal))
                    })
            } else if db_type == oracledb::DB_TYPE_INTERVAL_YM {
                row.get::<Option<OracleIntervalYM>>(index)?
                    .map_or(Cell::Null, |i| text(interval_ym_text(i, metadata)))
            } else if db_type == oracledb::DB_TYPE_RAW {
                row.get::<Option<Vec<u8>>>(index)?
                    .map_or(Cell::Null, Cell::Raw)
            } else if db_type == oracledb::DB_TYPE_BLOB {
                Self::lob_bytes(row.take::<Option<oracledb::Lob>>(index)?)?
                    .map_or(Cell::Null, Cell::Lob)
            } else if db_type == oracledb::DB_TYPE_CLOB || db_type == oracledb::DB_TYPE_NCLOB {
                Self::lob_bytes(row.take::<Option<oracledb::Lob>>(index)?)?.map_or(
                    Cell::Null,
                    |bytes| {
                        Cell::Lob(
                            self.received(String::from_utf8_lossy(&bytes).into_owned())
                                .into_bytes(),
                        )
                    },
                )
            } else if db_type == oracledb::DB_TYPE_LONG_RAW {
                // A LONG RAW is its bytes, with either extension.
                row.get::<Option<Vec<u8>>>(index)?
                    .map_or(Cell::Null, Cell::Text)
            } else if db_type == oracledb::DB_TYPE_LONG
                || db_type == oracledb::DB_TYPE_LONG_NVARCHAR
            {
                row.get::<Option<String>>(index)?.map_or(Cell::Null, text)
            } else if db_type == oracledb::DB_TYPE_BOOLEAN {
                row.get::<Option<bool>>(index)?
                    .map_or(Cell::Null, |b| text(if b { "1" } else { "0" }.to_owned()))
            } else {
                row.get::<Option<String>>(index)?.map_or(Cell::Null, text)
            },
        )
    }
}

/// The SQL of an empty `BLOB`.
const EMPTY_BLOB: &str = "EMPTY_BLOB()";

/// The bytes a `RAW` has at most in SQL. The client sends a longer value as
/// `LONG RAW`, which `TO_BLOB()` does not take.
const RAW_SIZE: usize = 32_767;

/// The SQL with each variable that is bound with a `BLOB` as an expression
/// of that type, and the names of the empty ones in order. The thin client
/// cannot bind a LOB locator (issue 73): it sends the bytes as `RAW`, and an
/// empty `RAW` is null.
fn with_blobs(sql: &str, binds: &[(String, Bind)]) -> (String, Vec<String>) {
    let plsql = first_word(sql, "BEGIN") || first_word(sql, "DECLARE");
    let mut sent = String::with_capacity(sql.len());
    let mut empty = Vec::new();
    let mut rest = sql;
    while let Some(start) = rest.find(['\'', '"', '-', '/', ':']) {
        let (before, from) = rest.split_at(start);
        sent.push_str(before);
        if let Some(variable) = from.strip_prefix(':') {
            let name = variable
                .split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '#')))
                .next()
                .unwrap_or_default();
            let upper = name.to_uppercase();
            let bind = binds.iter().find(|(bound, _)| *bound == upper);
            match bind.map(|(_, bind)| bind) {
                Some(Bind::EmptyLob) => {
                    sent.push_str(EMPTY_BLOB);
                    empty.push(upper);
                }
                Some(Bind::Blob(bytes)) if bytes.is_empty() => {
                    sent.push_str(EMPTY_BLOB);
                    empty.push(upper);
                }
                Some(Bind::Blob(bytes)) if bytes.len() <= RAW_SIZE && !plsql => {
                    let _ = write!(sent, "TO_BLOB(:{name})");
                }
                _ => {
                    sent.push(':');
                    sent.push_str(name);
                }
            }
            rest = &variable[name.len()..];
            continue;
        }
        // The end of the literal, quoted name or comment.
        let end = if from.starts_with("--") {
            from.find('\n')
        } else if from.starts_with("/*") {
            from.find("*/").map(|end| end + 2)
        } else if from.starts_with(['\'', '"']) {
            from[1..].find(&from[..1]).map(|end| end + 2)
        } else {
            Some(1)
        }
        .unwrap_or(from.len());
        sent.push_str(&from[..end]);
        rest = &from[end..];
    }
    sent.push_str(rest);
    (sent, empty)
}

/// The name of a column of the SQL that [`with_blobs`] gave, as it is for
/// the SQL before.
fn column_name(name: &str, empty: &mut impl Iterator<Item = String>) -> String {
    if name == EMPTY_BLOB
        && let Some(variable) = empty.next()
    {
        return format!(":{variable}");
    }
    name.strip_prefix("TO_BLOB(")
        .and_then(|name| name.strip_suffix(')'))
        .filter(|name| name.starts_with(':'))
        .unwrap_or(name)
        .to_owned()
}

/// A value bound to the thin client.
enum BindValue {
    Null,
    NullRaw,
    Text(String),
    Raw(Vec<u8>),
}

impl BindValue {
    fn as_dyn(&self) -> &dyn ToDbValue {
        match self {
            Self::Null => &oracledb::DB_TYPE_VARCHAR,
            Self::NullRaw => &oracledb::DB_TYPE_RAW,
            Self::Text(text) => text,
            Self::Raw(bytes) => bytes,
        }
    }
}

/// Whether the SQL starts with the word.
fn first_word(sql: &str, word: &str) -> bool {
    sql.split_ascii_whitespace()
        .next()
        .is_some_and(|first| first.eq_ignore_ascii_case(word))
}

/// An `ALTER SESSION` statement, after which the NLS settings are read
/// again.
fn is_alter_session(sql: &str) -> bool {
    first_word(sql, "ALTER")
        && sql
            .split_ascii_whitespace()
            .nth(1)
            .is_some_and(|word| word.eq_ignore_ascii_case("SESSION"))
}

/// A string literal without its closing quote (outside comments and
/// quoted names): what OCI's statement preparation rejects.
fn unterminated_literal(sql: &str) -> bool {
    let bytes = sql.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => {
                i += 1;
                loop {
                    match bytes.get(i) {
                        None => return true,
                        Some(b'\'') if bytes.get(i + 1) == Some(&b'\'') => i += 2,
                        Some(b'\'') => break,
                        Some(_) => i += 1,
                    }
                }
            }
            b'"' => match bytes[i + 1..].iter().position(|&b| b == b'"') {
                Some(end) => i += end + 1,
                None => return false,
            },
            b'-' if bytes.get(i + 1) == Some(&b'-') => {
                match bytes[i..].iter().position(|&b| b == b'\n') {
                    Some(end) => i += end,
                    None => return false,
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => match sql[i + 2..].find("*/") {
                Some(end) => i += end + 3,
                None => return false,
            },
            _ => {}
        }
        i += 1;
    }
    false
}

/// A `NUMBER` as OCI's text: its exact decimal, without the zero before
/// the decimal character (`.5`, `-.25`).
pub(crate) fn number_text(number: &OracleNumber, decimal: char) -> String {
    let text = number.to_string();
    let text = if let Some(rest) = text.strip_prefix("0.") {
        format!(".{rest}")
    } else if let Some(rest) = text.strip_prefix("-0.") {
        format!("-.{rest}")
    } else {
        text
    };
    if decimal == '.' {
        text
    } else {
        text.replace('.', &decimal.to_string())
    }
}

/// A `BINARY_FLOAT` (9 digits) or `BINARY_DOUBLE` (17 digits) as OCI's
/// text: `1.5E+000`, `1.0000000000000001E-001`, `Inf`, `-Inf`, `Nan`, and
/// `0` for a value below `NUMBER`'s range.
pub(crate) fn binary_float_text(value: f64, digits: usize, decimal: char) -> String {
    if value.is_nan() {
        return "Nan".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Inf" } else { "-Inf" }.to_owned();
    }
    if value.abs() < 1e-130 {
        return "0".to_owned();
    }
    let formatted = format!("{:.*e}", digits - 1, value);
    let (mantissa, exponent) = formatted.split_once('e').unwrap_or((&formatted, "0"));
    let mut mantissa = mantissa.trim_end_matches('0').to_owned();
    if mantissa.ends_with('.') {
        mantissa.push('0');
    }
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let sign = if exponent < 0 { '-' } else { '+' };
    let text = format!("{mantissa}E{sign}{:03}", exponent.unsigned_abs());
    if decimal == '.' {
        text
    } else {
        text.replace('.', &decimal.to_string())
    }
}

/// An `INTERVAL DAY TO SECOND` as OCI's text: `+01 02:03:04.500000`, the
/// days with the column's leading precision and the seconds with its
/// fractional precision.
fn interval_ds_text(interval: &OracleIntervalDS, metadata: &Metadata, decimal: char) -> String {
    let leading = usize::from(if metadata.precision() == 0 {
        2
    } else {
        metadata.precision()
    });
    let fraction = usize::try_from(metadata.scale()).unwrap_or(6);
    let negative = interval.days() < 0
        || interval.hours() < 0
        || interval.minutes() < 0
        || interval.seconds() < 0
        || interval.nanoseconds() < 0;
    let mut text = format!(
        "{}{:0leading$} {:02}:{:02}:{:02}",
        if negative { '-' } else { '+' },
        interval.days().unsigned_abs(),
        interval.hours().unsigned_abs(),
        interval.minutes().unsigned_abs(),
        interval.seconds().unsigned_abs(),
    );
    if fraction > 0 {
        let nanos = format!("{:09}", interval.nanoseconds().unsigned_abs());
        text.push(decimal);
        text.push_str(&nanos[..fraction.min(9)]);
    }
    text
}

/// An `INTERVAL YEAR TO MONTH` as OCI's text: `+01-02`.
fn interval_ym_text(interval: OracleIntervalYM, metadata: &Metadata) -> String {
    let leading = usize::from(if metadata.precision() == 0 {
        2
    } else {
        metadata.precision()
    });
    let negative = interval.years() < 0 || interval.months() < 0;
    format!(
        "{}{:0leading$}-{:02}",
        if negative { '-' } else { '+' },
        interval.years().unsigned_abs(),
        interval.months().unsigned_abs(),
    )
}

/// A date or timestamp, at its own time zone offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DateTime {
    pub(crate) year: i64,
    pub(crate) month: u32,
    pub(crate) day: u32,
    pub(crate) hour: u32,
    pub(crate) minute: u32,
    pub(crate) second: u32,
    pub(crate) nanoseconds: u32,
    /// The fractional seconds precision of the column (`FF`).
    pub(crate) precision: u8,
    /// The offset from UTC in minutes of a `TIMESTAMP WITH TIME ZONE`.
    pub(crate) offset: Option<i32>,
}

impl DateTime {
    fn from(t: &OracleTimestamp, precision: u8) -> Self {
        let mut dt = Self {
            year: i64::from(t.year()),
            month: u32::from(t.month()),
            day: u32::from(t.day()),
            hour: u32::from(t.hour()),
            minute: u32::from(t.minute()),
            second: u32::from(t.second()),
            nanoseconds: t.nanoseconds(),
            precision,
            offset: None,
        };
        // The client gives a `TIMESTAMP WITH TIME ZONE` in UTC, without the
        // offset it was stored with (issue 72).
        if t.is_utc() {
            dt.offset = Some(0);
        }
        dt
    }
}

/// Days since 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let month = i64::from(month);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

const MONTHS: [&str; 12] = [
    "JANUARY",
    "FEBRUARY",
    "MARCH",
    "APRIL",
    "MAY",
    "JUNE",
    "JULY",
    "AUGUST",
    "SEPTEMBER",
    "OCTOBER",
    "NOVEMBER",
    "DECEMBER",
];
const DAYS: [&str; 7] = [
    "THURSDAY",
    "FRIDAY",
    "SATURDAY",
    "SUNDAY",
    "MONDAY",
    "TUESDAY",
    "WEDNESDAY",
];

/// A name in the case of its format element: `MON` upper, `Mon`
/// capitalized, `mon` lower.
fn cased(name: &str, element: &str) -> String {
    let mut chars = element.chars();
    let first_upper = chars.next().is_some_and(char::is_uppercase);
    let second_upper = chars.next().is_none_or(char::is_uppercase);
    match (first_upper, second_upper) {
        (true, true) => name.to_owned(),
        (true, false) => {
            let lower = name.to_ascii_lowercase();
            let mut out = lower[..1].to_ascii_uppercase();
            out.push_str(&lower[1..]);
            out
        }
        _ => name.to_ascii_lowercase(),
    }
}

/// A date or timestamp as a datetime format model (`YYYY-MM-DD
/// HH24:MI:SS`, `DD-MON-RR HH.MI.SSXFF AM TZR`) gives it.
#[allow(clippy::too_many_lines, reason = "one arm per format element")]
pub(crate) fn format_datetime(format: &str, dt: &DateTime, nls: &Nls) -> String {
    let mut out = String::new();
    let upper = format.to_ascii_uppercase();
    let mut i = 0;
    let starts = |i: usize, element: &str| upper[i..].starts_with(element);
    let offset = dt.offset.unwrap_or(0);
    while i < format.len() {
        let Some(c) = format[i..].chars().next() else {
            break;
        };
        if c == '"' {
            match format[i + 1..].find('"') {
                Some(end) => {
                    out.push_str(&format[i + 1..i + 1 + end]);
                    i += end + 2;
                }
                None => i = format.len(),
            }
            continue;
        }
        let element = |n: usize| &format[i..i + n];
        let (text, len) = if starts(i, "YYYY") || starts(i, "RRRR") || starts(i, "SYYYY") {
            let len = if starts(i, "SYYYY") { 5 } else { 4 };
            (format!("{:04}", dt.year), len)
        } else if starts(i, "YYY") {
            (format!("{:03}", dt.year.rem_euclid(1000)), 3)
        } else if starts(i, "YY") || starts(i, "RR") {
            (format!("{:02}", dt.year.rem_euclid(100)), 2)
        } else if starts(i, "MONTH") {
            (
                cased(
                    MONTHS[(dt.month as usize).saturating_sub(1) % 12],
                    element(5),
                ),
                5,
            )
        } else if starts(i, "MON") {
            (
                cased(
                    &MONTHS[(dt.month as usize).saturating_sub(1) % 12][..3],
                    element(3),
                ),
                3,
            )
        } else if starts(i, "MM") {
            (format!("{:02}", dt.month), 2)
        } else if starts(i, "MI") {
            (format!("{:02}", dt.minute), 2)
        } else if starts(i, "DDD") {
            let doy =
                days_from_civil(dt.year, dt.month, dt.day) - days_from_civil(dt.year, 1, 1) + 1;
            (format!("{doy:03}"), 3)
        } else if starts(i, "DAY") {
            let weekday = days_from_civil(dt.year, dt.month, dt.day).rem_euclid(7);
            (
                cased(DAYS[usize::try_from(weekday).unwrap_or(0)], element(3)),
                3,
            )
        } else if starts(i, "DY") {
            let weekday = days_from_civil(dt.year, dt.month, dt.day).rem_euclid(7);
            (
                cased(
                    &DAYS[usize::try_from(weekday).unwrap_or(0)][..3],
                    element(2),
                ),
                2,
            )
        } else if starts(i, "DD") {
            (format!("{:02}", dt.day), 2)
        } else if starts(i, "HH24") {
            (format!("{:02}", dt.hour), 4)
        } else if starts(i, "HH12") || starts(i, "HH") {
            let hour = match dt.hour % 12 {
                0 => 12,
                h => h,
            };
            (format!("{hour:02}"), if starts(i, "HH12") { 4 } else { 2 })
        } else if starts(i, "SSSSS") {
            (
                format!("{:05}", dt.hour * 3600 + dt.minute * 60 + dt.second),
                5,
            )
        } else if starts(i, "SS") {
            (format!("{:02}", dt.second), 2)
        } else if starts(i, "FF") {
            let digit = upper[i + 2..]
                .chars()
                .next()
                .and_then(|d| d.to_digit(10))
                .filter(|d| (1..=9).contains(d));
            let precision = digit.map_or_else(|| usize::from(dt.precision), |d| d as usize);
            let nanos = format!("{:09}", dt.nanoseconds);
            (
                nanos[..precision.min(9)].to_owned(),
                if digit.is_some() { 3 } else { 2 },
            )
        } else if starts(i, "A.M.") || starts(i, "P.M.") {
            let pm = dt.hour >= 12;
            (cased(if pm { "P.M." } else { "A.M." }, element(4)), 4)
        } else if starts(i, "AM") || starts(i, "PM") {
            let pm = dt.hour >= 12;
            (cased(if pm { "PM" } else { "AM" }, element(2)), 2)
        } else if starts(i, "TZH") {
            let sign = if offset < 0 { '-' } else { '+' };
            (format!("{sign}{:02}", offset.unsigned_abs() / 60), 3)
        } else if starts(i, "TZM") {
            (format!("{:02}", offset.unsigned_abs() % 60), 3)
        } else if starts(i, "TZR") {
            let sign = if offset < 0 { '-' } else { '+' };
            let abs = offset.unsigned_abs();
            (format!("{sign}{:02}:{:02}", abs / 60, abs % 60), 3)
        } else if starts(i, "FM") || starts(i, "FX") {
            (String::new(), 2)
        } else if starts(i, "X") {
            (nls.decimal.to_string(), 1)
        } else if starts(i, "J") {
            (
                format!("{}", days_from_civil(dt.year, dt.month, dt.day) + 2_440_588),
                1,
            )
        } else if starts(i, "Q") {
            (format!("{}", dt.month.div_ceil(3)), 1)
        } else if starts(i, "D") {
            let weekday = (days_from_civil(dt.year, dt.month, dt.day) + 4).rem_euclid(7) + 1;
            (format!("{weekday}"), 1)
        } else {
            (c.to_string(), c.len_utf8())
        };
        out.push_str(&text);
        i += len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_floats_as_oci_gives_them() {
        assert_eq!(binary_float_text(1.5, 9, '.'), "1.5E+000");
        assert_eq!(binary_float_text(0.1, 17, '.'), "1.0000000000000001E-001");
        assert_eq!(binary_float_text(1e100, 17, '.'), "1.0E+100");
        assert_eq!(
            binary_float_text(0.000_001, 17, '.'),
            "9.9999999999999995E-007"
        );
        assert_eq!(
            binary_float_text(123_456_789.125, 17, '.'),
            "1.23456789125E+008"
        );
        assert_eq!(binary_float_text(1e-300, 17, '.'), "0");
        assert_eq!(
            binary_float_text(f64::from(3.4e38_f32), 9, '.'),
            "3.39999995E+038"
        );
    }

    #[test]
    fn datetimes_as_the_format_models_give_them() {
        let dt = DateTime {
            year: 2020,
            month: 1,
            day: 2,
            hour: 15,
            minute: 4,
            second: 5,
            nanoseconds: 123_456_000,
            precision: 6,
            offset: Some(-330),
        };
        let nls = Nls::default();
        assert_eq!(
            format_datetime("YYYY-MM-DD HH24:MI:SS TZH:TZM", &dt, &nls),
            "2020-01-02 15:04:05 -05:30"
        );
        assert_eq!(
            format_datetime("DD-MON-RR HH.MI.SSXFF AM TZR", &dt, &nls),
            "02-JAN-20 03.04.05.123456 PM -05:30"
        );
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(1, 1, 1), -719_162);
        assert_eq!(days_from_civil(9999, 12, 31), 2_932_896);
    }

    #[test]
    fn blob_variables() {
        let binds = [
            ("A".to_owned(), Bind::Blob(b"x".to_vec())),
            ("B".to_owned(), Bind::EmptyLob),
            ("C".to_owned(), Bind::Blob(vec![0; RAW_SIZE + 1])),
            ("D".to_owned(), Bind::Raw(b"x".to_vec())),
        ];
        assert_eq!(
            with_blobs(
                "SELECT :a, ':a' \":a\", :b, :c, :d /* :a */ - 1 / 2 -- :b\n, :ab, :A",
                &binds
            ),
            (
                "SELECT TO_BLOB(:a), ':a' \":a\", EMPTY_BLOB(), :c, :d /* :a */ - 1 / 2 -- :b\n, :ab, TO_BLOB(:A)"
                    .to_owned(),
                vec!["B".to_owned()]
            )
        );
        assert_eq!(
            with_blobs("BEGIN p(:a, :b); END;", &binds).0,
            "BEGIN p(:a, EMPTY_BLOB()); END;"
        );
        let mut empty = std::iter::once("B".to_owned());
        assert_eq!(column_name("TO_BLOB(:A)", &mut empty), ":A");
        assert_eq!(column_name(EMPTY_BLOB, &mut empty), ":B");
        assert_eq!(column_name(EMPTY_BLOB, &mut empty), EMPTY_BLOB);
    }

    #[test]
    fn unterminated_literals() {
        assert!(unterminated_literal("SELECT 'unterminated FROM DUAL"));
        assert!(!unterminated_literal("SELECT 'it''s' FROM DUAL -- '"));
    }
}
