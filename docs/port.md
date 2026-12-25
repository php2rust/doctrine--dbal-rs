# Doctrine DBAL

A port of `doctrine/dbal` 4.5.0 (`c435cd7e`), as
installed by symfony/demo. MIT; Doctrine source and tests copyright the
Doctrine Project. Unofficial, not affiliated with or endorsed by Doctrine.

```rust
use std::collections::BTreeMap;

use php2rs_doctrine_dbal::sql::Parser;
use php2rs_doctrine_dbal::{ArrayParameterType, ExpandArrayParameters, WrapperParameterType};
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};

let mut params = PhpArray::new();
params.insert("ids", Value::Array(PhpArray::list([Value::Int(1), Value::Int(2)])));
let mut types = BTreeMap::new();
types.insert(Key::from("ids"), WrapperParameterType::Array(ArrayParameterType::Integer));

let mut visitor = ExpandArrayParameters::new(&params, &types);
Parser::new(false)
    .parse(b"SELECT * FROM t WHERE id IN (:ids)", &mut visitor)
    .unwrap();
assert_eq!(visitor.get_sql().as_bytes(), b"SELECT * FROM t WHERE id IN (?, ?)");
assert_eq!(visitor.get_parameters(), &[Value::Int(1), Value::Int(2)]);
```

| Contract | Source | Evidence |
|---|---|---|
| Statement parameters found by `SQL\Parser`: named (`:name`), positional (`?`, not `??`), skipped inside ANSI or MySQL string literals, backtick and bracket identifiers (not `ARRAY[`), `::` casts and comments | `SQL/Parser.php`, `SQL/Parser/Visitor.php` | ParserTest (4); oracle vectors (`tests/parser_vectors.rs`) |
| List parameters expanded (`IN (?)` to `IN (?, ?, ?)`, empty list to `NULL`), named parameters made positional, types moved to their new positions; `MissingNamedParameter` / `MissingPositionalParameter` messages | `ExpandArrayParameters.php`, `ArrayParameters/Exception/*.php` | ExpandArrayParametersTest (3); oracle vectors |
| `ParameterType` and `ArrayParameterType` cases and `toElementParameterType()` | `ParameterType.php`, `ArrayParameterType.php` | ExpandArrayParametersTest |
| `QueryBuilder` SQL for SELECT (DISTINCT, FROM with aliases, inner/left/right/full joins in upstream's nesting order, WHERE, GROUP BY, HAVING, ORDER BY, LIMIT/OFFSET, FOR UPDATE [SKIP LOCKED], WITH), UNION [ALL], INSERT, UPDATE and DELETE; `where`/`andWhere`/`orWhere` and the HAVING equivalents' nesting; resets; the SQL cache, kept by `setValue()`, `setParameter()` and a failed `addUnion()` as in PHP | `Query/QueryBuilder.php`, `Query/*.php`, `SQL/Builder/{Select,DefaultSelect,Union,DefaultUnion,With}SQLBuilder.php` | `addComment()`; QueryBuilderTest (83 of 94); oracle call sequences on two platforms (`tests/query_builder_vectors.rs`) |
| Parameters: `setParameter(s)`, `getParameter(Type)(s)` with PHP's key normalization and order, `createNamedParameter()` (`:dcValueN`, custom placeholder) and `createPositionalParameter()` sharing one counter; `clone` gives object parameters a new identity | `Query/QueryBuilder.php` | QueryBuilderTest; oracle call sequences |
| Messages of `QueryException`, `NonUniqueAlias`, `UnknownAlias`, `NotSupported` (`FOR UPDATE`, `SKIP LOCKED`) and the negative-offset `InvalidArgumentException` | `Query/QueryException.php`, `Query/Exception/*.php`, `Platforms/Exception/NotSupported.php`, `Exception/InvalidArgumentException.php` | QueryBuilderTest; oracle call sequences |
| `ExpressionBuilder` comparisons, `IS [NOT] NULL`, `[NOT] LIKE ... ESCAPE`, `[NOT] IN (...)`, `and()`/`or()`; `literal()` delegates to the connection's `quote()` | `Query/Expression/ExpressionBuilder.php` | ExpressionBuilderTest (19) |
| `CompositeExpression` `and()`/`or()`, immutable `with()`, `count()`, string form (one part bare, else parenthesized and joined) | `Query/Expression/CompositeExpression.php` | CompositeExpressionTest (3) |
| `AbstractPlatform` defaults: `createSelectSQLBuilder()` (`FOR UPDATE`, `SKIP LOCKED`), `createUnionSQLBuilder()`, `createWithSQLBuilder()`, `modifyLimitQuery()`/`doModifyLimitQuery()`, `getUnionSelectPartSQL()` (`(sub)`), `getUnionAllSQL()`, `getUnionDistinctSQL()` | `Platforms/AbstractPlatform.php` | oracle call sequences ("default" platform: the methods as PostgreSQLPlatform keeps them) |
| `Type` trait and the process-wide registry: `getType()`, `hasType()`, `addType()` (class or instance), `overrideType()`, `lookupName()`, `getTypesMap()`, identity by instance; `TypeRegistry` and its `TypeNotFound`, `TypesAlreadyExists`, `TypeAlreadyRegistered`, `TypeNotRegistered`, `UnknownColumnType`, `TypeArgumentCountError` messages. The type provider of a connection (`TypeProvider`, `Configuration::setTypeProvider()`), which the connection, its platform and its schema objects use; a `TypeRegistry` has the built-in types and takes instances, classes (`TypeClass`: Rust has no reflection, so it tells how its constructor goes) or a service provider, and makes a type when it is first used; `Type`'s static methods are deprecated | `Types/Type.php`, `Types/TypeProvider.php`, `Types/TypeRegistry.php`, `Types/Types.php`, `Types/Exception/*.php` | TypeTest (4), TypeRegistryTest (35), ConfigurationTest (4), TypeAlreadyRegisteredTest (1), TypeNotRegisteredTest (1) |
| The 31 built-in types' PHP and database conversions, binding types, SQL declarations (through the platform) and `ConversionException` messages: strings, GUID, integers, floats, decimal, `BcMath\Number`, boolean, binary, blob, JSON and JSON object, simple array, enum, date, time, date-time (mutable, immutable, tz, UTC, variable) and date interval | `Types/*Type.php`, `Types/ConversionException.php`, `Types/Exception/*.php` | 164 tests of the 27 type test files (`tests/types_*_test.rs`; the inherited `BaseDateTypeTestCase` tests repeated in each date class), ConversionExceptionTest (4), SerializationFailedTest (1) |
| The `AbstractPlatform` methods the types call (declaration snippets, boolean conversion, date formats) and the column exceptions they throw (`ColumnLengthRequired`, `ColumnPrecisionRequired`, `ColumnScaleRequired`, `ColumnValuesRequired`, `InvalidColumnDeclaration`) | `Platforms/AbstractPlatform.php`, `Exception/*.php` | The type tests above, through a stub platform as upstream mocks it |
| `DateTime::createFromFormat()`, `new DateTime($text)` and `new DateInterval($duration)` as the date types use them (in php-value) | php-value | 12,036 + 89 + 1,602 recorded answers (`tests/date_vectors.rs`); the texts refused are counted there |
| `Connection`: lazy connect, `executeQuery()`, `executeStatement()`, `prepare()`, the `fetch*()` and `iterate*()` helpers, `insert()`/`update()`/`delete()`, list parameter expansion, type conversion of bound values, `quote()`/`quoteIdentifier()`, `lastInsertId()`, auto-commit, nested transactions with savepoints, rollback-only, `transactional()` with upstream's rollback rules, isolation levels, `close()`, and the conversion of driver exceptions (with the query) | `Connection.php`, `ConnectionException.php`, `TransactionIsolationLevel.php` | ConnectionTest (30 of 33, over a recording test driver); functional ConnectionTest (17 of 21), TransactionTest (1 of 6), WriteTest (19 of 20), NamedParametersTest, DataAccessTest (36), BooleanBindingTest, AutoIncrementColumnTest on `pdo_sqlite` |
| `Result` and `Statement`: `fetchNumeric/Associative/One()`, `fetchAll*()`, `fetchAllKeyValue()` (`NoKeyValue`), `fetchAllAssociativeIndexed()`, `fetchFirstColumn()`, the `iterate*()` forms, `rowCount()`, `columnCount()`, `getColumnName()`, `bindValue()` with wrapper types, `executeQuery()`/`executeStatement()` | `Result.php`, `Statement.php`, `Driver/FetchUtils.php` | Functional ResultTest, StatementTest (11 of 12), Connection/FetchTest (16), Connection/FetchEmptyTest (6) |
| Exceptions: the `SQLite` exception converter (`UniqueConstraintViolation`, `NotNullConstraintViolation`, `TableNotFound`, `TableExists`, `InvalidFieldName`, `NonUniqueFieldName`, `SyntaxError`, `ReadOnly`, `LockWaitTimeout`, `ConnectionException`, ...), `DriverException`'s message (`An exception occurred while executing a query: ...`), the `Exception/*` messages | `Driver/API/SQLite/ExceptionConverter.php`, `Exception/*.php` | Functional ExceptionTest (9 of 12); the recorded `pdo_sqlite` errors |
| The `pdo_sqlite` driver on rusqlite, synchronous (every call is done when its future is first polled): value storage classes, PDO's binding conversions, `SQLSTATE` messages, `rowCount()`, `lastInsertId()` (`NoIdentityValue`), `quote()`, `getServerVersion()`, `path`/`memory` parameters, `SQLite`'s math functions (`sqrt()`, `mod()`, `ln()`, `pi()`, ...) as PHP's `SQLite` has them | `Driver/PDO/SQLite/Driver.php`, `Driver/PDO/*.php`, `Driver/AbstractSQLiteDriver.php`, `Driver/*.php` interfaces | `tests/pdo_sqlite_vectors.rs` (recorded `pdo_sqlite` answers) |
| The `sqlite3` driver on rusqlite, as PHP's SQLite3 extension gives it to DBAL: `query()` and `execute()` step the first statement once and reset it, and each fetch runs it again from the start (a fetch after the last row starts the rows over); `SQLite3Exception` messages and codes (`Unable to prepare statement: ...`, `Unable to execute statement: ...`, `Unable to bind parameter number N` at execution), wrapped in the driver's `Exception` except from a fetch; text read to its first NUL byte; `(int)` binding of booleans; `lastInsertId()` as an int (`NoIdentityValue`); `rowCount()` as `changes()` after the first step; `quote()`; the `path`/`memory` parameters and their errors; no busy timeout, defensive mode, `SQLite`'s math functions. The functional tests run on it with `DBAL_TEST_SQLITE_DRIVER=sqlite3` | `Driver/SQLite3/*.php` | `tests/sqlite3_vectors.rs` (recorded answers of the sqlite3 driver, `scripts/record.sh dbal-sqlite3`), SQLite3 DriverTest (5, with `DBAL_TEST_SQLITE_DRIVER=sqlite3`), ConnectionTest `testDefaultSchemaManagerFactory` |
| The `EnableForeignKeys` middleware: `PRAGMA foreign_keys=ON` on each new connection of the wrapped driver | `Driver/AbstractSQLiteDriver/Middleware/EnableForeignKeys.php` | the functional tests' `SQLite` connections (`tests/test_util`), ForeignKeyExceptionTest, ForeignKeyConstraintViolationsTest |
| The `pdo_mysql` driver on the `mysql` crate, synchronous (the `pdo_mysql` cargo feature): server-side prepares with bound values, PDO's binding conversions, mysqlnd's native int and float values (`YEAR` as a string, as with PDO's emulated prepares), the first result set of several, `exec()` of a statement with rows leaving the connection out of sync (error 2014), `SQLSTATE` messages, unbuffered results (`PDO::MYSQL_ATTR_USE_BUFFERED_QUERY`, as a driver option or with `Inner::set_attribute()`), `rowCount()`, `lastInsertId()`, transactions, the server's default `utf8mb4` collation; checked against `pdo_mysql` on `MySQL` 8.4 and `MariaDB` 11.4 (`tests/pdo_mysql_vectors.rs`, `scripts/record.sh dbal-pdo-mysql`); the `charset` parameter as the DSN of PDO reads it (the name ends at a `;`; a name mysqlnd does not know is error 2019) and `quote()` for the character set of the connection, as mysqlnd escapes in each of its 36 sets (`src/driver/mysql_charset.rs`, `scripts/record.sh dbal-mysql-charset`); `AbstractMySQLDriver`'s platform detection (`MySQL` 5.7/8.0/8.4, `MariaDB` up to 12.3, `InvalidPlatformVersion`, the deprecations), the `MySQL` exception converter | `Driver/PDO/MySQL/Driver.php`, `Driver/AbstractMySQLDriver.php`, `Driver/API/MySQL/ExceptionConverter.php`, `Platforms/Exception/InvalidPlatformVersion.php` | VersionAwarePlatformDriverTest (3 of 5 with the mysqli row: `testPDOMySQL`, `testMalformedMariaDBVersionThrows`), PDO/MySQL DriverTest (2); on a live server (`DBAL_TEST_MYSQL_URL`): Functional/Driver/PDO/MySQL/DriverTest (3), MySQLSchemaManagerTest's own tests (24) |
| The `mysqli` driver on the `mysql` crate, synchronous (the `mysqli` cargo feature): server-side prepares for `query()` and `prepare()`, mysqli's `bind_param()` types and conversions (`ArgumentCountError` for a parameter count that does not match), mysqlnd's binary values, `exec()` over the text protocol with its affected rows, the server's syntax error for several statements, `mysqli_sql_exception` messages wrapped in `ConnectionError`, `StatementError`, `ConnectionFailed` and `InvalidCharset`, `HostRequired`, `InvalidOption`, `MYSQLI_INIT_COMMAND`, `rowCount()`, `columnCount()`, `free()`, `getColumnName()` (`InvalidColumnIndex` with the `ValueError`), `lastInsertId()` as an int, transactions; checked against mysqli on `MySQL` 8.4 and `MariaDB` 11.4 (`tests/mysqli_vectors.rs`, `scripts/record.sh dbal-mysqli`); `set_charset()` with the names mysqlnd knows and `quote()` for the character set of the connection (`src/driver/mysql_charset.rs`) | `Driver/Mysqli/**` | Driver/Mysqli/ConnectionTest (1), VersionAwarePlatformDriverTest `testMySQLi`; with a `mysqli://` `DBAL_TEST_MYSQL_URL`: Functional/Driver/Mysqli/ConnectionTest (3) and DriverTest (3) |
| `DriverManager::getConnection()` (driver map, `driverClass`, `wrapperClass` with registered classes that extend `Connection`, URL parameters through `DsnParser`), `getAvailableDrivers()`; `DsnParser::parse()`; the `Configuration` parts the connection reads (auto-commit, type comments) | `DriverManager.php`, `Tools/DsnParser.php`, `Configuration.php` | DriverManagerTest (8), DsnParserTest (2), ConfigurationTest (2) |
| The driver middlewares `AbstractDriverMiddleware`, `AbstractConnectionMiddleware`, `AbstractStatementMiddleware` and `AbstractResultMiddleware`, delegating each method to the wrapped driver, connection, statement or result (a `LogicException` from `getColumnName()` of a result without it); the driver connection's `getNativeConnection()` (the `pdo_sqlite` connection gives its rusqlite connection) | `Driver/Middleware/*.php`, `Driver/Connection.php` | AbstractConnectionMiddlewareTest (5), AbstractDriverMiddlewareTest (1), AbstractResultMiddlewareTest (1), AbstractStatementMiddlewareTest (1; `tests/driver_middleware_*_test.rs`) |
| The portability middleware: `Portability\Middleware`, `Driver`, `Connection`, `Statement` and `Result` with `Converter` (empty strings to `null`, right-trimmed strings, column case through `ColumnCase`) and `OptimizeFlags` (the flags each platform does not need) | `Portability/*.php`, `ColumnCase.php`, `Driver/Middleware.php` | Portability ConnectionTest, ConverterTest, OptimizeFlagsTest, ResultTest, StatementTest (`tests/portability_*_test.rs`) |
| The driver helpers that need no database: `AbstractOracleDriver\EasyConnectString` (with its deprecations), `IBMDB2\DataSourceName`, `OCI8\ExecutionMode` and `OCI8\ConvertPositionalToNamedPlaceholders`; `PDO\Exception::new()`; the `pdo_sqlite` driver's `InvalidConfiguration` for a `false` user or password; `DriverRequired` with a URL | `Driver/AbstractOracleDriver/EasyConnectString.php`, `Driver/IBMDB2/DataSourceName.php`, `Driver/OCI8/*.php`, `Driver/PDO/Exception.php`, `Exception/DriverRequired.php` | EasyConnectStringTest, DataSourceNameTest, ExecutionModeTest, ConvertPositionalToNamedPlaceholdersTest, PDO ExceptionTest (4), PDO SQLite DriverTest (2), DriverRequiredTest, ExceptionTest |
| With the `console` feature, on symfony-console: `RunSqlCommand` (`dbal:run-sql`, the `--connection`, deprecated `--depth` and `--force-fetch` options, the result table, `%d rows affected.`), `ConnectionProvider`, `SingleConnectionProvider` and `ConnectionNotFound` | `Tools/Console/**/*.php` | RunSqlCommandTest (5) |
| `QueryBuilder` execution: `executeQuery()` (with the profile of `enableResultCache()`, removed by `disableResultCache()`), `executeStatement()` and the `fetch*()` methods over a `Connection` | `Query/QueryBuilder.php` | QueryBuilderTest execution tests (10; `tests/query_builder_execution_test.rs`) |
| On `pdo_sqlite`: `QueryBuilder` UNION queries (`UNION`/`UNION ALL` of SQL strings and of sub-builders, with `ORDER BY`, limit and offset, named parameters of the outer builder), common table expressions (with column lists, named, positional and list parameters, a UNION inside a CTE and a UNION main query), and the `NotSupported` of `SKIP LOCKED` | `Query/QueryBuilder.php`, `SQL/Builder/{DefaultSelectSQLBuilder,DefaultUnionSQLBuilder,WithSQLBuilder}.php` | Functional Query/QueryBuilderTest (19 of 22; the other 3 upstream does not run on SQLite; `tests/functional_query_query_builder_test.rs`) |
| The result cache: `Connection::executeCacheQuery()` and `executeQuery()` with a `QueryCacheProfile` (`execute_query_with_profile()`), the profile's or the `Configuration`'s pool, the rows kept as `ArrayResult`s under the real key, an older cached format re-executed, `NoResultDriverConfigured`; `QueryCacheProfile` (immutable setters, `NoCacheKey`, `generateCacheKeys()` with PHP's `serialize()`, `sha1()` and the SHA-256 of the connection parameters without the password); `ArrayResult` (fetches, `InvalidColumnIndex`, `free()`, `serialize()`/`unserialize()` in the 4.2 and 4.1 formats) | `Cache/*.php`, `Cache/Exception/*.php`, `Connection.php`, `Configuration.php` | ArrayResultTest (14), QueryCacheProfileTest (6) and the keys PHP 8.3 computes for them, Connection/CachedQueryTest (3), ConnectionTest's cache test |
| `Configuration::setMiddlewares()`/`getMiddlewares()` (compared by identity), applied in order by `DriverManager::getConnection()`; the portability middleware on a live connection (fetch modes, column case, right-trimmed strings, empty strings to `null`) | `Configuration.php`, `DriverManager.php`, `Portability/*.php` | Functional PortabilityTest (6; `tests/functional_portability_test.rs`) |
| The logging middleware: `Logging\Middleware`, `Driver` (`Connecting with parameters {params}`, the password `<redacted>`), `Connection` (queries, statements, transactions; `Disconnecting` on drop, PHP's `__destruct()`) and `Statement` (the bound parameters and their `ParameterType` cases) on a `psr_log::LoggerInterface` (the psr/log port, php-fig--log-rs) | `Logging/*.php` | Logging MiddlewareTest (6; `tests/logging_middleware_test.rs`) |
| `Connections\PrimaryReadReplicaConnection` (a `Connection` made by `PrimaryReadReplicaConnection::new()` or the `wrapperClass` parameter): reads on a random replica (its charset inherited from the primary), writes, statements, transactions and savepoints on the primary, `keepReplica`, `ensureConnectedToPrimary()`/`ensureConnectedToReplica()`, `isConnectedToPrimary()`, `close()` | `Connections/PrimaryReadReplicaConnection.php`, `DriverManager.php` | Functional PrimaryReadReplicaConnectionTest (7, on `MySQL`; `tests/functional_primary_read_replica_connection_test.rs`) |
| On live servers: a broken connection (`KILL`, `pg_terminate_backend()`) raising a `DriverException`, `ConnectionLost` after `wait_timeout` and the reconnection, MySQL string escaping around `?`, sequences, `UNLOGGED` tables, dropping a primary key, tables with circular foreign keys created and dropped, the native PDO connection of each driver | `Connection.php`, `Driver/API/*/ExceptionConverter.php`, `SQL/Parser.php`, `Schema/*SchemaManager.php`, `Driver/PDO/*/Driver.php` | ErrorHandlingTest (2, also on `PostgreSQL`), ConnectionLostTest (1), SQL/ParserTest `testMySQLEscaping`, SequenceTest (1), DBAL6044Test (1), DBAL6024Test (1), CreateAndDropSchemaObjectsSQLBuilderTest (1), PDOSubclassTest (3 with the `PostgreSQL` file), PDO/SQLite DriverTest (3; `tests/functional_*_test.rs`) |
| A PSR-6 pool for the result cache (and the ORM's caches): `CacheItemPool` (`Psr\Cache\CacheItemPoolInterface`, as far as DBAL and the ORM use it), `CacheItem`, `validateKey()`'s messages, and an in-memory `ArrayAdapter` as Symfony's (copies of the values, expiry by `microtime()`, `clear($prefix)`). It lives here until a psr-cache crate exists, and may move there | none (`cache/pool.rs`) | the tests above |
| `SQLitePlatform`: expressions (trim, locate, substring, date arithmetic and difference, mod, concat, bit operations), `escapeStringForLike()`, quoting, `TRUNCATE`, limit/offset, column declarations and defaults, `CREATE TABLE` (primary keys, autoincrement, indexes, unique constraints, inline foreign keys, comments, `WITHOUT ROWID`), `ALTER TABLE` (`ADD COLUMN`, `RENAME`, and the temporary-table rebuild), indexes, foreign key SQL, transaction isolation, the reserved keywords (`SQLiteKeywords`, `KeywordList`), the `NotSupported` and `NoColumnsSpecifiedForTable` messages | `Platforms/SQLitePlatform.php`, `Platforms/AbstractPlatform.php`, `Platforms/Keywords/{KeywordList,SQLiteKeywords}.php`, `Platforms/{DateIntervalUnit,TrimMode}.php`, `Platforms/Exception/*.php`, `TransactionIsolationLevel.php`, `LockMode.php` | SQLitePlatformTest with the inherited AbstractPlatformTestCase tests (92 of 96; the other 4 upstream does not run on SQLite); 1,500 expression, 600 `CREATE TABLE` and 400 `ALTER TABLE` recorded outputs (`sqlite_platform_*_vectors` in `tests/platforms_sqlite_platform_test.rs`) |
| Schema value objects: names and their parser, `AbstractAsset` (and its named subclasses), `Identifier`, `Column`, `ColumnDiff`, `Index`, `IndexedColumn`, `UniqueConstraint`, `ForeignKeyConstraint` (match type, referential actions, deferrability), `PrimaryKeyConstraint`, `Table`, `TableDiff`, `SchemaConfig`, their editors, the named object sets and the Schema exceptions | `Schema/*.php` (not `Comparator.php`, `ComparatorConfig.php` or the schema managers), `Schema/Name/**`, `Schema/Collections/**`, `Schema/Exception/*.php` | 297 tests of the Schema test classes (`tests/schema_*_test.rs`): TableTest 83 of 84, TableEditorTest 38, IndexTest 28, ForeignKeyConstraintEditorTest 18, ForeignKeyConstraintTest 16, ColumnTest 15, AbstractAssetTest 4 (name parsing deprecations on the Oracle, PostgreSQL and MySQL platforms), the Collections, Name, editor and constraint tests |
| `Comparator::compareSchemas()` (created and dropped namespaces, tables and sequences by their shortest names, altered tables and sequences, auto-increment sequences left out), `diffSequence()`, `compareTables()` (added, dropped, changed and renamed columns, explicit renames, added, dropped, modified and renamed indexes with the ambiguity rules, foreign keys compared by properties, the modified-indexes deprecation), `ComparatorConfig`, and the SQLite comparator that ignores an explicit `BINARY` collation | `Schema/Comparator.php`, `Schema/ComparatorConfig.php`, `Platforms/SQLite/Comparator.php` | SQLite ComparatorTest with the inherited AbstractComparatorTestCase tests (42 of 43; the other upstream does not run on SQLite; `tests/platforms_sqlite_comparator_test.rs`) |
| `MySQLPlatform`, `MySQL80Platform`, `MySQL84Platform` and `AbstractMySQLPlatform`: backtick quoting, expressions (`LOCATE`, `CONCAT()`, date arithmetic and difference, `RLIKE`), limit/offset (`LIMIT 18446744073709551615` without a limit), the integer, float, decimal (`UNSIGNED`), text and blob tiers, `ENUM()`, `JSON`, `CHAR(36)` GUIDs, column charset and collation, `CREATE TABLE` with inline indexes and the table options (`ENGINE`, charset, collation, `AUTO_INCREMENT`, `COMMENT`, row format, partitions), `ALTER TABLE` (`CHANGE`, `ADD`/`DROP PRIMARY KEY`, foreign keys dropped and re-created around renamed indexes), `RENAME INDEX`, `DROP INDEX ... ON`, `SET SESSION TRANSACTION ISOLATION LEVEL`, no `TEXT`/`BLOB` defaults, the `MySQL`, `MySQL80` and `MySQL84` keywords; the `MySQL` comparator (charset and collation normalized against the table's) with its `DefaultTableOptions` and metadata provider interfaces; the caching charset and collation metadata providers (one lookup per name, `null` answers cached too) | `Platforms/{AbstractMySQLPlatform,MySQLPlatform,MySQL80Platform,MySQL84Platform}.php`, `Platforms/Keywords/{MySQL,MySQL80,MySQL84}Keywords.php`, `Platforms/MySQL/{Comparator,DefaultTableOptions,CharsetMetadataProvider,CollationMetadataProvider}.php`, `Platforms/MySQL/CharsetMetadataProvider/CachingCharsetMetadataProvider.php`, `Platforms/MySQL/CollationMetadataProvider/CachingCollationMetadataProvider.php` | MySQLPlatformTest with the inherited AbstractMySQLPlatformTestCase and AbstractPlatformTestCase tests (95 of 97; the other 2 upstream does not run on MySQL), MySQL84PlatformTest (96 of 98, likewise), MySQL ComparatorTest with the inherited AbstractComparatorTestCase tests (42; `tests/platforms_mysql*_test.rs`), Schema/Platforms/MySQLSchemaTest (2), MySQLInheritCharsetTest (2; `tests/schema_platforms_mysql_schema_test.rs`, `tests/schema_mysql_inherit_charset_test.rs`), CachingCollationMetadataProviderTest (1) |
| `MariaDBPlatform`, `MariaDB1052Platform`, `MariaDB1060Platform`, `MariaDB1010Platform`, `MariaDB110700Platform`, `MariaDB120300Platform`: the `AbstractMySQLPlatform` SQL; no collation or charset on a `JSON` column; foreign keys dropped and re-created around a renamed index, which is dropped and created (`RENAME INDEX` from 10.5); no SKIP LOCKED before 10.6; the `MariaDB`, `MariaDB117` and `MariaDB123` keywords | `Platforms/{MariaDB,MariaDB1052,MariaDB1060,MariaDB1010,MariaDB110700,MariaDB120300}Platform.php`, `Platforms/Keywords/{MariaDB,MariaDB117,MariaDB123}Keywords.php` | MariaDBPlatformTest with the inherited AbstractMySQLPlatformTestCase and AbstractPlatformTestCase tests (92 of 95; the other 3 upstream does not run on MariaDB), MariaDB1052PlatformTest (92 of 95, likewise), MariaDB110700PlatformTest (93 of 96), MariaDB120300PlatformTest (94 of 97), MariaDBJsonComparatorTest (1, 6 rows; `tests/platforms_mariadb*_test.rs`, `tests/platforms_mysql_mariadb_json_comparator_test.rs`) |
| `SQLServerPlatform`: `[...]` quoting, expressions (`CHARINDEX`, `DATEADD`/`DATEDIFF`, `SUBSTRING`, `+` concatenation, `LEN`), `TOP`/`OFFSET ... FETCH` limit queries with the `ORDER BY (SELECT 0)` fallback, `NVARCHAR`/`VARBINARY`, `UNIQUEIDENTIFIER`, `DATETIME2`/`DATETIMEOFFSET`, booleans as `BIT` integers, `CREATE TABLE` with named default constraints and column comments as extended properties (`sp_addextendedproperty`, `sp_updateextendedproperty`, `sp_dropextendedproperty`), `ALTER TABLE` (`ALTER COLUMN`, default constraints dropped and re-added, `sp_rename` for columns, indexes and tables), filtered unique indexes, the lock hints and `WITH (UPDLOCK, ROWLOCK[, READPAST])` select builder, `N'...'` literals, savepoints, the `SQLServer` keywords; the SQL Server comparator that drops a column collation equal to the database's | `Platforms/SQLServerPlatform.php`, `Platforms/Keywords/SQLServerKeywords.php`, `Platforms/SQLServer/Comparator.php`, `Platforms/SQLServer/SQL/Builder/SQLServerSelectSQLBuilder.php` | SQLServerPlatformTest with the inherited AbstractPlatformTestCase tests (122 of 123; the other upstream does not run on SQL Server), SQL Server ComparatorTest with the inherited AbstractComparatorTestCase tests (42; `tests/platforms_sqlserver_*_test.rs`) |
| `DB2Platform`: `LOCATE`, `SUBSTR`, `LENGTH(..., CODEUNITS32)`, `BITAND`/`BITOR`, date arithmetic (`+ n DAY`, weeks and quarters multiplied), `DAYS() - DAYS()`, `GENERATED BY DEFAULT AS IDENTITY`, `BLOB(1M)`/`CLOB(1M)`, `... FOR BIT DATA` binaries, `TIMESTAMP(0)` with the deprecated `version` option, `CREATE TABLE` with separate index statements (no inline index declarations), `ALTER TABLE` (`ADD COLUMN ... WITH DEFAULT`, `ALTER COLUMN ... SET DATA TYPE`/`SET NOT NULL`/`SET DEFAULT`/`DROP DEFAULT`, `RENAME COLUMN`, the `REORG TABLE` call), `RENAME TABLE`, `RENAME INDEX`, `TRUNCATE ... IMMEDIATE`, `DECLARE GLOBAL TEMPORARY TABLE` and `SESSION.` names, `OFFSET ... ROWS FETCH NEXT ... ROWS ONLY`, `WITH RR USE AND KEEP UPDATE LOCKS`, no savepoints, the `DB2` keywords | `Platforms/DB2Platform.php`, `Platforms/Keywords/DB2Keywords.php` | DB2PlatformTest with the inherited AbstractPlatformTestCase tests (82 of 83; the other upstream does not run on DB2; `tests/platforms_db2_platform_test.rs`) |
| `PostgreSQLPlatform`: `SIMILAR TO`, `||` concatenation, `SUBSTRING(... FROM ... FOR ...)`, boolean literals and conversions (`setUseBooleanTrueFalseStrings()`, the `UnexpectedValueException` for an unknown literal), identity columns (`GENERATED BY DEFAULT AS IDENTITY`), `BYTEA`, `UUID`, `JSON`/`JSONB`, `CREATE [UNLOGGED] TABLE` with separate index, unique constraint, foreign key and comment statements, `ALTER TABLE` (`TYPE`, collations, defaults, `NOT NULL`, identity, comments, `DROP CONSTRAINT`), `ALTER INDEX ... RENAME TO`, `DROP INDEX` of a primary key, sequences (`CACHE`, `DROP SEQUENCE ... CASCADE`, `NEXTVAL()`), `getListSequencesSQL()`, `CREATE SCHEMA`, the `PostgreSQL` keywords; the PostgreSQL comparator that drops an explicit `default` column collation | `Platforms/PostgreSQLPlatform.php`, `Platforms/Keywords/PostgreSQLKeywords.php`, `Platforms/PostgreSQL/Comparator.php` | PostgreSQLPlatformTest with the inherited AbstractPlatformTestCase tests (109 of 110; the other upstream does not run on PostgreSQL; `tests/platforms_postgresql_platform_test.rs`), PostgreSQL ComparatorTest with the inherited AbstractComparatorTestCase tests (42; `tests/platforms_postgresql_comparator_test.rs`) |
| `OraclePlatform`: `SUBSTR`, `INSTR`, date arithmetic (`ADD_MONTHS`, day fractions), `BITAND()`, `NUMBER(...)`, `VARCHAR2`/`RAW` with a required length, `CLOB`/`BLOB`, `CREATE TABLE` with the autoincrement block, sequence and trigger, `getDropAutoincrementSql()`, `ALTER TABLE` (`ADD (...)`, `MODIFY (...)`, `DROP (...)`), `ALTER INDEX ... RENAME TO`, sequences (`NOCACHE`/`CACHE`), the referential actions (`RESTRICT` and `NO ACTION` left out), `CREATE USER`/`DROP USER ... CASCADE`, `OFFSET ... ROWS FETCH NEXT ... ROWS ONLY`, `TRUNCATE TABLE`, the `Oracle` keywords | `Platforms/OraclePlatform.php`, `Platforms/Keywords/OracleKeywords.php` | OraclePlatformTest with the inherited AbstractPlatformTestCase tests (88 of 89; the other upstream does not run on Oracle; `tests/platforms_oracle_platform_test.rs`) |
| `Schema` (tables and sequences by case-insensitive, namespace-resolved name, implicit and deprecated explicit namespaces, the deprecated `createTable()`/`renameTable()`/`dropTable()`/`createSequence()`/`dropSequence()`, the qualified/unqualified name deprecations, deep `clone`), `SchemaEditor` (default namespace, add/modify/rename/drop of tables and sequences, uniform qualification), `Sequence` (`isAutoIncrementsFor()`), `View`, their editors, `SchemaDiff`, and the `InvalidSchemaModification`, `ImproperlyQualifiedName`, `InvalidSequenceDefinition`, `InvalidViewDefinition`, `NamespaceAlreadyExists`, `Sequence`/`Table` `AlreadyExists`/`DoesNotExist` messages | `Schema/{Schema,SchemaEditor,SchemaDiff,Sequence,SequenceEditor,View,ViewEditor}.php`, `Schema/Exception/*.php` | SchemaTest (28), SchemaEditorTest (28), SequenceTest (5), SequenceEditorTest (5), ViewTest (3), ViewEditorTest (5) |
| Schema managers on `SQLite`: `Connection::createSchemaManager()` through `DefaultSchemaManagerFactory`, `AbstractSchemaManager` (the deprecated `list*()`/`introspectTable()` and the `introspect*()` methods, `tablesExist()`, the schema assets filter, `introspectSchema()`, `createSchemaConfig()`, the `create*()`/`drop*()`/`alter*()`/`renameTable()` methods, `migrateSchema()`), `SQLiteSchemaManager` (PHP's SQL and regular expressions for collations, comments, `WITHOUT ROWID`, foreign key details and the shorthand foreign key form), `SQLiteMetadataProvider`, `IntrospectingSchemaProvider` (with the `SchemaProvider` interface as its own methods) and its processors, the `Metadata` rows, `Schema::toSql()`/`toDropSql()` with the `Create`/`DropSchemaObjectsSQLBuilder`, `getAlterSchemaSQL()`, the `UnsupportedName`/`UnsupportedSchema` messages | `Schema/{AbstractSchemaManager,SQLiteSchemaManager,SchemaManagerFactory,DefaultSchemaManagerFactory}.php`, `Platforms/SQLite/SQLiteMetadataProvider*.php`, `Schema/Introspection/**`, `Schema/SchemaProvider.php`, `Schema/Metadata/**`, `SQL/Builder/{Create,Drop}SchemaObjectsSQLBuilder.php`, `Schema/Exception/Unsupported{Name,Schema}.php` | Functional SQLiteSchemaManagerTest with the inherited SchemaManagerFunctionalTestCase tests (54 of 65; the other 11 upstream does not run on SQLite; `tests/functional_schema_sqlite_schema_manager_test.rs`), functional SchemaManagerTest (15 of 22; the other 7 upstream skips on SQLite), IntrospectingSchemaProviderTest (2), the two metadata row tests; functional AlterTableTest (3 of 8), ColumnCommentTest (3), ColumnRenameTest (2), CustomIntrospectionTest (1), DefaultValueTest (2) and ForeignKeyConstraintTest (4 of 5, without the `RESTRICT` cases), the rest upstream does not run on SQLite (`tests/functional_schema_*_test.rs`) |
| Schema managers on `MySQL` and `MariaDB`: `MySQLSchemaManager` (the deprecated `select*()`/`_getPortable*()` path, `MariaDB`'s quoted defaults and escape sequences, `createComparator()` and `migrateSchema()`), `MySQLMetadataProvider` (the `information_schema` queries, through `IntrospectingSchemaProvider`), the `AbstractMySQLPlatform` helpers `getColumnTypeSQLSnippet()` (`MariaDB`'s `json_valid()` check) and `fetchTableOptionsByTable()` (`FULL_COLLATION_NAME` from `MariaDB` 10.10), the connection-backed and caching charset and collation metadata providers | `Schema/MySQLSchemaManager.php`, `Platforms/MySQL/MySQLMetadataProvider.php`, `Platforms/MySQL/{CharsetMetadataProvider,CollationMetadataProvider}/*.php` | MySQLInheritCharsetTest `testInheritTableOptionsFromDatabase` (`tests/schema_mysql_inherit_charset_test.rs`); `tests/mysql_schema_manager_vectors.rs` checks introspection, the deprecated list methods and the comparator against PHP over a scripted driver (`scripts/record.sh dbal-mysql-schema`). on a live server (`DBAL_TEST_MYSQL_URL`): functional MySQLSchemaManagerTest (58; 9 upstream does not run on `MySQL`) |
| The `pdo_pgsql` driver (the `pdo_pgsql` cargo feature): the `PostgreSQL` protocol on `postgres-protocol` over TCP or Unix sockets, blocking or, with the connection parameter `async`, Tokio's (cleartext, MD5 and SCRAM-SHA-256 passwords), statements as pdo_pgsql runs them with prepares disabled (`PQexecParams()` on the unnamed statement, text parameters, `?` and `:name` rewritten to `$n`, `??` to `?`), its values (`bool`, `int2`/`int4`/`int8`/`oid` as integers, `float4`/`float8` as floats, the rest strings), `rowCount()`, `lastInsertId()` (`LASTVAL()`), transactions, `quote()`, libpq's error messages and `SQLSTATE`s; `AbstractPostgreSQLDriver`'s platform detection (`PostgreSQL120Platform` from 12, the deprecation below, `InvalidPlatformVersion`), the `PostgreSQL` exception converter | `Driver/PDO/PgSQL/Driver.php`, `Driver/AbstractPostgreSQLDriver.php`, `Driver/API/PostgreSQL/ExceptionConverter.php`, `Platforms/PostgreSQL120Platform.php` | VersionAwarePlatformDriverTest `testPDOPgSQL` (`tests/driver_version_aware_platform_driver_pgsql_test.rs`); unit tests of the protocol against a scripted server; on a live server (`DBAL_TEST_PGSQL_URL`): Functional/Driver/PDO/PgSQL/DriverTest (4), ConnectionTest (1), Functional/SQL/ParserTest `testPostgreSQLJSONBQuestionOperator`, PDOSubclassTest `testPgSQLSubclass` (`pdo_pgsql::is_pgsql()` for `instanceof Pdo\Pgsql`), `tests/pdo_pgsql_live_test.rs` |
| The `pgsql` driver on the libpq calls of `pdo_pgsql`, synchronous (the `pgsql` cargo feature): `query()` as `pg_send_query()` with the first result (the other results stay on the connection and fail the next send, `another command is already in progress`), named prepared statements (`uniqid('dbal', true)`, `?` and `:name` rewritten to `$n` by `ConvertParameters`, `DEALLOCATE` when the statement goes away), bound values as text by position (`BOOLEAN` as `t`/`f`, `BINARY` and `LARGE_OBJECT` through `pg_escape_bytea()`), the driver's type mapping (`bool`, `bytea`, `float4`/`float8`, `int2`/`int4`/`int8`), `pg_fetch_all()` from the first row, `rowCount()`, `columnCount()`, `getColumnName()`, `lastInsertId()` (`LASTVAL()`, `NoIdentityValue`), `quote()` as `pg_escape_literal()`, `application_name`, the `[::1]` host form, the primary message and `SQLSTATE` of errors, `UnknownParameter` and `UnexpectedValue`; checked against pgsql on `PostgreSQL` 17 (`tests/pgsql_vectors.rs`, `scripts/record.sh dbal-pgsql`) | `Driver/PgSQL/**` | VersionAwarePlatformDriverTest `testPgSQL`; with a `pgsql://` `DBAL_TEST_PGSQL_URL`: Driver/PgSQL/DriverTest (1), Functional/Driver/PgSQL/DriverTest (4) and ResultTest (7 of 8) |
| Schema manager on `PostgreSQL`: `PostgreSQLSchemaManager` (the deprecated `select*()`/`_getPortable*()` path with `quote_ident()` names, `schema.table` names outside the current schema, `condef` foreign keys, domain types, `jsonb`, partial indexes, `listSchemaNames()`, sequences and views, `createComparator()` and `migrateSchema()`), `PostgreSQLMetadataProvider` (the `pg_catalog` queries, through `IntrospectingSchemaProvider`), `PostgreSQLPlatform::getDefaultColumnValueSQLSnippet()` and `createSchemaManager()` (a `SchemaManager::PostgreSQL`) | `Schema/PostgreSQLSchemaManager.php`, `Platforms/PostgreSQL/PostgreSQLMetadataProvider.php` | `tests/postgresql_schema_manager_vectors.rs` checks introspection, the deprecated list methods, the name lists and the comparator against PHP over a scripted driver (20 cases, `scripts/record.sh dbal-pgsql-schema`); on a live server (`DBAL_TEST_PGSQL_URL`): PostgreSQLSchemaManagerTest with the tests it inherits from SchemaManagerFunctionalTestCase (63 of 64 written; `testGenerateAnIndexWithPartialColumnLength` upstream does not run on PostgreSQL), Functional/Schema/PostgreSQL AlterColumnCollationTest (1), ComparatorTest (4) and SchemaTest (1), Functional/Platform/ColumnTest/PostgreSQL (8) |
| The `sqlsrv` and `pdo_sqlsrv` drivers (the `sqlsrv` and `pdo_sqlsrv` cargo features) on what Microsoft's ODBC Driver 18 gives PHP's sqlsrv and pdo_sqlsrv extensions, over [tiberius](https://crates.io/crates/tiberius) 0.13 (TDS in Rust) on a blocking socket, synchronous: SQL batches for statements without parameters and `sp_prepexec`/`sp_unprepare` for prepared ones, the first result of the SQL, the diagnostic records (`[Microsoft][ODBC Driver 18 for SQL Server][SQL Server]...`, ODBC's `SQLSTATE`s), the bound types of each extension (sqlsrv's PHP types; pdo_sqlsrv's strings, `nvarchar` and `varbinary`), sqlsrv's typed values and pdo_sqlsrv's strings, `rowCount()`, `lastInsertId()` (`@@IDENTITY`), transactions, `quote()`, the DSN and connection options (`APP`, `Encrypt`, `TrustServerCertificate`, `MultipleActiveResultSets`; PDO attributes from the int keys of `driverOptions`), `PortWithoutHost`, `Error`, the SQL Server exception converter | `Driver/SQLSrv/**`, `Driver/PDO/SQLSrv/**`, `Driver/AbstractSQLServerDriver.php`, `Driver/AbstractSQLServerDriver/Exception/PortWithoutHost.php`, `Driver/API/SQLSrv/ExceptionConverter.php` | Driver/SQLSrv/DriverTest (1), Driver/PDO/SQLSrv/DriverTest (3); on a live server (`DBAL_TEST_SQLSRV_URL`): Functional/Driver/SQLSrv/DriverTest (3), Functional/Driver/PDO/SQLSrv/DriverTest (5); both drivers checked against PHP on SQL Server 2022 (`tests/sqlsrv_vectors.rs`, `scripts/record.sh dbal-sqlsrv`: bound types, fetched values, errors, statement sequences, connection errors) |
| Schema manager on SQL Server: `SQLServerSchemaManager` (the deprecated `select*()`/`_getPortable*()` path, default constraints, column collations and comments, `schema.table` names, sequences and views, `createComparator()` with the database collation, `migrateSchema()`), `SQLServerMetadataProvider` (the `sys.*` queries, through `IntrospectingSchemaProvider`), `SQLServerPlatform::createMetadataProvider()` and `createSchemaManager()` (a `SchemaManager::SQLServer`) | `Schema/SQLServerSchemaManager.php`, `Platforms/SQLServer/SQLServerMetadataProvider.php` | on a live server (`DBAL_TEST_SQLSRV_URL`, either driver): SQLServerSchemaManagerTest with the tests it inherits from SchemaManagerFunctionalTestCase (44; 3 upstream does not run on SQL Server), Functional/Platform/ColumnTest/SQLServer (6) |
| The `oci8` and `pdo_oci` drivers (the `oci8` and `pdo_oci` cargo features) on what the Oracle Call Interface gives PHP's oci8 and pdo_oci extensions, over [oracledb](https://crates.io/crates/oracledb) 26.0.0-beta.7 (Oracle's thin client in Rust, no Instant Client), synchronous: the Easy Connect string, `charset` (`US7ASCII` without it), oci8's shared, persistent and exclusive connections, `InitializeSession`, positional placeholders converted to named ones, the bound types of each extension (oci8's `SQLT_*` binds, pdo_oci's PDO types), values as text in the session's NLS formats, `RAW` and LOBs (pdo_oci's LOB streams), OCI's statement cache as far as it shows in a bound select-list item, the prefetch (the first 100 rows at execute, the rest as they are fetched), `rowCount()`, `lastInsertId()` (a sequence), transactions and `ExecutionMode`, `quote()`, the errors (`ORA-...`, pdo_oci's `SQLSTATE[HY000]: General error: ...`), the Oracle exception converter | `Driver/OCI8/**`, `Driver/PDO/OCI/**`, `Driver/AbstractOracleDriver.php`, `Driver/API/OCI/ExceptionConverter.php` | Driver/OCI8/DriverTest (1), Driver/PDO/OCI/DriverTest (2); on a live server (`DBAL_TEST_OCI_URL`): Functional/Driver/OCI8/DriverTest (1), ResultTest (1), StatementTest (2), Functional/Driver/PDO/OCI/DriverTest (1); both drivers checked against PHP on Oracle Database 23 Free (`tests/oci_vectors.rs`, `scripts/record.sh dbal-oci`: bound types, fetched values, errors, statement sequences, connection errors) |
| Schema manager on Oracle: `OracleSchemaManager` (the deprecated `select*()`/`_getPortable*()` path over the `ALL_*` views, the `OWNER` as the database, quoted identifiers, sequences and views, `createDatabase()` as a user with `GRANT DBA`, `dropTable()` with its autoincrement sequence and trigger), `OracleMetadataProvider` (the `ALL_*` queries, through `IntrospectingSchemaProvider`), `OraclePlatform::createMetadataProvider()` and `createSchemaManager()` (a `SchemaManager::Oracle`) | `Schema/OracleSchemaManager.php`, `Platforms/Oracle/OracleMetadataProvider.php` | on a live server (`DBAL_TEST_OCI_URL`, either driver): OracleSchemaManagerTest with the tests it inherits from SchemaManagerFunctionalTestCase (42; 6 upstream does not run on Oracle), Functional/Schema/Oracle/ComparatorTest (1), Functional/Platform/ColumnTest/Oracle (2 of 5) |
| The `ibm_db2` driver (the `ibm_db2` cargo feature) on what IBM's CLI driver gives PHP's ibm_db2 extension, over [odbc-api](https://crates.io/crates/odbc-api) 30 (IBM's CLI is an ODBC driver; the driver links its `libdb2o` as the ODBC library) with [ouroboros](https://crates.io/crates/ouroboros) for the cursor that borrows its prepared statement, synchronous: the `DataSourceName` (a cataloged database or a connection string), persistent connections, every bound value as PHP's string (`null` as `NULL`, `false` as `''`), LOB streams read at execute, the fetched values (`SMALLINT`/`INTEGER` as ints, `REAL`/`DOUBLE` as floats, `BOOLEAN` as bools, the rest strings; text and `FOR BIT DATA` cut at a NUL byte, `BLOB` whole), `rowCount()` (`-1` for a query), `lastInsertId()` (`IDENTITY_VAL_LOCAL()`, `NoIdentityValue`), transactions through autocommit, `quote()`, the server version (`VV.RR.MMFF`), the CLI's messages and ODBC 3 `SQLSTATE`s (with ` SQLCODE=` where the extension adds it), `ConnectionError`, `ConnectionFailed`, `PrepareFailed`, `StatementError`, `CannotCopyStreamToStream`, `AbstractDB2Driver` and the Db2 exception converter | `Driver/IBMDB2/**`, `Driver/AbstractDB2Driver.php`, `Driver/API/IBMDB2/ExceptionConverter.php` | on a live server (`DBAL_TEST_DB2_URL`): Functional/Driver/IBMDB2/DriverTest (1; 2 upstream does not run on Db2); checked against PHP's ibm_db2 on Db2 11.5.8 (`tests/ibm_db2_vectors.rs`, `scripts/record.sh dbal-db2`: bound types, fetched values, errors, statement sequences, connection errors) |
| Schema manager on Db2: `DB2SchemaManager` (the deprecated `select*()`/`_getPortable*()` path over the `SYSCAT` views, `CODEPAGE 0` columns as binary, views from their `TEXT`), `Db2MetadataProvider` (the `SYSCAT` queries of the `CURRENT USER` schema, through `IntrospectingSchemaProvider`; no database names, schema names or sequences), `DB2Platform::createMetadataProvider()` and `createSchemaManager()` (a `SchemaManager::DB2`) | `Schema/DB2SchemaManager.php`, `Platforms/Db2/Db2MetadataProvider.php` | on a live server (`DBAL_TEST_DB2_URL`): Db2SchemaManagerTest with the tests it inherits from SchemaManagerFunctionalTestCase (32; 11 upstream does not run on Db2), Functional/Platform/ColumnTest/IBMDB2 (6 of 8; 2 upstream does not run on Db2) |
| On `pdo_sqlite`: the comparator against introspected tables (default values, float defaults converging after `alterTable()`, explicit column renames, collation changes), foreign key violations raised as `ForeignKeyConstraintViolationException` (insert, update, delete, truncate, in transactions and savepoints), string and binary columns round-tripped through their types, `alterTable()` with added defaults (the table rebuild for `CURRENT_TIMESTAMP` on a populated table), length, precision and scale changes and renames that keep the column order, the default expressions, the platform's expression and quoting SQL run on the database, and a table in an attached database | `Schema/Comparator.php`, `Platforms/SQLite/Comparator.php`, `Schema/SQLiteSchemaManager.php`, `Driver/API/SQLite/ExceptionConverter.php`, `Types/{String,Binary}Type.php` | Functional Schema/ComparatorTest (3), Schema/SQLite/ComparatorTest (1), ForeignKeyExceptionTest (4), ForeignKeyConstraintViolationsTest (3 of 8; the other 5 upstream does not run on SQLite), Platform/ColumnTest/SQLite (8), the other functional Platform tests on SQLite (AddColumnWithDefaultTest 2, AlterColumnLengthChangeTest 1, AlterColumnTest 1 of 3, AlterDecimalColumnTest 1, BitwiseExpressionTest 2, ConcatExpressionTest 1, DateExpressionTest 1, DefaultExpressionTest 3, LengthExpressionTest 1, ModExpressionTest 1, OtherSchemaTest 1, PlatformRestrictionsTest 1, QuotingTest 2, RenameColumnTest 3; `tests/functional_platform_*_test.rs`; OtherSchemaTest reopens the attached file with the `sqlite3` driver). The functional tests' `SQLite` connections have the `EnableForeignKeys` middleware (`PRAGMA foreign_keys=ON` on connect), as upstream's test setup gives them | 
| On `pdo_sqlite`: `modifyLimitQuery()` results, `escapeStringForLike()` in a `LIKE ... ESCAPE`, temporary tables inside transactions, binary parameters and `ArrayParameterType::BINARY` lists, the round trip of values through the mapping types (boolean, integer, bigint, float, string, text, json, json_object, jsonb_object, date and time, decimal, number, guid, ascii_string, binary, enum), unique constraint violations as `UniqueConstraintViolationException`, result metadata (`InvalidColumnIndex`, also after `free()`), the introspection of unsigned integers | `Platforms/SQLitePlatform.php`, `Driver/PDO/Result.php`, `Types/*.php`, `Driver/API/SQLite/ExceptionConverter.php`, `Schema/SQLiteSchemaManager.php` | Functional ModifyLimitQueryTest (9), LikeWildcardsEscapingTest (1), TemporaryTableTest (2), BinaryDataAccessTest (12), TypeConversionTest (9), ResultMetadataTest (4 of 5), UniqueConstraintViolationsTest (3 of 8), BlobTest (8), Types/{AsciiString,Binary,Decimal,Guid,Json,JsonObject,Jsonb,JsonbObject}Test, Types/BigIntTypeTest (1 of 2), Types/NumberTest (2), Types/EnumTypeTest (2 of 4), Ticket/DBAL752Test; the rest upstream does not run on SQLite |

Vectors: `scripts/record.sh dbal` runs `oracle/recorders/doctrine_dbal.php`
and writes `tests/data/php.json`: the upstream data providers, the
tokens that the real parser gives for generated statements, and
`QueryBuilder` call sequences with each call's result, the final SQL or
exception, and the parameters, and PHP's answers for generated date
formats, date texts and interval durations, and `SQLitePlatform`'s
outputs on generated expressions, tables and table diffs (`sqlite_platform`).
Some date rows depend on the clock (`now`, an empty text), so a new
recording changes them.

`ConnectionStandIn` is the part of `Connection.php` the query builder
uses (`getDatabasePlatform()`, `quote()`, `createExpressionBuilder()`,
`createQueryBuilder()`); `Connection` implements it, and a test can too.

Connection vectors: `scripts/record.sh dbal-connection` runs
`oracle/recorders/doctrine_dbal_connection.php` and writes
`tests/data/connection.json`: the providers of DsnParserTest,
DriverManagerTest, NamedParametersTest and DataAccessTest; the tables of
the functional tests as `SQLitePlatform` creates them; the SQL that
`SQLitePlatform` builds for those tests; and `pdo_sqlite`'s answers for
bindings, errors, `lastInsertId()` and connect parameters
(`tests/pdo_sqlite_vectors.rs`).

## Differences

[differences.md](differences.md) is the complete list, with the reason and
the test of each. This section explains them in more detail.

PHP's parser is one PCRE pattern, and `SQL\Parser\Exception\RegularExpressionError`
tells that PCRE stopped at one of its limits. These matchers do not
backtrack and have no such limit, so `parse()` never gives it. In
4.6.0 PHP parses all the 3,027 recorded statements too, each with the
same calls (`tests/parser_vectors.rs`); 4.5.0 refused some long ones.

- A list parameter given as an object is refused with the `TypeError`
  message that `count()` gives for a non-countable value. For a
  `\Countable` object PHP's message names `appendTypedParameter()` and a
  file path instead.

### Query

- QueryBuilderTest `testExecuteQueryWithResultCaching` mocks
  `Connection::executeQuery()` to check that it gets the profile; here
  the builder runs on a connection whose configuration has a result
  cache, and the second run reads the cached rows.
- QueryBuilderTest `testExecuteStatement` passes named parameters to `?`
  placeholders, which only a mocked `Connection::executeStatement()`
  accepts (a real one throws `MissingPositionalParameter`); its mock is a
  `ConnectionOverrides`.
- `(string) $qb` is `get_sql()`, which returns the exceptions that PHP's
  `__toString()` throws; there is no `Display`.
- A `QueryBuilder` given to `with()`, `union()` or `addUnion()` is moved
  into the query (and shared by its clones, as PHP shares the object). PHP
  keeps a reference, so changing the sub-builder afterwards changes the
  outer query; in Rust it cannot be changed once given.
- `clone` gives `stdClass`, `ArrayObject` and recorded-class (generic)
  parameters a new identity, as `__clone()` does. Other objects
  (closures, enum cases, custom `PhpObject`s) are shared: they have no
  general copy here, and PHP refuses to clone an enum case (`Error`),
  which `Clone` cannot report.
- An unknown join alias that is a canonical decimal integer (`'9'`)
  becomes an int array key in PHP, and `UnknownAlias::new()` refuses it
  with a `TypeError` naming the file and line. The port throws the
  `UnknownAlias` that PHP means; `tests/query_builder_vectors.rs` checks
  that this is the only difference in the recorded sequences.
- SQL fragments are Rust strings (UTF-8); PHP accepts any bytes.
  Parameter values and keys keep PHP's types (`Value`, `Key`).
- PHP's variadic arguments are a first argument and a list (`where($p,
  [])`, `addSelect('a', &[])`); PHP's default arguments are explicit:
  `DEFAULT_PARAMETER_TYPE` (`ParameterType::STRING`),
  `ConflictResolutionMode::default()` (`ORDINARY`), `UnionType::default()`
  (`DISTINCT`), `distinct(true)`.
- `modifyLimitQuery()` is final in PHP; a Rust trait method cannot be
  final, so platforms must override `do_modify_limit_query()` only.
- PHP's `From` class is `FromTable`, so that it does not shadow Rust's
  `From` trait.

### Types

- Streams are `php_value::stream` resources (`Value::Resource`):
  `BinaryType`, `BlobType`, `JsonType`, `JsonObjectType`, `SimpleArrayType`
  and `TextType` read a stream with `stream_get_contents()`, and `BlobType`
  gives a `php://temp` stream for a string, as upstream does.
- IANA time zones and the default time zone
  (`date_default_timezone_set()`) are php-value's; the default is per
  thread, so each test sets and restores its own. The UTC date-time tests
  that use America/New_York still use the fixed offset -05:00, which gives
  the same answers for the January dates they convert.
- Date and interval texts outside what php-value reads (relative words,
  `R` recurrences, `/` periods, texts of only blanks) are refused
  (`ConversionError::Unsupported`) instead of answered.
- `TypeError` messages leave out PHP's `called in <file> on line <n>`
  suffix.
- `getEnumDeclarationSQL()` refuses a `length` that is not an int and values
  that are not UTF-8 (`Exception` class `Unsupported`), where PHP casts;
  `getDecimalTypeDeclarationSQL()` likewise refuses an array or object
  precision or scale.
- `TypeAlreadyRegistered` and `TypeNotRegistered` name the instance by a
  hash of its address, not by PHP's `spl_object_hash()`.
- `BigIntType` with an out-of-range float throws the `AssertionError`
  PHP throws with assertions on (as under PHPUnit); with assertions off
  PHP returns the value.
- `BcMath\Number` is not in the oracle image; its parsing and comparison
  were checked on PHP 8.4.27 with the bcmath extension and are pinned in
  php-value's unit tests.

### Console

- The `Tools\Console` commands are behind the optional `console` feature
  (upstream suggests symfony/console for them). A command runs the
  connection's async calls on the current Tokio runtime, which must be a
  multi-threaded one, or on a new current-thread runtime; a DBAL
  exception leaves it as a `ConsoleError::Other` of the same class and
  message.

### Connection

- The API is async (PLAN.md, decision 22): the methods that may reach the
  database are `async fn`; a driver result is read at execute time, so
  `Result`'s `fetch*()` and `iterate*()` are synchronous. One connection
  serves one task at a time, as one PDO handle does.
- `driverOptions` (PDO attributes) are ignored; `persistent` is not
  supported (upstream skips its test on `SQLite`). On `pdo_mysql` and
  `pdo_pgsql` it shows only in `PDO::getAttribute()`.
- `getColumnName()` past the last column: PDO answers `100 another row
  available` when nothing was fetched yet and rows remain; that rule is
  kept, but after every row was fetched the port throws
  `InvalidColumnIndex` where PDO's message can depend on the statement's
  state.
- A `PDOException` is not a separate level of the `previous` chain: the
  driver's exception is the `PDO\Exception` itself.
- `wrapperClass` is `Doctrine\DBAL\Connection`,
  `PrimaryReadReplicaConnection`, or a class that extends `Connection`
  declared with `register_wrapper_class()` (a `WrapperClass`: its name
  and the constructor that builds its `Connection`, with the
  `ConnectionOverrides` of the methods it overrides); any other class is
  refused with `InvalidWrapperClass`. `is_connection_class()` is
  `is_a($class, Connection::class, true)` and `Connection::instance_of()`
  is `instanceof`. `new_connection($class, $params, $driver, $config)`
  is `new $class($params, $driver, $config)` for those classes, over a
  driver the caller already has.
  A custom `driverClass` is registered with `DriverManager::get_connection_with()`
  (a `DriverClass`), and a DSN's driver class must be declared to
  `DsnParser`.
- Every driver of the driver map is ported. `pdo_mysql`, `mysqli`,
  `pdo_pgsql`, `pgsql`, `sqlsrv`, `pdo_sqlsrv`, `oci8`, `pdo_oci` and
  `ibm_db2` build a connection without their cargo feature, but
  `connect()` refuses with `Unsupported`.
- `sqlsrv` and `pdo_sqlsrv` (the `sqlsrv` and `pdo_sqlsrv` features) run
  on tiberius, not on Microsoft's ODBC driver: they give what the ODBC
  driver gives the PHP extensions, as recorded from PHP 8.4.27 on Linux
  with ODBC Driver 18 (`tests/sqlsrv_vectors.rs`). What differs:
  - No MARS (several active result sets). A batch that leaves a
    transaction open outside an API transaction (`BEGIN TRANSACTION` in
    `exec()`) is rolled back and fails with error 3997, as with the
    extensions' MARS connection; a statement reads its whole first result
    into memory.
  - Strings are sent as Unicode and the server converts them to a
    `varchar` parameter; the ODBC driver on Linux converts them with
    iconv, which transliterates a character outside the code page (`Я`
    as `YA`, where the server gives `?`). With a UTF-8 collation (upstream
    CI's `Latin1_General_100_CI_AS_SC_UTF8`, which the tests use) both
    keep the character.
  - A truncation can report error 8152 (`String or binary data would be
    truncated.`) where PHP reported 2628 with the column and value: the
    server gives 8152 when a session reuses the cached plan of a
    temporary table from an earlier session with the same id.
  - A failed login reports the server's first error; a missing database
    (4060) adds the `Login failed` record (18456) that ODBC shows after
    it. A TLS failure has a fixed message.
  - sqlsrv always returns dates as strings (`ReturnDatesAsStrings`, as
    DBAL sets it) and always uses UTF-8 (`CharacterSet`); other
    `sqlsrv_connect()` options are ignored.
  - A `PRINT` (or another informational message) before a result set
    does not give an empty first result: the result set is the first.
  - The native connection is the driver's connection object
    (`sqlsrv::is_sqlsrv()`, `pdo_sqlsrv::Pdo`); `Pdo::get_attribute()`
    gives the attributes set at connect, and `PDO::ATTR_CASE` changes
    the case of fetched column names.
- `oci8` and `pdo_oci` (the `oci8` and `pdo_oci` features) run on
  Oracle's thin client (oracledb), not on the Oracle Call Interface: they
  give what OCI gives the PHP extensions, as recorded from PHP 8.4.27 with
  Instant Client (`tests/oci_vectors.rs`). What differs:
  - The thin client has no statement cache of OCI's kind. The driver
    keeps a mirror of it (20 statements, `oci8.statement_cache_size`) for
    what it shows: a bind variable in a select list keeps the type of the
    execution that cached the statement (a LOB bound to one cached as text
    fails with ORA-03106, a binary value comes back as hex).
  - The session's module (`SYS_CONTEXT('USERENV', 'MODULE')`) is the Rust
    program, not `php@<host>`.
  - Any `charset` other than none is spoken as UTF-8; without one the
    client speaks `US7ASCII`, as OCI does.
  - oci8's shared connections (`oci_connect()` with the same arguments)
    are shared within a thread while one is open; persistent ones stay
    open for the life of the process, and another thread gets one when
    nobody uses it. Two requests on one thread of an asynchronous server
    still share: give the driver option `exclusive` there.
  - A pdo_oci LOB stream reads the column's locator; the streams of
    earlier rows read the latest row's LOB, as pdo_oci's do.
  - The recorded vectors are taken as a user without `DBA`: oci8 describes
    a bound select-list item differently for a user that has it, and
    upstream's test setup grants it (`createDatabase()`).
- `ibm_db2` (the `ibm_db2` feature) calls IBM's CLI driver as PHP's
  ibm_db2 extension does, through odbc-api: the CLI is an ODBC driver,
  so the calls give the same diagnostics, as recorded from PHP 8.4.27
  with ibm_db2 on Db2 11.5.8 (`tests/ibm_db2_vectors.rs`). The CLI
  library that odbc-api can link (`libdb2o`, 64-bit lengths) is the one
  of a Db2 install or of IBM's ODBC/CLI driver package; the tests build
  and run in a container from Db2's image (README.md at the repository
  root, Live Db2 tests). The other crates looked at: IBM's `ibm_db`
  crate (raw FFI over the same CLI, which this crate's no-`unsafe` rule
  rules out) and pure-Rust DRDA clients (none complete enough to give
  the CLI's messages and `SQLSTATE`s); odbc-api is maintained, safe, and
  makes the same CLI calls. What differs:
  - The application name the server sees is the Rust program, not `php`.
  - The `driverOptions` are not passed to `db2_connect()` (DBAL passes
    them; the CLI's connection attributes are not set).
  - A LOB stream bound with `ParameterType::LARGE_OBJECT` is read into
    memory at execute and bound as a binary value, where the extension
    copies it to a temporary file (`DB2_PARAM_FILE`), so
    `CannotCreateTemporaryFile` is never raised.
  - The server version is read from `sysproc.env_get_inst_info()` (the
    same `VV.RR.MMFF` as `SQL_DBMS_VER`, which odbc-api does not expose).
- `pdo_pgsql` (the `pdo_pgsql` feature) speaks the protocol itself on the
  `postgres-protocol` crate, as libpq would: sqlx and tokio-postgres
  read and bind values in the binary format, where pdo_pgsql sends text
  parameters and reads text results. It always runs with prepares
  disabled (DBAL's default): `driverOptions`, `persistent` and
  `ATTR_DISABLE_PREPARES => false` are ignored. TLS is rustls's, with
  libpq's rules and messages (`src/driver/pdo_pgsql/tls.rs`): each
  `sslmode`, `sslrootcert`, `sslcert`, `sslkey` and `sslcrl`, their
  variables (`PGSSLMODE`, ...) and the files in `~/.postgresql`, and SCRAM
  with channel binding. The limits are those of rustls: TLS 1.2 and 1.3,
  and no check of a certificate of X.509 version 1. `gssencmode` is
  ignored; Kerberos, GSSAPI and SSPI authentication are not supported. A `bytea` value is the bytes
  as a string, where pdo_pgsql gives a stream. `connect_timeout` bounds
  each read and write of the startup, where libpq bounds the whole of it.
  Without `user`, `password`, `host` or `port` it reads `PGUSER`
  (then `USER` or `USERNAME`), `PGPASSWORD`, `PGHOST` (then the socket
  `/var/run/postgresql`) and `PGPORT` (then 5432), as libpq does; the
  other libpq variables, `.pgpass` and service files are not read. The
  driver's functional tests need a server (README.md, Live PostgreSQL
  tests).
- `pdo_mysql` (the `mysql` crate, the `pdo_mysql` feature) prepares
  statements on the server and binds the values, as
  `PDO::ATTR_EMULATE_PREPARES` off does (PDO's default for `pdo_mysql`
  writes them into the SQL; this repository binds every value): a
  syntax error comes from `prepare()`, `prepare()` refuses several
  statements (PDO runs them as `query()` does), and a named placeholder
  used twice binds its value twice. A `FLOAT` read from a prepared
  statement is rounded to 6 significant digits (`FLT_DIG`), where PDO's
  emulated prepares read the text. TLS is the `mysql` crate's, on rustls,
  with mysqlnd's rules and messages (`src/driver/mysql_tls.rs`): one of the
  `PDO::MYSQL_ATTR_SSL_*` options asks for it, and
  `MYSQL_ATTR_SSL_VERIFY_SERVER_CERT => false` turns off the check of the
  certificate. The crate also trusts Mozilla's list of authorities, wants
  an authority and an alternative name (SAN) in a certificate that it
  checks. TLS with `unix_socket` fails, as in PHP. The driver ignores the other
  `driverOptions` and `persistent`;
  without `host` (or with `localhost`) PDO uses the Unix socket, where
  this driver connects over TCP unless `unix_socket` is given;
  the state of the transaction is a flag of the driver, where PDO reads the
  server's status: after an implicit commit (`CREATE TABLE`) a `commit()`
  succeeds here and fails in PHP; the messages of network errors are the
  operating system's. The driver's functional tests need a server
  (README.md, Live MySQL tests).
- `mysqli` (the `mysql` crate, the `mysqli` feature) keeps no
  `persistent` connection between connections (the `host` check is
  kept); TLS (the `ssl_*` parameters and the flags `MYSQLI_CLIENT_SSL` and
  `MYSQLI_CLIENT_SSL_DONT_VERIFY_SERVER_CERT`) is as in `pdo_mysql` above; of the
  `driverOptions` it reads `MYSQLI_OPT_CONNECT_TIMEOUT`,
  `MYSQLI_INIT_COMMAND`, `MYSQLI_OPT_READ_TIMEOUT`,
  `MYSQLI_OPT_WRITE_TIMEOUT`, `MYSQLI_OPT_SSL_VERIFY_SERVER_CERT` (which
  changes nothing in PHP either) and `MYSQLI_OPT_INT_AND_FLOAT_NATIVE`, and
  refuses the other options mysqlnd knows with `Unsupported`. A
  `LARGE_OBJECT` stream is read in chunks of 8192 bytes and sent with the
  other parameters (mysqli sends it with `send_long_data()`); a closed
  resource gives `NonStreamResourceUsedAsLargeObject`. Any other
  `LARGE_OBJECT` value binds as the string it converts to. The `mysql` crate always
  enables several statements per query, so `exec()` asks the server to
  prepare SQL with an inner `;` first and gives its syntax error, as
  mysqli's single-statement query does. The socket and network messages
  are those of `pdo_mysql` above. Functional/Driver/Mysqli/StatementTest
  reads the closed `mysqli_stmt` through reflection; dropping the Rust
  statement leaves nothing to read, so the test checks that the server
  closed it (`Com_stmt_close`).
- `pgsql` (the `pgsql` feature) runs on the protocol code of `pdo_pgsql`
  above, with its TLS (Doctrine gives `pg_connect()` `sslmode` alone; the
  files come from the environment or the home directory) and its limits
  (`gssencmode` is ignored).
  `pg_connect()` sets no `connect_timeout`, so the connection waits as
  long as the network does. libpq reads all the results of a query at
  once; the results that `pg_get_result()` has not taken are counted, so
  the next sends fail as in PHP. The `ErrorException` of a failed
  connection has the warning's message, without its severity, file and
  line. A parameter of the wrong type is the `TypeError` of the
  connection string's closure. `quote()` does not check that the value
  is valid in the client encoding (libpq returns an error for an
  incomplete character). Functional/Driver/PgSQL/StatementTest reads
  the statement name from `pg_prepared_statements` instead of reflection.
  ResultTest `testResultIsFreedOnDestruct` is n/a: it uses the native
  result after the `Result` that freed it, and a Rust `Result` owns its
  native result, so that use does not compile.
- Parameter types are a `BTreeMap` (integer keys first), so
  `is_string(key($types))` is true only when every key is a string; PHP
  looks at the first key in insertion order. Mixed keys do not occur in
  DBAL's own calls.
- An `ArrayParameterType` that reaches `getBindingInfo()` (a value that
  was not expanded) throws the `TypeError` of PHP's parameter check, with
  its message but without the `called in <file> on line <n>` suffix.
- `ConnectionStandIn` is synchronous: through it, `quote()` and the
  platform connect when needed, as in PHP, by polling once. The blocking
  drivers do not wait; an async connection or a driver that waits gives
  `Unsupported` until `connect()` is awaited.
- The clients behind the drivers block their thread. On tokio's
  multi-thread runtime each call runs in `block_in_place()`
  (`src/driver/blocking.rs`), so the worker first gives its other tasks to
  another thread and a slow query, or one that waits for a lock, holds up
  its own request only. The call still finishes at the first poll. On a
  current-thread runtime it blocks the runtime; in a `LocalSet` on a
  multi-thread runtime `block_in_place()` panics. `pdo_pgsql` has an
  async mode too (`src/driver/mode.rs`, README.md, Async connections): the
  same code on Tokio's sockets. So has `pdo_mysql`, on the `mysql_async`
  crate (`src/driver/pdo_mysql/async_connection.rs`), and `sqlsrv` and
  `pdo_sqlsrv`, on tiberius in both modes.
- `executeQuery()`'s optional `$qcp` is a separate method,
  `execute_query_with_profile()`. ConnectionTest's cache test mocks
  `QueryCacheProfile` (a value here): it gives the profile the key
  `cacheKey` and checks that the result is saved under the real key
  made from the parameters without the password.
- The `sqlite3` driver reads all rows of a run on the first fetch after
  a reset, so an error after a run's first rows comes on that fetch (PHP:
  on the fetch of the failing row); a statement of only whitespace or
  comments prepares as one that runs nothing. Its native connection is the
  rusqlite connection (PHP: the `SQLite3` object, whose own methods are
  not ported).
- `Configuration::setSchemaManagerFactory()` takes an
  `Arc<dyn SchemaManagerFactory>`, whose `createSchemaManager()` returns
  a boxed future of a `SchemaManager`: a custom factory gives one of the
  ported managers (Rust has no subclasses of them), on the platform it
  likes. `createSchemaManager()` asks the configuration's factory each
  time, as PHP's connection keeps the one it was constructed with.
- `Deprecation::triggerIfCalledFromOutside()` looks at the backtrace; here
  a method that the package calls too is `#[track_caller]` and looks at
  its caller's file. Rust gives no caller for a call through
  `dyn AbstractPlatform`, so `getReservedKeywordsList()`,
  `supportsColumnLengthIndexes()` and the primary key case of
  PostgreSQL's `getDropIndexSQL()` raise their notice only on the
  platform's own type.
- The tests upstream skips on every ported platform (ConnectionTest's
  three savepoints-not-supported tests and `testPersistentConnection`,
  WriteTest `testLastInsertIdNotSupported`) are n/a; the others run on a
  live server.

### MySQL, MariaDB, PostgreSQL, Oracle, SQL Server and DB2 platforms

- A method that calls `parent::` calls the default body, which lives in
  `abstract_platform::parent` as a free function the trait default also
  calls. The `AbstractMySQLPlatform` methods are written once and
  expanded into each `MySQL` platform's impl.
- `convertBooleans()`, `convertBooleansToDatabaseValue()` and
  `createWithSQLBuilder()` return a `Result`: `PostgreSQLPlatform` throws
  `UnexpectedValueException` for an unknown boolean literal and
  `MySQLPlatform` throws `NotSupported` for `WITH`.
- The `MySQL` `getAlterTableSQL()` works on a copy of the `TableDiff`
  (PHP changes the caller's diff while it drops and re-creates foreign
  keys around renamed indexes).
- `MariaDBPlatform`'s foreign keys of renamed indexes are the old
  table's less the dropped ones by their key (`array_diff_key()`): the
  comparator's diffs keep the keys it gave them, and a diff built by hand
  has a list's keys. A foreign key is left out when it equals a modified
  one (PHP compares object identity). `instanceof JsonType` is the
  `JsonType` and `JsonbType` classes.
- `SQLServerPlatform::doModifyLimitQuery()` matches its two patterns
  (`/^SELECT\s+DISTINCT/im`, `/[\s]+order\s+by\s/im`) by hand, with
  PCRE's `\s` and multiline `^`.
- The `MySQL` schema manager helpers (`getColumnTypeSQLSnippet()`,
  `fetchTableOptionsByTable()`) and `instanceof MariaDBPlatform` are the
  `AbstractMySQLPlatform` trait, which every `MySQL` and `MariaDB`
  platform implements; the schema manager and metadata provider hold a
  `&dyn AbstractMySQLPlatform`.
- `createSchemaManager()` gives a `SchemaManager`, the enum of the ported
  managers (`SQLite`, `MySQL`, the latter for every `MySQL` and
  `MariaDB` platform, `PostgreSQL`, `SQLServer`, `Oracle` and `DB2`), which forwards the `AbstractSchemaManager`
  methods to its variant (the trait is not object safe). Its
  `createComparator()` is `async` and gives a `SchemaComparator` that
  dereferences to `Comparator`. `createMetadataProvider()` is
  `MySQLMetadataProvider::new()`, which is `async`: its constructor reads
  the current database.
- `MySQLSchemaManager::createComparator()` is `async` (it reads the
  database's default character set and collation). The comparator calls
  its charset and collation providers synchronously, so the
  connection-backed providers poll their query once: a driver whose query
  has to wait refuses with an "unsupported" exception. On an async
  connection `create_comparator()` reads both lists of the server first
  (`LoadedMetadataProvider`). The caching
  providers do not cache a failed lookup, as PHP's exception leaves the
  cache unset.
- `PostgreSQLSchemaManager` keeps the current schema it reads (`SELECT
  current_schema()`, once), as PHP's `getCurrentSchemaName()` caches it;
  `_getPortableTableDefinition()` is not `async`, so the methods that hand
  it rows read the schema first, once they have a row, at the point where
  PHP reads it. Its `createComparator()` is not `async` (the
  `SchemaManager` enum's is).
- `AbstractMySQLDriver` picks the platform from the server version with
  a port of PHP's `version_compare()`; `MariaDB` versions are read as its
  regular expression reads them, and a malformed one is
  `InvalidPlatformVersion`. The
  functional `MySQL` tests run on a live server (README.md at the
  repository root, Live MySQL tests).
- `SQLServerSchemaManager` keeps the database collation and the current
  schema it reads, once each, as PHP caches them; the methods that hand
  rows to the synchronous `_getPortable*()` methods read the schema
  first.
- Platform/ColumnTest on Db2: the unicode cases of the string tests fail
  in PHP too on Db2 11.5 (a UTF-8 database whose lengths count bytes: the
  CLI refuses the value with CLI0109E, `22001`), and assert that failure.
  On Oracle too: Oracle Database 23 Free refuses them with ORA-12899 (the
  column length counts bytes), and the tests assert that;
  the binary tests run on oci8 only, as pdo_oci inserts a binary value
  bound as a LOB into a `RAW` column as `NULL` (ORA-01400), in PHP too.
- The Oracle test setup (`initializeDatabase()`) ends the test user's
  open sessions before it drops the user: oci8's shared and persistent
  connections of the test process keep sessions that `DROP USER` would
  fail on.

### SQLite platform and Schema

- The `AbstractPlatform` methods that PHP declares abstract and that this
  slice adds (`getLocateExpression()`, `getDateDiffExpression()`,
  `getDateArithmeticIntervalExpression()`, `getCurrentDatabaseExpression()`,
  `getAlterTableSQL()`, `getListViewsSQL()`,
  `getSetTransactionIsolationSQL()`, `getCommonIntegerTypeDeclarationSQL()`)
  have default bodies that throw `NotSupported` naming the method, and
  `initializeDoctrineTypeMappings()` and `createReservedKeywordsList()`
  default to empty. A platform that does not override them compiles; PHP
  would refuse the class.
- A platform's state (`$doctrineTypeMapping`, `$_keywords`) is a
  `PlatformState` the platform hands out (`platform_state()`). A platform
  that hands out none (the test stubs) has no type mapping, and
  `getReservedKeywordsList()` builds a new list on each call.
- The editors (`TableEditor`, `ColumnEditor`, `IndexEditor`,
  `ForeignKeyConstraintEditor`, `UniqueConstraintEditor`,
  `PrimaryKeyConstraintEditor`) are by-value builders. A call PHP throws
  from at once (an invalid name, an existing or missing object) keeps the
  first error, and `create()` returns it; the tests check the exception
  on `create()`.
- `SchemaEditor`, `SequenceEditor` and `ViewEditor` are by-value
  builders too; after a `SchemaEditor` call fails, the later calls change
  nothing (in PHP the exception ends the chain). `modifyTable()` takes a
  function from the table's editor to the changed editor.
- `Schema` owns its tables and sequences: its constructor takes them by
  value (PHP calls `setSchemaConfig()` on the caller's handles, so a
  caller's table changes too), the getters borrow them and
  `createTable()`/`createSequence()` return the stored object mutably.
  `renameTable()` changes the stored table's `_name`, `_namespace` and
  `_quoted` (not its object name), as PHP does. SchemaTest and
  SchemaEditorTest `assertSame()` on tables compare the tables a round trip
  through `edit()` gives; `assertNotSame()` after `clone` compares
  addresses.
- PHP compares objects by identity where this port compares values:
  `TableDiff::unsetAddedIndex()` and `unsetDroppedIndex()` remove every
  equal index. TableTest
  `testAddingFulfillingExplicitIndexOverridingImplicitForeignKeyConstraintIndexWithSameName`
  compares the addresses of the two indexes.
- SQL, identifiers and names are UTF-8 `String`s; a non-UTF-8 PHP string
  given as an option or default is refused (`Unsupported`). A non-string
  given to a `string` parameter (a `bool` column default passed to
  `quoteStringLiteral()`) is the `TypeError` PHP raises under
  `strict_types`, without PHP's `called in` suffix.
- `$options` of `_getCreateTableSQL()` is the `CreateTableOptions` struct
  (the table options plus `primary`, `primary_index`, `indexes`,
  `uniqueConstraints` and `foreignKeys`).
- `AbstractSchemaManager` is a trait (its protected methods are public
  trait methods) and is not object-safe: a connection hands out a
  `SchemaManager` enum, whose own methods are `createComparator()`
  (`async`; `create_comparator_with()` for a config) and
  `migrateSchema()`; `as_sqlite()`, `as_mysql()` and `as_postgresql()`
  give the concrete manager. The current schema name is not cached (`SQLite` has
  none). The schema assets filter is a `Configuration` closure set
  before the connection is made. A PHP regular expression that fails to
  match (PHP's warning and `false`) is an exception.
- A subclass whose constructor skips `parent::__construct()`
  (AbstractOptionallyNamedObjectTest `testSetAccessToUninitializedName`)
  is `AbstractAsset::without_parent_constructor()`.
- `TransactionIsolationLevel` and `LockMode` are at the crate root, as in
  PHP's namespace.
