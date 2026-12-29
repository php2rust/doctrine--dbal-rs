//! Port of tests/Logging/MiddlewareTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. PHPUnit's stubs are small
//! doubles that return nothing; `Psr\Log\Test\TestLogger` is a logger
//! that keeps its records, and `hasInfo()`/`hasDebug()` compare the
//! message strictly and the context with `==`, as it does.
//!
//! Upstream: doctrine/dbal tests/Logging/MiddlewareTest.php

#![allow(
    clippy::literal_string_with_formatting_args,
    reason = "PSR-3 messages hold {placeholder}s that the logger fills"
)]

use std::sync::{Arc, Mutex};

use php2rs_compatibility_tools::value::vectors::phpunit_equals;
use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};
use php2rs_doctrine_dbal::driver::api::ExceptionConverter;
use php2rs_doctrine_dbal::driver::middleware::Middleware as _;
use php2rs_doctrine_dbal::driver::{
    BoxFuture, Connection, Driver, NativeConnection, PlatformBox, Result as DriverResult, Statement,
};
use php2rs_doctrine_dbal::logging::{Middleware, parameter_type_value};
use php2rs_doctrine_dbal::{Exception, ParameterType, ServerVersionProvider};
use psr_log::{Context, ContextValue, LogLevel, LoggerInterface};

/// `Psr\Log\Test\TestLogger`: the records it got.
#[derive(Default)]
struct TestLogger {
    records: Mutex<Vec<(LogLevel, String, Context)>>,
}

impl LoggerInterface for TestLogger {
    fn log(&self, level: LogLevel, message: &str, context: Context) {
        self.records
            .lock()
            .unwrap()
            .push((level, message.to_owned(), context));
    }
}

/// A context value as PHP holds it.
fn context_value(value: &ContextValue) -> Value {
    match value {
        ContextValue::String(s) => Value::string(s.as_str()),
        ContextValue::Value(v) => v.clone(),
        ContextValue::Exception(e) => Value::string(e.to_string()),
    }
}

impl TestLogger {
    /// `hasRecord($record, $level)`: the message (`===`) and the context
    /// (`==`, compared as arrays).
    fn has_record(&self, level: LogLevel, message: &str, context: &[(&str, Value)]) -> bool {
        let expected = context
            .iter()
            .fold(PhpArray::new(), |mut array, (key, value)| {
                array.insert(*key, value.clone());
                array
            });
        self.records.lock().unwrap().iter().any(|(l, m, c)| {
            let actual = c.iter().fold(PhpArray::new(), |mut array, (key, value)| {
                array.insert(key.as_str(), context_value(value));
                array
            });
            *l == level
                && m == message
                && phpunit_equals(&Value::Array(expected.clone()), &Value::Array(actual))
        })
    }

    /// `hasInfo($record)`.
    fn has_info(&self, message: &str, context: &[(&str, Value)]) -> bool {
        self.has_record(LogLevel::Info, message, context)
    }

    /// `hasDebug($record)`; a string record is the message with any
    /// context.
    fn has_debug(&self, message: &str, context: Option<&[(&str, Value)]>) -> bool {
        match context {
            Some(context) => self.has_record(LogLevel::Debug, message, context),
            None => self
                .records
                .lock()
                .unwrap()
                .iter()
                .any(|(l, m, _)| *l == LogLevel::Debug && m == message),
        }
    }
}

/// `createStub(Statement::class)`.
struct StubStatement;

impl Statement for StubStatement {
    fn bind_value(
        &mut self,
        _param: &Key,
        _value: Value,
        _type: ParameterType,
    ) -> Result<(), Exception> {
        Ok(())
    }

    fn execute(&mut self) -> BoxFuture<'_, Result<Box<dyn DriverResult>, Exception>> {
        Box::pin(async { Ok(Box::new(StubResult) as Box<dyn DriverResult>) })
    }
}

/// `createStub(Result::class)`.
struct StubResult;

impl DriverResult for StubResult {
    fn fetch_numeric(&mut self) -> Result<Option<PhpArray>, Exception> {
        Ok(None)
    }

    fn fetch_associative(&mut self) -> Result<Option<PhpArray>, Exception> {
        Ok(None)
    }

    fn row_count(&self) -> Result<i64, Exception> {
        Ok(0)
    }

    fn column_count(&self) -> Result<usize, Exception> {
        Ok(0)
    }

    fn free(&mut self) {}

    fn class(&self) -> &'static str {
        "Stub_Result"
    }
}

/// `createStub(Connection::class)`.
struct StubConnection;

impl Connection for StubConnection {
    fn prepare<'a>(
        &'a self,
        _sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn Statement>, Exception>> {
        Box::pin(async { Ok(Box::new(StubStatement) as Box<dyn Statement>) })
    }

    fn query<'a>(
        &'a self,
        _sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverResult>, Exception>> {
        Box::pin(async { Ok(Box::new(StubResult) as Box<dyn DriverResult>) })
    }

    fn quote(&self, _value: &[u8]) -> Result<PhpString, Exception> {
        Ok(PhpString::default())
    }

    fn exec<'a>(&'a self, _sql: &'a str) -> BoxFuture<'a, Result<i64, Exception>> {
        Box::pin(async { Ok(0) })
    }

    fn last_insert_id(&self) -> BoxFuture<'_, Result<Value, Exception>> {
        Box::pin(async { Ok(Value::Int(0)) })
    }

    fn begin_transaction(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Box::pin(async { Ok(()) })
    }

    fn commit(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Box::pin(async { Ok(()) })
    }

    fn roll_back(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Box::pin(async { Ok(()) })
    }

    fn get_server_version(&self) -> BoxFuture<'_, Result<String, Exception>> {
        Box::pin(async { Ok(String::new()) })
    }

    fn get_native_connection(&self) -> NativeConnection {
        Arc::new(())
    }
}

/// `createStub(Driver::class)`, whose `connect()` returns the stub
/// connection.
struct StubDriver;

impl Driver for StubDriver {
    fn class(&self) -> &'static str {
        "Stub_Driver"
    }

    fn connect<'a>(
        &'a self,
        _params: &'a PhpArray,
    ) -> BoxFuture<'a, Result<Arc<dyn Connection>, Exception>> {
        Box::pin(async { Ok(Arc::new(StubConnection) as Arc<dyn Connection>) })
    }

    fn get_database_platform<'a>(
        &'a self,
        _version_provider: &'a dyn ServerVersionProvider,
    ) -> BoxFuture<'a, Result<PlatformBox, Exception>> {
        unreachable!("not stubbed")
    }

    fn get_exception_converter(&self) -> Arc<dyn ExceptionConverter> {
        unreachable!("not stubbed")
    }
}

/// `setUp()`: the wrapped driver and the logger.
fn set_up() -> (Arc<dyn Driver>, Arc<TestLogger>) {
    let logger = Arc::new(TestLogger::default());
    let middleware = Middleware::new(Arc::clone(&logger) as Arc<dyn LoggerInterface>);
    (middleware.wrap(Arc::new(StubDriver)), logger)
}

#[tokio::test]
async fn testConnectAndDisconnect() {
    let (driver, logger) = set_up();
    let mut params = PhpArray::new();
    params.insert("user", Value::string("admin"));
    params.insert("password", Value::string("Passw0rd!"));
    drop(driver.connect(&params).await.unwrap());

    let mut expected = PhpArray::new();
    expected.insert("user", Value::string("admin"));
    expected.insert("password", Value::string("<redacted>"));
    assert!(logger.has_info(
        "Connecting with parameters {params}",
        &[("params", Value::Array(expected))]
    ));
}

#[tokio::test]
async fn testQuery() {
    let (driver, logger) = set_up();
    let connection = driver.connect(&PhpArray::new()).await.unwrap();
    connection.query("SELECT 1").await.unwrap();

    assert!(logger.has_debug(
        "Executing query: {sql}",
        Some(&[("sql", Value::string("SELECT 1"))])
    ));
}

#[tokio::test]
async fn testExec() {
    let (driver, logger) = set_up();
    let connection = driver.connect(&PhpArray::new()).await.unwrap();
    connection.exec("DROP DATABASE doctrine").await.unwrap();

    assert!(logger.has_debug(
        "Executing statement: {sql}",
        Some(&[("sql", Value::string("DROP DATABASE doctrine"))])
    ));
}

#[tokio::test]
async fn testBeginCommitRollback() {
    let (driver, logger) = set_up();
    let connection = driver.connect(&PhpArray::new()).await.unwrap();
    connection.begin_transaction().await.unwrap();
    connection.commit().await.unwrap();
    connection.roll_back().await.unwrap();

    assert!(logger.has_debug("Beginning transaction", None));
    assert!(logger.has_debug("Committing transaction", None));
    assert!(logger.has_debug("Rolling back transaction", None));
}

#[tokio::test]
async fn testExecuteStatementWithParameters() {
    let (driver, logger) = set_up();
    let connection = driver.connect(&PhpArray::new()).await.unwrap();
    let mut statement = connection.prepare("SELECT ?, ?").await.unwrap();
    statement
        .bind_value(&Key::Int(1), Value::Int(42), ParameterType::Integer)
        .unwrap();
    statement.execute().await.unwrap();

    let mut params = PhpArray::new();
    params.insert(1, Value::Int(42));
    let mut types = PhpArray::new();
    types.insert(1, parameter_type_value(ParameterType::Integer));
    assert!(logger.has_debug(
        "Executing statement: {sql} (parameters: {params}, types: {types})",
        Some(&[
            ("sql", Value::string("SELECT ?, ?")),
            ("params", Value::Array(params)),
            ("types", Value::Array(types)),
        ])
    ));
}

#[tokio::test]
async fn testExecuteStatementWithNamedParameters() {
    let (driver, logger) = set_up();
    let connection = driver.connect(&PhpArray::new()).await.unwrap();
    let mut statement = connection.prepare("SELECT :value").await.unwrap();
    statement
        .bind_value(
            &Key::from("value"),
            Value::string("Test"),
            ParameterType::String,
        )
        .unwrap();
    statement.execute().await.unwrap();

    let mut params = PhpArray::new();
    params.insert("value", Value::string("Test"));
    let mut types = PhpArray::new();
    types.insert("value", parameter_type_value(ParameterType::String));
    assert!(logger.has_debug(
        "Executing statement: {sql} (parameters: {params}, types: {types})",
        Some(&[
            ("sql", Value::string("SELECT :value")),
            ("params", Value::Array(params)),
            ("types", Value::Array(types)),
        ])
    ));
}
