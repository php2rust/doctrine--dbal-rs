//! What IBM's CLI driver gives PHP's `ibm_db2` extension, over odbc-api:
//! the CLI is an ODBC driver, and the driver links it as the ODBC library
//! (`libdb2o`, see README.md), so the same calls give the same
//! diagnostics.
//!
//! A statement handle is shared by the statement and its results, as the
//! extension's statement resource is: a result reads the cursor of the
//! statement's latest execution. The open cursor borrows the prepared
//! handle (`Open`).
//!
//! Upstream: none (the `ibm_db2` extension's calls, on the CLI)

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use odbc_api::handles::{
    AsStatementRef, SqlResult, Statement as _, StatementConnection, StatementRef,
};
use odbc_api::parameter::{InputParameter, VarBinaryBox, VarCharBox, WithDataType};
use odbc_api::sys::SqlDataType;
use odbc_api::{
    ConnectionOptions, ConnectionTransitions, Cursor, CursorImpl, DataType, Error, Nullable,
    Prepared, ResultSetMetadata, Shared,
};
use ouroboros::self_referencing;

/// The connection, shared with the statements prepared on it.
pub(crate) type Parent = Shared<odbc_api::Connection<'static>>;

type PreparedHandle = Prepared<StatementConnection<Parent>>;

/// A diagnostic record of the CLI: what `db2_stmt_error()` and
/// `db2_stmt_errormsg()` (or their `db2_conn_*` peers) give.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CliError {
    /// The `SQLSTATE` (the ODBC 3 one).
    pub(crate) state: String,
    /// The native error: the `SQLCODE`.
    pub(crate) native: i32,
    /// The message, `[IBM][CLI Driver]...`.
    pub(crate) message: String,
}

impl CliError {
    /// The first diagnostic record of a failed call.
    pub(crate) fn from_odbc(error: &Error) -> Self {
        match error {
            Error::Diagnostics { record, .. } => Self {
                state: record.state.as_str().to_owned(),
                native: record.native_error,
                // The CLI ends a message with a line break, which the extension
                // drops.
                message: odbc_api::handles::slice_to_cow_utf8(&record.message)
                    .trim_end()
                    .to_owned(),
            },
            other => Self {
                state: String::new(),
                native: 0,
                message: other.to_string(),
            },
        }
    }

    /// `db2_stmt_errormsg()` and `db2_conn_errormsg()` without a resource:
    /// the message of the latest error, with its `SQLCODE`.
    pub(crate) fn with_sqlcode(&self) -> String {
        format!("{} SQLCODE={}", self.message, self.native)
    }
}

/// `$lock->lock()`, keeping the state of a lock poisoned by a panic.
#[expect(
    clippy::disallowed_methods,
    reason = "keeps the state of a lock poisoned by a panic elsewhere: PHP has no locks to poison"
)]
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `SQLRowCount()`: `-1` where the CLI has no count.
fn row_count(statement: &mut StatementRef<'_>) -> i64 {
    match statement.row_count() {
        SqlResult::Success(count) | SqlResult::SuccessWithInfo(count) => {
            i64::try_from(count).unwrap_or(-1)
        }
        _ => -1,
    }
}

/// An open connection (`db2_connect()`).
#[derive(Debug)]
pub(crate) struct CliConnection {
    parent: Parent,
}

impl CliConnection {
    /// `db2_connect($database, $username, $password)`: a connection
    /// string when the database has a `=`, a cataloged database otherwise.
    pub(crate) fn connect(database: &str, user: &str, password: &str) -> Result<Self, CliError> {
        let environment = odbc_api::environment().map_err(|e| CliError::from_odbc(&e))?;
        let connection = if database.contains('=') {
            environment.connect_with_connection_string(database, ConnectionOptions::default())
        } else {
            environment.connect(database, user, password, ConnectionOptions::default())
        }
        .map_err(|e| CliError::from_odbc(&e))?;
        Ok(Self {
            parent: Shared::new(connection),
        })
    }

    /// `db2_prepare()`: the CLI defers the prepare to the execution, so
    /// only an empty statement fails here.
    pub(crate) fn prepare(&self, sql: &str) -> Result<CliStatement, CliError> {
        let guard = self.parent.lock();
        let prepared = (&guard)
            .into_prepared(sql)
            .map_err(|e| CliError::from_odbc(&e))?;
        Ok(CliStatement {
            handle: Handle::Prepared(prepared),
            columns: Vec::new(),
            row_count: -1,
            done: false,
            freed: false,
        })
    }

    /// `db2_exec()` and `db2_num_rows()`.
    pub(crate) fn exec(&self, sql: &str) -> Result<i64, CliError> {
        let guard = self.parent.lock();
        let mut statement = guard
            .connection()
            .preallocate()
            .map_err(|e| CliError::from_odbc(&e))?;
        let counted = match statement.execute(sql, ()) {
            Ok(Some(mut cursor)) => Some(row_count(&mut cursor.as_stmt_ref())),
            Ok(None) => None,
            Err(error) => return Err(CliError::from_odbc(&error)),
        };
        Ok(counted.unwrap_or_else(|| row_count(&mut statement.as_stmt_ref())))
    }

    /// The first column of the first row of a query, as text.
    fn query_text(&self, sql: &str) -> Result<Option<Vec<u8>>, CliError> {
        let guard = self.parent.lock();
        let cursor = guard
            .connection()
            .execute(sql, (), None)
            .map_err(|e| CliError::from_odbc(&e))?;
        let Some(mut cursor) = cursor else {
            return Ok(None);
        };
        let Some(mut row) = cursor.next_row().map_err(|e| CliError::from_odbc(&e))? else {
            return Ok(None);
        };
        let mut text = Vec::new();
        let not_null = row
            .get_text(1, &mut text)
            .map_err(|e| CliError::from_odbc(&e))?;
        Ok(not_null.then_some(text))
    }

    /// `db2_last_insert_id()`: `IDENTITY_VAL_LOCAL()`, `null` when the
    /// session has none.
    pub(crate) fn last_insert_id(&self) -> Result<Option<Vec<u8>>, CliError> {
        self.query_text("SELECT IDENTITY_VAL_LOCAL() AS last_id FROM SYSIBM.SYSDUMMY1")
    }

    /// `db2_server_info()->DBMS_VER`: `SQL_DBMS_VER`, the release as
    /// `VV.RR.MMFF` (`11.05.0800` for 11.5.8.0), read from the instance's
    /// service level.
    pub(crate) fn server_version(&self) -> Result<String, CliError> {
        let level = self
            .query_text("SELECT service_level FROM TABLE (sysproc.env_get_inst_info())")?
            .unwrap_or_default();
        let level = String::from_utf8_lossy(&level);
        // `DB2 v11.5.8.0`: the release follows the last space.
        let numbers: Vec<u32> = level
            .split_whitespace()
            .last()
            .unwrap_or_default()
            .trim_start_matches(|c: char| !c.is_ascii_digit())
            .split('.')
            .map(|part| part.parse().unwrap_or(0))
            .collect();
        let part = |index: usize| numbers.get(index).copied().unwrap_or(0);
        Ok(format!(
            "{:02}.{:02}.{:02}{:02}",
            part(0),
            part(1),
            part(2),
            part(3)
        ))
    }

    /// `db2_autocommit($connection, $value)`.
    pub(crate) fn set_autocommit(&self, enabled: bool) -> Result<(), CliError> {
        self.parent
            .lock()
            .connection()
            .set_autocommit(enabled)
            .map_err(|e| CliError::from_odbc(&e))
    }

    /// `db2_commit()`.
    pub(crate) fn commit(&self) -> Result<(), CliError> {
        self.parent
            .lock()
            .connection()
            .commit()
            .map_err(|e| CliError::from_odbc(&e))
    }

    /// `db2_rollback()`.
    pub(crate) fn rollback(&self) -> Result<(), CliError> {
        self.parent
            .lock()
            .connection()
            .rollback()
            .map_err(|e| CliError::from_odbc(&e))
    }
}

/// How the extension gives a column's values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `SMALLINT` and `INTEGER`: an `int`.
    Int,
    /// `REAL`, `FLOAT` and `DOUBLE`: a `float` (a `REAL` widened).
    Float,
    /// `BOOLEAN`: a `bool`.
    Bool,
    /// Binary strings: their bytes, up to the first NUL.
    Binary,
    /// `BLOB`: all of its bytes.
    Blob,
    /// Anything else as text: `BIGINT`, decimals, strings, dates.
    Text,
}

/// `SQL_BOOLEAN`, Db2's `BOOLEAN`.
const SQL_BOOLEAN: i16 = 16;
/// `SQL_BLOB`.
const SQL_BLOB: i16 = -98;

impl Kind {
    fn of(data_type: &DataType) -> Self {
        match data_type {
            DataType::SmallInt | DataType::Integer | DataType::TinyInt => Self::Int,
            DataType::Real | DataType::Float { .. } | DataType::Double => Self::Float,
            DataType::Bit => Self::Bool,
            DataType::Binary { .. }
            | DataType::Varbinary { .. }
            | DataType::LongVarbinary { .. } => Self::Binary,
            DataType::Other { data_type, .. } if *data_type == SqlDataType(SQL_BOOLEAN) => {
                Self::Bool
            }
            DataType::Other { data_type, .. } if *data_type == SqlDataType(SQL_BLOB) => Self::Blob,
            _ => Self::Text,
        }
    }
}

/// A column of a result set.
#[derive(Debug, Clone)]
pub(crate) struct Column {
    pub(crate) name: String,
    pub(crate) kind: Kind,
}

/// A value as the extension fetches it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Cell {
    Null,
    Int(i64),
    Float(f64),
    Bool(bool),
    /// Text or bytes, up to the first NUL (the extension reads the CLI's
    /// buffer as a C string).
    Bytes(Vec<u8>),
}

/// A bound parameter: its text (or bytes) and the type the CLI described
/// for its marker.
#[derive(Debug, Clone)]
pub(crate) struct Param {
    pub(crate) value: Option<Vec<u8>>,
    pub(crate) data_type: DataType,
}

impl Param {
    fn input(&self) -> Box<dyn InputParameter> {
        let data_type = self.data_type;
        let binary = matches!(Kind::of(&data_type), Kind::Binary | Kind::Blob);
        match (&self.value, binary) {
            (None, false) => Box::new(WithDataType {
                value: VarCharBox::null(),
                data_type,
            }),
            (None, true) => Box::new(WithDataType {
                value: VarBinaryBox::null(),
                data_type,
            }),
            (Some(bytes), false) => Box::new(WithDataType {
                value: VarCharBox::from_vec(bytes.clone()),
                data_type,
            }),
            (Some(bytes), true) => Box::new(WithDataType {
                value: VarBinaryBox::from_vec(bytes.clone()),
                data_type,
            }),
        }
    }
}

/// A statement whose cursor is open: the cursor borrows the handle.
#[self_referencing]
struct Open {
    prepared: PreparedHandle,
    #[borrows(mut prepared)]
    #[not_covariant]
    cursor: Quiet<'this>,
}

/// An open cursor that closes without a panic: odbc-api panics when
/// `SQLCloseCursor()` fails, as it does (`24000`) on a cursor the CLI
/// closed after a failed fetch, where the extension ignores the failure.
struct Quiet<'a>(Option<CursorImpl<StatementRef<'a>>>);

impl<'a> Quiet<'a> {
    fn cursor(&mut self) -> Result<&mut CursorImpl<StatementRef<'a>>, Error> {
        // Only `Drop` takes the cursor.
        self.0.as_mut().ok_or(Error::NoDiagnostics {
            function: "SQLFetch",
        })
    }
}

impl Drop for Quiet<'_> {
    fn drop(&mut self) {
        if let Some(cursor) = self.0.take() {
            // The failure of the close is the extension's to ignore.
            let _ = cursor.into_stmt().close_cursor();
        }
    }
}

/// The statement handle, in the state of its latest call.
enum Handle {
    Prepared(PreparedHandle),
    Open(Open),
    /// Only while the handle changes state.
    Gone,
}

/// Why an execution has no open cursor.
enum Run {
    NoResultSet,
    Failed(CliError),
}

/// A statement resource (`db2_prepare()`), shared by the statement and
/// its results.
#[expect(
    clippy::struct_excessive_bools,
    reason = "the states of the extension's statement resource"
)]
pub(crate) struct CliStatement {
    handle: Handle,
    /// The columns of the latest execution's result set (none for a
    /// statement without one).
    columns: Vec<Column>,
    /// `SQLRowCount()` of the latest execution.
    row_count: i64,
    /// The cursor is past its last row.
    done: bool,
    /// `db2_free_result()` closed the cursor.
    freed: bool,
}

impl std::fmt::Debug for CliStatement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CliStatement")
            .field("columns", &self.columns)
            .field("row_count", &self.row_count)
            .finish_non_exhaustive()
    }
}

/// A statement resource as the statement and its results share it.
pub(crate) type SharedStatement = Arc<Mutex<CliStatement>>;

impl CliStatement {
    /// The prepared handle, its cursor closed.
    fn take_prepared(&mut self) -> Option<PreparedHandle> {
        match std::mem::replace(&mut self.handle, Handle::Gone) {
            Handle::Prepared(prepared) => Some(prepared),
            Handle::Open(open) => Some(open.into_heads().prepared),
            Handle::Gone => None,
        }
    }

    fn with_prepared<T>(
        &mut self,
        call: impl FnOnce(&mut PreparedHandle) -> Result<T, Error>,
    ) -> Result<T, CliError> {
        if let Handle::Open(_) = self.handle
            && let Some(prepared) = self.take_prepared()
        {
            self.handle = Handle::Prepared(prepared);
        }
        match &mut self.handle {
            Handle::Prepared(prepared) => call(prepared).map_err(|e| CliError::from_odbc(&e)),
            _ => Err(function_sequence_error()),
        }
    }

    /// `SQLNumParams()`.
    pub(crate) fn num_params(&mut self) -> Result<u16, CliError> {
        self.with_prepared(Prepared::num_params)
    }

    /// `SQLDescribeParam()` of a marker (1-based): an invalid number
    /// fails.
    pub(crate) fn describe_param(&mut self, number: u16) -> Result<DataType, CliError> {
        self.with_prepared(|prepared| prepared.describe_param(number))
            .map(|column| column.data_type)
    }

    /// `db2_execute()` with the parameters in order.
    pub(crate) fn execute(&mut self, params: &[Param]) -> Result<(), CliError> {
        let Some(prepared) = self.take_prepared() else {
            return Err(function_sequence_error());
        };
        let inputs: Vec<Box<dyn InputParameter>> = params.iter().map(Param::input).collect();
        self.columns.clear();
        self.row_count = -1;
        self.done = false;
        self.freed = false;
        let built = OpenTryBuilder {
            prepared,
            cursor_builder: |prepared: &mut PreparedHandle| match prepared.execute(&inputs[..]) {
                Ok(Some(cursor)) => Ok(Quiet(Some(cursor))),
                Ok(None) => Err(Run::NoResultSet),
                Err(error) => Err(Run::Failed(CliError::from_odbc(&error))),
            },
        }
        .try_build_or_recover();
        match built {
            Ok(mut open) => {
                let described = open.with_cursor_mut(|quiet| {
                    let cursor = quiet.cursor()?;
                    let count = cursor.num_result_cols()?;
                    let mut columns = Vec::new();
                    for number in 1..=u16::try_from(count).unwrap_or(0) {
                        columns.push(Column {
                            name: cursor.col_name(number)?,
                            kind: Kind::of(&cursor.col_data_type(number)?),
                        });
                    }
                    Ok::<_, Error>((columns, row_count(&mut cursor.as_stmt_ref())))
                });
                self.handle = Handle::Open(open);
                let (columns, rows) = described.map_err(|e| CliError::from_odbc(&e))?;
                self.columns = columns;
                self.row_count = rows;
                Ok(())
            }
            Err((run, heads)) => {
                let mut prepared = heads.prepared;
                let outcome = match run {
                    Run::NoResultSet => {
                        self.row_count = row_count(&mut prepared.as_stmt_ref());
                        Ok(())
                    }
                    Run::Failed(error) => Err(error),
                };
                self.handle = Handle::Prepared(prepared);
                outcome
            }
        }
    }

    /// The columns of the latest execution.
    pub(crate) fn columns(&self) -> &[Column] {
        &self.columns
    }

    /// `db2_num_rows()`.
    pub(crate) fn row_count(&self) -> i64 {
        self.row_count
    }

    /// `db2_free_result()`: the cursor closed.
    pub(crate) fn free(&mut self) {
        if let Some(prepared) = self.take_prepared() {
            self.handle = Handle::Prepared(prepared);
        }
        self.freed = true;
    }

    /// `SQLFetch()` and the row's values: `None` past the last row. A
    /// statement without a result set has no row and no diagnostic
    /// (`Ok(None)` with `no_result_set()`).
    pub(crate) fn fetch(&mut self) -> Result<Option<Vec<Cell>>, CliError> {
        if self.freed {
            return Err(function_sequence_error());
        }
        if self.done {
            return Ok(None);
        }
        let kinds: Vec<Kind> = self.columns.iter().map(|column| column.kind).collect();
        let Handle::Open(open) = &mut self.handle else {
            return Ok(None);
        };
        let fetched = open.with_cursor_mut(|quiet| -> Result<Option<Vec<Cell>>, Error> {
            let Some(mut row) = quiet.cursor()?.next_row()? else {
                return Ok(None);
            };
            let mut cells = Vec::with_capacity(kinds.len());
            for (index, kind) in kinds.iter().enumerate() {
                let number = u16::try_from(index + 1).unwrap_or(u16::MAX);
                let cell = match kind {
                    Kind::Float => {
                        let mut value = Nullable::<f64>::null();
                        row.get_data(number, &mut value)?;
                        value.into_opt().map_or(Cell::Null, Cell::Float)
                    }
                    Kind::Bool => {
                        let mut value = Nullable::<i32>::null();
                        row.get_data(number, &mut value)?;
                        value.into_opt().map_or(Cell::Null, |v| Cell::Bool(v != 0))
                    }
                    Kind::Int | Kind::Text | Kind::Binary | Kind::Blob => {
                        let mut bytes = Vec::new();
                        let not_null = if matches!(kind, Kind::Binary | Kind::Blob) {
                            row.get_binary(number, &mut bytes)?
                        } else {
                            row.get_text(number, &mut bytes)?
                        };
                        if not_null {
                            if *kind != Kind::Blob
                                && let Some(nul) = bytes.iter().position(|&b| b == 0)
                            {
                                bytes.truncate(nul);
                            }
                            match kind {
                                Kind::Int => std::str::from_utf8(&bytes)
                                    .ok()
                                    .and_then(|text| text.trim().parse().ok())
                                    .map_or(Cell::Bytes(bytes), Cell::Int),
                                _ => Cell::Bytes(bytes),
                            }
                        } else {
                            Cell::Null
                        }
                    }
                };
                cells.push(cell);
            }
            Ok(Some(cells))
        });
        match fetched {
            Ok(None) => {
                self.done = true;
                Ok(None)
            }
            Ok(Some(cells)) => Ok(Some(cells)),
            Err(error) => Err(CliError::from_odbc(&error)),
        }
    }

    /// The statement has no result set.
    pub(crate) fn no_result_set(&self) -> bool {
        self.columns.is_empty()
    }
}

/// `SQLFetch()` on a closed cursor: the CLI's `HY010`.
fn function_sequence_error() -> CliError {
    CliError {
        state: "HY010".to_owned(),
        native: -99_999,
        message: "[IBM][CLI Driver] CLI0125E  Function sequence error. SQLSTATE=HY010".to_owned(),
    }
}
