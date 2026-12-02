<?php
// doctrine/dbal sqlite3 driver vectors (scripts/record.sh dbal-sqlite3),
// as typed JSON (lib/typed.php). Output:
// crates/php2rust-doctrine-dbal/tests/data/sqlite3.json.
//
// The cases of doctrine_dbal_connection.php ("bind", "errors", "fetched",
// "sequence", "connect") on the sqlite3 driver (DriverManager, 'sqlite3',
// 'memory'), and "extra": what the SQLite3 extension does that those
// cases leave open. Each outcome is ["ok", typed] or ["throws", class,
// message, code, sqlstate, [previous classes and messages, outermost
// first], query sql].
//
// Run with: scripts/record.sh dbal-sqlite3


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
    // PDO warns when it binds an array as a string ("Array"): keep the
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

    function sqlite(): Connection
    {
        return DriverManager::getConnection(['driver' => 'sqlite3', 'memory' => true]);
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

    $values = [null, true, false, 0, 1, -5, PHP_INT_MAX, 1.5, 0.3, 1.0, 1e100, -0.0, 'abc', '12', '', "a\0b", [1, 2]];
    $bind = [];
    foreach (ParameterType::cases() as $type) {
        foreach ($values as $value) {
            $bind[] = [typed_value($type), typed_value($value), outcome(static function () use ($value, $type) {
                $conn = sqlite();
                $stmt = $conn->prepare('SELECT typeof(?), ?');
                @$stmt->bindValue(1, $value, $type);
                @$stmt->bindValue(2, $value, $type);

                return $stmt->executeQuery()->fetchNumeric();
            })];
        }
    }

    $cases = [
        'values' => [
            'SELECT 1, -1, 9223372036854775807, 1.5, 0.1, 1e100, -0.0, \'a\', X\'00ff\', NULL',
            'SELECT 1 AS "1", 2 AS a, 3 AS a, 4 AS "0x1", 5 AS "-1", 6 AS "01"',
            'SELECT CAST(1 AS TEXT), CAST(\'2\' AS INTEGER), CAST(\'x\' AS BLOB), 3.0, 1/2, 1.0/2',
            // SQLite's math functions (SQLITE_ENABLE_MATH_FUNCTIONS).
            'SELECT SQRT(16), SQRT(2), SQRT(-1), SQRT(NULL), SQRT(\'9\'), SQRT(\'x\'), SQRT(\' 4\'), SQRT(\'4abc\'), SQRT(X\'3136\'), sqrt(4.0)',
            'SELECT MOD(5, 2), MOD(-5, 2), MOD(5.5, 2), MOD(5, 0), MOD(NULL, 2), POWER(2, 10), POW(2, 0.5), POW(-8, 0.5), ATAN2(1, 1), PI()',
            'SELECT CEIL(1.2), CEILING(-1.2), FLOOR(1.8), TRUNC(-1.8), CEIL(5), FLOOR(\'2.5\'), FLOOR(\'7\'), TRUNC(NULL), CEIL(9223372036854775807), FLOOR(\'x\')',
            'SELECT LN(1), LOG(100), LOG10(1000), LOG2(8), LOG(2, 8), LOG(1, 8), LOG(0), LOG(-1), LOG(2, \'8abc\'), LOG(\'x\', 8), LOG(NULL)',
            'SELECT EXP(0), DEGREES(0), RADIANS(0), SIN(0), COS(0), TAN(0), ACOS(2), ASIN(1), ACOSH(1), ASINH(0), ATANH(0), COSH(0), SINH(0), TANH(0), ATANH(1)',
        ],
        'errors' => [
            'SELECT * FROM no_table',
            'MUUHAAAAHAAAA',
            'SELECT no_column',
            'CREATE TABLE t (id INTEGER PRIMARY KEY); CREATE TABLE t (id INTEGER)',
            'CREATE TABLE t (id INTEGER PRIMARY KEY); INSERT INTO t (id) VALUES (1); INSERT INTO t (id) VALUES (1)',
            'CREATE TABLE t (id INTEGER NOT NULL); INSERT INTO t (id) VALUES (NULL)',
            'CREATE TABLE t (id INTEGER PRIMARY KEY); INSERT INTO t (id) VALUES (\'a\')',
            'CREATE TABLE t (id INTEGER); INSERT INTO t (nope) VALUES (1)',
            'CREATE TABLE t (id INTEGER CHECK (id > 0)); INSERT INTO t (id) VALUES (0)',
            'CREATE TABLE t (id INTEGER); CREATE TABLE u (id INTEGER); SELECT id FROM t, u',
            'SELECT 1; SELECT * FROM no_table',
            '',
        ],
    ];
    $errors = [];
    foreach ($cases['errors'] as $statement) {
        $errors[] = [base64_encode($statement), outcome(static fn () => sqlite()->executeStatement($statement)),
            outcome(static fn () => sqlite()->executeQuery($statement)->fetchAllNumeric()),
            outcome(static fn () => sqlite()->prepare($statement)->executeQuery()->fetchAllNumeric())];
    }
    $fetched = [];
    foreach ($cases['values'] as $statement) {
        $fetched[] = [base64_encode($statement),
            outcome(static fn () => sqlite()->fetchNumeric($statement)),
            outcome(static fn () => sqlite()->fetchAssociative($statement))];
    }

    // rowCount(), executeStatement() and lastInsertId() in sequence.
    $sequence = [];
    $conn = sqlite();
    $steps = [
        ['lastInsertId'],
        ['statement', 'CREATE TABLE t (id INTEGER PRIMARY KEY AUTOINCREMENT, v TEXT)'],
        ['lastInsertId'],
        ['statement', "INSERT INTO t (v) VALUES ('a'), ('b'), ('c')"],
        ['lastInsertId'],
        ['rowCount', 'SELECT * FROM t WHERE 0'],
        ['rowCount', 'SELECT * FROM t'],
        ['statement', 'CREATE TABLE u (id INTEGER)'],
        ['rowCount', 'SELECT * FROM t WHERE 0'],
        ['statement', "UPDATE t SET v = 'x' WHERE id > 1"],
        ['statement', "UPDATE t SET v = 'x' WHERE id > 1"],
        ['statement', 'DELETE FROM t WHERE id = 99'],
        ['statement', "INSERT INTO t (v) VALUES ('d'); INSERT INTO t (v) VALUES ('e'), ('f')"],
        ['lastInsertId'],
        ['statementParams', 'INSERT INTO t (v) VALUES (?)', ['g']],
        ['statementParams', 'UPDATE t SET v = ? WHERE id < ?', ['y', 3]],
        ['statementParams', 'SELECT * FROM t WHERE id = ?', [1]],
        ['statement', 'DELETE FROM t'],
        ['lastInsertId'],
        ['quote', "a'b"],
        ['quote', "a\0b'"],
        ['quote', ''],
        ['columnName', 'SELECT 1 AS a, 2 AS "b c"', 1],
        ['columnName', 'SELECT 1 AS a', 5],
        ['columnName', 'SELECT 1 AS a', -1],
        ['statement', 'DROP TABLE nope'],
        ['bindNamed', 'SELECT :foo', 'bar', 'baz'],
        ['bindNamed', 'SELECT :foo', 'foo', 'baz'],
        ['bindNamed', 'SELECT :foo', ':foo', 'baz'],
        ['bindIndex', 'SELECT ?', 2, 'baz'],
        ['bindIndex', 'SELECT 1', 1, null],
        ['statement', 'SELECT 1'],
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
                'bindNamed', 'bindIndex' => (static function () use ($conn, $step) {
                    $stmt = $conn->prepare($step[1]);
                    $stmt->bindValue($step[2], $step[3]);

                    return $stmt->executeQuery()->fetchAllNumeric();
                })(),
                'database' => $conn->getDatabase(),
            };
        })];
    }

    $connect = [
        outcome(static fn () => DriverManager::getConnection(['driver' => 'sqlite3', 'path' => '/nonexistent/dir/db.sqlite'])->executeQuery('SELECT 1')),
        outcome(static fn () => DriverManager::getConnection(['driver' => 'sqlite3', 'user' => 1, 'memory' => true])->executeQuery('SELECT 1')),
    ];

    // ---- extra: the SQLite3 extension -------------------------------------
    $extra = [];
    $steps = [
        // query() and execute() step the statement once and reset it; a
        // fetch steps it again from the start.
        ['twice', 'CREATE TABLE t (id INTEGER PRIMARY KEY AUTOINCREMENT, v TEXT)', "INSERT INTO t (v) VALUES ('a')", 'SELECT COUNT(*) FROM t'],
        ['queryRows', 'SELECT 1 UNION ALL SELECT 2'],
        ['queryRows', 'SELECT 1 WHERE 0'],
        ['queryRows', 'SELECT 1; SELECT 2'],
        ['queryRows', 'CREATE TABLE x (id INTEGER); INSERT INTO x VALUES (1)'],
        ['prepareRows', 'SELECT 1; SELECT 2'],
        ['statement', 'CREATE TABLE y (id INTEGER); INSERT INTO y VALUES (1); INSERT INTO y VALUES (2), (3)'],
        ['columnCount', 'SELECT 1, 2, 3'],
        ['columnCount', 'SELECT 1 WHERE 0'],
        ['freeThenFetch', 'SELECT 1'],
        ['fetchAfterEnd', 'SELECT 1'],
        ['transaction', 'commit'],
        ['transaction', 'rollBack'],
        ['nested', 'BEGIN'],
        ['commitWithout'],
        ['lastInsertIdType'],
        ['driverLastInsertId'],
        ['driverParams', []],
        ['driverParams', ['memory' => true, 'path' => '/tmp/x.db']],
        ['driverParams', ['memory' => false]],
        ['serverVersion'],
        ['nativeClass'],
    ];
    foreach ($steps as $step) {
        $extra[] = [typed_value($step), outcome(static function () use ($step) {
            $conn = sqlite();

            return match ($step[0]) {
                'twice' => (static function () use ($conn, $step) {
                    $conn->executeStatement($step[1]);
                    $rows = $conn->executeQuery($step[2])->fetchAllNumeric();

                    return [$rows, $conn->fetchOne($step[3])];
                })(),
                'queryRows' => $conn->executeQuery($step[1])->fetchAllNumeric(),
                'prepareRows' => $conn->prepare($step[1])->executeQuery()->fetchAllNumeric(),
                'statement' => [$conn->executeStatement($step[1]), $conn->fetchAllNumeric('SELECT * FROM y')],
                'columnCount' => $conn->executeQuery($step[1])->columnCount(),
                'freeThenFetch' => (static function () use ($conn, $step) {
                    $result = $conn->executeQuery($step[1]);
                    $result->free();

                    return [$result->fetchNumeric(), $result->columnCount()];
                })(),
                'fetchAfterEnd' => (static function () use ($conn, $step) {
                    $result = $conn->executeQuery($step[1]);

                    return [$result->fetchNumeric(), $result->fetchNumeric(), $result->fetchNumeric()];
                })(),
                'transaction' => (static function () use ($conn, $step) {
                    $conn->executeStatement('CREATE TABLE z (id INTEGER)');
                    $conn->beginTransaction();
                    $conn->executeStatement('INSERT INTO z VALUES (1)');
                    $step[1] === 'commit' ? $conn->commit() : $conn->rollBack();

                    return $conn->fetchAllNumeric('SELECT * FROM z');
                })(),
                'nested' => (static function () use ($conn) {
                    $native = $conn->getNativeConnection();
                    $native->exec('BEGIN');

                    return $native->exec('BEGIN');
                })(),
                'commitWithout' => (new Doctrine\DBAL\Driver\SQLite3\Driver())->connect(['memory' => true])->commit(),
                'driverLastInsertId' => (static function () {
                    $driver = (new Doctrine\DBAL\Driver\SQLite3\Driver())->connect(['memory' => true]);
                    $driver->exec('CREATE TABLE w (id INTEGER PRIMARY KEY)');
                    $driver->exec('INSERT INTO w VALUES (42)');

                    return $driver->lastInsertId();
                })(),
                'driverParams' => (new Doctrine\DBAL\Driver\SQLite3\Driver())->connect($step[1]),
                'lastInsertIdType' => (static function () use ($conn) {
                    $conn->executeStatement('CREATE TABLE w (id INTEGER PRIMARY KEY)');
                    $conn->executeStatement('INSERT INTO w VALUES (42)');

                    return $conn->lastInsertId();
                })(),
                'serverVersion' => preg_match('/^\d+\.\d+\.\d+$/', $conn->getServerVersion()),
                'nativeClass' => $conn->getNativeConnection()::class,
            };
        })];
    }

    echo json_encode([
        'bind' => $bind,
        'errors' => $errors,
        'fetched' => $fetched,
        'sequence' => $sequence,
        'connect' => $connect,
        'extra' => $extra,
    ], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR), "\n";
}
