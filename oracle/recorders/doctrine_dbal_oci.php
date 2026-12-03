<?php
// oci8 and pdo_oci vectors (scripts/record.sh dbal-oci), as typed JSON
// (lib/typed.php): what the oci8 and pdo_oci extensions (Oracle Instant
// Client) give through DBAL on a live Oracle Database 23 Free, with the
// InitializeSession middleware of upstream's TestUtil, written to
// crates/php2rust-doctrine-dbal/tests/data/oci.json, keyed by the driver.
//
//   bind     each ParameterType with each value, bound to
//            SELECT ?, CASE WHEN ? IS NULL ... FROM DUAL, and to
//            SELECT DUMP(?) FROM DUAL (the type Oracle received)
//   fetched  value types: each case's setup statements, then its SELECT
//            through query() and prepare(); a stream (a pdo_oci LOB)
//            as ['stream', its contents].
//   errors   failing statements through executeStatement(),
//            executeQuery() and prepare(), each on a fresh connection.
//   sequence one connection through rowCount(), executeStatement(),
//            lastInsertId(), quote(), column names, bound parameters and
//            transactions.
//   connect  connection errors and the driver's own parameters.
//
// Each outcome is ["ok", typed] or ["throws", class, message, code,
// sqlstate, [previous classes, outermost first], query sql].
//
// The server is DBAL_TEST_OCI_URL (oci8://user:password@host:port/service).

namespace Doctrine\Deprecations {
    if (!class_exists(Deprecation::class)) {
        final class Deprecation
        {
            public static function trigger(string $package, string $link, string $message, mixed ...$args): void
            {
            }

            public static function triggerIfCalledFromOutside(string $package, string $link, string $message, mixed ...$args): void
            {
            }
        }
    }
}

namespace {
    ini_set('display_errors', 'stderr');
    require __DIR__ . '/lib/typed.php';

    $dbal = '/work/upstream/doctrine/dbal';
    spl_autoload_register(static function (string $name) use ($dbal): void {
        foreach (['Doctrine\\DBAL\\Tests\\' => '/tests/', 'Doctrine\\DBAL\\' => '/src/'] as $prefix => $dir) {
            if (str_starts_with($name, $prefix)) {
                $file = $dbal . $dir . str_replace('\\', '/', substr($name, strlen($prefix))) . '.php';
                if (is_file($file)) {
                    require_once $file;
                }

                return;
            }
        }
    });

    use Doctrine\DBAL\Configuration;
    use Doctrine\DBAL\Connection;
    use Doctrine\DBAL\Driver\OCI8\Middleware\InitializeSession;
    use Doctrine\DBAL\DriverManager;
    use Doctrine\DBAL\Exception\DriverException;
    use Doctrine\DBAL\ParameterType;
    use Doctrine\DBAL\Tools\DsnParser;

    $url = getenv('DBAL_TEST_OCI_URL');
    if ($url === false || $url === '') {
        fwrite(STDERR, "DBAL_TEST_OCI_URL is not set\n");
        exit(1);
    }
    $driverName = getenv('DBAL_RECORD_OCI_DRIVER') ?: 'oci8';
    $params = (new DsnParser(['oci8' => 'oci8', 'pdo-oci' => 'pdo_oci']))->parse($url);
    $params['driver'] = $driverName;
    // The URL's path is the service name; the charset is upstream CI's
    // (ci/github/phpunit/oci8.xml).
    $params['servicename'] = $params['dbname'];
    unset($params['dbname']);
    $params['charset'] = 'AL32UTF8';

    // With DBAL_RECORD_OCI_RESET=1 (scripts/record.sh, in a process of its
    // own before the recording) the test user is made again, as the server
    // image makes its APP_USER, so the vectors do not depend on what ran
    // before: the functional tests' setup (TestUtil,
    // OracleSchemaManager::createDatabase()) grants it DBA, and oci8 then
    // describes a bound select-list item differently, as it does after a
    // privileged connection in the same process. The privileged user is
    // DBAL_TEST_OCI_PRIVILEGED_USER (default system) with
    // DBAL_TEST_OCI_PRIVILEGED_PASSWORD (default the test password), as in
    // the Rust tests.
    if (getenv('DBAL_RECORD_OCI_RESET') === '1') {
        $privileged = DriverManager::getConnection(array_merge($params, [
            'user' => getenv('DBAL_TEST_OCI_PRIVILEGED_USER') ?: 'system',
            'password' => getenv('DBAL_TEST_OCI_PRIVILEGED_PASSWORD') ?: $params['password'],
        ]));
        $user = strtoupper($params['user']);
        foreach ($privileged->fetchAllNumeric('SELECT sid, serial# FROM v$session WHERE username = ?', [$user]) as [$sid, $serial]) {
            $privileged->executeStatement("ALTER SYSTEM KILL SESSION '$sid,$serial' IMMEDIATE");
        }
        if ($privileged->fetchOne('SELECT 1 FROM dba_users WHERE username = ?', [$user]) !== false) {
            $privileged->executeStatement("DROP USER $user CASCADE");
        }
        $privileged->executeStatement(sprintf('CREATE USER %s IDENTIFIED BY "%s" QUOTA UNLIMITED ON USERS', $user, $params['password']));
        $privileged->executeStatement("GRANT CONNECT, RESOURCE, CREATE VIEW, CREATE MATERIALIZED VIEW, CREATE SYNONYM TO $user");
        $privileged->close();

        exit(0);
    }

    function ora(array $override = [], bool $session = true): Connection
    {
        global $params;

        $configuration = new Configuration();
        if ($session) {
            $configuration->setMiddlewares([new InitializeSession()]);
        }

        return DriverManager::getConnection(array_merge($params, $override), $configuration);
    }

    function outcome(callable $f): array
    {
        try {
            return ['ok', typed_value($f())];
        } catch (Throwable $e) {
            $previous = [];
            for ($p = $e->getPrevious(); $p !== null; $p = $p->getPrevious()) {
                $previous[] = [$p::class, base64_encode($p->getMessage())];
            }

            return [
                'throws',
                $e::class,
                base64_encode($e->getMessage()),
                $e->getCode(),
                $e instanceof DriverException ? $e->getSQLState() : null,
                $previous,
                $e instanceof DriverException && $e->getQuery() !== null ? base64_encode($e->getQuery()->getSQL()) : null,
            ];
        }
    }

    /** Drops the tables, ignoring a missing one. */
    function drop(Connection $conn, string ...$tables): void
    {
        foreach ($tables as $table) {
            $conn->executeStatement("BEGIN EXECUTE IMMEDIATE 'DROP TABLE $table PURGE'; EXCEPTION WHEN OTHERS THEN IF SQLCODE != -942 THEN RAISE; END IF; END;");
        }
    }

    // ---- bind ---------------------------------------------------------------
    $values = [null, true, false, 0, 1, -5, PHP_INT_MAX, 1.5, 0.3, 1.0, 1e100, -0.0, 'abc', '12', '', "a\0b", 'Я'];
    $bind = [];
    $conn = ora();
    foreach (ParameterType::cases() as $type) {
        foreach ($values as $value) {
            $bind[] = [typed_value($type), typed_value($value), outcome(static function () use ($conn, $value, $type) {
                $stmt = $conn->prepare('SELECT ?, CASE WHEN ? IS NULL THEN 1 ELSE 0 END FROM DUAL');
                @$stmt->bindValue(1, $value, $type);
                @$stmt->bindValue(2, $value, $type);

                return $stmt->executeQuery()->fetchNumeric();
            }), outcome(static function () use ($conn, $value, $type) {
                $stmt = $conn->prepare('SELECT DUMP(?) FROM DUAL');
                @$stmt->bindValue(1, $value, $type);

                return $stmt->executeQuery()->fetchOne();
            })];
        }
    }

    // ---- fetched ------------------------------------------------------------
    $cases = [
        [[], "SELECT 1, -1, 9223372036854775807, 1.5, 0.5, -0.25, 1e100, 'a', N'Я', HEXTORAW('00FF'), NULL, '', 123456789012345678901234567890123456789 FROM DUAL"],
        [[], 'SELECT 1 AS "1", 2 AS a, 3 AS "a", 4 AS "Mixed Case", 5 AS b FROM DUAL'],
        [[], "SELECT CAST(1 AS NUMBER(3)), CAST(1.5 AS NUMBER(5,2)), CAST(2 AS INTEGER), CAST(1.5 AS FLOAT), CAST(1.5 AS BINARY_FLOAT), CAST(0.1 AS BINARY_DOUBLE), CAST(1e100 AS BINARY_DOUBLE), CAST('x' AS CHAR(3)), CAST('x' AS NCHAR(3)), CAST('x' AS VARCHAR2(5)), CAST('x' AS NVARCHAR2(5)), TO_CLOB('clob'), TO_NCLOB('nclob'), TO_BLOB(HEXTORAW('6162')), EMPTY_CLOB(), EMPTY_BLOB() FROM DUAL"],
        [[], "SELECT DATE '2020-01-02', TO_DATE('2020-01-02 03:04:05', 'YYYY-MM-DD HH24:MI:SS'), TIMESTAMP '2020-01-02 03:04:05.123456', CAST(TIMESTAMP '2020-01-02 03:04:05.12' AS TIMESTAMP(2)), TIMESTAMP '2020-01-02 03:04:05.123456 +02:00', CAST(TIMESTAMP '2020-01-02 03:04:05 -05:30' AS TIMESTAMP(0) WITH TIME ZONE), INTERVAL '1 02:03:04.5' DAY TO SECOND, INTERVAL '1-2' YEAR TO MONTH FROM DUAL"],
        [[], "SELECT BINARY_DOUBLE_INFINITY, BINARY_DOUBLE_NAN, CAST(0.000001 AS BINARY_DOUBLE), CAST(123456789.125 AS BINARY_DOUBLE), CAST(1e-300 AS BINARY_DOUBLE), 1/3, -1/3, 0.1 + 0.2, 100, 1e3, 12345678901234567890, CAST(3.4e38 AS BINARY_FLOAT), DATE '0001-01-01', DATE '9999-12-31' FROM DUAL"],
        [[
            'rec_v',
            'CREATE TABLE rec_v (a NUMBER(5), b NUMBER(10), c NUMBER(19), d BINARY_FLOAT, e BINARY_DOUBLE, f NUMBER(10,3), g NUMBER(1), h BLOB, i NCLOB, j CLOB, k TIMESTAMP(6), l RAW(10), m VARCHAR2(4000))',
            "INSERT INTO rec_v VALUES (-32768, -2147483648, -9223372036854775808, -3.4e38, 1e-300, -2.3, 1, HEXTORAW('0001FF'), N'Я', 'x', TIMESTAMP '2020-01-02 03:04:05.123456', HEXTORAW('AB'), 'm')",
            'INSERT INTO rec_v VALUES (NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL)',
        ], 'SELECT * FROM rec_v'],
        [[
            'rec_w',
            'CREATE TABLE rec_w (id NUMBER(10))',
        ], 'SELECT * FROM rec_w'],
    ];
    $fetched = [];
    foreach ($cases as [$setup, $select]) {
        $fetched[] = [array_map('base64_encode', $setup), base64_encode($select),
            outcome(static function () use ($setup, $select) {
                $conn = ora();
                setup($conn, $setup);

                return streams($conn->executeQuery($select)->fetchAllNumeric());
            }),
            outcome(static function () use ($setup, $select) {
                $conn = ora();
                setup($conn, $setup);

                return streams($conn->prepare($select)->executeQuery()->fetchAllAssociative());
            })];
    }

    /** The rows with each stream (a pdo_oci LOB) as ['stream', its contents]. */
    function streams(array $rows): array
    {
        return array_map(static fn (array $row) => array_map(
            static fn ($value) => is_resource($value) ? ['stream', stream_get_contents($value)] : $value,
            $row,
        ), $rows);
    }

    /** A case's setup: the first item names the tables to drop first. */
    function setup(Connection $conn, array $setup): void
    {
        if ($setup === []) {
            return;
        }
        drop($conn, ...explode(',', $setup[0]));
        foreach (array_slice($setup, 1) as $statement) {
            $conn->executeStatement($statement);
        }
    }

    // ---- errors -------------------------------------------------------------
    $errorCases = [
        [[], 'SELECT * FROM no_table'],
        [[], 'MUUHAAAAHAAAA'],
        [[], 'SELECT no_column FROM DUAL'],
        [['rec_t', 'CREATE TABLE rec_t (id NUMBER(10) PRIMARY KEY)', 'INSERT INTO rec_t VALUES (1)'], 'INSERT INTO rec_t VALUES (1)'],
        [['rec_t', 'CREATE TABLE rec_t (id NUMBER(10) NOT NULL)'], 'INSERT INTO rec_t VALUES (NULL)'],
        [['rec_t', 'CREATE TABLE rec_t (v VARCHAR2(2))'], "INSERT INTO rec_t VALUES ('abc')"],
        [['rec_t', 'CREATE TABLE rec_t (v NUMBER(3))'], 'INSERT INTO rec_t VALUES (100000)'],
        [['rec_t', 'CREATE TABLE rec_t (id NUMBER(10))', 'CREATE UNIQUE INDEX rec_u ON rec_t (id)', 'INSERT INTO rec_t VALUES (1)'], 'INSERT INTO rec_t VALUES (1)'],
        [['rec_t,rec_u', 'CREATE TABLE rec_t (id NUMBER(10))', 'CREATE TABLE rec_u (id NUMBER(10))'], 'SELECT id FROM rec_t, rec_u'],
        [['rec_t', 'CREATE TABLE rec_t (id NUMBER(10))'], 'CREATE TABLE rec_t (id NUMBER(10))'],
        [['rec_c,rec_p', 'CREATE TABLE rec_p (id NUMBER(10) PRIMARY KEY)', 'CREATE TABLE rec_c (p NUMBER(10) REFERENCES rec_p (id))'], 'INSERT INTO rec_c VALUES (1)'],
        [['rec_c,rec_p', 'CREATE TABLE rec_p (id NUMBER(10) PRIMARY KEY)', 'CREATE TABLE rec_c (p NUMBER(10) REFERENCES rec_p (id))', 'INSERT INTO rec_p VALUES (1)', 'INSERT INTO rec_c VALUES (1)'], 'DELETE FROM rec_p'],
        [[], 'DROP TABLE no_table'],
        [[], 'DROP SEQUENCE no_sequence'],
        [[], 'SELECT 1/0 FROM DUAL'],
        [[], "SELECT TO_NUMBER('x') FROM DUAL"],
        [[], 'SELECT 1 FROM DUAL; SELECT 2 FROM DUAL'],
        [[], "BEGIN RAISE_APPLICATION_ERROR(-20001, 'custom'); END;"],
        [[], 'SELECT 1'],
        [[], "SELECT 'unterminated FROM DUAL"],
        [[], ''],
        [[], ' '],
    ];
    $errors = [];
    foreach ($errorCases as [$setup, $statement]) {
        $run = static function (callable $f) use ($setup) {
            return outcome(static function () use ($setup, $f) {
                $conn = ora();
                setup($conn, $setup);

                return $f($conn);
            });
        };
        $errors[] = [array_map('base64_encode', $setup), base64_encode($statement),
            $run(static fn (Connection $c) => $c->executeStatement($statement)),
            $run(static fn (Connection $c) => $c->executeQuery($statement)->fetchAllNumeric()),
            $run(static fn (Connection $c) => $c->prepare($statement)->executeQuery()->fetchAllNumeric())];
    }

    // ---- sequence -----------------------------------------------------------
    $sequence = [];
    $conn = ora();
    drop($conn, 'rec_t');
    $steps = [
        ['lastInsertId'],
        ['statement', 'CREATE TABLE rec_t (id NUMBER(10) GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, v VARCHAR2(10))'],
        ['statement', "INSERT INTO rec_t (v) VALUES ('a')"],
        ['statement', "INSERT INTO rec_t (v) SELECT 'b' FROM DUAL UNION ALL SELECT 'c' FROM DUAL"],
        ['lastInsertId'],
        ['rowCount', 'SELECT * FROM rec_t WHERE 1 = 0'],
        ['rowCount', 'SELECT * FROM rec_t'],
        ['fetchThenRowCount', 'SELECT * FROM rec_t ORDER BY id'],
        ['rowCount', 'UPDATE rec_t SET v = v'],
        ['rowCount', "UPDATE rec_t SET v = 'z' WHERE id = 1"],
        ['rowCount', "INSERT INTO rec_t (v) VALUES ('q')"],
        ['columnCount', 'SELECT * FROM rec_t'],
        ['columnCount', 'UPDATE rec_t SET v = v'],
        ['freeFetch', 'SELECT * FROM rec_t ORDER BY id'],
        ['fetchNonQuery', 'UPDATE rec_t SET v = v'],
        ['statement', "UPDATE rec_t SET v = 'x' WHERE id > 1"],
        ['statement', 'DELETE FROM rec_t WHERE id = 99'],
        ['statement', 'SELECT * FROM rec_t'],
        ['statement', "BEGIN INSERT INTO rec_t (v) VALUES ('d'); INSERT INTO rec_t (v) VALUES ('e'); END;"],
        ['statement', 'SELECT 1 FROM DUAL'],
        ['statementParams', 'INSERT INTO rec_t (v) VALUES (?)', ['g']],
        ['statementParams', 'UPDATE rec_t SET v = ? WHERE id < ?', ['y', 3]],
        ['statementParams', 'SELECT * FROM rec_t WHERE id = ?', [1]],
        ['queryParams', 'SELECT v FROM rec_t WHERE id = ?', [1]],
        ['queryParams', 'SELECT v FROM rec_t WHERE id = ? AND v = ? OR v = \'?\'', [1, 'y']],
        ['queryParams', 'insert into rec_t (v) VALUES (?)', ['h']],
        ['statement', 'DELETE FROM rec_t'],
        ['quote', "a'b"],
        ['quote', "a\\b"],
        ['quote', "a\0b'\n\r\x1a"],
        ['quote', ''],
        ['quote', 'Я'],
        ['columnName', 'SELECT 1 AS a, 2 AS "b c" FROM DUAL', 1],
        ['columnName', 'SELECT 1 AS a FROM DUAL', 5],
        ['columnName', 'SELECT 1 AS a FROM DUAL', -1],
        ['columnName', 'SELECT 1 FROM DUAL', 0],
        ['columnName', 'UPDATE rec_t SET v = v', 0],
        ['statement', 'DROP TABLE nope'],
        ['bindNamed', 'SELECT :foo FROM DUAL', 'foo', 'baz'],
        ['bindNamed', 'SELECT :foo FROM DUAL', 'bar', 'baz'],
        ['bindIndex', 'SELECT ? FROM DUAL', 2, 'baz'],
        ['bindIndex', 'SELECT 1 FROM DUAL', 1, null],
        ['bindIndex', 'SELECT ?, ? FROM DUAL', 2, 'baz'],
        ['bindNone', 'SELECT ? FROM DUAL'],
        ['bindBinary', 'SELECT ? FROM DUAL', "a\0b\xff"],
        ['bindBinary', 'SELECT DUMP(?) FROM DUAL', 'ab'],
        ['bindAscii', 'SELECT ?, DUMP(?) FROM DUAL', 'ab'],
        ['bindLob', 'SELECT ? FROM DUAL', 'lob'],
        ['bindLob', 'SELECT ? FROM DUAL', 'string'],
        ['bindLob', 'SELECT DBMS_LOB.GETLENGTH(?) FROM DUAL', 'lob'],
        ['statement', "BEGIN EXECUTE IMMEDIATE 'DROP TABLE rec_l PURGE'; EXCEPTION WHEN OTHERS THEN NULL; END;"],
        ['statement', 'CREATE TABLE rec_l (n NUMBER(3), b BLOB, r RAW(10), c CLOB)'],
        ['bindDml', 'INSERT INTO rec_l (n, b) VALUES (1, ?)', 'LARGE_OBJECT', 'xyz'],
        ['bindDml', 'INSERT INTO rec_l (n, b) VALUES (2, ?)', 'LARGE_OBJECT', 'lob'],
        ['bindDml', 'INSERT INTO rec_l (n, b) VALUES (3, ?)', 'LARGE_OBJECT', null],
        ['bindDml', 'INSERT INTO rec_l (n, c) VALUES (4, ?)', 'LARGE_OBJECT', 'clob text'],
        ['bindDml', 'INSERT INTO rec_l (n, r) VALUES (5, ?)', 'BINARY', "a\0b"],
        ['bindDml', 'INSERT INTO rec_l (n, r) VALUES (6, ?)', 'BINARY', null],
        ['bindDml', 'UPDATE rec_l SET b = ? WHERE n = 1', 'LARGE_OBJECT', 'upd'],
        ['fetchAll', 'SELECT n, DBMS_LOB.GETLENGTH(b), RAWTOHEX(DBMS_LOB.SUBSTR(b, 10, 1)), RAWTOHEX(r), TO_CHAR(c) FROM rec_l ORDER BY n'],
        ['statement', 'DROP TABLE rec_l PURGE'],
        ['statement', "BEGIN EXECUTE IMMEDIATE 'DROP TABLE rec_g PURGE'; EXCEPTION WHEN OTHERS THEN NULL; END;"],
        ['statement', "CREATE TABLE rec_g (n NUMBER(3) DEFAULT 5 , g LONG)"],
        ['statement', "INSERT INTO rec_g (n, g) VALUES (1, 'long text')"],
        ['statement', "INSERT INTO rec_g (n, g) VALUES (2, NULL)"],
        ['fetchAll', 'SELECT n, g FROM rec_g ORDER BY n'],
        ['fetchAll', "SELECT COLUMN_NAME, DATA_DEFAULT FROM USER_TAB_COLUMNS WHERE TABLE_NAME = 'REC_G' ORDER BY COLUMN_ID"],
        ['statement', 'DROP TABLE rec_g PURGE'],
        ['statement', "BEGIN EXECUTE IMMEDIATE 'DROP TABLE rec_h PURGE'; EXCEPTION WHEN OTHERS THEN NULL; END;"],
        ['statement', 'CREATE TABLE rec_h (n NUMBER(3), h LONG RAW)'],
        ['statement', "INSERT INTO rec_h (n, h) VALUES (1, HEXTORAW('00FF61'))"],
        ['fetchAll', 'SELECT n, h FROM rec_h ORDER BY n'],
        ['statement', 'DROP TABLE rec_h PURGE'],
        ['nativeConnection'],
        ['serverVersion'],
        ['session'],
        ['begin'],
        ['statement', "INSERT INTO rec_t (v) VALUES ('t')"],
        ['rollBack'],
        ['fetchAll', 'SELECT COUNT(*) FROM rec_t'],
        ['begin'],
        ['statement', "INSERT INTO rec_t (v) VALUES ('t')"],
        ['commit'],
        ['fetchAll', 'SELECT COUNT(*) FROM rec_t'],
        ['commit'],
        ['rollBack'],
        ['database'],
        ['statement', 'DROP TABLE rec_t PURGE'],
    ];
    foreach ($steps as $step) {
        $sequence[] = [typed_value($step), outcome(static function () use ($conn, $step) {
            return match ($step[0]) {
                'lastInsertId' => $conn->lastInsertId(),
                'statement' => $conn->executeStatement($step[1]),
                'statementParams' => $conn->executeStatement($step[1], $step[2]),
                'queryParams' => (static function () use ($conn, $step) {
                    $result = $conn->executeQuery($step[1], $step[2]);

                    return [$result->rowCount(), $result->columnCount(), $result->fetchAllNumeric(), $result->rowCount()];
                })(),
                'rowCount' => $conn->executeQuery($step[1])->rowCount(),
                'fetchThenRowCount' => (static function () use ($conn, $step) {
                    $result = $conn->executeQuery($step[1]);
                    $counts = [$result->rowCount()];
                    $result->fetchNumeric();
                    $counts[] = $result->rowCount();
                    $result->fetchAllNumeric();
                    $counts[] = $result->rowCount();

                    return $counts;
                })(),
                'fetchAll' => $conn->executeQuery($step[1])->fetchAllNumeric(),
                'quote' => $conn->quote($step[1]),
                'columnName' => $conn->executeQuery($step[1])->getColumnName($step[2]),
                'columnCount' => $conn->executeQuery($step[1])->columnCount(),
                'freeFetch' => (static function () use ($conn, $step) {
                    $result = $conn->executeQuery($step[1]);
                    $first = $result->fetchNumeric();
                    $result->free();

                    return [$first, outcome(static fn () => $result->fetchNumeric()), outcome(static fn () => $result->fetchAllNumeric()), $result->columnCount(), $result->rowCount()];
                })(),
                'fetchNonQuery' => (static function () use ($conn, $step) {
                    $result = $conn->executeQuery($step[1]);

                    return [outcome(static fn () => $result->fetchNumeric()), outcome(static fn () => $result->fetchAssociative()), outcome(static fn () => $result->fetchOne()), outcome(static fn () => $result->fetchAllNumeric()), outcome(static fn () => $result->fetchAllAssociative()), outcome(static fn () => $result->fetchFirstColumn())];
                })(),
                'nativeConnection' => get_debug_type($conn->getNativeConnection()),
                'serverVersion' => [$conn->getServerVersion(), $conn->fetchOne("SELECT version_full FROM product_component_version WHERE product LIKE 'Oracle%'")],
                'session' => $conn->fetchAllNumeric("SELECT parameter, value FROM nls_session_parameters ORDER BY parameter"),
                'bindBinary', 'bindAscii' => (static function () use ($conn, $step) {
                    $stmt = $conn->prepare($step[1]);
                    $type = $step[0] === 'bindBinary' ? ParameterType::BINARY : ParameterType::ASCII;
                    $stmt->bindValue(1, $step[2], $type);
                    if ($step[0] === 'bindAscii') {
                        $stmt->bindValue(2, $step[2], $type);
                    }

                    return $stmt->executeQuery()->fetchAllNumeric();
                })(),
                'bindNone' => $conn->prepare($step[1])->executeQuery()->fetchAllNumeric(),
                'bindLob' => (static function () use ($conn, $step) {
                    $value = $step[2] === 'lob' ? fopen('php://memory', 'r+') : 'not a stream';
                    if (is_resource($value)) {
                        fwrite($value, str_repeat('x', 20000));
                        rewind($value);
                    }
                    $stmt = $conn->prepare($step[1]);
                    $stmt->bindValue(1, $value, ParameterType::LARGE_OBJECT);

                    return array_map(static fn ($row) => is_string($row[0]) ? [strlen($row[0]), substr($row[0], 0, 4)] : $row, $stmt->executeQuery()->fetchAllNumeric());
                })(),
                'bindNamed', 'bindIndex' => (static function () use ($conn, $step) {
                    $stmt = $conn->prepare($step[1]);
                    $stmt->bindValue($step[2], $step[3]);

                    return $stmt->executeQuery()->fetchAllNumeric();
                })(),
                'bindDml' => (static function () use ($conn, $step) {
                    $value = $step[3] === 'lob' ? fopen('php://memory', 'r+') : $step[3];
                    if (is_resource($value)) {
                        fwrite($value, 'stream');
                        rewind($value);
                    }
                    $stmt = $conn->prepare($step[1]);
                    $stmt->bindValue(1, $value, constant(ParameterType::class . '::' . $step[2]));

                    return $stmt->executeStatement();
                })(),
                'begin' => $conn->beginTransaction(),
                'commit' => $conn->commit(),
                'rollBack' => $conn->rollBack(),
                'database' => $conn->getDatabase(),
            };
        })];
    }

    // ---- connect ------------------------------------------------------------
    $connect = [
        outcome(static fn () => ora(['servicename' => 'no_such_service'])->executeQuery('SELECT 1 FROM DUAL')->fetchOne()),
        outcome(static fn () => ora(['password' => 'wrong'])->executeQuery('SELECT 1 FROM DUAL')->fetchOne()),
        outcome(static fn () => ora(['user' => 'no_such_user'])->executeQuery('SELECT 1 FROM DUAL')->fetchOne()),
        outcome(static fn () => ora(['port' => 1])->executeQuery('SELECT 1 FROM DUAL')->fetchOne()),
        outcome(static fn () => ora(['persistent' => true, 'driverOptions' => ['exclusive' => true]])->executeQuery('SELECT 1 FROM DUAL')->fetchOne()),
        outcome(static fn () => ora(['charset' => null])->executeQuery("SELECT N'Я' FROM DUAL")->fetchOne()),
        outcome(static fn () => ora([], false)->fetchAllNumeric("SELECT SYSDATE - SYSDATE, TO_CHAR(DATE '2020-01-02'), 1.5, TIMESTAMP '2020-01-02 03:04:05' FROM DUAL")),
        outcome(static fn () => ora([], false)->fetchAllNumeric("SELECT parameter, value FROM nls_session_parameters WHERE parameter IN ('NLS_DATE_FORMAT', 'NLS_NUMERIC_CHARACTERS', 'NLS_TIMESTAMP_FORMAT', 'NLS_LANGUAGE', 'NLS_TERRITORY') ORDER BY parameter")),
        outcome(static fn () => ora()->fetchOne("SELECT SYS_CONTEXT('USERENV', 'MODULE') FROM DUAL")),
        outcome(static fn () => ora()->fetchOne("SELECT SYS_CONTEXT('USERENV', 'CURRENT_SCHEMA') FROM DUAL")),
    ];

    echo json_encode([
        'driver' => $driverName,
        'bind' => $bind,
        'fetched' => $fetched,
        'errors' => $errors,
        'sequence' => $sequence,
        'connect' => $connect,
    ], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR), "\n";
}
