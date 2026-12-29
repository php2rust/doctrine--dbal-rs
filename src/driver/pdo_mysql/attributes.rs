//! The attributes of `new PDO('mysql:...', ..., $driverOptions)` that change
//! how the connection works. TLS (`MYSQL_ATTR_SSL_*`) is with the options of
//! the client, and the attributes that change a result are in
//! `driver/pdo_attributes.rs`.
//!
//! Upstream: none

use std::fs::File;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use futures_util::future::{self, BoxFuture, FutureExt as _};
use futures_util::{StreamExt as _, stream};
use mysql::consts::CapabilityFlags;
use mysql::{Compression, LocalInfileHandler, OptsBuilder};
use mysql_async::InfileData;
use mysql_async::prelude::GlobalHandler;
use php2rs_compatibility_tools::value::path::to_path;
use php2rs_compatibility_tools::value::{PhpArray, Value};

use super::{Inner, statement_error};
use crate::Exception;
use crate::driver::pdo_attributes::{bool_value, driver_option, int_option};

/// `PDO::ATTR_AUTOCOMMIT`.
const AUTOCOMMIT: i64 = 0;
/// `PDO::ATTR_TIMEOUT`.
const TIMEOUT: i64 = 2;
/// `PDO::ATTR_FETCH_TABLE_NAMES`.
const FETCH_TABLE_NAMES: i64 = 14;
/// `PDO::ATTR_EMULATE_PREPARES`.
const EMULATE_PREPARES: i64 = 20;
/// `PDO::MYSQL_ATTR_*`.
const LOCAL_INFILE: i64 = 1001;
const INIT_COMMAND: i64 = 1002;
const COMPRESS: i64 = 1003;
const DIRECT_QUERY: i64 = 1004;
const FOUND_ROWS: i64 = 1005;
const IGNORE_SPACE: i64 = 1006;
const SERVER_PUBLIC_KEY: i64 = 1012;
const MULTI_STATEMENTS: i64 = 1013;
const LOCAL_INFILE_DIRECTORY: i64 = 1015;

/// How a connection runs its statements.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent attributes of PDO"
)]
#[derive(Debug, Clone, Copy)]
pub(super) struct Statements {
    /// `ATTR_EMULATE_PREPARES`: `prepare()` sends nothing, and one
    /// `execute()` can run several statements.
    pub emulated: bool,
    /// `MYSQL_ATTR_MULTI_STATEMENTS`.
    pub several: bool,
    /// `ATTR_FETCH_TABLE_NAMES`: a column is `table.column`.
    pub table_names: bool,
}

/// The attributes that the connection is made with.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent attributes of PDO"
)]
#[derive(Debug)]
pub(super) struct Attributes {
    pub statements: Statements,
    /// What runs after the connection is made.
    pub commands: Vec<String>,
    pub local_infile: LocalInfile,
    timeout: Option<Duration>,
    compress: bool,
    found_rows: bool,
}

impl Attributes {
    /// # Errors
    ///
    /// PDO's `TypeError`, and an exception for
    /// `MYSQL_ATTR_SERVER_PUBLIC_KEY`.
    pub fn new(params: &PhpArray) -> Result<Self, Exception> {
        let bool = |attribute| driver_option(params, attribute).map(bool_value).transpose();
        let is_set = |attribute| int_option(params, attribute).is_some_and(|value| value != 0);
        let text = |attribute| {
            driver_option(params, attribute)
                .and_then(Value::to_php_string)
                .map(|text| text.to_string_lossy().into_owned())
        };
        bool(Inner::ATTR_USE_BUFFERED_QUERY)?;
        if text(SERVER_PUBLIC_KEY).is_some_and(|file| !file.is_empty()) {
            return Err(Exception::new(
                Exception::UNSUPPORTED,
                "PDO::MYSQL_ATTR_SERVER_PUBLIC_KEY",
            ));
        }
        let mut commands = Vec::new();
        if is_set(IGNORE_SPACE) {
            // What the server does for `CLIENT_IGNORE_SPACE`.
            commands.push("SET sql_mode = CONCAT(@@sql_mode, ',IGNORE_SPACE')".to_owned());
        }
        commands.extend(text(INIT_COMMAND).filter(|command| !command.is_empty()));
        if bool(AUTOCOMMIT)? == Some(false) {
            commands.push("SET autocommit = 0".to_owned());
        }
        // `DIRECT_QUERY` is the older name of the same setting.
        let emulated = match bool(DIRECT_QUERY)? {
            Some(direct) => direct,
            None => bool(EMULATE_PREPARES)?.unwrap_or(true),
        };
        Ok(Self {
            statements: Statements {
                emulated,
                several: driver_option(params, MULTI_STATEMENTS).is_none_or(Value::is_truthy),
                table_names: bool(FETCH_TABLE_NAMES)?.unwrap_or_default(),
            },
            commands,
            local_infile: LocalInfile {
                rule: if is_set(LOCAL_INFILE) {
                    Rule::Any
                } else {
                    text(LOCAL_INFILE_DIRECTORY)
                        .filter(|directory| !directory.is_empty())
                        .map_or(Rule::None, |directory| Rule::In(directory.into()))
                },
                failure: Arc::default(),
            },
            timeout: int_option(params, TIMEOUT)
                .and_then(|seconds| u64::try_from(seconds).ok())
                .filter(|seconds| *seconds > 0)
                .map(Duration::from_secs),
            compress: is_set(COMPRESS),
            found_rows: is_set(FOUND_ROWS),
        })
    }

    pub const fn timeout(&self) -> Option<Duration> {
        self.timeout
    }

    /// The options of the blocking client. The server tells it the changes
    /// of the transaction's state
    /// ([`Transaction`](super::transaction::Transaction)).
    pub fn blocking(&self, options: OptsBuilder) -> OptsBuilder {
        let mut capabilities = CapabilityFlags::CLIENT_SESSION_TRACK;
        capabilities.set(CapabilityFlags::CLIENT_FOUND_ROWS, self.found_rows);
        options
            .tcp_connect_timeout(self.timeout)
            .compress(self.compress.then(Compression::default))
            .additional_capabilities(capabilities)
            .local_infile_handler(Some(self.local_infile.blocking()))
    }

    /// The options of the asynchronous client, which has no timeout.
    pub fn asynchronous(&self, options: mysql_async::OptsBuilder) -> mysql_async::OptsBuilder {
        options
            .compression(self.compress.then(mysql_async::Compression::default))
            .client_found_rows(self.found_rows)
            .local_infile_handler(Some(self.local_infile.clone()))
    }
}

/// `mysqlnd`'s error for a file: its number and message.
type Failure = (i64, String);

#[derive(Debug, Clone)]
enum Rule {
    None,
    /// `MYSQL_ATTR_LOCAL_INFILE`.
    Any,
    /// `MYSQL_ATTR_LOCAL_INFILE_DIRECTORY`.
    In(PathBuf),
}

/// The files that `LOAD DATA LOCAL INFILE` may read.
///
/// The server gets an empty file for one that fails, because the clients
/// cannot use the connection after an error of their handler. The failure
/// is kept, and the call that ran the statement throws it.
#[derive(Debug, Clone)]
pub(super) struct LocalInfile {
    rule: Rule,
    failure: Arc<Mutex<Option<Failure>>>,
}

impl LocalInfile {
    /// The error of the last statement's file.
    pub fn failure(&self) -> Option<Exception> {
        let (code, message) = self.kept().take()?;
        Some(statement_error("HY000", code, &message))
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "keeps the state of a lock poisoned by a panic elsewhere: PHP has no locks to poison"
    )]
    fn kept(&self) -> std::sync::MutexGuard<'_, Option<Failure>> {
        self.failure.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn open(&self, name: &[u8]) -> Result<File, Failure> {
        let restricted = |message: &str| (2068, message.to_owned());
        let not_found = || {
            let name = String::from_utf8_lossy(name);
            (7890, format!("Can't find file '{name}'."))
        };
        let path = to_path(name).ok_or_else(not_found)?;
        match &self.rule {
            Rule::None => {
                return Err(restricted(
                    "LOAD DATA LOCAL INFILE is forbidden, check related settings like mysqli.allow_local_infile|mysqli.local_infile_directory or PDO::MYSQL_ATTR_LOCAL_INFILE|PDO::MYSQL_ATTR_LOCAL_INFILE_DIRECTORY",
                ));
            }
            Rule::Any => {}
            Rule::In(directory) => {
                let directory = directory
                    .canonicalize()
                    .ok()
                    .filter(|directory| directory.is_dir())
                    .ok_or_else(|| restricted("cannot open local_infile_directory"))?;
                let real = real_path(&path).filter(|path| path.starts_with(&directory));
                let Some(real) = real else {
                    return Err(restricted(
                        "LOAD DATA LOCAL INFILE DIRECTORY restriction in effect. Unable to open file",
                    ));
                };
                return File::open(real).map_err(|_| not_found());
            }
        }
        File::open(path).map_err(|_| not_found())
    }

    /// The file, or nothing when it fails.
    fn start(&self, name: &[u8]) -> Option<File> {
        match self.open(name) {
            Ok(file) => Some(file),
            Err(failure) => {
                *self.kept() = Some(failure);
                None
            }
        }
    }

    fn stop(&self, error: &io::Error) {
        *self.kept() = Some((2068, format!("Error reading file: {error}")));
    }

    fn blocking(&self) -> LocalInfileHandler {
        let files = self.clone();
        LocalInfileHandler::new(move |name, server| {
            let Some(mut file) = files.start(name) else {
                return Ok(());
            };
            let mut chunk = vec![0; CHUNK];
            loop {
                match file.read(&mut chunk) {
                    Ok(0) => return Ok(()),
                    Ok(length) => io::Write::write_all(server, &chunk[..length])?,
                    Err(error) => {
                        files.stop(&error);
                        return Ok(());
                    }
                }
            }
        })
    }
}

impl GlobalHandler for LocalInfile {
    fn handle(
        &self,
        name: &[u8],
    ) -> BoxFuture<'static, Result<InfileData, mysql_async::LocalInfileError>> {
        let chunks = Chunks {
            file: self.start(name),
            files: self.clone(),
        };
        future::ready(Ok(stream::iter(chunks).boxed())).boxed()
    }
}

const CHUNK: usize = 64 * 1024;

/// The parts of a file, for the asynchronous client.
struct Chunks {
    files: LocalInfile,
    /// `None` after the last part.
    file: Option<File>,
}

impl Iterator for Chunks {
    type Item = io::Result<Bytes>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut chunk = vec![0; CHUNK];
        match self.file.as_mut()?.read(&mut chunk) {
            Ok(0) => self.file = None,
            Ok(length) => {
                chunk.truncate(length);
                return Some(Ok(chunk.into()));
            }
            Err(error) => {
                self.files.stop(&error);
                self.file = None;
            }
        }
        None
    }
}

/// The path without links and `..`. The last name does not have to exist.
fn real_path(path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok().or_else(|| {
        let directory = match path.parent()? {
            parent if parent.as_os_str().is_empty() => Path::new("."),
            parent => parent,
        };
        Some(directory.canonicalize().ok()?.join(path.file_name()?))
    })
}
