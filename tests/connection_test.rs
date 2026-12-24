//! Port of tests/ConnectionTest.php.
//!
//! The PHP test mocks the driver, its connection and `Connection` itself.
//! Here `connection_support::TestDriver` stands for the stubs and mocks: it
//! records the calls its connection, statements and results get, so a
//! test that expects `executeStatement()` to get an SQL and parameters
//! checks what reaches the driver instead (the SQL prepared, each value
//! bound with its binding type, after the type's conversion). An anonymous
//! subclass of `Connection` is a [`ConnectionOverrides`].
//!
//! Upstream: doctrine/dbal tests/ConnectionTest.php

use std::sync::Arc;

use connection_support::{
    Script, TestDriver, array, i, list, named_types, no_types, none, positional_types, s,
};
use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::driver::{BoxFuture, sqlite3};
use php2rs_doctrine_dbal::platforms::OraclePlatform;
use php2rs_doctrine_dbal::schema::{
    AbstractSchemaManager as _, OracleSchemaManager, SchemaManager, SchemaManagerFactory,
};
use php2rs_doctrine_dbal::{
    Configuration, Connection, ConnectionOverrides, ConnectionStandIn, DriverManager, Exception,
    ParameterType, WrapperParameterType,
};

use crate::connection_support;

fn connection_params() -> PhpArray {
    array([
        ("driver", s("pdo_mysql")),
        ("host", s("localhost")),
        ("user", s("root")),
        ("password", s("password")),
        ("port", i(1234)),
    ])
}

fn set_up() -> Connection {
    DriverManager::get_connection(connection_params(), None).unwrap()
}

#[test]
fn testIsConnected() {
    assert!(!set_up().is_connected());
}

#[test]
fn testNoTransactionActiveByDefault() {
    assert!(!set_up().is_transaction_active());
}

#[tokio::test]
async fn testCommitWithNoActiveTransactionThrowsException() {
    let e = set_up().commit().await.unwrap_err();
    assert!(e.is_instance_of(Exception::CONNECTION_EXCEPTION));
}

#[tokio::test]
async fn testRollbackWithNoActiveTransactionThrowsException() {
    let e = set_up().roll_back().await.unwrap_err();
    assert!(e.is_instance_of(Exception::CONNECTION_EXCEPTION));
}

#[test]
fn testSetRollbackOnlyNoActiveTransactionThrowsException() {
    let e = set_up().set_rollback_only().unwrap_err();
    assert!(e.is_instance_of(Exception::CONNECTION_EXCEPTION));
}

#[test]
fn testIsRollbackOnlyNoActiveTransactionThrowsException() {
    let e = set_up().is_rollback_only().unwrap_err();
    assert!(e.is_instance_of(Exception::CONNECTION_EXCEPTION));
}

#[test]
fn testGetDriver() {
    assert_eq!(
        set_up().get_driver().class(),
        "Doctrine\\DBAL\\Driver\\PDO\\MySQL\\Driver"
    );
}

/// `getQueryMethods()`.
#[tokio::test]
async fn testDriverExceptionIsWrapped() {
    for method in ["executeQuery", "executeStatement", "prepare"] {
        let connection = connection_support::sqlite();
        let statement = "MUUHAAAAHAAAA";
        let e = match method {
            "executeQuery" => connection
                .execute_query(statement, &none(), &no_types())
                .await
                .map(drop)
                .unwrap_err(),
            "executeStatement" => connection
                .execute_statement(statement, &none(), &no_types())
                .await
                .map(drop)
                .unwrap_err(),
            _ => connection.prepare(statement).await.map(drop).unwrap_err(),
        };
        assert!(e.is_instance_of("Doctrine\\DBAL\\Exception"), "{method}");
        let message = e.message().to_string_lossy();
        assert!(
            message.contains(
                "An exception occurred while executing a query: SQLSTATE[HY000]: General error: 1 near \"MUUHAAAAHAAAA\""
            ),
            "{method}: {message}"
        );
    }
}

#[test]
fn testIsAutoCommit() {
    assert!(set_up().is_auto_commit());
}

#[tokio::test]
async fn testSetAutoCommit() {
    let connection = set_up();
    connection.set_auto_commit(false).await.unwrap();
    assert!(!connection.is_auto_commit());
}

#[tokio::test]
async fn testConnectStartsTransactionInNoAutoCommitMode() {
    let driver = TestDriver::new(Script::default());
    let conn = driver.connection(none());
    conn.set_auto_commit(false).await.unwrap();
    assert!(!conn.is_transaction_active());
    conn.execute_query("SELECT 1", &none(), &no_types())
        .await
        .unwrap();
    assert!(conn.is_transaction_active());
}

#[tokio::test]
async fn testTransactionIsNotActiveAfterTransactionalInAutoCommitMode() {
    let driver = TestDriver::new(Script::default());
    let conn = driver.connection(none());
    conn.set_auto_commit(true).await.unwrap();
    assert!(!conn.is_transaction_active());
    conn.transactional(async |_connection: &Connection| Ok(()))
        .await
        .unwrap();
    assert!(!conn.is_transaction_active());
}

#[tokio::test]
async fn testTransactionIsActiveAfterTransactionalInNoAutoCommitMode() {
    let driver = TestDriver::new(Script {
        savepoints: true,
        ..Script::default()
    });
    let conn = driver.connection(none());
    conn.set_auto_commit(false).await.unwrap();
    conn.transactional(async |_connection: &Connection| Ok(()))
        .await
        .unwrap();
    assert!(conn.is_transaction_active());
}

#[tokio::test]
async fn testCommitStartsTransactionInNoAutoCommitMode() {
    let driver = TestDriver::new(Script::default());
    let conn = driver.connection(none());
    conn.set_auto_commit(false).await.unwrap();
    conn.execute_query("SELECT 1", &none(), &no_types())
        .await
        .unwrap();
    conn.commit().await.unwrap();
    assert!(conn.is_transaction_active());
}

#[tokio::test]
async fn testBeginTransactionFailureAfterCommitInNoAutoCommitMode() {
    let driver = TestDriver::new(Script {
        begin_failures: vec![2],
        ..Script::default()
    });
    let conn = driver.connection(none());
    conn.set_auto_commit(false).await.unwrap();
    php2rs_doctrine_dbal::ServerVersionProvider::get_server_version(&conn)
        .await
        .unwrap();
    // The RuntimeException is not a driver exception: it goes through.
    let e = conn.commit().await.unwrap_err();
    assert_eq!(e.class(), "RuntimeException");
    assert!(conn.is_transaction_active());
    assert_eq!(driver.calls.count("beginTransaction"), 2);
}

#[tokio::test]
async fn testRollBackStartsTransactionInNoAutoCommitMode() {
    let driver = TestDriver::new(Script::default());
    let conn = driver.connection(none());
    conn.set_auto_commit(false).await.unwrap();
    conn.execute_query("SELECT 1", &none(), &no_types())
        .await
        .unwrap();
    conn.roll_back().await.unwrap();
    assert!(conn.is_transaction_active());
}

#[tokio::test]
async fn testSwitchingAutoCommitModeCommitsAllCurrentTransactions() {
    let driver = TestDriver::new(Script {
        savepoints: true,
        ..Script::default()
    });
    let conn = driver.connection(none());
    conn.begin_transaction().await.unwrap();
    conn.begin_transaction().await.unwrap();
    conn.set_auto_commit(false).await.unwrap();
    assert_eq!(conn.get_transaction_nesting_level(), 1);
    conn.begin_transaction().await.unwrap();
    conn.begin_transaction().await.unwrap();
    conn.set_auto_commit(true).await.unwrap();
    assert!(!conn.is_transaction_active());
}

#[tokio::test]
async fn testEmptyInsert() {
    let driver = TestDriver::new(Script::default());
    let conn = driver.connection(none());
    conn.insert("footable", &none(), &no_types()).await.unwrap();
    assert_eq!(
        driver.calls.all(),
        ["connect", "exec INSERT INTO footable () VALUES ()"]
    );
}

fn named(types: &[(&'static str, &'static str)]) -> php2rs_doctrine_dbal::ParameterTypes {
    named_types(
        types
            .iter()
            .map(|(name, type_)| (*name, WrapperParameterType::from(*type_))),
    )
}

#[tokio::test]
async fn testUpdateWithDifferentColumnsInDataAndIdentifiers() {
    let driver = TestDriver::new(Script::default());
    let conn = driver.connection(none());
    conn.update(
        "TestTable",
        &array([("text", s("some text")), ("is_edited", Value::Bool(true))]),
        &array([("id", i(1)), ("name", s("foo"))]),
        &named(&[
            ("text", "string"),
            ("is_edited", "boolean"),
            ("id", "integer"),
            ("name", "string"),
        ]),
    )
    .await
    .unwrap();
    assert_eq!(
        driver.calls.all(),
        [
            "connect",
            "prepare UPDATE TestTable SET text = ?, is_edited = ? WHERE id = ? AND name = ?",
            "getDatabasePlatform",
            "bind 1 'some text' STRING",
            "bind 2 1 BOOLEAN",
            "bind 3 1 INTEGER",
            "bind 4 'foo' STRING",
            "execute",
        ]
    );
}

#[tokio::test]
async fn testUpdateWithSameColumnInDataAndIdentifiers() {
    let driver = TestDriver::new(Script::default());
    let conn = driver.connection(none());
    conn.update(
        "TestTable",
        &array([("text", s("some text")), ("is_edited", Value::Bool(true))]),
        &array([("id", i(1)), ("is_edited", Value::Bool(false))]),
        &named(&[
            ("text", "string"),
            ("is_edited", "boolean"),
            ("id", "integer"),
        ]),
    )
    .await
    .unwrap();
    assert_eq!(
        driver.calls.all(),
        [
            "connect",
            "prepare UPDATE TestTable SET text = ?, is_edited = ? WHERE id = ? AND is_edited = ?",
            "getDatabasePlatform",
            "bind 1 'some text' STRING",
            "bind 2 1 BOOLEAN",
            "bind 3 1 INTEGER",
            "bind 4 0 BOOLEAN",
            "execute",
        ]
    );
}

#[tokio::test]
async fn testUpdateWithIsNull() {
    let driver = TestDriver::new(Script::default());
    let conn = driver.connection(none());
    conn.update(
        "TestTable",
        &array([("text", s("some text")), ("is_edited", Value::Null)]),
        &array([("id", Value::Null), ("name", s("foo"))]),
        &named(&[
            ("text", "string"),
            ("is_edited", "boolean"),
            ("id", "integer"),
            ("name", "string"),
        ]),
    )
    .await
    .unwrap();
    assert_eq!(
        driver.calls.all(),
        [
            "connect",
            "prepare UPDATE TestTable SET text = ?, is_edited = ? WHERE id IS NULL AND name = ?",
            "getDatabasePlatform",
            "bind 1 'some text' STRING",
            "bind 2 null BOOLEAN",
            "bind 3 'foo' STRING",
            "execute",
        ]
    );
}

#[tokio::test]
async fn testDeleteWithIsNull() {
    let driver = TestDriver::new(Script::default());
    let conn = driver.connection(none());
    conn.delete(
        "TestTable",
        &array([("id", Value::Null), ("name", s("foo"))]),
        &named(&[("id", "integer"), ("name", "string")]),
    )
    .await
    .unwrap();
    assert_eq!(
        driver.calls.all(),
        [
            "connect",
            "prepare DELETE FROM TestTable WHERE id IS NULL AND name = ?",
            "getDatabasePlatform",
            "bind 1 'foo' STRING",
            "execute",
        ]
    );
}

/// `fetchModeProvider()`: each fetch method gives what the result gives,
/// and the query reaches the driver with its parameter.
#[tokio::test]
async fn testFetch() {
    let query = "SELECT * FROM foo WHERE bar = ?";
    let params = list([i(666)]);
    let types = positional_types([ParameterType::Integer.into()]);
    let rows = || vec![vec![("foo", s("bar"))], vec![("foo", s("baz"))]];
    let row = |value: &str| array([("foo", s(value))]);
    for method in [
        "numeric",
        "associative",
        "one",
        "all-numeric",
        "all-associative",
        "first-column",
    ] {
        let driver = TestDriver::new(Script {
            rows: rows(),
            ..Script::default()
        });
        let conn = driver.connection(none());
        let actual = match method {
            "numeric" => {
                let result = conn.fetch_numeric(query, &params, &types).await.unwrap();
                assert_eq!(result, Some(list([s("bar")])));
                continue_with(&driver)
            }
            "associative" => {
                let result = conn
                    .fetch_associative(query, &params, &types)
                    .await
                    .unwrap();
                assert_eq!(result, Some(row("bar")));
                continue_with(&driver)
            }
            "one" => {
                let result = conn.fetch_one(query, &params, &types).await.unwrap();
                assert_eq!(result, Some(s("bar")));
                continue_with(&driver)
            }
            "all-numeric" => {
                let result = conn
                    .fetch_all_numeric(query, &params, &types)
                    .await
                    .unwrap();
                assert_eq!(result, vec![list([s("bar")]), list([s("baz")])]);
                continue_with(&driver)
            }
            "all-associative" => {
                let result = conn
                    .fetch_all_associative(query, &params, &types)
                    .await
                    .unwrap();
                assert_eq!(result, vec![row("bar"), row("baz")]);
                continue_with(&driver)
            }
            _ => {
                let result = conn
                    .fetch_first_column(query, &params, &types)
                    .await
                    .unwrap();
                assert_eq!(result, vec![s("bar"), s("baz")]);
                continue_with(&driver)
            }
        };
        assert_eq!(
            actual,
            [
                "connect",
                "prepare SELECT * FROM foo WHERE bar = ?",
                "bind 1 666 INTEGER",
                "execute",
            ],
            "{method}"
        );
    }
}

fn continue_with(driver: &TestDriver) -> Vec<String> {
    driver.calls.all()
}

#[tokio::test]
async fn testCallConnectOnce() {
    let driver = TestDriver::new(Script::default());
    let conn = driver.connection(none());
    conn.execute_query("SELECT 1", &none(), &no_types())
        .await
        .unwrap();
    conn.execute_query("SELECT 2", &none(), &no_types())
        .await
        .unwrap();
    assert_eq!(driver.calls.count("connect"), 1);
}

#[tokio::test]
async fn testPlatformDetectionTriggersConnectionIfRequiredByTheDriver() {
    let driver = TestDriver::new(Script {
        server_version: "6.6.6".to_owned(),
        platform_reads_version: true,
        ..Script::default()
    });
    let connection = driver.connection(none());
    let platform = connection.get_database_platform().await.unwrap();
    assert_eq!(platform.class(), "Mock_AbstractPlatform");
    assert_eq!(
        driver.calls.all(),
        ["connect", "getServerVersion", "getDatabasePlatform 6.6.6"]
    );
}

#[tokio::test]
async fn testPlatformDetectionDoesNotTriggerConnectionIfNotRequiredByTheDriver() {
    let driver = TestDriver::new(Script::default());
    let connection = driver.connection(none());
    let platform = connection.get_database_platform().await.unwrap();
    assert_eq!(platform.class(), "Mock_AbstractPlatform");
    assert_eq!(driver.calls.all(), ["getDatabasePlatform"]);
}

#[tokio::test]
async fn testPlatformDetectionFetchedFromParameters() {
    let driver = TestDriver::new(Script {
        platform_reads_version: true,
        ..Script::default()
    });
    let connection = driver.connection(array([("serverVersion", s("8.0"))]));
    connection.get_database_platform().await.unwrap();
    assert_eq!(driver.calls.all(), ["getDatabasePlatform 8.0"]);
}

#[tokio::test]
async fn testPlatformDetectionFetchedFromPrimaryReplicaParameters() {
    let driver = TestDriver::new(Script {
        platform_reads_version: true,
        ..Script::default()
    });
    let connection = driver.connection(array([(
        "primary",
        Value::Array(array([("serverVersion", s("8.0"))])),
    )]));
    connection.get_database_platform().await.unwrap();
    assert_eq!(driver.calls.all(), ["getDatabasePlatform 8.0"]);
}

/// The PHP test overrides `rollBack()` in a subclass; here the driver
/// connection's rollback throws the `ConnectionException`, which is not a
/// driver exception and goes through `Connection::rollBack()` as it is.
#[tokio::test]
async fn testItPreservesTheOriginalExceptionOnRollbackFailure() {
    let driver = TestDriver::new(Script {
        rollback_error: Some(Exception::new(
            Exception::CONNECTION_EXCEPTION,
            "Rollback exception",
        )),
        ..Script::default()
    });
    let connection = driver.connection(array([("memory", Value::Bool(true))]));
    let e = connection
        .transactional(async |_connection: &Connection| -> Result<(), Exception> {
            Err(Exception::new(
                Exception::CONNECTION_EXCEPTION,
                "Original exception",
            ))
        })
        .await
        .unwrap_err();
    assert!(e.is_instance_of(Exception::CONNECTION_EXCEPTION));
    assert_eq!(e.message().as_bytes(), b"Rollback exception");
    let previous = e.previous().unwrap();
    assert_eq!(previous.message().as_bytes(), b"Original exception");
}

/// A pool that records the keys it is asked for and the items it saves,
/// and gives every key the hit of the PHP test's item stub
/// (`['realKey' => [[], []]]`).
#[derive(Debug, Default)]
struct RecordingPool {
    keys: std::sync::Mutex<Vec<String>>,
    saved: std::sync::Mutex<Vec<php2rs_doctrine_dbal::cache::CacheItem>>,
}

impl php2rs_doctrine_dbal::cache::CacheItemPool for RecordingPool {
    fn get_item(
        &self,
        key: &str,
    ) -> Result<php2rs_doctrine_dbal::cache::CacheItem, php_value::Thrown> {
        use php2rs_doctrine_dbal::cache::{CacheItem, PoolValue};
        self.keys.lock().unwrap().push(key.to_owned());
        let mut value = PhpArray::new();
        value.insert(
            "realKey",
            Value::Array(list([Value::Array(none()), Value::Array(none())])),
        );
        Ok(CacheItem::new(
            key,
            Some(PoolValue::Value(Value::Array(value))),
        ))
    }

    fn get_items(
        &self,
        keys: &[String],
    ) -> Result<Vec<php2rs_doctrine_dbal::cache::CacheItem>, php_value::Thrown> {
        keys.iter().map(|key| self.get_item(key)).collect()
    }

    fn has_item(&self, _key: &str) -> Result<bool, php_value::Thrown> {
        Ok(true)
    }

    fn clear(&self, _prefix: &str) -> bool {
        true
    }

    fn delete_item(&self, _key: &str) -> Result<bool, php_value::Thrown> {
        Ok(true)
    }

    fn save(&self, item: php2rs_doctrine_dbal::cache::CacheItem) -> bool {
        self.saved.lock().unwrap().push(item);
        true
    }
}

/// The PHP test mocks `QueryCacheProfile` and expects `generateCacheKeys()`
/// to get the connection parameters without the password. The profile is
/// a final value here: it has the key `cacheKey`, and the test checks that
/// the pool is asked for that key and that the result is saved under the
/// real key generated from the parameters without the password.
#[tokio::test]
async fn testConnectionParamsArePassedToTheQueryCacheProfileInExecuteCacheQuery() {
    use php2rs_doctrine_dbal::cache::{CacheItemPool, PoolValue, QueryCacheProfile};

    let result_cache_mock = std::sync::Arc::new(RecordingPool::default());

    let query = "SELECT * FROM foo WHERE bar = ?";
    let params = list([i(666)]);
    let types = positional_types([WrapperParameterType::Parameter(ParameterType::Integer)]);

    let pool: std::sync::Arc<dyn CacheItemPool> = result_cache_mock.clone();
    let query_cache_profile = QueryCacheProfile::new(0, Some("cacheKey".to_owned()), Some(pool));

    let mut expected_connection_params = connection_params();
    expected_connection_params.remove(&php_value::Key::from("password"));

    let driver = TestDriver::new(Script::default());
    driver
        .connection(connection_params())
        .execute_cache_query(query, &params, &types, &query_cache_profile)
        .await
        .unwrap();

    assert!(!result_cache_mock.keys.lock().unwrap().is_empty());
    assert!(
        result_cache_mock
            .keys
            .lock()
            .unwrap()
            .iter()
            .all(|key| key == "cacheKey")
    );
    let (_, real_key) = query_cache_profile.generate_cache_keys(
        query,
        &params,
        &types,
        &expected_connection_params,
    );
    let saved = result_cache_mock.saved.lock().unwrap();
    let Some(PoolValue::Results(results)) = saved[0].get() else {
        panic!("the result is not saved");
    };
    assert!(
        results
            .iter()
            .any(|(key, _)| *key == php_value::Key::from(real_key.clone()))
    );
}

/// The mock of `SchemaManagerFactory`: it counts its calls and returns
/// its own schema manager (the stub), an `OracleSchemaManager` on its own
/// platform, which the default factory would not give for `sqlite3`.
struct CountingSchemaManagerFactory {
    calls: std::sync::atomic::AtomicUsize,
    platform: OraclePlatform,
}

impl SchemaManagerFactory for CountingSchemaManagerFactory {
    fn create_schema_manager<'c>(
        &'c self,
        connection: &'c Connection,
    ) -> BoxFuture<'c, Result<SchemaManager<'c>, Exception>> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Box::pin(async move { Ok(OracleSchemaManager::new(connection, &self.platform).into()) })
    }
}

#[tokio::test]
async fn testCustomSchemaManagerFactory() {
    let factory = Arc::new(CountingSchemaManagerFactory {
        calls: std::sync::atomic::AtomicUsize::new(0),
        platform: OraclePlatform::new(),
    });

    let mut configuration = Configuration::new();
    configuration.set_schema_manager_factory(factory.clone());

    let connection = DriverManager::get_connection(
        array([("driver", s("sqlite3")), ("memory", Value::Bool(true))]),
        Some(configuration),
    )
    .unwrap();
    let schema_manager = connection.create_schema_manager().await.unwrap();

    // $factory->expects(self::once())->method('createSchemaManager')
    assert_eq!(1, factory.calls.load(std::sync::atomic::Ordering::SeqCst));
    // assertSame($schemaManager, $connection->createSchemaManager())
    assert!(matches!(schema_manager, SchemaManager::Oracle(_)));
    assert!(std::ptr::addr_eq(
        schema_manager.platform(),
        &raw const factory.platform
    ));
}

#[tokio::test]
async fn testDefaultSchemaManagerFactory() {
    let connection = DriverManager::get_connection(
        array([("driver", s("sqlite3")), ("memory", Value::Bool(true))]),
        None,
    )
    .unwrap();
    // assertInstanceOf(SQLiteSchemaManager::class, ...)
    assert!(matches!(
        connection.create_schema_manager().await.unwrap(),
        php2rs_doctrine_dbal::schema::SchemaManager::SQLite(_)
    ));
}

/// `new class (...) extends Connection` with its own `commit()` and
/// `rollBack()`.
struct FailingCommit;

impl ConnectionOverrides for FailingCommit {
    fn commit<'a>(
        &'a self,
        _connection: &'a Connection,
    ) -> Option<BoxFuture<'a, Result<(), Exception>>> {
        Some(Box::pin(std::future::ready(Err(Exception::new(
            "Exception",
            "Fail before touching the db",
        )))))
    }

    fn roll_back<'a>(
        &'a self,
        _connection: &'a Connection,
    ) -> Option<BoxFuture<'a, Result<(), Exception>>> {
        Some(Box::pin(std::future::ready(Err(Exception::new(
            "Exception",
            "Rollback got triggered",
        )))))
    }
}

#[tokio::test]
async fn testItFailsDuringCommitBeforeTouchingDb() {
    let connection = Connection::with_overrides(
        array([("memory", Value::Bool(true))]),
        Arc::new(sqlite3::Driver::new()),
        None,
        Arc::new(FailingCommit),
    );

    let e = connection
        .transactional(async |_connection: &Connection| Ok(()))
        .await
        .unwrap_err();
    assert_eq!("Rollback got triggered", e.message().to_string_lossy());
}

/// `quote()` connects when nothing has yet, also from synchronous code
/// (the port's own test).
#[test]
fn quote_connects_lazily() {
    let connection = connection_support::sqlite();
    assert!(!connection.is_connected());

    let quoted = ConnectionStandIn::quote(&connection, "it's").unwrap();

    assert_eq!("'it''s'", quoted);
    assert!(connection.is_connected());
}

/// A connection that fails gives its exception, as in PHP.
#[test]
fn quote_gives_the_connection_exception() {
    let connection = Connection::new(
        array([("path", s("/nonexistent/dir/db.sqlite"))]),
        Arc::new(sqlite3::Driver::new()),
        None,
    );

    let e = ConnectionStandIn::quote(&connection, "x").unwrap_err();

    assert!(e.class().ends_with("ConnectionException"), "{}", e.class());
}
