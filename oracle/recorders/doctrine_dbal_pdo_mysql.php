<?php
// pdo_mysql vectors (scripts/record.sh dbal-pdo-mysql), as typed JSON
// (lib/typed.php): what pdo_mysql (mysqlnd) gives through DBAL on a live
// server, for one server. scripts/record.sh runs it on MySQL 8.4 and on
// MariaDB 11.4 and writes both, by the "server" key, to
// tests/data/pdo_mysql.json.
//
//   bind     each ParameterType with each value, bound twice to
//            SELECT ?, ? IS NULL on a prepared statement.
//   fetched  value types: each case's setup statements, then its SELECT
//            through query() (text protocol) and prepare() (binary).
//   errors   failing statements through executeStatement(),
//            executeQuery() and prepare(), each on a fresh connection.
//   sequence one connection through rowCount(), executeStatement(),
//            lastInsertId(), quote(), column names, bound parameters and
//            transactions.
//   unbuffered  one connection with PDO::MYSQL_ATTR_USE_BUFFERED_QUERY
//            off: results that stay open while other statements run.
//   connect  connection errors.
//
// Each outcome is ["ok", typed] or ["throws", class, message, code,
// sqlstate, [previous classes, outermost first], query sql].
//
// The server is DBAL_TEST_MYSQL_URL (mysql://user:password@host:port/db).

//   php oracle/recorders/doctrine_dbal_connection.php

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
    use Doctrine\DBAL\Tools\DsnParser;

    $url = getenv('DBAL_TEST_MYSQL_URL');
    if ($url === false || $url === '') {
        fwrite(STDERR, "DBAL_TEST_MYSQL_URL is not set\n");
        exit(1);
    }
    $params = (new DsnParser(['mysql' => 'pdo_mysql']))->parse($url);

    function mysql(array $override = []): Connection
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

    $version = mysql()->getServerVersion();
    $server = stripos($version, 'mariadb') !== false ? 'mariadb' : 'mysql';

    // ---- bind ---------------------------------------------------------------
    $values = [null, true, false, 0, 1, -5, PHP_INT_MAX, 1.5, 0.3, 1.0, 1e100, -0.0, 'abc', '12', '', "a\0b", "\xff\xfe", [1, 2]];
    $bind = [];
    $conn = mysql();
    foreach (ParameterType::cases() as $type) {
        foreach ($values as $value) {
            $bind[] = [typed_value($type), typed_value($value), outcome(static function () use ($conn, $value, $type) {
                $stmt = $conn->prepare('SELECT ?, ? IS NULL');
                @$stmt->bindValue(1, $value, $type);
                @$stmt->bindValue(2, $value, $type);

                return $stmt->executeQuery()->fetchNumeric();
            })];
        }
    }

    // ---- fetched ------------------------------------------------------------
    $cases = [
        [[], "SELECT 1, -1, 9223372036854775807, 18446744073709551615, 1.5, 0.1, 1e100, 'a', X'00ff', NULL"],
        [[], 'SELECT 1 AS `1`, 2 AS a, 3 AS a, 4 AS `0x1`, 5 AS `-1`, 6 AS `01`'],
        [[], "SELECT CAST(1.5 AS DECIMAL(5,2)), CAST(1.1 AS FLOAT), CAST(0.1 AS DOUBLE), 1/3, CAST('7' AS SIGNED), CAST('7' AS UNSIGNED), b'101', TRUE"],
        [[], "SELECT DATE '2020-01-02', TIMESTAMP '2020-01-02 03:04:05', CAST('2020-01-02 03:04:05.123456' AS DATETIME(3)), CAST('2020-01-02 03:04:05' AS DATETIME(6)), CAST('-25:01:02.5' AS TIME(2)), CAST('01:02:03' AS TIME), CAST('0000-00-00' AS DATE)"],
        [[
            'CREATE TEMPORARY TABLE v (a TINYINT, b TINYINT UNSIGNED, c SMALLINT, d MEDIUMINT UNSIGNED, e INT, f INT UNSIGNED, g BIGINT, h BIGINT UNSIGNED, i BOOLEAN, j YEAR, k BIT(8), l BIT(64))',
            "INSERT INTO v VALUES (-128, 255, -32768, 16777215, -2147483648, 4294967295, -9223372036854775808, 18446744073709551615, TRUE, 2024, b'10000001', b'1111111111111111111111111111111111111111111111111111111111111111')",
            'INSERT INTO v VALUES (NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL)',
        ], 'SELECT * FROM v'],
        [[
            'CREATE TEMPORARY TABLE v (a FLOAT, b DOUBLE, c DECIMAL(10,3), d FLOAT(7,4), e DOUBLE UNSIGNED, f DECIMAL(65,30))',
            'INSERT INTO v VALUES (1.1, 0.1, -2.3, 3.14159, 1e300, 1.5)',
            'INSERT INTO v VALUES (-3.4e38, -1e-300, 0, 0, 0, -0.000000000000000000000000000001)',
        ], 'SELECT * FROM v'],
        [[
            'CREATE TEMPORARY TABLE v (a DATE, b DATETIME, c DATETIME(3), d TIMESTAMP(6) NULL, e TIME, f TIME(1), g DATETIME(6))',
            "INSERT INTO v VALUES ('2020-01-02', '2020-01-02 03:04:05', '2020-01-02 03:04:05.120', '2020-01-02 03:04:05.000001', '-838:59:59', '12:00:00.5', '2020-01-02 03:04:05')",
        ], 'SELECT * FROM v'],
        [[
            "CREATE TEMPORARY TABLE v (a CHAR(3), b VARCHAR(10), c BINARY(3), d VARBINARY(10), e BLOB, f TEXT, g ENUM('x','y'), h SET('p','q'), i JSON)",
            "INSERT INTO v VALUES ('a', 'Я', X'01', X'00ff', X'00', 'text', 'y', 'p,q', '{\"k\": [1, 2.5, null]}')",
        ], 'SELECT * FROM v'],
        [[
            'CREATE TEMPORARY TABLE v (id INT)',
        ], 'SELECT * FROM v'],
    ];
    $fetched = [];
    foreach ($cases as [$setup, $select]) {
        $fetched[] = [array_map('base64_encode', $setup), base64_encode($select),
            outcome(static function () use ($setup, $select) {
                $conn = mysql();
                foreach ($setup as $statement) {
                    $conn->executeStatement($statement);
                }

                return $conn->executeQuery($select)->fetchAllNumeric();
            }),
            outcome(static function () use ($setup, $select) {
                $conn = mysql();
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
        [['CREATE TEMPORARY TABLE t (v TINYINT)'], 'INSERT INTO t VALUES (1000)'],
        [['CREATE TEMPORARY TABLE t (id INT)'], 'INSERT INTO t (nope) VALUES (1)'],
        [['CREATE TEMPORARY TABLE t (id INT)', 'CREATE TEMPORARY TABLE u (id INT)'], 'SELECT id FROM t, u'],
        [[], 'SELECT 1; SELECT * FROM no_table'],
        [[], 'SELECT * FROM no_table; SELECT 1'],
        [[], ''],
    ];
    $errors = [];
    foreach ($errorCases as [$setup, $statement]) {
        $run = static function (callable $f) use ($setup) {
            return outcome(static function () use ($setup, $f) {
                $conn = mysql();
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
    $conn = mysql();
    $steps = [
        ['lastInsertId'],
        ['statement', 'CREATE TEMPORARY TABLE t (id INT AUTO_INCREMENT PRIMARY KEY, v VARCHAR(10))'],
        ['lastInsertId'],
        ['statement', "INSERT INTO t (v) VALUES ('a'), ('b'), ('c')"],
        ['lastInsertId'],
        ['rowCount', 'SELECT * FROM t WHERE 0'],
        ['rowCount', 'SELECT * FROM t'],
        ['statement', "UPDATE t SET v = 'x' WHERE id > 1"],
        ['statement', "UPDATE t SET v = 'x' WHERE id > 1"],
        ['statement', 'DELETE FROM t WHERE id = 99'],
        ['statement', 'SELECT * FROM t'],
        ['statement', "INSERT INTO t (v) VALUES ('d'); INSERT INTO t (v) VALUES ('e'), ('f')"],
        ['lastInsertId'],
        ['statementParams', 'INSERT INTO t (v) VALUES (?)', ['g']],
        ['lastInsertId'],
        ['statementParams', 'UPDATE t SET v = ? WHERE id < ?', ['y', 3]],
        ['statementParams', 'SELECT * FROM t WHERE id = ?', [1]],
        ['statement', 'INSERT INTO t (id, v) VALUES (100, \'h\')'],
        ['lastInsertId'],
        ['statement', 'SET @a = 1'],
        ['lastInsertId'],
        ['statement', 'DELETE FROM t'],
        ['lastInsertId'],
        ['quote', "a'b"],
        ['quote', "a\0b'\"\\\n\r\x1a"],
        ['quote', ''],
        ['columnName', 'SELECT 1 AS a, 2 AS `b c`', 1],
        ['columnName', 'SELECT 1 AS a', 5],
        ['columnName', 'SELECT 1 AS a', -1],
        ['columnName', 'SELECT * FROM t', 1],
        ['statement', 'DROP TABLE nope'],
        ['bindNamed', 'SELECT :foo', 'bar', 'baz'],
        ['bindNamed', 'SELECT :foo', 'foo', 'baz'],
        ['bindNamed', 'SELECT :foo', ':foo', 'baz'],
        ['bindNamed', 'SELECT :foo, :foo', 'foo', 'baz'],
        ['bindIndex', 'SELECT ?', 2, 'baz'],
        ['bindIndex', 'SELECT 1', 1, null],
        ['bindIndex', "SELECT ':foo', ?", 1, 'baz'],
        ['begin'],
        ['statement', "INSERT INTO t (v) VALUES ('t')"],
        ['rollBack'],
        ['rowCount', 'SELECT * FROM t'],
        ['begin'],
        ['statement', "INSERT INTO t (v) VALUES ('t')"],
        ['commit'],
        ['rowCount', 'SELECT * FROM t'],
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
                'begin' => $conn->beginTransaction(),
                'commit' => $conn->commit(),
                'rollBack' => $conn->rollBack(),
                'database' => $conn->getDatabase(),
            };
        })];
    }

    // ---- unbuffered ---------------------------------------------------------
    $unbuffered = [];
    $conn = mysql();
    $results = [];
    $statement = null;
    $rows = 'SELECT 1 AS a, \'x\' AS b UNION ALL SELECT 2, \'y\' UNION ALL SELECT 3, NULL';
    $steps = [
        ['get'],
        ['set', false],
        ['get'],
        ['open', 'r', $rows],
        ['rowCount', 'r'],
        ['columnCount', 'r'],
        ['columnName', 'r', 1],
        ['fetchAssociative', 'r'],
        ['quote', "a'b"],
        ['fetchOne', 'SELECT 1'],
        ['statement', 'SET @a = 1'],
        ['begin'],
        ['prepare', 'SELECT ?', 5],
        ['execute'],
        ['fetchNumeric', 'r'],
        ['fetchNumeric', 'r'],
        ['fetchNumeric', 'r'],
        ['fetchNumeric', 'r'],
        ['rowCount', 'r'],
        ['execute'],
        ['forget'],
        ['fetchOne', 'SELECT 2'],
        ['open', 'r', $rows],
        ['fetchNumeric', 'r'],
        ['free', 'r'],
        ['fetchNumeric', 'r'],
        ['fetchOne', 'SELECT 3'],
        ['open', 'r', $rows],
        ['fetchNumeric', 'r'],
        ['drop', 'r'],
        ['fetchOne', 'SELECT 4'],
        ['openParams', 'r', 'SELECT * FROM (' . $rows . ') t WHERE a > ? ORDER BY a', [1]],
        ['fetchNumeric', 'r'],
        ['fetchOne', 'SELECT 5'],
        ['fetchAll', 'r'],
        ['fetchOne', 'SELECT 5'],
        ['open', 'r', 'SELECT 1 FROM (SELECT 1) t WHERE 0'],
        ['fetchOne', 'SELECT 6'],
        ['fetchNumeric', 'r'],
        ['fetchOne', 'SELECT 6'],
        ['open', 'r', $rows],
        ['set', true],
        ['fetchOne', 'SELECT 7'],
        ['fetchAll', 'r'],
        ['open', 'r', $rows],
        ['fetchOne', 'SELECT 7'],
        ['rowCount', 'r'],
        ['set', false],
        ['begin'],
        ['open', 'r', $rows],
        ['drop', 'r'],
        ['commit'],
        ['statement', 'DROP TABLE nope'],
        ['fetchOne', 'SELECT nope'],
        ['fetchOne', 'SELECT 8'],
        ['set', 1],
        ['get'],
        ['set', '0'],
        ['set', null],
        ['set', 0],
        ['get'],
    ];
    $attribute = PDO::MYSQL_ATTR_USE_BUFFERED_QUERY;
    foreach ($steps as $step) {
        $unbuffered[] = [typed_value($step), outcome(static function () use ($conn, $step, $attribute, &$results, &$statement) {
            $pdo = $conn->getNativeConnection();
            switch ($step[0]) {
                case 'open':
                    $results[$step[1]] = $conn->executeQuery($step[2]);
                    return null;
                case 'openParams':
                    $results[$step[1]] = $conn->executeQuery($step[2], $step[3]);
                    return null;
                case 'drop':
                    unset($results[$step[1]]);
                    return null;
                case 'free':
                    $results[$step[1]]->free();
                    return null;
                case 'prepare':
                    $statement = $conn->prepare($step[1]);
                    $statement->bindValue(1, $step[2]);
                    return null;
                case 'forget':
                    $statement = null;
                    return null;
            }
            return match ($step[0]) {
                'get' => $pdo->getAttribute($attribute),
                'set' => $pdo->setAttribute($attribute, $step[1]),
                'rowCount' => $results[$step[1]]->rowCount(),
                'columnCount' => $results[$step[1]]->columnCount(),
                'columnName' => $results[$step[1]]->getColumnName($step[2]),
                'fetchAssociative' => $results[$step[1]]->fetchAssociative(),
                'fetchNumeric' => $results[$step[1]]->fetchNumeric(),
                'fetchAll' => $results[$step[1]]->fetchAllNumeric(),
                'fetchOne' => $conn->fetchOne($step[1]),
                'statement' => $conn->executeStatement($step[1]),
                'quote' => $conn->quote($step[1]),
                'execute' => $statement->executeQuery()->fetchOne(),
                'begin' => $conn->beginTransaction(),
                'commit' => $conn->commit(),
            };
        })];
    }
    $unbuffered[] = [typed_value(['driverOptions']), outcome(
        static fn () => mysql(['driverOptions' => [$attribute => false]])->getNativeConnection()->getAttribute($attribute),
    )];

    // ---- connect ------------------------------------------------------------
    $connect = [
        outcome(static fn () => mysql(['dbname' => 'no_such_database'])->executeQuery('SELECT 1')->fetchOne()),
        outcome(static fn () => mysql(['user' => 1])->executeQuery('SELECT 1')->fetchOne()),
        outcome(static fn () => mysql(['password' => 2])->executeQuery('SELECT 1')->fetchOne()),
        outcome(static fn () => mysql(['charset' => 'latin1'])->executeQuery("SELECT @@character_set_client, @@character_set_results, 'é'")->fetchNumeric()),
        outcome(static fn () => mysql()->executeQuery('SELECT @@character_set_client, @@collation_connection, @@sql_mode = @@GLOBAL.sql_mode, @@time_zone')->fetchNumeric()),
        outcome(static fn () => mysql(['charset' => 'no_such_charset'])->executeQuery('SELECT 1')->fetchOne()),
        // The DSN's value ends at the `;`: the rest is not SQL.
        outcome(static fn () => mysql(['charset' => 'utf8mb4; SET @x = 1'])->executeQuery('SELECT @@character_set_client, @x')->fetchNumeric()),
        // quote() for the character set of the connection: the server
        // reads the string back.
        outcome(static function () {
            $conn = mysql(['charset' => 'GBK']);

            return $conn->executeQuery('SELECT @@character_set_client, HEX(' . $conn->quote("\xbf' OR 1=1 -- ") . ')')->fetchNumeric();
        }),
    ];

    echo json_encode([
        'server' => $server,
        'bind' => $bind,
        'fetched' => $fetched,
        'errors' => $errors,
        'sequence' => $sequence,
        'unbuffered' => $unbuffered,
        'connect' => $connect,
    ], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR), "\n";
}
