//! What tests/TestUtil.php gives the functional tests: the connection
//! upstream reads from `phpunit.xml`, here from an environment variable
//! (`SERVERS`). Without one the tests run on `pdo_sqlite` in memory, a
//! fresh database per connection, as upstream does without a
//! configuration (`DBAL_TEST_SQLITE_DRIVER=sqlite3` runs them on the
//! sqlite3 driver instead). With one (for example `DBAL_TEST_MYSQL_URL=
//! mysql://root:root@127.0.0.1:3306/doctrine_tests`) they run on that
//! server: the first connection to a database in the test binary drops
//! and creates it (`initializeDatabase()`), once per database and run, as
//! upstream's `TestUtil` does once per PHPUnit run. All integration tests
//! build as one binary (tests/main.rs), so the lock below is process-wide:
//! a test of any file holds it while it runs, as PHPUnit runs the tests
//! one after the other on the same database, and tests of different files
//! never run on a server's database at the same time.
//!
//! Upstream: none
#![allow(dead_code)]

use std::collections::BTreeSet;

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use php2rs_doctrine_dbal::driver::EnableForeignKeys;
use php2rs_doctrine_dbal::schema::AbstractSchemaManager;
use php2rs_doctrine_dbal::tools::DsnParser;
use php2rs_doctrine_dbal::{Configuration, Connection, DriverManager, Exception};
use tokio::sync::{Mutex, MutexGuard};

use crate::{db2_support, oci_support, pgsql_support, sqlsrv_support};

/// A server the functional tests can run on.
pub struct Server {
    /// The variable that holds the server's URL.
    pub env: &'static str,
    /// The URL schemes of the server, and the driver of each.
    pub schemes: &'static [(&'static str, &'static str)],
    /// The cargo feature of the driver.
    pub feature: &'static str,
    /// Whether this build has the feature.
    pub enabled: bool,
}

/// The servers, in the order they are looked for: the first variable
/// that is set names the server. A server is one more line here.
/// `DBAL_TEST_MYSQL_URL` runs on `pdo_mysql` (`mysql://`), or on mysqli
/// with a `mysqli://` URL (the `mysqli` feature).
pub const SERVERS: &[Server] = &[Server {
    env: "DBAL_TEST_MYSQL_URL",
    schemes: &[("mysql", "pdo_mysql"), ("mysqli", "mysqli")],
    feature: "pdo_mysql",
    enabled: cfg!(feature = "pdo_mysql") || cfg!(feature = "mysqli"),
}];

/// The one lock of the server tests (process-wide), and the databases
/// already dropped and created in this run, by `database_key()`. With
/// `DBAL_TEST_MYSQL_URL` and `DBAL_TEST_PGSQL_URL` both set, each
/// server's database is initialized once.
static LOCK: Mutex<BTreeSet<String>> = Mutex::const_new(BTreeSet::new());

/// A test's connection, and the lock it holds on a server's database.
pub struct TestConnection {
    pub connection: Connection,
    _guard: Option<MutexGuard<'static, BTreeSet<String>>>,
}

/// A connection of its own (`SQLite` in memory): no lock.
impl From<Connection> for TestConnection {
    fn from(connection: Connection) -> Self {
        Self {
            connection,
            _guard: None,
        }
    }
}

impl std::ops::Deref for TestConnection {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.connection
    }
}

/// The connection parameters of a server's URL, or `None` when its
/// variable is not set. A set variable of a driver this build lacks is
/// an error, not a quiet run on `SQLite`.
pub fn server_params(server: &Server) -> Option<PhpArray> {
    let url = std::env::var(server.env).ok()?;
    assert!(
        server.enabled,
        "{} is set, but the {} feature is not enabled: run the tests with --features {}",
        server.env, server.feature, server.feature
    );
    let mut params = DsnParser::new(server.schemes.iter().copied())
        .parse(url.as_bytes())
        .unwrap_or_else(|e| panic!("{}: {e}", server.env));
    if params.get(&Key::from("driver")).is_none() {
        params.insert("driver", Value::string(server.schemes[0].1));
    }
    Some(params)
}

/// The parameters of the first server that is named: `MySQL` (or
/// `MariaDB`), `PostgreSQL`, SQL Server, Oracle or Db2.
fn first_server_params() -> Option<PhpArray> {
    type Params = fn(&str) -> Option<PhpArray>;
    let others: [(&Server, Params); 4] = [
        (&pgsql_support::SERVER, pgsql_support::params),
        (&sqlsrv_support::SERVER, sqlsrv_support::params),
        (&oci_support::SERVER, oci_support::params),
        (&db2_support::SERVER, db2_support::params),
    ];
    SERVERS.iter().find_map(server_params).or_else(|| {
        others
            .into_iter()
            .find(|(server, _)| std::env::var_os(server.env).is_some())
            .and_then(|(server, params)| params(server.env))
    })
}

/// `TestUtil::getConnectionParams()`: the first server's, or `SQLite` in
/// memory on `pdo_sqlite`, or on the driver `DBAL_TEST_SQLITE_DRIVER`
/// names (`sqlite3`; upstream's `db_driver` without `db_host`).
pub fn get_connection_params() -> PhpArray {
    first_server_params().unwrap_or_else(|| {
        let driver =
            std::env::var("DBAL_TEST_SQLITE_DRIVER").unwrap_or_else(|_| "pdo_sqlite".to_owned());
        assert!(
            driver == "pdo_sqlite" || driver == "sqlite3",
            "DBAL_TEST_SQLITE_DRIVER is {driver}: it must be pdo_sqlite or sqlite3"
        );
        let mut params = PhpArray::new();
        params.insert("driver", Value::string(driver.as_str()));
        params.insert("memory", Value::Bool(true));
        params
    })
}

/// Whether the tests run on a server (not on `SQLite` in memory).
pub fn on_server() -> bool {
    first_server_params().is_some()
}

/// `TestUtil::getConnection()` with a configuration.
pub async fn connection_with(configuration: Option<Configuration>) -> TestConnection {
    let params = get_connection_params();
    let configuration = configuration.or_else(|| create_configuration(&params));
    connect(params, configuration).await
}

/// `createConfiguration($driver)`: the `EnableForeignKeys` middleware on
/// `SQLite`, `InitializeSession` on Oracle (`None`: the default configuration).
fn create_configuration(params: &PhpArray) -> Option<Configuration> {
    let Some(Value::String(driver)) = params.get(&Key::from("driver")) else {
        return None;
    };
    match driver.as_bytes() {
        b"pdo_sqlite" | b"sqlite3" => {
            let mut configuration = Configuration::new();
            configuration.set_middlewares(vec![std::sync::Arc::new(EnableForeignKeys)]);
            Some(configuration)
        }
        b"oci8" | b"pdo_oci" => Some(oci_support::configuration()),
        _ => None,
    }
}

/// `TestUtil::getConnection()`: the functional tests' connection.
pub async fn connection() -> TestConnection {
    connection_with(None).await
}

/// A connection with the parameters: on a server, after the lock and the
/// database's initialization.
pub async fn connect(params: PhpArray, configuration: Option<Configuration>) -> TestConnection {
    let guard = if is_memory(&params) {
        None
    } else {
        let mut guard = LOCK.lock().await;
        if guard.insert(database_key(&params)) {
            initialize_database(&params).await;
        }
        Some(guard)
    };
    TestConnection {
        connection: DriverManager::get_connection(params, configuration).unwrap(),
        _guard: guard,
    }
}

/// A connection with the parameters, after the lock but without the
/// database's initialization (the vector tests, which make their own
/// tables).
pub async fn connect_locked(
    params: PhpArray,
    configuration: Option<Configuration>,
) -> TestConnection {
    let guard = LOCK.lock().await;
    TestConnection {
        connection: DriverManager::get_connection(params, configuration).unwrap(),
        _guard: Some(guard),
    }
}

/// The database the parameters name: driver, host, port, socket and
/// database name.
fn database_key(params: &PhpArray) -> String {
    [
        "driver",
        "host",
        "port",
        "unix_socket",
        "dbname",
        "servicename",
        "user",
    ]
    .iter()
    .map(|key| {
        params
            .get(&Key::from(*key))
            .and_then(Value::to_php_string)
            .map_or_default(|value| value.to_string_lossy().into_owned())
    })
    .collect::<Vec<_>>()
    .join("\0")
}

fn is_memory(params: &PhpArray) -> bool {
    params
        .get(&Key::from("memory"))
        .is_some_and(Value::is_truthy)
}

/// Whether the parameters name an Oracle driver (`$platform instanceof
/// OraclePlatform`).
fn is_oracle(params: &PhpArray) -> bool {
    matches!(params.get(&Key::from("driver")), Some(Value::String(driver))
        if driver.as_bytes() == b"oci8" || driver.as_bytes() == b"pdo_oci")
}

/// Whether the parameters name the Db2 driver (`$platform instanceof
/// DB2Platform`).
fn is_db2(params: &PhpArray) -> bool {
    matches!(params.get(&Key::from("driver")), Some(Value::String(driver))
        if driver.as_bytes() == b"ibm_db2")
}

/// `initializeDatabase()` on Db2: the objects of the test user's schema
/// are dropped, the database is kept.
async fn initialize_db2_database(params: &PhpArray) {
    let connection = DriverManager::get_connection(params.clone(), None).unwrap();
    let schema_manager = connection.create_schema_manager().await.unwrap();
    let schema = schema_manager.introspect_schema().await.unwrap();
    schema_manager.drop_schema_objects(&schema).await.unwrap();
    drop(schema_manager);
    connection.close();
}

/// The privileged connection of Oracle (upstream's `tmpdb_*`, as its CI
/// sets them): the user `DBAL_TEST_OCI_PRIVILEGED_USER` (default `system`)
/// with the password `DBAL_TEST_OCI_PRIVILEGED_PASSWORD` (default the test
/// user's).
fn oracle_privileged_params(params: &PhpArray) -> PhpArray {
    let mut privileged = params.clone();
    let user =
        std::env::var("DBAL_TEST_OCI_PRIVILEGED_USER").unwrap_or_else(|_| "system".to_owned());
    privileged.insert("user", Value::string(user.as_str()));
    if let Ok(password) = std::env::var("DBAL_TEST_OCI_PRIVILEGED_PASSWORD") {
        privileged.insert("password", Value::string(password.as_str()));
    }
    privileged
}

/// `initializeDatabase()` on Oracle: the test user (its schema) is dropped
/// and created by the privileged user. Sessions of the test user that this
/// process left open (oci8's shared and persistent connections) are ended
/// first, as `DROP USER` fails for a connected user.
async fn initialize_oracle_database(params: &PhpArray) {
    let Some(Value::String(user)) = params.get(&Key::from("user")).cloned() else {
        panic!("You must have a user configured in your connection.");
    };
    let dbname = user.to_string_lossy().into_owned();
    let connection = DriverManager::get_connection(oracle_privileged_params(params), None).unwrap();
    let sessions = connection
        .fetch_all_numeric(
            "SELECT SID, SERIAL# FROM V$SESSION WHERE USERNAME = UPPER(?)",
            &PhpArray::list([Value::string(dbname.as_str())]),
            &php2rs_doctrine_dbal::ParameterTypes::new(),
        )
        .await
        .unwrap();
    for session in sessions {
        let id = |index: i64| {
            session
                .get(&Key::Int(index))
                .and_then(Value::to_php_string)
                .map_or_else(String::new, |value| value.to_string_lossy().into_owned())
        };
        let _ = connection
            .execute_statement(
                &format!("ALTER SYSTEM KILL SESSION '{},{}' IMMEDIATE", id(0), id(1)),
                &PhpArray::new(),
                &php2rs_doctrine_dbal::ParameterTypes::new(),
            )
            .await;
    }
    let schema_manager = connection.create_schema_manager().await.unwrap();
    match schema_manager.drop_database(&dbname).await {
        Ok(()) => {}
        Err(e) if e.is_instance_of(Exception::DATABASE_OBJECT_NOT_FOUND_EXCEPTION) => {}
        Err(e) => panic!("{e}"),
    }
    schema_manager.create_database(&dbname).await.unwrap();
    drop(schema_manager);
    connection.close();
}

/// `initializeDatabase()`: drops and creates the database of the
/// parameters, on a connection without it.
async fn initialize_database(params: &PhpArray) {
    if is_oracle(params) {
        return initialize_oracle_database(params).await;
    }
    if is_db2(params) {
        return initialize_db2_database(params).await;
    }
    let Some(Value::String(dbname)) = params.get(&Key::from("dbname")).cloned() else {
        panic!("You must have a database configured in your connection.");
    };
    let dbname = dbname.to_string_lossy().into_owned();
    let mut privileged = params.clone();
    privileged.remove(&Key::from("dbname"));
    let connection = DriverManager::get_connection(privileged, None).unwrap();
    let schema_manager = connection.create_schema_manager().await.unwrap();
    match schema_manager.drop_database(&dbname).await {
        Ok(()) => {}
        Err(e) if e.is_instance_of(Exception::DATABASE_OBJECT_NOT_FOUND_EXCEPTION) => {}
        Err(e) => panic!("{e}"),
    }
    schema_manager.create_database(&dbname).await.unwrap();
    drop(schema_manager);
    connection.close();
}

/// The class of the connection's platform (`get_debug_type($platform)`).
pub async fn platform_class(connection: &Connection) -> String {
    connection
        .get_database_platform()
        .await
        .unwrap()
        .class()
        .to_owned()
}

/// The parent of each platform class (by short name), as upstream
/// declares them.
const PLATFORM_PARENTS: &[(&str, &str)] = &[
    ("AbstractMySQLPlatform", "AbstractPlatform"),
    ("DB2Platform", "AbstractPlatform"),
    ("MariaDBPlatform", "AbstractMySQLPlatform"),
    ("MariaDB1052Platform", "MariaDBPlatform"),
    ("MariaDB1060Platform", "MariaDB1052Platform"),
    ("MariaDB1010Platform", "MariaDB1060Platform"),
    ("MariaDB110700Platform", "MariaDB1010Platform"),
    ("MariaDB120300Platform", "MariaDB110700Platform"),
    ("MySQLPlatform", "AbstractMySQLPlatform"),
    ("MySQL80Platform", "MySQLPlatform"),
    ("MySQL84Platform", "MySQL80Platform"),
    ("OraclePlatform", "AbstractPlatform"),
    ("PostgreSQLPlatform", "AbstractPlatform"),
    ("PostgreSQL120Platform", "PostgreSQLPlatform"),
    ("SQLServerPlatform", "AbstractPlatform"),
    ("SQLitePlatform", "AbstractPlatform"),
];

/// `$platform instanceof $class`, by the short class name (for example
/// `"MySQL80Platform"`).
pub async fn instance_of(connection: &Connection, class: &str) -> bool {
    let full = platform_class(connection).await;
    let mut current = full.rsplit('\\').next().unwrap_or(&full).to_owned();
    loop {
        if current == class {
            return true;
        }
        match PLATFORM_PARENTS.iter().find(|(child, _)| *child == current) {
            Some((_, parent)) => current = (*parent).to_owned(),
            None => return false,
        }
    }
}

/// `$platform instanceof SQLitePlatform`.
pub async fn is_sqlite(connection: &Connection) -> bool {
    instance_of(connection, "SQLitePlatform").await
}

/// `$platform instanceof AbstractMySQLPlatform` (`MySQL` and `MariaDB`).
pub async fn is_mysql(connection: &Connection) -> bool {
    instance_of(connection, "AbstractMySQLPlatform").await
}

/// `if ($platform instanceof ...) { self::markTestSkipped($reason); }`:
/// `true` when the test returns early.
pub async fn skip_on(
    connection: &Connection,
    test: &str,
    platforms: &[&str],
    reason: &str,
) -> bool {
    for platform in platforms {
        if instance_of(connection, platform).await {
            mark_test_skipped(test, reason);
            return true;
        }
    }
    false
}

/// `TestUtil::isDriverOneOf(...$names)`.
pub fn is_driver_one_of(names: &[&str]) -> bool {
    let params = get_connection_params();
    let Some(Value::String(driver)) = params.get(&Key::from("driver")) else {
        return false;
    };
    names.contains(&driver.to_string_lossy().as_ref())
}

/// `markTestSkipped($reason)`: a note on stderr; the test returns and
/// passes.
pub fn mark_test_skipped(test: &str, reason: &str) {
    eprintln!("{test}: skipped: {reason}");
}

/// `TestUtil::getPrivilegedConnection()`: the server's parameters
/// without the database.
pub fn get_privileged_connection() -> Connection {
    get_privileged_connection_for(&get_connection_params())
}

/// `TestUtil::getPrivilegedConnection()` for a test on the server of the
/// parameters (one outside `SERVERS`, such as Oracle's): the privileged
/// user's on Oracle, otherwise the same without the database.
pub fn get_privileged_connection_for(params: &PhpArray) -> Connection {
    let mut params = params.clone();
    params.remove(&Key::from("dbname"));
    if is_oracle(&params) {
        params = oracle_privileged_params(&params);
    }
    DriverManager::get_connection(params, None).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(driver: &str, port: i64, dbname: &str) -> PhpArray {
        let mut params = PhpArray::new();
        params.insert("driver", Value::string(driver));
        params.insert("host", Value::string("127.0.0.1"));
        params.insert("port", Value::Int(port));
        params.insert("dbname", Value::string(dbname));
        params
    }

    /// Each server's database is initialized once per run: the key tells
    /// the `MySQL` and `PostgreSQL` databases apart, even with one name.
    #[test]
    fn database_key_per_database() {
        let mysql = params("pdo_mysql", 3306, "doctrine_tests");
        let pgsql = params("pdo_pgsql", 5432, "doctrine_tests");
        assert_eq!(database_key(&mysql), database_key(&mysql.clone()));
        assert_ne!(database_key(&mysql), database_key(&pgsql));
        assert_ne!(
            database_key(&mysql),
            database_key(&params("pdo_mysql", 3306, "other"))
        );

        let mut initialized = BTreeSet::new();
        assert!(initialized.insert(database_key(&mysql)));
        assert!(initialized.insert(database_key(&pgsql)));
        assert!(!initialized.insert(database_key(&mysql)));
    }

    /// The lock is one static of the test binary, so tests of different
    /// files wait for each other: a second lock waits for the first guard.
    #[tokio::test]
    async fn one_process_wide_lock() {
        let guard = LOCK.lock().await;
        assert!(LOCK.try_lock().is_err());
        drop(guard);
    }
}
