# Differences from PHP

This is the complete list of the known differences between `php2rs-doctrine-dbal` and
`doctrine/dbal` 4.6.0. Each one has its reason, and the test that fixes the behaviour
of the port. "Types" in the last column means that the compiler enforces it.

Review: tests and source compared with the PHP source on 2026-12-24
(`parity/ported-test-audit.tsv`). A program compared the number of
assertions and the texts of every ported test with the PHP test, and Claude
read those that it reported. Approved by the owner on 2026-12-25,
with Nos. 32 and 52 to 55, which came with TLS. Nos. 56 and 57 came with
the character sets of MySQL on the same day, after that approval. The owner
approved them on 2026-12-25 at 23:27 UTC.

| No. | In PHP | In this port | Reason | Test |
|---|---|---|---|---|
| 1 | Every method that reaches the database returns when the work is done | Those methods are `async`. The drivers of this port finish at the first poll, as PHP blocks; a driver of your own may wait. On tokio's multi-thread runtime they block in `block_in_place()`, so the other tasks go on; in a `LocalSet` there, that panics. `pdo_pgsql`, `pdo_mysql`, `sqlsrv` and `pdo_sqlsrv` with the connection parameter `async` wait without blocking | A program can also use a driver that waits, and a server can answer other requests during a query | `functional_connection_test.rs`, `driver_blocking.rs`, `driver_async.rs` |
| 2 | A result reads its rows while you fetch | The driver has read the result when `execute` ends, so `fetch*()` and `iterate*()` are ordinary functions. sqlite3 reads the rows of a run at its first fetch, so an error in a later row comes at that fetch | A Rust result cannot borrow the connection for as long as PHP does | `functional_result_test.rs`, `sqlite3_vectors.rs` |
| 3 | Every driver is there when its PHP extension is installed | Each driver is a Cargo feature; only SQLite is on by default. Without its feature a connection can be built, and connecting gives an "unsupported" exception | A program compiles only what it uses | `driver_manager_test.rs` |
| 4 | `Tools\Console` works when symfony/console is installed | It is the Cargo feature `console`; the command runs the asynchronous calls itself | Same reason | `tools_console_run_sql_command_test.rs` |
| 5 | A value of a wrong type for a typed parameter is a `TypeError` | It does not compile. Where the port gives a `TypeError`, the text has no ", called in ... on line N" | Rust checks types when it compiles | Types |
| 6 | Default and variable arguments | They are explicit: a list for variable arguments, `None` or a named constant for a default. `executeQuery()` with a cache profile is `execute_query_with_profile()` | Rust has neither | Types |
| 7 | SQL, identifiers and names may hold any bytes | They are UTF-8 strings; an option that is not UTF-8 is refused. Values of parameters and rows may hold any bytes | SQL is text, and Rust text is UTF-8 | `query_builder_vectors.rs` |
| 8 | Parameter types keep the order in which they were given | They are sorted by key, integers first. Only a mix of positional and named types can show it | DBAL itself never mixes them | `expand_array_parameters_test.rs` |
| 9 | `(string) $queryBuilder` gives the SQL | `get_sql()` gives it, or the exception | A conversion to text cannot fail in Rust | `query_builder_test.rs` |
| 10 | A sub-query builder can be changed after it was given to `with()`, `union()` or `addUnion()` | It cannot: the outer query owns it | Rust has one owner for each value | `query_builder_test.rs` |
| 11 | Cloning a query builder clones the objects among its parameters | Plain PHP objects are cloned; closures, enum cases and objects of your own types are shared | They have no general copy in Rust | `query_builder_test.rs` |
| 12 | An unknown join alias that looks like a number is a `TypeError` | It is the `UnknownAlias` exception that PHP means to throw | The `TypeError` is an accident in PHP | `query_builder_vectors.rs` |
| 13 | The SQL parser can stop at a limit of PCRE (`RegularExpressionError`) | It has no such limit | It does not use PCRE; no recorded statement reaches the limit in PHP | `parser_vectors.rs` |
| 14 | `TypeAlreadyRegistered` and `TypeNotRegistered` name the object by its `spl_object_hash()` | By a hash of its address | There are no PHP object numbers | `types_exception_type_already_registered_test.rs` |
| 15 | Date types read every text that PHP's date parser reads | Relative words ("tomorrow"), recurrences and `/` periods are refused with an exception | The date parser of the ports does not read them | `date_vectors.rs` |
| 16 | `BigIntType` with a float out of range returns it when assertions are off | It always gives the `AssertionError` of a PHP with assertions on | A wrong number would go on unseen | `functional_types_big_int_type_test.rs` |
| 17 | The length, precision or scale of a column may be any value that PHP can cast | A length that is not an integer, and an array or object as precision or scale, are refused | A mistake in the mapping is found early | `platforms_mysql_platform_test.rs` |
| 18 | A `wrapperClass` or `driverClass` is any class that inherits the right one | The class is registered (`register_wrapper_class()`, `DriverManager::get_connection_with()`) | Rust has no class inheritance and cannot make an object from a class name | `driver_manager_test.rs` |
| 19 | A platform or schema manager can be inherited and its methods changed | `AbstractPlatform` and `AbstractSchemaManager` are traits. A connection gives the enum `SchemaManager` of the managers that exist; a factory of your own chooses among them | Same reason | `functional_schema_custom_introspection_test.rs` |
| 20 | PHP refuses a platform class that does not write every abstract method | A missing method gives `NotSupported` when it is called | The trait has a default for each | `platforms_support` |
| 21 | `modifyLimitQuery()` is final | It could be overridden; override `do_modify_limit_query()` only | A method of a Rust trait cannot be final | Types |
| 22 | An editor (`Table::editor()` and the others) throws at the wrong call | It keeps the first error, and `create()` returns it | The calls can be chained without `?` after each | `schema_table_editor_test.rs`, `schema_editor_test.rs` |
| 23 | A `Schema` shares its tables with the caller | It owns them; `create_table()` gives access to the one inside | Rust has one owner for each value | `schema_test.rs` |
| 24 | Objects are compared by identity in `TableDiff` and for changed foreign keys | They are compared by value, so equal indexes are removed together | Same reason | `schema_table_diff_test.rs` |
| 25 | MySQL's `getAlterTableSQL()` changes the `TableDiff` of the caller | It works on a copy | The caller's value is only borrowed | `platforms_mysql_platform_test.rs` |
| 26 | Deprecations of `getReservedKeywordsList()`, `supportsColumnLengthIndexes()` and one case of `getDropIndexSQL()` are always reported | Only when the method is called on the concrete platform type | Rust does not tell the caller of a method called through a trait object | `deprecations_test.rs` |
| 27 | A `PDOException` is the previous exception of the driver exception | The driver exception is itself the last one | The port has no PDO layer below the driver | `driver_pdo_exception_test.rs` |
| 28 | A failed pgsql connection has an `ErrorException` with severity, file and line | It has only the message | The error does not come from a PHP file | `functional_driver_pgsql_driver_test.rs` |
| 29 | `driverOptions` are PDO attributes that change the connection | `pdo_sqlite`, `pdo_pgsql` and `ibm_db2` ignore them. `pdo_mysql` reads only `PDO::MYSQL_ATTR_USE_BUFFERED_QUERY` and the `PDO::MYSQL_ATTR_SSL_*` attributes. `mysqli` reads the connect, read and write timeouts, the init command, `MYSQLI_OPT_SSL_VERIFY_SERVER_CERT` and `MYSQLI_OPT_INT_AND_FLOAT_NATIVE`, and refuses the others. `sqlsrv` reads `APP`, `Encrypt` and `TrustServerCertificate` | The Rust clients have no such attributes | `mysqli_vectors.rs`, `sqlsrv_vectors.rs` |
| 30 | `persistent` keeps a connection for the next request | Only `oci8` and `ibm_db2` keep it, for the life of the process; a request on another thread gets it when nobody uses it, and else a new one. The PDO drivers and `mysqli` open a new one | A Rust program lives longer than a request; a pool is the usual answer | `oci_vectors.rs`, `ibm_db2_vectors.rs`, `src/driver/persistent.rs` |
| 31 | PostgreSQL logins can use Kerberos, GSSAPI or SSPI | They are missing, and `gssencmode` is ignored | The port speaks the protocol itself, without libpq | No test |
| 32 | With TLS, MySQL trusts the authorities of `ssl_ca` and `ssl_capath` alone, or those of the system when neither is given | It also trusts the public authorities of Mozilla's list, which the client has inside, and does not read the system's | The `mysql` crate always adds that list | No test |
| 33 | PostgreSQL also reads `.pgpass`, service files and all `PG*` variables | Only `PGUSER`, `PGPASSWORD`, `PGHOST`, `PGPORT` and those of TLS (`PGSSLMODE`, `PGSSLROOTCERT`, `PGSSLCRL`, `PGSSLCERT`, `PGSSLKEY`). `connect_timeout` limits each step of the start, not the whole | The port speaks the protocol itself, without libpq | `functional_driver_pdo_pgsql_driver_test.rs` |
| 34 | MySQL on `localhost` uses the Unix socket | It uses TCP unless `unix_socket` is given | Windows has no such socket; the result is the same | `pdo_mysql_vectors.rs` |
| 35 | `pdo_pgsql` gives a stream for a `bytea` value | It gives the bytes. The `binary` and `blob` types give the same value as in PHP | The value is in memory in both cases | `pdo_pgsql_live_test.rs`, `functional_blob_test.rs` |
| 36 | `pdo_mysql` writes the values into the SQL (emulated prepares) | It always prepares on the server. A syntax error comes from `prepare()`, several statements in one `prepare()` are refused, and a `FLOAT` has 6 digits | The rule of these ports is to bind every value | `pdo_mysql_vectors.rs` |
| 37 | On PostgreSQL `quote()` refuses an incomplete UTF-8 character | It quotes the bytes; the server refuses them | Rare; use parameters for values | No test |
| 38 | Messages of network errors come from mysqlnd or libpq | For MySQL they are the messages of the operating system | The Rust client opens the socket | No test |
| 39 | On `pdo_mysql` a `commit()` after an implicit commit (for example after `CREATE TABLE`) fails with "There is no active transaction" | It succeeds | The `mysql` crate does not give the transaction state of the server | No test |
| 40 | SQL Server is reached through Microsoft's ODBC driver | Through the crate `tiberius`. There is no MARS: a statement reads its whole first result | The port needs no ODBC driver | `sqlsrv_vectors.rs` |
| 41 | ODBC converts a text for a `varchar` column on the client | The server converts it: a letter outside the code page is `?`, not a similar letter. With a UTF-8 collation both keep it | Same reason | `functional_types_ascii_string_test.rs` |
| 42 | A `PRINT` before a result set gives an empty first result | The result set is the first | Same reason | `sqlsrv_vectors.rs` |
| 43 | A text that is too long gives error 2628 with the column | It can be error 8152 without the column | The server chooses it when it reuses the plan of a temporary table | `sqlsrv_vectors.rs` |
| 44 | A failed TLS connection to SQL Server has the message of OpenSSL | It has a fixed message | OpenSSL is not used | No test |
| 45 | Oracle is reached through the Instant Client | Through Oracle's thin client (`oracledb`). The program name in the session is that of the Rust program | The port needs no Instant Client | `oci_vectors.rs` |
| 46 | `charset` may be any character set of Oracle | Any `charset` is spoken as UTF-8; without one it is `US7ASCII`, as in PHP | The thin client speaks only UTF-8 | `oci_vectors.rs` |
| 47 | `ibm_db2` copies a stream to a temporary file | It reads the stream into memory, so `CannotCreateTemporaryFile` never comes | `odbc-api` does not offer the file binding | `ibm_db2_vectors.rs` |
| 48 | The Db2 server version comes from the client | It is read with a query; the value is the same | `odbc-api` does not offer it | `functional_driver_ibm_db2_driver_test.rs` |
| 50 | `getNativeConnection()` gives the `PDO`, `SQLite3`, `mysqli`, ... object | It gives the connection object of the port. Only pgsql has the functions of its PHP extension that applications need (LISTEN/NOTIFY, asynchronous queries) | There are no PHP extensions | `functional_driver_pgsql_driver_test.rs`, `pgsql_notify_vectors.rs` |
| 51 | Using the native pgsql result after its `Result` is freed fails | It does not compile | The `Result` owns it | `n/a` in the ledger |
| 52 | A check of the server's certificate takes one of X.509 version 1 (OpenSSL makes them without extensions) | It refuses the certificate. PostgreSQL with `sslmode=prefer` then connects without TLS, as after every failed check | rustls takes version 3 alone | `tls_vectors.rs` |
| 53 | The certificate of a MySQL server may be signed by itself, with itself as `ssl_ca`, and may name the host in its common name | It needs an authority and an alternative name (SAN), or the check turned off. PostgreSQL takes both, as PHP does | The check is inside the `mysql` crate | `tls_vectors.rs` |
| 54 | PostgreSQL and MySQL can use TLS 1.0 and 1.1, and ciphers without forward secrecy, when OpenSSL allows them | TLS 1.2 and 1.3 with ECDHE ciphers only | rustls leaves out what is not safe | `mysql_tls.rs` (the ciphers) |
| 55 | MySQL on `localhost` with TLS fails: PHP uses the Unix socket, which has none | It connects over TCP (No. 34), with TLS. With `unix_socket` it fails as PHP does | The same reason as No. 34 | `tls_vectors.rs` (`unix_socket`) |
| 56 | On MySQL under `gb18030`, `quote()` gives no backslash to a byte that only looks like the start of a character. For 126 strings of two bytes the server then reads the end of the quoted string too early, and what follows as SQL | The byte gets its backslash, as under the other character sets and in the MySQL C library. A string that is valid `gb18030` is quoted as in PHP | PHP's result lets a value change the SQL | `src/driver/mysql_charset.rs` (`quotes_as_the_c_library_under_gb18030`) |
| 57 | On MySQL `quote()` always gives the escaped string in single quotes | When that string is not UTF-8, it gives a hexadecimal literal with the same bytes: a string of the character set (`_latin1 X'E9'`) when the server takes the bytes as text of the set, and else a string of bytes (`X'E4B8AD27'`). Under `euckr`, `gb2312`, `ujis` and `eucjpms` it is always a string of bytes. The server reads the same value. It compares a string of bytes byte by byte, and does not convert it to the character set of a column | SQL is UTF-8 text (No. 7). As text the escaped string would have other bytes, and under `big5`, `cp932`, `gb18030`, `gbk` and `sjis` the server could read its end too early | `mysql_support/mod.rs` (`assert_quote_holds`), `src/driver/mysql_charset.rs` |

## Limits of the published client crates

The crates `mysql`, `tiberius` and `oracledb` are used as published. The
owner accepted these differences:

| Issue | In PHP | In this port | Test |
|---|---|---|---|
| [68](https://github.com/php2rust/doctrine--dbal-rs/issues/68) | MySQL accounts with `sha256_password` connect | They do not: `ConnectionException` with error 2054. A wrong user name can give the same error instead of 1045, because the server also names this plugin for some unknown users | `functional_exception_test.rs` |
| [69](https://github.com/php2rust/doctrine--dbal-rs/issues/69) | MySQL's error 4031 (idle too long) is read from the server | It is concluded from a packet out of order, and has a fixed message | No test |
| [70](https://github.com/php2rust/doctrine--dbal-rs/issues/70) | SQL Server gives the row count and the messages of each statement of a call | For several statements without parameters the row count is that of the last one, and an error of a later statement comes at once. A message without an error (`PRINT`) is not kept. The count is read with a second request, so a `SELECT @@ROWCOUNT` of the application after it gives 1 | `sqlsrv_vectors.rs` |
| [71](https://github.com/php2rust/doctrine--dbal-rs/issues/71) | SQL Server's `MONEY` is exact | Above about 900 billion the last decimals can differ | No test |
| [72](https://github.com/php2rust/doctrine--dbal-rs/issues/72) | Oracle's `TIMESTAMP WITH TIME ZONE` keeps its offset | The value is the same moment in UTC | `oci_vectors.rs` |
| [73](https://github.com/php2rust/doctrine--dbal-rs/issues/73) | Oracle binds a `BLOB` locator | It binds the bytes. More than 32,767 bytes are stored in a `BLOB` column, but fail with an error for a `CLOB` column or inside a PL/SQL block | `oci_vectors.rs` |
| [74](https://github.com/php2rust/doctrine--dbal-rs/issues/74) | Oracle's error messages keep the spaces at their end | They are removed | `oci_vectors.rs` |

tiberius reports the messages after the first error only as `tracing`
events, so the SQL Server driver listens to them. A program that prints
`tracing` events through the `log` crate, without a `tracing` subscriber of
its own, no longer gets them after the first SQL Server connection.
