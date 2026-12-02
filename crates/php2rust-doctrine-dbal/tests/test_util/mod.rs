//! What tests/TestUtil.php gives the functional tests: the connection
//! upstream reads from `phpunit.xml`, here from an environment variable
//! (`SERVERS`). Without one the tests run on `pdo_sqlite` in memory, a
//! fresh database per connection, as upstream does without a
//! configuration. With one (for example `DBAL_TEST_MYSQL_URL=
//! mysql://root:root@127.0.0.1:3306/doctrine_tests`) they run on that
//! server: the first connection of a test binary drops and creates the
//! URL's database (`initializeDatabase()`), and a test holds one lock
//! while it runs, as PHPUnit runs the tests one after the other on the
//! same database.
//!
//! Upstream: none
#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, Ordering};

use php_value::{Key, PhpArray, Value};
use php2rust_doctrine_dbal::schema::AbstractSchemaManager;
use php2rust_doctrine_dbal::tools::DsnParser;
use php2rust_doctrine_dbal::{Configuration, Connection, DriverManager, Exception};
use tokio::sync::{Mutex, MutexGuard};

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
pub const SERVERS: &[Server] = &[Server {
    env: "DBAL_TEST_MYSQL_URL",
    schemes: &[("mysql", "pdo_mysql")],
    feature: "pdo_mysql",
    enabled: cfg!(feature = "pdo_mysql"),
}];

static LOCK: Mutex<()> = Mutex::const_new(());
static INITIALIZED: AtomicBool = AtomicBool::new(false);

/// A test's connection, and the lock it holds on a server's database.
pub struct TestConnection {
    pub connection: Connection,
    _guard: Option<MutexGuard<'static, ()>>,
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

/// `TestUtil::getConnectionParams()`: the first server's, or `pdo_sqlite`
/// in memory.
pub fn get_connection_params() -> PhpArray {
    SERVERS.iter().find_map(server_params).unwrap_or_else(|| {
        let mut params = PhpArray::new();
        params.insert("driver", Value::string("pdo_sqlite"));
        params.insert("memory", Value::Bool(true));
        params
    })
}

/// Whether the tests run on a server (not on `SQLite` in memory).
pub fn on_server() -> bool {
    SERVERS
        .iter()
        .any(|server| std::env::var_os(server.env).is_some())
}

/// `TestUtil::getConnection()` with a configuration.
pub async fn connection_with(configuration: Option<Configuration>) -> TestConnection {
    connect(get_connection_params(), configuration).await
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
        let guard = LOCK.lock().await;
        if !INITIALIZED.load(Ordering::SeqCst) {
            initialize_database(&params).await;
            INITIALIZED.store(true, Ordering::SeqCst);
        }
        Some(guard)
    };
    TestConnection {
        connection: DriverManager::get_connection(params, configuration).unwrap(),
        _guard: guard,
    }
}

fn is_memory(params: &PhpArray) -> bool {
    params
        .get(&Key::from("memory"))
        .is_some_and(Value::is_truthy)
}

/// `initializeDatabase()`: drops and creates the database of the
/// parameters, on a connection without it.
async fn initialize_database(params: &PhpArray) {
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
    let mut params = get_connection_params();
    params.remove(&Key::from("dbname"));
    DriverManager::get_connection(params, None).unwrap()
}
