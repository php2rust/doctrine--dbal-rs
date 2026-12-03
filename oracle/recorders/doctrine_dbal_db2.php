<?php
// ibm_db2 vectors (scripts/record.sh dbal-db2), as typed JSON
// (lib/typed.php): what the ibm_db2 extension (IBM's CLI driver) gives
// through DBAL on a live Db2 11.5, written to
// crates/php2rust-doctrine-dbal/tests/data/db2.json.
//
//   bind     each ParameterType with each value, bound to
//            SELECT CAST(? AS VARCHAR(200)), CASE WHEN ... IS NULL ..., and
//            to SELECT HEX(CAST(? AS VARCHAR(200) FOR BIT DATA)) (the bytes
//            Db2 received)
//   fetched  value types: each case's setup statements, then its SELECT
//            through query() and prepare().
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
// The server is DBAL_TEST_DB2_URL (ibm-db2://user:password@host:port/db).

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

    use Doctrine\DBAL\Connection;
    use Doctrine\DBAL\DriverManager;
    use Doctrine\DBAL\Exception\DriverException;
    use Doctrine\DBAL\ParameterType;
    use Doctrine\DBAL\Tools\DsnParser;

    $url = getenv('DBAL_TEST_DB2_URL');
    if ($url === false || $url === '') {
        fwrite(STDERR, "DBAL_TEST_DB2_URL is not set\n");
        exit(1);
    }
    $params = (new DsnParser(['ibm-db2' => 'ibm_db2']))->parse($url);

    function db2(array $override = []): Connection
    {
        global $params;

        return DriverManager::getConnection(array_merge($params, $override));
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
            try {
                $conn->executeStatement("DROP TABLE $table");
            } catch (\Doctrine\DBAL\Exception\TableNotFoundException) {
            }
        }
    }

    // ---- bind ---------------------------------------------------------------
    $values = [null, true, false, 0, 1, -5, PHP_INT_MAX, 1.5, 0.3, 1.0, 1e100, -0.0, 'abc', '12', '', "a\0b", 'Я'];
    $bind = [];
    $conn = db2();
    foreach (ParameterType::cases() as $type) {
        foreach ($values as $value) {
            $bind[] = [typed_value($type), typed_value($value), outcome(static function () use ($conn, $value, $type) {
                $stmt = $conn->prepare('SELECT CAST(? AS VARCHAR(200)), CASE WHEN CAST(? AS VARCHAR(200)) IS NULL THEN 1 ELSE 0 END FROM SYSIBM.SYSDUMMY1');
                @$stmt->bindValue(1, $value, $type);
                @$stmt->bindValue(2, $value, $type);

                return $stmt->executeQuery()->fetchNumeric();
            }), outcome(static function () use ($conn, $value, $type) {
                $stmt = $conn->prepare('SELECT HEX(CAST(? AS VARCHAR(200) FOR BIT DATA)) FROM SYSIBM.SYSDUMMY1');
                @$stmt->bindValue(1, $value, $type);

                return $stmt->executeQuery()->fetchOne();
            })];
        }
    }

    // ---- fetched ------------------------------------------------------------
    $cases = [
        [[], "SELECT 1, -1, 9223372036854775807, 1.5, 0.5, -0.25, 1e100, 'a', 'Я', X'00FF', CAST(NULL AS INTEGER), '' FROM SYSIBM.SYSDUMMY1"],
        [[], 'SELECT 1 AS "1", 2 AS a, 3 AS "a", 4 AS "Mixed Case", 5 AS b FROM SYSIBM.SYSDUMMY1'],
        [[], "SELECT CAST(1 AS SMALLINT), CAST(2 AS INTEGER), CAST(3 AS BIGINT), CAST(1.5 AS DECIMAL(5,2)), CAST(1.5 AS REAL), CAST(0.1 AS DOUBLE), CAST(1.5 AS DECFLOAT), CAST(1.5 AS NUMERIC(10,3)), CAST('x' AS CHAR(3)), CAST('x' AS VARCHAR(5)), CAST('x' AS GRAPHIC(3)), CAST('x' AS VARGRAPHIC(5)), CAST('clob' AS CLOB), CAST('dbclob' AS DBCLOB), CAST(X'6162' AS BLOB), CAST(X'6162' AS VARBINARY(5)), CAST(X'6162' AS BINARY(3)), CAST('ab' AS CHAR(3) FOR BIT DATA), CAST('ab' AS VARCHAR(3) FOR BIT DATA) FROM SYSIBM.SYSDUMMY1"],
        [[], "SELECT DATE('2020-01-02'), TIME('03:04:05'), TIMESTAMP('2020-01-02 03:04:05.123456'), CAST(TIMESTAMP('2020-01-02 03:04:05.12') AS TIMESTAMP(2)), CAST(TIMESTAMP('2020-01-02 03:04:05') AS TIMESTAMP(0)), CAST(TIMESTAMP('2020-01-02 03:04:05.123456789012') AS TIMESTAMP(12)), TRUE, FALSE, CAST(NULL AS BOOLEAN) FROM SYSIBM.SYSDUMMY1"],
        [[], "SELECT CAST(1 AS DOUBLE) / 3, CAST(-1 AS DOUBLE) / 3, CAST(0.000001 AS DOUBLE), CAST(123456789.125 AS DOUBLE), CAST(1e-300 AS DOUBLE), 1/3, 0.1 + 0.2, 100, 1e3, CAST(12345678901234567890 AS DECIMAL(31,0)), CAST(3.4e38 AS REAL), DATE('0001-01-01'), DATE('9999-12-31'), CAST(-32768 AS SMALLINT), CAST(-2147483648 AS INTEGER), CAST(-9223372036854775808 AS BIGINT), CAST(123.4500 AS DECIMAL(10,4)), CAST(-0.5 AS DECIMAL(3,1)) FROM SYSIBM.SYSDUMMY1"],
        [[
            'rec_v',
            'CREATE TABLE rec_v (a SMALLINT, b INTEGER, c BIGINT, d REAL, e DOUBLE, f DECIMAL(10,3), g BOOLEAN, h BLOB(1M), i DBCLOB(1M), j CLOB(1M), k TIMESTAMP(6), l VARBINARY(10), m VARCHAR(4000), n DATE, o TIME, p CHAR(3), q DECFLOAT(16))',
            "INSERT INTO rec_v VALUES (-32768, -2147483648, -9223372036854775808, -3.4e38, 1e-300, -2.3, TRUE, BLOB(X'0001FF'), 'Я', 'x', '2020-01-02 03:04:05.123456', BX'AB', 'm', '2020-01-02', '03:04:05', 'p', 1.25)",
            'INSERT INTO rec_v VALUES (NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL)',
        ], 'SELECT * FROM rec_v'],
        [[
            'rec_w',
            'CREATE TABLE rec_w (id INTEGER)',
        ], 'SELECT * FROM rec_w'],
    ];
    $fetched = [];
    foreach ($cases as [$setup, $select]) {
        $fetched[] = [array_map('base64_encode', $setup), base64_encode($select),
            outcome(static function () use ($setup, $select) {
                $conn = db2();
                setup($conn, $setup);

                return $conn->executeQuery($select)->fetchAllNumeric();
            }),
            outcome(static function () use ($setup, $select) {
                $conn = db2();
                setup($conn, $setup);

                return $conn->prepare($select)->executeQuery()->fetchAllAssociative();
            })];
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
        [[], 'SELECT no_column FROM SYSIBM.SYSDUMMY1'],
        [['rec_t', 'CREATE TABLE rec_t (id INTEGER NOT NULL PRIMARY KEY)', 'INSERT INTO rec_t VALUES (1)'], 'INSERT INTO rec_t VALUES (1)'],
        [['rec_t', 'CREATE TABLE rec_t (id INTEGER NOT NULL)'], 'INSERT INTO rec_t VALUES (NULL)'],
        [['rec_t', 'CREATE TABLE rec_t (v VARCHAR(2))'], "INSERT INTO rec_t VALUES ('abc')"],
        [['rec_t', 'CREATE TABLE rec_t (v SMALLINT)'], 'INSERT INTO rec_t VALUES (100000)'],
        [['rec_t', 'CREATE TABLE rec_t (id INTEGER)', 'CREATE UNIQUE INDEX rec_u ON rec_t (id)', 'INSERT INTO rec_t VALUES (1)'], 'INSERT INTO rec_t VALUES (1)'],
        [['rec_t,rec_u', 'CREATE TABLE rec_t (id INTEGER)', 'CREATE TABLE rec_u (id INTEGER)'], 'SELECT id FROM rec_t, rec_u'],
        [['rec_t', 'CREATE TABLE rec_t (id INTEGER)'], 'CREATE TABLE rec_t (id INTEGER)'],
        [['rec_c,rec_p', 'CREATE TABLE rec_p (id INTEGER NOT NULL PRIMARY KEY)', 'CREATE TABLE rec_c (p INTEGER REFERENCES rec_p (id))'], 'INSERT INTO rec_c VALUES (1)'],
        [['rec_c,rec_p', 'CREATE TABLE rec_p (id INTEGER NOT NULL PRIMARY KEY)', 'CREATE TABLE rec_c (p INTEGER REFERENCES rec_p (id))', 'INSERT INTO rec_p VALUES (1)', 'INSERT INTO rec_c VALUES (1)'], 'DELETE FROM rec_p'],
        [[], 'DROP TABLE no_table'],
        [[], 'DROP SEQUENCE no_sequence'],
        [[], 'SELECT 1/0 FROM SYSIBM.SYSDUMMY1'],
        [[], "SELECT INTEGER('x') FROM SYSIBM.SYSDUMMY1"],
        [[], 'SELECT 1 FROM SYSIBM.SYSDUMMY1; SELECT 2 FROM SYSIBM.SYSDUMMY1'],
        [[], "SIGNAL SQLSTATE '75001' SET MESSAGE_TEXT = 'custom'"],
        [[], 'SELECT 1'],
        [[], 'SELECT ? FROM SYSIBM.SYSDUMMY1'],
        [[], "SELECT 'unterminated FROM SYSIBM.SYSDUMMY1"],
        [[], ''],
        [[], ' '],
    ];
    $errors = [];
    foreach ($errorCases as [$setup, $statement]) {
        $run = static function (callable $f) use ($setup) {
            return outcome(static function () use ($setup, $f) {
                $conn = db2();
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
    $conn = db2();
    drop($conn, 'rec_t', 'rec_l');
    $steps = [
        ['lastInsertId'],
        ['statement', 'CREATE TABLE rec_t (id INTEGER GENERATED BY DEFAULT AS IDENTITY NOT NULL PRIMARY KEY, v VARCHAR(10))'],
        ['statement', "INSERT INTO rec_t (v) VALUES ('a')"],
        ['lastInsertId'],
        ['statement', "INSERT INTO rec_t (v) VALUES ('b'), ('c')"],
        ['lastInsertId'],
        ['rowCount', 'SELECT * FROM rec_t WHERE 1 = 0'],
        ['rowCount', 'SELECT * FROM rec_t'],
        ['fetchThenRowCount', 'SELECT * FROM rec_t ORDER BY id'],
        ['rowCount', 'UPDATE rec_t SET v = v'],
        ['rowCount', "UPDATE rec_t SET v = 'z' WHERE id = 1"],
        ['rowCount', 'UPDATE rec_t SET v = v WHERE id = 99'],
        ['rowCount', "INSERT INTO rec_t (v) VALUES ('q')"],
        ['columnCount', 'SELECT * FROM rec_t'],
        ['columnCount', 'UPDATE rec_t SET v = v'],
        ['freeFetch', 'SELECT * FROM rec_t ORDER BY id'],
        ['fetchNonQuery', 'UPDATE rec_t SET v = v'],
        ['statement', "UPDATE rec_t SET v = 'x' WHERE id > 1"],
        ['statement', 'DELETE FROM rec_t WHERE id = 99'],
        ['statement', 'SELECT * FROM rec_t'],
        ['statement', 'SELECT 1 FROM SYSIBM.SYSDUMMY1'],
        ['statementParams', 'INSERT INTO rec_t (v) VALUES (?)', ['g']],
        ['statementParams', 'UPDATE rec_t SET v = ? WHERE id < ?', ['y', 3]],
        ['statementParams', 'SELECT * FROM rec_t WHERE id = ?', [1]],
        ['queryParams', 'SELECT v FROM rec_t WHERE id = ?', [1]],
        ['queryParams', 'SELECT v FROM rec_t WHERE id = ? AND v = ? OR v = \'?\'', [1, 'y']],
        ['queryParams', 'insert into rec_t (v) VALUES (?)', ['h']],
        ['lastInsertId'],
        ['statement', 'DELETE FROM rec_t'],
        ['quote', "a'b"],
        ['quote', "a\\b"],
        ['quote', "a\0b'\n\r\x1a\""],
        ['quote', ''],
        ['quote', 'Я'],
        ['columnName', 'SELECT 1 AS a, 2 AS "b c" FROM SYSIBM.SYSDUMMY1', 1],
        ['columnName', 'SELECT 1 AS a FROM SYSIBM.SYSDUMMY1', 5],
        ['columnName', 'SELECT 1 AS a FROM SYSIBM.SYSDUMMY1', -1],
        ['columnName', 'SELECT 1 FROM SYSIBM.SYSDUMMY1', 0],
        ['columnName', 'UPDATE rec_t SET v = v', 0],
        ['statement', 'DROP TABLE nope'],
        ['bindIndex', 'SELECT CAST(? AS VARCHAR(10)) FROM SYSIBM.SYSDUMMY1', 2, 'baz'],
        ['bindIndex', 'SELECT 1 FROM SYSIBM.SYSDUMMY1', 1, null],
        ['bindIndex', 'SELECT CAST(? AS VARCHAR(10)), CAST(? AS VARCHAR(10)) FROM SYSIBM.SYSDUMMY1', 2, 'baz'],
        ['bindNone', 'SELECT CAST(? AS VARCHAR(10)) FROM SYSIBM.SYSDUMMY1'],
        ['bindInteger', 'SELECT CAST(? AS BIGINT) FROM SYSIBM.SYSDUMMY1', '12'],
        ['bindInteger', 'SELECT CAST(? AS BIGINT) FROM SYSIBM.SYSDUMMY1', 'x'],
        ['bindInteger', 'SELECT CAST(? AS BIGINT) FROM SYSIBM.SYSDUMMY1', 9223372036854775807],
        ['bindInteger', 'SELECT CAST(? AS VARCHAR(30)) FROM SYSIBM.SYSDUMMY1', 3000000000],
        ['bindBinary', 'SELECT HEX(CAST(? AS VARBINARY(10))) FROM SYSIBM.SYSDUMMY1', "a\0b\xff"],
        ['bindLob', 'SELECT LENGTH(CAST(? AS BLOB(1M))) FROM SYSIBM.SYSDUMMY1', 'lob'],
        ['bindLob', 'SELECT CAST(? AS VARCHAR(20)) FROM SYSIBM.SYSDUMMY1', 'string'],
        ['statement', 'CREATE TABLE rec_l (n SMALLINT, b BLOB(1M), r VARBINARY(10), c CLOB(1M))'],
        ['bindDml', 'INSERT INTO rec_l (n, b) VALUES (1, ?)', 'LARGE_OBJECT', 'xyz'],
        ['bindDml', 'INSERT INTO rec_l (n, b) VALUES (2, ?)', 'LARGE_OBJECT', 'lob'],
        ['bindDml', 'INSERT INTO rec_l (n, b) VALUES (3, ?)', 'LARGE_OBJECT', null],
        ['bindDml', 'INSERT INTO rec_l (n, c) VALUES (4, ?)', 'LARGE_OBJECT', 'clob text'],
        ['bindDml', 'INSERT INTO rec_l (n, c) VALUES (7, ?)', 'LARGE_OBJECT', 'lob'],
        ['bindDml', 'INSERT INTO rec_l (n, r) VALUES (5, ?)', 'BINARY', "a\0b"],
        ['bindDml', 'INSERT INTO rec_l (n, r) VALUES (6, ?)', 'BINARY', null],
        ['bindDml', 'UPDATE rec_l SET b = ? WHERE n = 1', 'LARGE_OBJECT', 'upd'],
        ['fetchAll', 'SELECT n, LENGTH(b), HEX(SUBSTR(b, 1, 10)), HEX(r), c FROM rec_l ORDER BY n'],
        ['fetchAll', 'SELECT b FROM rec_l ORDER BY n'],
        ['statement', 'DROP TABLE rec_l'],
        ['nativeConnection'],
        ['serverVersion'],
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
        ['statement', 'DROP TABLE rec_t'],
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

                    return [$first, outcome(static fn () => $result->fetchNumeric()), outcome(static fn () => $result->fetchAllNumeric()), outcome(static fn () => $result->columnCount()), outcome(static fn () => $result->rowCount())];
                })(),
                'fetchNonQuery' => (static function () use ($conn, $step) {
                    $result = $conn->executeQuery($step[1]);

                    return [outcome(static fn () => $result->fetchNumeric()), outcome(static fn () => $result->fetchAssociative()), outcome(static fn () => $result->fetchOne()), outcome(static fn () => $result->fetchAllNumeric()), outcome(static fn () => $result->fetchAllAssociative()), outcome(static fn () => $result->fetchFirstColumn())];
                })(),
                'nativeConnection' => get_debug_type($conn->getNativeConnection()),
                'serverVersion' => [$conn->getServerVersion(), $conn->fetchOne("SELECT service_level FROM TABLE (sysproc.env_get_inst_info())")],
                'bindBinary' => (static function () use ($conn, $step) {
                    $stmt = $conn->prepare($step[1]);
                    $stmt->bindValue(1, $step[2], ParameterType::BINARY);

                    return $stmt->executeQuery()->fetchAllNumeric();
                })(),
                'bindInteger' => (static function () use ($conn, $step) {
                    $stmt = $conn->prepare($step[1]);
                    $stmt->bindValue(1, $step[2], ParameterType::INTEGER);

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

                    return $stmt->executeQuery()->fetchAllNumeric();
                })(),
                'bindIndex' => (static function () use ($conn, $step) {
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
        outcome(static fn () => db2(['dbname' => 'nodb'])->fetchOne('SELECT 1 FROM SYSIBM.SYSDUMMY1')),
        outcome(static fn () => db2(['password' => 'wrong'])->fetchOne('SELECT 1 FROM SYSIBM.SYSDUMMY1')),
        outcome(static fn () => db2(['user' => 'no_such_user'])->fetchOne('SELECT 1 FROM SYSIBM.SYSDUMMY1')),
        outcome(static fn () => db2(['port' => 1])->fetchOne('SELECT 1 FROM SYSIBM.SYSDUMMY1')),
        outcome(static fn () => db2(['persistent' => true])->fetchOne('SELECT 1 FROM SYSIBM.SYSDUMMY1')),
        outcome(static fn () => db2(['host' => null, 'port' => null])->fetchOne('SELECT 1 FROM SYSIBM.SYSDUMMY1')),
        outcome(static fn () => db2()->fetchOne('SELECT CURRENT SCHEMA FROM SYSIBM.SYSDUMMY1')),
        outcome(static fn () => db2()->fetchOne("SELECT APPLICATION_NAME FROM TABLE(MON_GET_CONNECTION(MON_GET_APPLICATION_HANDLE(), -1))")),
    ];

    echo json_encode([
        'bind' => $bind,
        'fetched' => $fetched,
        'errors' => $errors,
        'sequence' => $sequence,
        'connect' => $connect,
    ], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR) . "\n";
}
