//! The test doubles of the connection tests: a driver that records the
//! calls it gets (PHPUnit's `createStub(Driver::class)` and mocks), and the
//! connection helpers of the functional tests. On `SQLite` their tables
//! and SQL are the ones PHP built (recorded); on another platform (a
//! server named in `test_util`) that platform builds them.
//!
//! Upstream: none
#![allow(dead_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers; a panic is a test failure"
)]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};
use php2rs_doctrine_dbal::cache::ArrayResult;
use php2rs_doctrine_dbal::driver::api::ExceptionConverter;
use php2rs_doctrine_dbal::driver::{
    BoxFuture, Connection as DriverConnection, Driver, PlatformBox, Result as DriverResult,
    Statement as DriverStatement,
};
use php2rs_doctrine_dbal::platforms::{AbstractPlatform, TrimMode};
use php2rs_doctrine_dbal::schema::{Column, Index, IndexType, PrimaryKeyConstraint, Table};
use php2rs_doctrine_dbal::types::Types;
use php2rs_doctrine_dbal::{
    Connection, DriverManager, Exception, ParameterType, ParameterTypes, Query,
    ServerVersionProvider, TransactionIsolationLevel, WrapperParameterType,
};

use crate::schema_manager_support;

/// The calls a [`TestDriver`] got, in order.
#[derive(Debug, Default)]
pub struct Calls(Mutex<Vec<String>>);

impl Calls {
    pub fn push(&self, call: impl Into<String>) {
        self.0.lock().unwrap().push(call.into());
    }

    pub fn all(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }

    pub fn count(&self, call: &str) -> usize {
        self.all().iter().filter(|c| c.as_str() == call).count()
    }
}

/// What the doubles answer.
#[derive(Debug, Clone, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent answers of the test doubles"
)]
pub struct Script {
    /// `supportsSavepoints()` of the platform (a stub's `false` by
    /// default).
    pub savepoints: bool,
    /// The rows (column name, value) every query gives.
    pub rows: Vec<Vec<(&'static str, Value)>>,
    /// `getServerVersion()` of the driver connection.
    pub server_version: String,
    /// The driver's `getDatabasePlatform()` asks the version provider.
    pub platform_reads_version: bool,
    /// The `beginTransaction()` calls (1-based) that throw a
    /// `RuntimeException`.
    pub begin_failures: Vec<usize>,
    /// What `commit()` and `rollBack()` of the driver connection throw.
    pub commit_error: Option<Exception>,
    pub rollback_error: Option<Exception>,
    /// What every query gives instead of `rows`: an `ArrayResult` (a
    /// mock's `willReturnCallback(fn () => new ArrayResult(...))`).
    pub array_result: Option<ArrayResult>,
    /// What `exec()` of the driver connection gives (a mock's
    /// `executeStatement()->willReturn(...)`).
    pub affected_rows: i64,
}

/// A driver whose connection, statements and results record their calls.
pub struct TestDriver {
    pub calls: Arc<Calls>,
    script: Script,
    begins: Arc<AtomicUsize>,
}

impl TestDriver {
    pub fn new(script: Script) -> Arc<Self> {
        Arc::new(Self {
            calls: Arc::new(Calls::default()),
            script,
            begins: Arc::new(AtomicUsize::new(0)),
        })
    }

    /// `new Connection($params, $driver)` over this driver.
    pub fn connection(self: &Arc<Self>, params: PhpArray) -> Connection {
        Connection::new(params, self.clone(), None)
    }
}

/// The platform of the doubles: `createStub(AbstractPlatform::class)`, its
/// strings empty, with `supportsSavepoints()` as configured.
#[derive(Debug)]
pub struct TestPlatform {
    savepoints: bool,
}

macro_rules! declarations {
    ($($name:ident),*) => {
        $(
            fn $name(&self, _column: &PhpArray) -> Result<PhpString, Exception> {
                Ok(PhpString::from(""))
            }
        )*
    };
}

impl AbstractPlatform for TestPlatform {
    fn class(&self) -> &'static str {
        "Mock_AbstractPlatform"
    }

    declarations!(
        get_boolean_type_declaration_sql,
        get_integer_type_declaration_sql,
        get_big_int_type_declaration_sql,
        get_small_int_type_declaration_sql,
        get_clob_type_declaration_sql,
        get_blob_type_declaration_sql,
        get_date_time_type_declaration_sql,
        get_date_type_declaration_sql,
        get_time_type_declaration_sql
    );

    fn get_current_database_expression(&self) -> Result<String, php2rs_doctrine_dbal::Exception> {
        Ok(String::new())
    }

    fn get_set_transaction_isolation_sql(
        &self,
        _level: TransactionIsolationLevel,
    ) -> Result<String, php2rs_doctrine_dbal::Exception> {
        Ok(String::new())
    }

    fn supports_savepoints(&self) -> bool {
        self.savepoints
    }

    fn create_save_point(&self, _savepoint: &str) -> String {
        String::new()
    }

    fn release_save_point(&self, _savepoint: &str) -> String {
        String::new()
    }

    fn rollback_save_point(&self, _savepoint: &str) -> String {
        String::new()
    }
}

/// Wraps every driver exception in a `DriverException`.
struct TestConverter;

impl ExceptionConverter for TestConverter {
    fn convert(&self, exception: Exception, query: Option<Query>) -> Exception {
        Exception::driver_exception(Exception::DRIVER_EXCEPTION, exception, query)
    }
}

impl Driver for TestDriver {
    fn class(&self) -> &'static str {
        "Mock_Driver"
    }

    fn connect<'a>(
        &'a self,
        _params: &'a PhpArray,
    ) -> BoxFuture<'a, Result<Arc<dyn DriverConnection>, Exception>> {
        Box::pin(async move {
            self.calls.push("connect");
            let connection: Arc<dyn DriverConnection> = Arc::new(TestConnection {
                calls: self.calls.clone(),
                script: self.script.clone(),
                begins: self.begins.clone(),
            });
            Ok(connection)
        })
    }

    fn get_database_platform<'a>(
        &'a self,
        version_provider: &'a dyn ServerVersionProvider,
    ) -> BoxFuture<'a, Result<PlatformBox, Exception>> {
        Box::pin(async move {
            if self.script.platform_reads_version {
                let version = version_provider.get_server_version().await?;
                self.calls.push(format!("getDatabasePlatform {version}"));
            } else {
                self.calls.push("getDatabasePlatform");
            }
            let platform: PlatformBox = Box::new(TestPlatform {
                savepoints: self.script.savepoints,
            });
            Ok(platform)
        })
    }

    fn get_exception_converter(&self) -> Arc<dyn ExceptionConverter> {
        Arc::new(TestConverter)
    }
}

struct TestConnection {
    calls: Arc<Calls>,
    script: Script,
    begins: Arc<AtomicUsize>,
}

impl TestConnection {
    fn result(&self) -> Box<dyn DriverResult> {
        if let Some(result) = &self.script.array_result {
            return Box::new(result.clone());
        }
        Box::new(TestResult {
            rows: self.script.rows.iter().cloned().collect(),
            columns: self.script.rows.first().map_or(0, Vec::len),
            names: self
                .script
                .rows
                .first()
                .map_or_default(|row| row.iter().map(|(name, _)| *name).collect()),
        })
    }
}

impl DriverConnection for TestConnection {
    fn prepare<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverStatement>, Exception>> {
        Box::pin(async move {
            self.calls.push(format!("prepare {sql}"));
            let statement: Box<dyn DriverStatement> = Box::new(TestStatement {
                calls: self.calls.clone(),
                result: Some(self.result()),
            });
            Ok(statement)
        })
    }

    fn query<'a>(
        &'a self,
        sql: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn DriverResult>, Exception>> {
        Box::pin(async move {
            self.calls.push(format!("query {sql}"));
            Ok(self.result())
        })
    }

    fn quote(&self, value: &[u8]) -> Result<PhpString, Exception> {
        let mut quoted = b"'".to_vec();
        quoted.extend_from_slice(value);
        quoted.push(b'\'');
        Ok(PhpString::from(quoted))
    }

    fn exec<'a>(&'a self, sql: &'a str) -> BoxFuture<'a, Result<i64, Exception>> {
        Box::pin(async move {
            self.calls.push(format!("exec {sql}"));
            Ok(self.script.affected_rows)
        })
    }

    fn last_insert_id(&self) -> BoxFuture<'_, Result<Value, Exception>> {
        Box::pin(async move { Ok(Value::string("0")) })
    }

    fn begin_transaction(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Box::pin(async move {
            let call = self.begins.fetch_add(1, Ordering::SeqCst) + 1;
            self.calls.push("beginTransaction");
            if self.script.begin_failures.contains(&call) {
                return Err(Exception::new("RuntimeException", ""));
            }
            Ok(())
        })
    }

    fn commit(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Box::pin(async move {
            self.calls.push("commit");
            self.script.commit_error.clone().map_or(Ok(()), Err)
        })
    }

    fn roll_back(&self) -> BoxFuture<'_, Result<(), Exception>> {
        Box::pin(async move {
            self.calls.push("rollBack");
            self.script.rollback_error.clone().map_or(Ok(()), Err)
        })
    }

    fn get_server_version(&self) -> BoxFuture<'_, Result<String, Exception>> {
        Box::pin(async move {
            self.calls.push("getServerVersion");
            Ok(self.script.server_version.clone())
        })
    }

    fn get_native_connection(&self) -> php2rs_doctrine_dbal::driver::NativeConnection {
        self.calls.push("getNativeConnection");
        Arc::new(())
    }
}

struct TestStatement {
    calls: Arc<Calls>,
    result: Option<Box<dyn DriverResult>>,
}

/// A value as the calls show it.
pub fn show(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => format!("{f:?}"),
        Value::String(s) => format!("'{}'", s.to_string_lossy()),
        other => format!("{other:?}"),
    }
}

impl DriverStatement for TestStatement {
    fn bind_value(
        &mut self,
        param: &Key,
        value: Value,
        r#type: ParameterType,
    ) -> Result<(), Exception> {
        let param = match param {
            Key::Int(i) => i.to_string(),
            Key::Str(s) => s.to_string_lossy().into_owned(),
        };
        self.calls
            .push(format!("bind {param} {} {}", show(&value), r#type.name()));
        Ok(())
    }

    fn execute(&mut self) -> BoxFuture<'_, Result<Box<dyn DriverResult>, Exception>> {
        Box::pin(async move {
            self.calls.push("execute");
            self.result
                .take()
                .ok_or_else(|| Exception::new(Exception::UNSUPPORTED, "executed twice"))
        })
    }
}

struct TestResult {
    rows: VecDeque<Vec<(&'static str, Value)>>,
    columns: usize,
    /// The column names, from the first row.
    names: Vec<&'static str>,
}

impl DriverResult for TestResult {
    fn fetch_numeric(&mut self) -> Result<Option<PhpArray>, Exception> {
        Ok(self
            .rows
            .pop_front()
            .map(|row| PhpArray::list(row.into_iter().map(|(_, value)| value))))
    }

    fn fetch_associative(&mut self) -> Result<Option<PhpArray>, Exception> {
        Ok(self.rows.pop_front().map(|row| {
            let mut array = PhpArray::new();
            for (name, value) in row {
                array.insert(name, value);
            }
            array
        }))
    }

    fn row_count(&self) -> Result<i64, Exception> {
        Ok(0)
    }

    fn column_count(&self) -> Result<usize, Exception> {
        Ok(self.columns)
    }

    fn free(&mut self) {
        self.rows.clear();
    }

    fn get_column_name(&self, index: i64) -> Option<Result<PhpString, Exception>> {
        let name = usize::try_from(index)
            .ok()
            .and_then(|index| self.names.get(index));
        Some(
            name.map(|name| PhpString::from(*name))
                .ok_or_else(|| Exception::invalid_column_index(index, None)),
        )
    }

    fn class(&self) -> &'static str {
        "Mock_Result"
    }
}

/// An array from pairs.
pub fn array<K: Into<Key>>(pairs: impl IntoIterator<Item = (K, Value)>) -> PhpArray {
    let mut array = PhpArray::new();
    for (key, value) in pairs {
        array.insert(key, value);
    }
    array
}

/// A list.
pub fn list(values: impl IntoIterator<Item = Value>) -> PhpArray {
    PhpArray::list(values)
}

/// No parameters.
pub fn none() -> PhpArray {
    PhpArray::new()
}

/// No types.
pub fn no_types() -> ParameterTypes {
    ParameterTypes::new()
}

/// Types by position.
pub fn positional_types(types: impl IntoIterator<Item = WrapperParameterType>) -> ParameterTypes {
    types
        .into_iter()
        .zip(0_i64..)
        .map(|(type_, index)| (Key::Int(index), type_))
        .collect()
}

/// Types by name.
pub fn named_types<'a>(
    types: impl IntoIterator<Item = (&'a str, WrapperParameterType)>,
) -> ParameterTypes {
    types
        .into_iter()
        .map(|(name, type_)| (Key::from(name), type_))
        .collect()
}

pub fn s(text: &str) -> Value {
    Value::string(text)
}

pub fn i(value: i64) -> Value {
    Value::Int(value)
}

/// `DriverManager::getConnection(['driver' => 'pdo_sqlite', 'memory' =>
/// true])`, the functional tests' connection.
pub fn sqlite() -> Connection {
    DriverManager::get_connection(
        array([("driver", s("pdo_sqlite")), ("memory", Value::Bool(true))]),
        None,
    )
    .unwrap()
}

/// A current-thread runtime for one test.
pub fn run<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

/// tests/data/connection.json (`scripts/record.sh dbal-connection`).
pub fn data() -> &'static serde_json::Value {
    static DATA: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/connection.json"
        ))
        .expect("tests/data/connection.json (scripts/record.sh dbal-connection)");
        serde_json::from_str(&text).expect("valid JSON")
    })
}

/// A recorded base64 string as text.
pub fn text(json: &serde_json::Value) -> String {
    let bytes = php2rs_compatibility_tools::value::vectors::base64(json.as_str().expect("base64"))
        .expect("base64");
    String::from_utf8(bytes).expect("UTF-8")
}

/// The SQL that `SQLitePlatform` builds for `name` (recorded).
pub fn sql(name: &str) -> String {
    text(&data()["sql"][name])
}

/// The DDL of a functional test's table, as the schema manager creates it
/// on `pdo_sqlite` (recorded); `sqlite_sequence` is `SQLite`'s own.
pub fn ddl(table: &str) -> Vec<String> {
    data()["ddl"][table]
        .as_array()
        .unwrap_or_else(|| panic!("no DDL for {table}"))
        .iter()
        .map(text)
        .filter(|sql| !sql.starts_with("CREATE TABLE sqlite_sequence"))
        .collect()
}

/// `dropAndCreateTable()`: the table from its recorded DDL on `SQLite`,
/// from its definition on another platform.
pub async fn drop_and_create_table(connection: &Connection, table: &str) {
    if is_sqlite(connection.get_database_platform().await.unwrap()) {
        connection
            .execute_statement(
                &format!("DROP TABLE IF EXISTS {table}"),
                &none(),
                &no_types(),
            )
            .await
            .unwrap();
    } else {
        // With what belongs to the table (the sequence of an
        // auto-increment column on Oracle).
        schema_manager_support::drop_table_if_exists(connection, table).await;
    }
    for sql in create_table_sql(connection, table).await {
        connection
            .execute_statement(&sql, &none(), &no_types())
            .await
            .unwrap();
    }
}

/// Whether the platform is `SQLitePlatform`, the one the recordings are
/// of.
pub fn is_sqlite(platform: &(dyn AbstractPlatform + Send + Sync)) -> bool {
    platform.class().ends_with("\\SQLitePlatform")
}

/// The statements that create a functional test's table on the
/// connection's platform: `ddl()` on `SQLite`.
pub async fn create_table_sql(connection: &Connection, table: &str) -> Vec<String> {
    let platform = connection.get_database_platform().await.unwrap();
    if is_sqlite(platform) {
        return ddl(table);
    }
    platform
        .get_create_table_sql(&table_definition(table))
        .unwrap()
}

/// The functional tests' tables, as their `setUp()` defines them (and as
/// the recorder creates them for `ddl()`).
#[allow(clippy::too_many_lines)]
pub fn table_definition(name: &str) -> Table {
    let column = |name: &str, type_name: &str| {
        Column::editor()
            .set_unquoted_name(name)
            .set_type_name(type_name)
    };
    let int = |name: &str| column(name, Types::INTEGER).create().unwrap();
    let auto = |name: &str| {
        column(name, Types::INTEGER)
            .set_autoincrement(true)
            .create()
            .unwrap()
    };
    let string = |name: &str, length: i64, not_null: bool| {
        column(name, Types::STRING)
            .set_length(Some(length))
            .set_not_null(not_null)
            .create()
            .unwrap()
    };
    let (columns, primary_key): (Vec<Column>, Option<&str>) = match name {
        "fetch_table" => (
            vec![
                int("test_int"),
                string("test_string", 32, true),
                column("test_datetime", Types::DATETIME_MUTABLE)
                    .set_not_null(false)
                    .create()
                    .unwrap(),
            ],
            Some("test_int"),
        ),
        "fetch_table_date_math" => (
            vec![
                column("test_date", Types::DATE_MUTABLE).create().unwrap(),
                int("test_days"),
            ],
            Some("test_date"),
        ),
        "connection_test" | "duplicatekey_table" => (vec![int("id")], Some("id")),
        "storage" => (vec![int("test_int")], Some("test_int")),
        "write_table" => (
            vec![
                auto("id"),
                int("test_int"),
                string("test_string", 32, false),
            ],
            Some("id"),
        ),
        "test_empty_identity" => (vec![auto("id")], Some("id")),
        "ddc1372_foobar" => (
            vec![int("id"), string("foo", 1, true), string("bar", 1, true)],
            Some("id"),
        ),
        "stmt_test" => (
            vec![
                int("id"),
                column("name", Types::TEXT)
                    .set_not_null(false)
                    .create()
                    .unwrap(),
            ],
            None,
        ),
        "stmt_longer_results" => (
            vec![
                string("param", 24, true),
                column("val", Types::TEXT).create().unwrap(),
            ],
            None,
        ),
        "notnull_table" => (vec![int("id"), int("val")], None),
        "alreadyexist_table"
        | "bad_columnname_table"
        | "ambiguous_list_table_1"
        | "ambiguous_list_table_2"
        | "unique_column_table"
        | "syntax_error_table"
        | "no_connection" => (vec![int("id")], None),
        "boolean_test_table" => (
            vec![
                column("val", Types::BOOLEAN)
                    .set_not_null(false)
                    .create()
                    .unwrap(),
            ],
            None,
        ),
        "auto_increment_table" => (vec![auto("id"), int("val")], Some("id")),
        _ => panic!("no definition of the table {name}"),
    };
    let mut editor = Table::editor()
        .set_unquoted_name(name, None)
        .set_columns(columns);
    if let Some(primary_key) = primary_key {
        editor = editor.set_primary_key_constraint(Some(
            PrimaryKeyConstraint::editor()
                .set_unquoted_column_names(&[primary_key])
                .create()
                .unwrap(),
        ));
    }
    if name == "unique_column_table" {
        editor = editor.add_index(
            Index::editor()
                .set_type(IndexType::Unique)
                .set_unquoted_column_names(&["id"]),
        );
    }
    editor.create().unwrap()
}

/// The SQL that the connection's platform builds for `name`: `sql()` on
/// `SQLite`, the platform's own on another (the recorder's expressions).
pub async fn platform_sql(connection: &Connection, name: &str) -> String {
    let platform = connection.get_database_platform().await.unwrap();
    if is_sqlite(platform) {
        return sql(name);
    }
    build_sql(platform, name)
}

/// `TestUtil::generateResultSetQuery()` of strings and integers.
pub fn generate_result_set_query(
    column_names: &[&str],
    rows: &[&[Value]],
    platform: &(dyn AbstractPlatform + Send + Sync),
) -> String {
    rows.iter()
        .map(|row| {
            platform.get_dummy_select_sql(
                &column_names
                    .iter()
                    .zip(row.iter())
                    .map(|(column, value)| {
                        let value = match value {
                            Value::String(text) => {
                                platform.quote_string_literal(&text.to_string_lossy())
                            }
                            Value::Int(int) => int.to_string(),
                            other => panic!("{other:?}"),
                        };
                        format!("{value} {}", platform.quote_single_identifier(column))
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
            )
        })
        .collect::<Vec<_>>()
        .join(" UNION ALL ")
}

#[allow(clippy::too_many_lines, reason = "one arm per recorded name")]
pub fn build_sql(platform: &(dyn AbstractPlatform + Send + Sync), name: &str) -> String {
    let provider = |method: &str| {
        data()["providers"]["Functional/DataAccessTest"][method]["rows"]
            .as_array()
            .unwrap()
    };
    let decoded = |json: &serde_json::Value| {
        php2rs_compatibility_tools::value::vectors::decode(json).unwrap()
    };
    let string = |value: &Value| {
        value
            .to_php_string()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    };
    let fetch_query = || {
        generate_result_set_query(
            &["a", "b"],
            &[&[s("foo"), i(1)], &[s("bar"), i(2)], &[s("baz"), i(3)]],
            platform,
        )
    };
    if let Some(index) = name.strip_prefix("trim_") {
        let row = &provider("testTrimExpression")[index.parse::<usize>().unwrap()][1];
        let mode = match row[1][2].as_str().unwrap() {
            "UNSPECIFIED" => TrimMode::Unspecified,
            "LEADING" => TrimMode::Leading,
            "TRAILING" => TrimMode::Trailing,
            "BOTH" => TrimMode::Both,
            other => panic!("{other}"),
        };
        let char = decoded(&row[2]);
        let char = (!char.is_null()).then(|| string(&char));
        return format!(
            "SELECT {} AS trimmed FROM fetch_table",
            platform.get_trim_expression(&string(&decoded(&row[0])), mode, char.as_deref())
        );
    }
    if let Some(case) = name.strip_prefix("substring_") {
        let row = provider("testSubstringExpression")
            .iter()
            .find(|row| row[0].as_str() == Some(case))
            .unwrap();
        let length = decoded(&row[1][2]);
        let length = (!length.is_null()).then(|| string(&length));
        return platform.get_dummy_select_sql(&platform.get_substring_expression(
            &string(&decoded(&row[1][0])),
            &string(&decoded(&row[1][1])),
            length.as_deref(),
        ));
    }
    if let Some((test, mode)) = name.rsplit_once('_')
        && test.starts_with("testDate")
    {
        return date_sql(platform, test, mode);
    }
    match name {
        "dummy_select" => platform.get_dummy_select_sql("1"),
        "dummy_select_foo" => platform.get_dummy_select_sql(":foo"),
        "length_length" => platform.get_dummy_select_sql(&format!(
            "{}, {}",
            platform.get_length_expression("?"),
            platform.get_length_expression("?")
        )),
        "empty_identity_insert" => {
            platform.get_empty_identity_insert_sql("test_empty_identity", "id")
        }
        "datetime_format" => platform.get_date_time_format_string(),
        "fetch_query" => fetch_query(),
        "fetch_empty_query" => format!(
            "SELECT * FROM ({}) t WHERE 1 = 0",
            platform.get_dummy_select_sql("1 c")
        ),
        "fetch_query_limit" => platform
            .modify_limit_query(&fetch_query(), Some(1), 1)
            .unwrap(),
        "sqlite_date_math" => format!(
            "SELECT COUNT(*) FROM fetch_table_date_math WHERE {} < '2010-05-12'",
            platform
                .get_date_sub_days_expression("test_date", "test_days")
                .unwrap()
        ),
        "locate" => {
            let locate = [
                ("test_string", "'oo'", None),
                ("test_string", "'foo'", None),
                ("test_string", "'bar'", None),
                ("test_string", "test_string", None),
                ("'foo'", "test_string", None),
                ("'barfoobaz'", "test_string", None),
                ("'bar'", "test_string", None),
                ("test_string", "'oo'", Some("2")),
                ("test_string", "'oo'", Some("3")),
                ("test_string", "'foo'", Some("1")),
                ("test_string", "'oo'", Some("1 + 1")),
            ]
            .iter()
            .enumerate()
            .map(|(n, (string, substring, start))| {
                format!(
                    "{} AS locate{}",
                    platform
                        .get_locate_expression(string, substring, *start)
                        .unwrap(),
                    n + 1
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
            format!("SELECT {locate} FROM fetch_table")
        }
        _ => panic!("no SQL named {name} for {}", platform.class()),
    }
}

/// The date expressions of `DataAccessTest`, in a `modeProvider()` mode.
fn date_sql(platform: &(dyn AbstractPlatform + Send + Sync), test: &str, mode: &str) -> String {
    let interval: i64 = match test {
        "testDateAddSeconds" | "testDateSubSeconds" | "testDateAddWeeks" | "testDateSubWeeks" => 1,
        "testDateAddMinutes" | "testDateSubMinutes" => 5,
        "testDateAddHours" | "testDateSubHours" | "testDateAddQuarters" | "testDateSubQuarters" => {
            3
        }
        "testDateAddDays" | "testDateSubDays" => 10,
        "testDateAddMonths" | "testDateSubMonths" => 2,
        "testDateAddYears" | "testDateSubYears" => 6,
        _ => panic!("no date expression for {test}"),
    };
    let interval = match mode {
        "bind" => "?".to_owned(),
        "literal" => interval.to_string(),
        "expression" => format!("(0 + {interval})"),
        _ => panic!("no mode {mode}"),
    };
    let date = "test_datetime";
    let expression = match test {
        "testDateAddSeconds" => platform.get_date_add_seconds_expression(date, &interval),
        "testDateSubSeconds" => platform.get_date_sub_seconds_expression(date, &interval),
        "testDateAddMinutes" => platform.get_date_add_minutes_expression(date, &interval),
        "testDateSubMinutes" => platform.get_date_sub_minutes_expression(date, &interval),
        "testDateAddHours" => platform.get_date_add_hour_expression(date, &interval),
        "testDateSubHours" => platform.get_date_sub_hour_expression(date, &interval),
        "testDateAddDays" => platform.get_date_add_days_expression(date, &interval),
        "testDateSubDays" => platform.get_date_sub_days_expression(date, &interval),
        "testDateAddWeeks" => platform.get_date_add_weeks_expression(date, &interval),
        "testDateSubWeeks" => platform.get_date_sub_weeks_expression(date, &interval),
        "testDateAddMonths" => platform.get_date_add_month_expression(date, &interval),
        "testDateSubMonths" => platform.get_date_sub_month_expression(date, &interval),
        "testDateAddQuarters" => platform.get_date_add_quarters_expression(date, &interval),
        "testDateSubQuarters" => platform.get_date_sub_quarters_expression(date, &interval),
        "testDateAddYears" => platform.get_date_add_years_expression(date, &interval),
        _ => platform.get_date_sub_years_expression(date, &interval),
    };
    format!("SELECT {} FROM fetch_table", expression.unwrap())
}

/// Checks an outcome against a recorded one: ["ok", typed] or ["throws",
/// class, message, code, sqlstate, previous, query].
pub fn assert_outcome(
    context: &str,
    expected: &serde_json::Value,
    actual: Result<Value, Exception>,
) {
    match (expected[0].as_str(), actual) {
        (Some("ok"), Ok(value)) => {
            let expected = php2rs_compatibility_tools::value::vectors::decode(&expected[1])
                .expect("typed value");
            assert!(
                expected.identical(&value),
                "{context}: expected {expected:?}, got {value:?}"
            );
        }
        (Some("throws"), Err(e)) => {
            assert_eq!(e.class(), expected[1].as_str().unwrap(), "{context}: {e}");
            assert_eq!(
                e.message().to_string_lossy(),
                text(&expected[2]),
                "{context}"
            );
            assert_eq!(e.code(), expected[3].as_i64().unwrap(), "{context}");
            assert_eq!(e.sql_state(), expected[4].as_str(), "{context}");
            let previous = expected[5].as_array().unwrap();
            match (previous.first(), e.previous()) {
                (Some(first), Some(actual)) => {
                    assert_eq!(actual.class(), first[0].as_str().unwrap(), "{context}");
                    assert_eq!(
                        actual.message().to_string_lossy(),
                        text(&first[1]),
                        "{context}"
                    );
                }
                (None, None) => {}
                (first, actual) => panic!("{context}: previous {first:?} / {actual:?}"),
            }
            assert_eq!(
                e.query().map(|query| query.get_sql().to_owned()),
                expected[6].as_str().map(|_| text(&expected[6])),
                "{context}"
            );
        }
        (_, actual) => panic!("{context}: expected {expected}, got {actual:?}"),
    }
}

/// `new DateTime($text)` as a value.
pub fn date_time(text: &str) -> Value {
    let date = php2rs_compatibility_tools::value::date_create::date_create(text.as_bytes(), None)
        .expect("a text php_value reads")
        .expect("a valid date");
    php2rs_compatibility_tools::value::datetime::DateTime::object(date)
}
