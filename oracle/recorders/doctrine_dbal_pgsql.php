<?php
// pgsql vectors (scripts/record.sh dbal-pgsql), as typed JSON
// (lib/typed.php): what the pgsql extension (libpq) gives through DBAL on
// a live PostgreSQL 17 server, written to
// crates/php2rust-doctrine-dbal/tests/data/pgsql.json.
//
//   bind     each ParameterType with each value, bound to
//            SELECT ?::text, ?::text IS NULL on a prepared statement.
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
// sqlstate, [previous classes, outermost first], query sql]. The name of
// a prepared statement (uniqid('dbal', true)) is written as "dbal<id>".
//
// The server is DBAL_TEST_PGSQL_URL (postgres://user:password@host:port/db).

namespace PHPUnit\Framework {
    if (!class_exists(TestCase::class)) {
        abstract class TestCase
        {
        }
    }
}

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

namespace Doctrine\Deprecations\PHPUnit {
    if (!trait_exists(VerifyDeprecations::class)) {
        trait VerifyDeprecations
        {
        }
    }
}

namespace {
    // pgsql warns when it binds an array as a string ("Array"): keep the
    // warnings off the JSON.
    ini_set('display_errors', 'stderr');
    if (is_file('/demo/vendor/autoload.php')) {
        require '/demo/vendor/autoload.php';
    }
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

    $url = getenv('DBAL_TEST_PGSQL_URL');
    if ($url === false || $url === '') {
        fwrite(STDERR, "DBAL_TEST_PGSQL_URL is not set\n");
        exit(1);
    }
    $params = (new DsnParser(['postgres' => 'pgsql', 'postgresql' => 'pgsql', 'pgsql' => 'pgsql']))->parse($url);

    function pg(array $override = []): Connection
    {
        global $params;

        return DriverManager::getConnection(array_merge($params, $override));
    }

    function masked(string $text): string
    {
        return preg_replace('/dbal[0-9a-f]{13}\.[0-9]{8}/', 'dbal<id>', $text);
    }

    function outcome(callable $f): array
    {
        try {
            return ['ok', typed_value($f())];
        } catch (Throwable $e) {
            $previous = [];
            for ($p = $e->getPrevious(); $p !== null; $p = $p->getPrevious()) {
                $previous[] = [$p::class, base64_encode(masked($p->getMessage()))];
            }

            return [
                'throws',
                $e::class,
                base64_encode(masked($e->getMessage())),
                $e->getCode(),
                $e instanceof DriverException ? $e->getSQLState() : null,
                $previous,
                $e instanceof DriverException && $e->getQuery() !== null ? base64_encode($e->getQuery()->getSQL()) : null,
            ];
        }
    }


    // ---- bind ---------------------------------------------------------------
    $values = [null, true, false, 0, 1, -5, PHP_INT_MAX, 1.5, 0.3, 1.0, 1e100, -0.0, 'abc', '12', '', "a\0b", "\xff\xfe", [1, 2]];
    $bind = [];
    $conn = pg();
    foreach (ParameterType::cases() as $type) {
        foreach ($values as $value) {
            $bind[] = [typed_value($type), typed_value($value), outcome(static function () use ($conn, $value, $type) {
                $stmt = $conn->prepare('SELECT ?::text, ?::text IS NULL');
                @$stmt->bindValue(1, $value, $type);
                @$stmt->bindValue(2, $value, $type);

                return $stmt->executeQuery()->fetchNumeric();
            })];
        }
    }

    // ---- fetched ------------------------------------------------------------
    $cases = [
        [[], "SELECT 1, -1, 9223372036854775807, 1.5, 0.1::float8, 1e100::float8, 'a', 'a'::bytea, '\\x00ff'::bytea, NULL, true, false"],
        [[], 'SELECT 1 AS "1", 2 AS a, 3 AS a, 4 AS "0x1", 5 AS "-1", 6 AS "01"'],
        [[], "SELECT 1::int2, 2::int4, 3::int8, 1.5::float4, 1.1::float4, 0.1::float8, 'NaN'::float8, 'Infinity'::float4, '-Infinity'::float8, 1.50::numeric(5,2), 1::oid, 'x'::char(3), 'x'::varchar, 'x'::name"],
        [[], "SELECT DATE '2020-01-02', TIMESTAMP '2020-01-02 03:04:05.123', TIMESTAMPTZ '2020-01-02 03:04:05+02', TIME '01:02:03', INTERVAL '1 day 2 hours', '{1,2,3}'::int[], '{\"k\": [1, 2.5, null]}'::json, '{\"k\": 1}'::jsonb, 'a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11'::uuid, '10.0.0.1'::inet, '(1,2)'::point"],
        [[
            'CREATE TEMPORARY TABLE v (a SMALLINT, b INT, c BIGINT, d REAL, e DOUBLE PRECISION, f NUMERIC(10,3), g BOOLEAN, h BYTEA, i TEXT)',
            "INSERT INTO v VALUES (-32768, -2147483648, -9223372036854775808, -3.4e38, 1e-300, -2.3, true, '\\x0001ff', 'Я')",
            'INSERT INTO v VALUES (NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL)',
        ], 'SELECT * FROM v'],
        [[
            'CREATE TEMPORARY TABLE v (id INT)',
        ], 'SELECT * FROM v'],
    ];
    $fetched = [];
    foreach ($cases as [$setup, $select]) {
        $fetched[] = [array_map('base64_encode', $setup), base64_encode($select),
            outcome(static function () use ($setup, $select) {
                $conn = pg();
                foreach ($setup as $statement) {
                    $conn->executeStatement($statement);
                }

                return $conn->executeQuery($select)->fetchAllNumeric();
            }),
            outcome(static function () use ($setup, $select) {
                $conn = pg();
                foreach ($setup as $statement) {
                    $conn->executeStatement($statement);
                }

                return $conn->prepare($select)->executeQuery()->fetchAllAssociative();
            })];
    }

    // ---- errors -------------------------------------------------------------
    $errorCases = [
        [[], 'SELECT * FROM no_table'],
        [[], 'MUUHAAAAHAAAA'],
        [[], 'SELECT no_column'],
        [['CREATE TEMPORARY TABLE t (id INT PRIMARY KEY)', 'INSERT INTO t VALUES (1)'], 'INSERT INTO t VALUES (1)'],
        [['CREATE TEMPORARY TABLE t (id INT NOT NULL)'], 'INSERT INTO t VALUES (NULL)'],
        [['CREATE TEMPORARY TABLE t (v VARCHAR(2))'], "INSERT INTO t VALUES ('abc')"],
        [['CREATE TEMPORARY TABLE t (v SMALLINT)'], 'INSERT INTO t VALUES (100000)'],
        [['CREATE TEMPORARY TABLE p (id INT PRIMARY KEY)', 'CREATE TEMPORARY TABLE c (p INT REFERENCES p (id))'], 'INSERT INTO c VALUES (1)'],
        [['CREATE TEMPORARY TABLE t (id INT)', 'CREATE TEMPORARY TABLE u (id INT)'], 'SELECT id FROM t, u'],
        [[], 'SELECT 1/0'],
        [[], 'SELECT 1; SELECT * FROM no_table'],
        [[], 'SELECT * FROM no_table; SELECT 1'],
        [[], 'SELECT 1; SELECT 2'],
        [[], ''],
        [[], ' '],
    ];
    $errors = [];
    foreach ($errorCases as [$setup, $statement]) {
        $run = static function (callable $f) use ($setup) {
            return outcome(static function () use ($setup, $f) {
                $conn = pg();
                foreach ($setup as $s) {
                    $conn->executeStatement($s);
                }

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
    $conn = pg();
    $steps = [
        ['lastInsertId'],
        ['statement', 'CREATE TEMPORARY TABLE t (id SERIAL PRIMARY KEY, v VARCHAR(10))'],
        ['lastInsertId'],
        ['statement', "INSERT INTO t (v) VALUES ('a'), ('b'), ('c')"],
        ['lastInsertId'],
        ['rowCount', 'SELECT * FROM t WHERE false'],
        ['rowCount', 'SELECT * FROM t'],
        ['rowCount', 'UPDATE t SET v = v'],
        ['rowCount', "UPDATE t SET v = 'z' WHERE id = 1"],
        ['columnCount', 'SELECT * FROM t'],
        ['columnCount', 'UPDATE t SET v = v'],
        ['freeFetch', 'SELECT * FROM t ORDER BY id'],
        ['fetchNonQuery', 'UPDATE t SET v = v'],
        ['statement', "UPDATE t SET v = 'x' WHERE id > 1"],
        ['statement', 'DELETE FROM t WHERE id = 99'],
        ['statement', 'SELECT * FROM t'],
        ['statement', 'CREATE TEMPORARY TABLE u (id INT)'],
        ['statement', "INSERT INTO t (v) VALUES ('d'); INSERT INTO t (v) VALUES ('e'), ('f')"],
        ['statement', 'SELECT 1'],
        ['lastInsertId'],
        ['statementParams', 'INSERT INTO t (v) VALUES (?)', ['g']],
        ['lastInsertId'],
        ['statementParams', 'UPDATE t SET v = ? WHERE id < ?', ['y', 3]],
        ['statementParams', 'SELECT * FROM t WHERE id = ?', [1]],
        ['statement', 'DELETE FROM t'],
        ['lastInsertId'],
        ['quote', "a'b"],
        ['quote', "a\\b"],
        ['quote', "a\0b'"],
        ['quote', ''],
        ['quote', 'Я'],
        ['columnName', 'SELECT 1 AS a, 2 AS "b c"', 1],
        ['columnName', 'SELECT 1 AS a', 5],
        ['columnName', 'SELECT 1 AS a', -1],
        ['columnName', 'UPDATE t SET v = v', 0],
        ['statement', 'DROP TABLE nope'],
        ['bindNamed', 'SELECT :foo::text', 'bar', 'baz'],
        ['bindNamed', 'SELECT :foo::text', 'foo', 'baz'],
        ['bindNamed', 'SELECT :foo::text', ':foo', 'baz'],
        ['bindNamed', 'SELECT :foo::text, :foo::text', ':foo', 'baz'],
        ['bindIndex', 'SELECT ?::text', 2, 'baz'],
        ['bindIndex', 'SELECT 1', 1, null],
        ['bindIndex', "SELECT ':foo', ?::text", 1, 'baz'],
        ['bindIndex', 'SELECT ?::text, ?::text', 2, 'baz'],
        ['bindNone', 'SELECT ?::text'],
        ['bindBinary', 'SELECT ?::bytea', "a\0b\xff"],
        ['bindBinary', 'SELECT ?::text', "ab"],
        ['nativeConnection'],
        ['serverVersion'],
        ['begin'],
        ['statement', "INSERT INTO t (v) VALUES ('t')"],
        ['rollBack'],
        ['rowCount', 'SELECT * FROM t'],
        ['begin'],
        ['statement', "INSERT INTO t (v) VALUES ('t')"],
        ['commit'],
        ['rowCount', 'SELECT * FROM t'],
        ['statement', 'BEGIN'],
        ['statement', 'SELECT * FROM no_table'],
        ['statement', 'SELECT 1'],
        ['statement', 'ROLLBACK'],
        ['database'],
    ];
    foreach ($steps as $step) {
        $sequence[] = [typed_value($step), outcome(static function () use ($conn, $step) {
            return match ($step[0]) {
                'lastInsertId' => $conn->lastInsertId(),
                'statement' => $conn->executeStatement($step[1]),
                'statementParams' => $conn->executeStatement($step[1], $step[2]),
                'rowCount' => $conn->executeQuery($step[1])->rowCount(),
                'quote' => $conn->quote($step[1]),
                'columnName' => $conn->executeQuery($step[1])->getColumnName($step[2]),
                'columnCount' => $conn->executeQuery($step[1])->columnCount(),
                'freeFetch' => (static function () use ($conn, $step) {
                    $result = $conn->executeQuery($step[1]);
                    $first = $result->fetchNumeric();
                    $result->free();

                    return [$first, $result->fetchNumeric(), $result->fetchAllNumeric(), $result->columnCount(), $result->rowCount()];
                })(),
                'fetchNonQuery' => (static function () use ($conn, $step) {
                    $result = $conn->executeQuery($step[1]);

                    return [$result->fetchNumeric(), $result->fetchAssociative(), $result->fetchOne(), $result->fetchAllNumeric(), $result->fetchAllAssociative(), $result->fetchFirstColumn()];
                })(),
                'nativeConnection' => $conn->getNativeConnection()::class,
                'serverVersion' => $conn->getServerVersion() === $conn->fetchOne('SHOW server_version'),
                'bindBinary' => (static function () use ($conn, $step) {
                    $stmt = $conn->prepare($step[1]);
                    $stmt->bindValue(1, $step[2], ParameterType::BINARY);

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

                    return array_map(static fn ($row) => [strlen($row[0]), substr($row[0], 0, 4)], $stmt->executeQuery()->fetchAllNumeric());
                })(),
                'nativeBegin' => $conn->getNativeConnection()->begin_transaction(),
                'nativeCommit' => $conn->getNativeConnection()->commit(),
                'nativeRollBack' => $conn->getNativeConnection()->rollback(),
                'bindNamed', 'bindIndex' => (static function () use ($conn, $step) {
                    $stmt = $conn->prepare($step[1]);
                    $stmt->bindValue($step[2], $step[3]);

                    return $stmt->executeQuery()->fetchAllNumeric();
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
        outcome(static fn () => pg(['dbname' => 'no_such_database'])->executeQuery('SELECT 1')->fetchOne()),
        outcome(static fn () => pg(['password' => 'wrong'])->executeQuery('SELECT 1')->fetchOne()),
        outcome(static fn () => pg(['user' => 'no_such_user'])->executeQuery('SELECT 1')->fetchOne()),
        outcome(static fn () => pg(['application_name' => "dbal's test"])->executeQuery("SELECT current_setting('application_name')")->fetchOne()),
        outcome(static fn () => pg()->executeQuery("SELECT current_setting('client_encoding'), current_setting('DateStyle'), current_setting('standard_conforming_strings')")->fetchNumeric()),
        outcome(static fn () => pg(['dbname' => null])->executeQuery('SELECT current_database()')->fetchOne()),
        outcome(static fn () => pg(['sslmode' => 'require'])->executeQuery('SELECT 1')->fetchOne()),
        outcome(static fn () => pg(['host' => '[127.0.0.1]'])->getDatabasePlatform()::class),
    ];

    echo json_encode([
        'bind' => $bind,
        'fetched' => $fetched,
        'errors' => $errors,
        'sequence' => $sequence,
        'connect' => $connect,
    ], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR), "\n";
}
