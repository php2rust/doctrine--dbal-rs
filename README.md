<a href="https://php2rust.io"><img src="https://raw.githubusercontent.com/php2rust/.github/main/php2rust.svg" alt="php2rust — PHP to Rust" width="360" height="88"></a>

[Website](https://php2rust.io) · [All projects](https://github.com/php2rust)

_php2rust is an independent project. It is not affiliated with, or endorsed by, the authors of the original PHP software._

# php2rs-doctrine-dbal

## Purpose

The main purpose of php2rust is to support the migration of applications
built on PHP's Symfony framework to Rust. The long-term goal is to replace
all non-Rust code in those applications while preserving application behavior.

Dependencies are ported as separate projects to keep the code modular,
reduce complexity, and make each component easier to develop and maintain.

**These ports are migration components, not drop-in replacements for PHP
packages.** They provide building blocks for converting applications to Rust;
they are not intended to be installed in an existing PHP application as
package substitutes. Supported behavior is limited to each project's
documented scope.

An unofficial Rust port of [Doctrine DBAL](https://github.com/doctrine/dbal)
4.6.0, behaviour for behaviour: the same SQL, parameters, messages and
errors as the PHP library. The upstream PHPUnit tests are ported with the
same names, and vectors recorded from real PHP 8.4.27 and doctrine/dbal
pin what the tests leave open. Not affiliated with or endorsed by the
Doctrine Project.

Part of the php2rust project. The crate came from
[symfony--symfony-rs](https://github.com/php2rust/symfony--symfony-rs), with its git
history. PHP's own behaviour (values, arrays, dates) comes from
[php2rust/compatibility-tools](https://github.com/php2rust/compatibility-tools);
the logging middleware logs to the psr/log port,
[php2rust/php-fig--log-rs](https://github.com/php2rust/php-fig--log-rs).

**Status.** Work in progress: see the crate's contract table in
[docs/port.md](docs/port.md),
the list of the differences from PHP in [docs/differences.md](docs/differences.md)
and the test manifest `parity/doctrine/dbal.tsv` (`ported`, `n/a` or
`pending` for every upstream test). The drivers are synchronous, as
PHP's are (each call is done when its future is first polled), except `pdo_pgsql`,
`pdo_mysql`, `sqlsrv` and `pdo_sqlsrv` with the connection parameter `async` (Async connections, below): SQLite on
rusqlite (`pdo_sqlite` and `sqlite3`, on by default;
`default-features = false` turns them off), MySQL on the `mysql` crate (`pdo_mysql`, behind the `pdo_mysql`
cargo feature, so that the default build has no MySQL client) and
PostgreSQL on `postgres-protocol` over blocking sockets (`pdo_pgsql`,
behind the `pdo_pgsql` feature, and `pgsql`, behind the `pgsql`
feature) and SQL Server on tiberius over a blocking socket (`sqlsrv` and
`pdo_sqlsrv`, behind the features of the same names). The clients are the published crates; what
that changes is in `docs/differences.md`. Not
published to crates.io (`publish = false`); use a git dependency on
the `main` branch, as all php2rust repositories do; your `Cargo.lock`
records the commit:

```toml
[dependencies]
php2rs-doctrine-dbal = { git = "https://github.com/php2rust/doctrine--dbal-rs", branch = "main" }
```

To change php2rust/compatibility-tools and see the result here at once,
add an uncommitted `.cargo/config.toml`:

```toml
[patch."https://github.com/php2rust/compatibility-tools"]
php2rs-compatibility-tools = { path = "../compatibility-tools/crates/php2rs-compatibility-tools" }
```

When the change is merged there, run `cargo update php2rs-compatibility-tools` here.

## Checks

There is no hosted CI. Run the checks locally:

```sh
python scripts/port_check.py         # every gate, from any directory
```

`port_check.py` runs `cargo +nightly fmt --check` (rustfmt.toml has
nightly-only options), clippy with `-D warnings` without and with
`--all-features`, `cargo test --workspace --all-features` (the live
database tests skip without their URL), the script tests and the
sources, parity and classes checks. It reuses `dev_check.py full`, which
runs the same with the pinned toolchain's `cargo fmt`. Every check runs
even after a failure; the failures are listed at the end.

or one at a time:

```sh
cargo +nightly fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
bash scripts/sources.sh --check      # parity/sources.tsv from `//! Upstream:` lines
bash scripts/parity-check.sh         # parity/doctrine/dbal.tsv against the tests
python scripts/classes.py check      # parity/classes/ against parity/sources.tsv
```

`full` and `port_check.py` also run clippy and the tests with
`--all-features` (the `console` commands and the `pdo_mysql` and
`pdo_pgsql` drivers and their tests).

## Async connections

With the connection parameter `async` (`"async" => true`, or `?async=1` in
a URL), a `pdo_pgsql`, `pdo_mysql`, `sqlsrv` or `pdo_sqlsrv` connection uses
Tokio's sockets: a query that waits for the server gives its thread back, so one thread can wait for
many connections. The other drivers ignore the parameter and block; `pgsql`
and `mysqli` reach the same servers as the two PDO drivers.

- The connection needs a Tokio runtime with its I/O and time drivers
  (`enable_all()`), and must be used on the runtime that opened it.
- Synchronous code can poll a call once with `driver::poll_now()`, as the ORM
  does where a property is read. It gets `None` for a call that has to wait,
  and the connection sends nothing to the server for it.
- `QueryBuilder::get_sql()` of a `SELECT` needs the platform: await
  `Connection::get_database_platform()` first. The methods that execute the
  query do that.
- A caller can drop a call that waits. With `pdo_pgsql` the next call first
  reads the rest of its answer, so it waits until the server has finished that
  query. Do not go on with a transaction in which you dropped a call: the
  server may have executed it. A transaction whose `begin_transaction()` you
  dropped is rolled back. With the other drivers the connection is lost, and
  the server rolls back an open transaction: the next call fails, with
  `ConnectionLost` (error 2006) on `pdo_mysql` and `Communication link failure`
  (`08S01`) on SQL Server. Call `close()` to connect again.
- `pdo_mysql` uses the `mysql_async` crate here. It always buffers a result,
  and it refuses `PDO::MYSQL_ATTR_SSL_CIPHER`.

Very short queries on a server on the same computer are faster on blocking
connections, because the threads of the kernel do the waiting. The async
mode needs few threads: 6 in the place of 518 for 500 connections.

## Live MySQL tests

The tests that need a MySQL server (functional MySQLSchemaManagerTest,
Functional/Driver/PDO/MySQL, ...) read the server from
`DBAL_TEST_MYSQL_URL` and pass with a note on stderr when it is not set,
so run them with a server after each change to a driver, a platform or a
schema manager. Start MySQL 8.4 in Docker and wait until
it accepts TCP connections:

```sh
docker run -d --name dbal-mysql -p 3306:3306 \
  -e MYSQL_ROOT_PASSWORD=root -e MYSQL_DATABASE=doctrine_tests mysql:8.4
until docker exec dbal-mysql mysql -h127.0.0.1 -uroot -proot -e 'SELECT 1' >/dev/null 2>&1; do sleep 1; done
```

Then run the tests with the feature and the URL (add `?async=1` to run them
on async connections):

```sh
DBAL_TEST_MYSQL_URL=mysql://root:root@127.0.0.1:3306/doctrine_tests \
  cargo test -p php2rs-doctrine-dbal --features pdo_mysql
```

(PowerShell: `$env:DBAL_TEST_MYSQL_URL = "mysql://root:root@127.0.0.1:3306/doctrine_tests"`,
then the same `cargo test` line.) Stop the server with
`docker rm -f dbal-mysql`.

QueryBuilderTest `testPlatformDoesNotSupportCTE` needs MySQL 5.7 (no
common table expressions; the other tests skip it): run it on a
`mysql:5.7` container on another port, for example
`docker run -d --name dbal-mysql57 -p 3308:3306 -e MYSQL_ROOT_PASSWORD=root -e MYSQL_DATABASE=doctrine_tests mysql:5.7`
and `DBAL_TEST_MYSQL_URL=mysql://root:root@127.0.0.1:3308/doctrine_tests`.

A `mysqli://` URL (`mysqli://root:root@127.0.0.1:3306/doctrine_tests`)
runs the same tests on the mysqli driver; build them with
`--features mysqli` (or `--all-features`).

With the variable set (or, without it, the variable of PostgreSQL, SQL
Server, Oracle or Db2 below), the whole functional suite (the
tests/Functional ports, which run on `pdo_sqlite` in memory without one)
runs on that server too, as upstream picks the connection from `phpunit.xml`
(`tests/test_util`). The first test that connects drops and creates the
URL's database, once per run, and the server tests of every file run one
after the other on it: all integration tests build as one binary
(`tests/main.rs`), and `test_util` holds one process-wide lock. A set
variable without the feature fails the tests instead of running them on
`SQLite`. Another server is one more entry in `test_util::SERVERS`.

## Live PostgreSQL tests

The tests that need a PostgreSQL server (Functional/Driver/PDO/PgSQL,
PostgreSQLSchemaManagerTest with the tests it inherits,
Functional/Schema/PostgreSQL, Functional/Platform/ColumnTest/PostgreSQL,
the PostgreSQL tests of Functional/SQL/ParserTest and PDOSubclassTest,
and `tests/pdo_pgsql_live_test.rs`) read the server from
`DBAL_TEST_PGSQL_URL` and pass with a note on stderr when it is not set,
so run them with a server after each change to a driver, a platform or a
schema manager. Start PostgreSQL 17 in Docker and wait
until it accepts connections:

```sh
docker run -d --name dbal-pgsql -p 5432:5432 \
  -e POSTGRES_PASSWORD=postgres -e POSTGRES_DB=doctrine_tests postgres:17
until docker exec dbal-pgsql pg_isready -h 127.0.0.1 -U postgres >/dev/null 2>&1; do sleep 1; done
```

Then run the tests with the feature and the URL:

```sh
DBAL_TEST_PGSQL_URL=postgres://postgres:postgres@127.0.0.1:5432/doctrine_tests \
  cargo test -p php2rs-doctrine-dbal --features pdo_pgsql
```

(PowerShell: `$env:DBAL_TEST_PGSQL_URL = "postgres://postgres:postgres@127.0.0.1:5432/doctrine_tests"`,
then the same `cargo test` line.) TLS has its own servers (Live TLS
tests, below). As
upstream's `TestUtil` does once per run, the first test that connects
drops the database of the URL and creates it again (through
`tests/test_util`, as for `MySQL`; with both URLs set each database is
initialized once), so the URL must name a database the tests may own;
the server tests of all files run one after the other under the same
process-wide lock.
A `pgsql://` URL (`pgsql://postgres:postgres@127.0.0.1:5432/doctrine_tests`)
runs the same tests on the pgsql driver, with the Functional/Driver/PgSQL
tests; build them with `--features pgsql` (or `--all-features`).
Add `?async=1` to a `postgres://` URL to run them on an async connection.
`DBAL_TEST_PGSQL_URL` is not in `test_util::SERVERS`: the general
functional suite does not run on PostgreSQL yet. Stop the server with `docker rm -f dbal-pgsql`.

The native connection of the pgsql driver (`get_native_connection()`, a
`Mutex<driver::pgsql::PgSql>`, PHP's `PgSql\Connection`) has the `pg_*()`
functions that LISTEN/NOTIFY and an asynchronous query need:
`get_notify()` (`pg_get_notify()`, each mode), `consume_input()`,
`connection_status()`, `get_pid()`, `wait_for_socket()` (`stream_select()`
on `pg_socket()`), `send_query()`, `get_result()` and `close()` (after it,
each call throws PHP's `Error`). A notification that arrives while a query
runs is kept, as libpq keeps it. `tests/pgsql_notify_vectors.rs` checks
them against PHP on the same server. The `pdo_pgsql` driver has no
`Pdo\Pgsql::getNotify()` yet.

## Live TLS tests

`tests/tls_vectors.rs` compares TLS with the `pdo_pgsql`, `pgsql`,
`pdo_mysql` and `mysqli` drivers with what PHP gives
(`tests/data/tls.json`). The servers have a good certificate, one for
another host, an expired one, one signed by itself, one of X.509 version 1,
or no TLS; a script makes the certificates when they start. The tests run
in a container in the network of the servers, as PHP did for the recording:

```sh
docker compose -f scripts/servers/tls/compose.yaml up -d --wait
scripts/tls-tests.sh
docker compose -f scripts/servers/tls/compose.yaml down -v
```

## Live SQL Server tests

The tests that need a SQL Server (Functional/Driver/SQLSrv and
Functional/Driver/PDO/SQLSrv, SQLServerSchemaManagerTest with the tests
it inherits, Functional/Platform/ColumnTest/SQLServer and
`tests/sqlsrv_vectors.rs`) read the server from `DBAL_TEST_SQLSRV_URL`
and pass with a note on stderr when it is not set. Start SQL Server 2022
in Docker as upstream's CI does (image, password and the
`Latin1_General_100_CI_AS_SC_UTF8` collation):

```sh
docker compose -f scripts/servers/compose.yaml up -d --wait mssql
```

Then run the tests with the feature and the URL (`sqlsrv://` for the
sqlsrv driver, `pdo-sqlsrv://` for pdo_sqlsrv; add `?async=1` for async connections):

```sh
DBAL_TEST_SQLSRV_URL=sqlsrv://sa:Doctrine2018@127.0.0.1:1433/doctrine_tests   cargo test -p php2rs-doctrine-dbal --features pdo_sqlsrv
```

(PowerShell: `$env:DBAL_TEST_SQLSRV_URL = "sqlsrv://sa:Doctrine2018@127.0.0.1:1433/doctrine_tests"`,
then the same `cargo test` line.) The tests trust the server's
self-signed certificate (`driverOptions[TrustServerCertificate]`) unless
the URL sets the option. The first test that connects drops the database
of the URL and creates it again, as for MySQL and PostgreSQL. The vectors
run every case on both drivers, whichever the URL names. Stop the server
with `docker compose -f scripts/servers/compose.yaml rm -sf mssql`.

## Live Oracle tests

The tests that need an Oracle Database (Functional/Driver/OCI8 and
Functional/Driver/PDO/OCI, OracleSchemaManagerTest with the tests it
inherits, Functional/Schema/Oracle/ComparatorTest,
Functional/Platform/ColumnTest/Oracle and `tests/oci_vectors.rs`) read the
server from `DBAL_TEST_OCI_URL` and pass with a note on stderr when it is
not set. Start Oracle Database 23 Free in Docker as upstream's CI does
(gvenzl's image, password `oracle`, the `doctrine` user):

```sh
docker compose -f scripts/servers/compose.yaml up -d --wait oracle
```

Then run the tests with the feature and the URL (`oci8://` for the oci8
driver, `pdo-oci://` for pdo_oci; the path is the service name):

```sh
DBAL_TEST_OCI_URL=oci8://doctrine:oracle@127.0.0.1:1521/FREEPDB1   cargo test -p php2rs-doctrine-dbal --features oci8,pdo_oci
```

(PowerShell: `$env:DBAL_TEST_OCI_URL = "oci8://doctrine:oracle@127.0.0.1:1521/FREEPDB1"`,
then the same `cargo test` line.) The first test that connects drops the
test user and creates it again (`CREATE USER`, `GRANT DBA`), as upstream's
`TestUtil` does, as the privileged user `DBAL_TEST_OCI_PRIVILEGED_USER`
(default `system`) with `DBAL_TEST_OCI_PRIVILEGED_PASSWORD` (default the
test user's password). The vectors run every case on both drivers,
whichever the URL names. Stop the server with
`docker compose -f scripts/servers/compose.yaml rm -sf oracle`.

## Live Db2 tests

The tests that need Db2 (Functional/Driver/IBMDB2, Db2SchemaManagerTest
with the tests it inherits, Functional/Platform/ColumnTest/IBMDB2 and
`tests/ibm_db2_vectors.rs`) read the server from `DBAL_TEST_DB2_URL` and
pass with a note on stderr when it is not set. The `ibm_db2` driver
needs IBM's CLI driver, so they build and run in the `db2-tests`
container (Db2's own image with a client instance and Rust; the cargo
registry and the target directory are Docker volumes). Start Db2 11.5.8
as upstream's CI does, and create the temporary tablespace upstream's CI
creates:

```sh
docker compose -f scripts/servers/compose.yaml up -d --wait db2
docker exec dbal-db2 su - db2inst1 -c "db2 CONNECT TO doctrine; db2 CREATE USER TEMPORARY TABLESPACE doctrine_tbsp PAGESIZE 4 K"
```

Then run the tests in the container (it sets
`DBAL_TEST_DB2_URL=ibm-db2://db2inst1:Doctrine2018@db2:50000/doctrine`):

```sh
docker compose -f scripts/servers/compose.yaml --profile tests run --rm db2-tests cargo test -p php2rs-doctrine-dbal --features ibm_db2 --test integration db2
```

(Git Bash on Windows: set `MSYS_NO_PATHCONV=1` first.) The first test
that connects drops the objects of the test user's schema, as upstream's
`TestUtil` does on Db2. Stop the server with
`docker compose -f scripts/servers/compose.yaml rm -sf db2`.

## Upstream and vectors

`scripts/fetch-upstream.sh` checks out doctrine/dbal at the pinned commit
(`parity/packages.tsv`) into `upstream/` (ignored by Git, read only).
`scripts/record.sh dbal|dbal-connection|dbal-mysql-schema|dbal-pgsql-schema|dbal-pgsql|dbal-pgsql-notify|dbal-sqlsrv|dbal-oci|dbal-db2` runs the recorders in
`oracle/recorders/` in the PHP 8.4.27 image (`oracle/`, Docker) and writes
`tests/data/`.

## Licence

MIT, see [LICENSE](LICENSE). Doctrine DBAL's source and tests are
copyright the Doctrine Project (MIT); the port keeps their notice.

