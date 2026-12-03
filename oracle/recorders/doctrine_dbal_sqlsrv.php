<?php
// sqlsrv and pdo_sqlsrv vectors (scripts/record.sh dbal-sqlsrv), as typed
// JSON (lib/typed.php): what the sqlsrv and pdo_sqlsrv extensions
// (Microsoft's ODBC Driver 18) give through DBAL on a live SQL Server 2022,
// written to crates/php2rust-doctrine-dbal/tests/data/sqlsrv.json, keyed by
// the driver.
//
//   bind     each ParameterType with each value, bound to
//            SELECT CAST(? AS NVARCHAR(MAX)), CASE WHEN ? IS NULL ...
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
// The server is DBAL_TEST_SQLSRV_URL (sqlsrv://user:password@host:port/db).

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

    $url = getenv('DBAL_TEST_SQLSRV_URL');
    if ($url === false || $url === '') {
        fwrite(STDERR, "DBAL_TEST_SQLSRV_URL is not set\n");
        exit(1);
    }
    $driverName = getenv('DBAL_RECORD_SQLSRV_DRIVER') ?: 'sqlsrv';
    $params = (new DsnParser(['sqlsrv' => 'sqlsrv', 'pdo-sqlsrv' => 'pdo_sqlsrv']))->parse($url);
    $params['driver'] = $driverName;
    $params['driverOptions'] = ['TrustServerCertificate' => 1];

    // The database, as TestUtil creates it.
    $master = DriverManager::getConnection(array_merge($params, ['dbname' => null]));
    $master->executeStatement("IF DB_ID('" . $params['dbname'] . "') IS NULL CREATE DATABASE " . $params['dbname']);
    $master->close();

    function ms(array $override = []): Connection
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

    // ---- bind ---------------------------------------------------------------
    $values = [null, true, false, 0, 1, -5, PHP_INT_MAX, 1.5, 0.3, 1.0, 1e100, -0.0, 'abc', '12', '', "a\0b", 'Я'];
    $bind = [];
    $conn = ms();
    foreach (ParameterType::cases() as $type) {
        foreach ($values as $value) {
            $bind[] = [typed_value($type), typed_value($value), outcome(static function () use ($conn, $value, $type) {
                $stmt = $conn->prepare('SELECT CAST(? AS NVARCHAR(MAX)), CASE WHEN ? IS NULL THEN 1 ELSE 0 END, SQL_VARIANT_PROPERTY(?, \'BaseType\')');
                @$stmt->bindValue(1, $value, $type);
                @$stmt->bindValue(2, $value, $type);
                @$stmt->bindValue(3, $value, $type);

                return $stmt->executeQuery()->fetchNumeric();
            })];
        }
    }

    // ---- fetched ------------------------------------------------------------
    $cases = [
        [[], "SELECT 1, -1, 9223372036854775807, 1.5, CAST(0.1 AS FLOAT), CAST(1e100 AS FLOAT), 'a', N'Я', CAST('a' AS VARBINARY(10)), 0x00FF, NULL, CAST(1 AS BIT), CAST(0 AS BIT)"],
        [[], 'SELECT 1 AS [1], 2 AS a, 3 AS a, 4 AS [0x1], 5 AS [-1], 6 AS [01], 7'],
        [[], "SELECT CAST(1 AS TINYINT), CAST(2 AS SMALLINT), CAST(3 AS INT), CAST(4 AS BIGINT), CAST(1.5 AS REAL), CAST(1.1 AS REAL), CAST(0.1 AS FLOAT), CAST(1.50 AS NUMERIC(5,2)), CAST(-0.5 AS DECIMAL(10,3)), CAST(12.5 AS MONEY), CAST(1.25 AS SMALLMONEY), CAST('x' AS CHAR(3)), CAST('x' AS NCHAR(3)), CAST('x' AS VARCHAR(5)), CAST('x' AS NVARCHAR(MAX)), CAST('x' COLLATE SQL_Latin1_General_CP1_CI_AS AS TEXT), CAST(N'x' COLLATE SQL_Latin1_General_CP1_CI_AS AS NTEXT), CAST('ab' AS BINARY(4)), CAST('ab' AS IMAGE)"],
        [[], "SELECT CAST('2020-01-02' AS DATE), CAST('2020-01-02 03:04:05.123' AS DATETIME), CAST('2020-01-02 03:04:05.1234567' AS DATETIME2), CAST('2020-01-02 03:04:05.12' AS DATETIME2(2)), CAST('2020-01-02 03:04:00' AS SMALLDATETIME), CAST('2020-01-02 03:04:05.1234567 +02:00' AS DATETIMEOFFSET), CAST('2020-01-02 03:04:05 -05:30' AS DATETIMEOFFSET(0)), CAST('01:02:03.1234567' AS TIME), CAST('01:02:03' AS TIME(0)), CAST('01:02:03.5' AS TIME(3))"],
        [[], "SELECT CAST('A0EEBC99-9C0B-4EF8-BB6D-6BB9BD380A11' AS UNIQUEIDENTIFIER), CAST('<a>1</a>' AS XML), CAST(5 AS SQL_VARIANT), CAST(0.000001 AS FLOAT), CAST(123456789.125 AS FLOAT), CAST(1e-300 AS FLOAT), CAST(3.4e38 AS REAL), CAST(99999999999999999999999999999999999999 AS DECIMAL(38,0)), CAST(0.00001 AS DECIMAL(10,5)), CAST(-922337203685477.5808 AS MONEY), CAST('0001-01-01' AS DATE), CAST('9999-12-31 23:59:59.997' AS DATETIME)"],
        [[
            'CREATE TABLE #v (a SMALLINT, b INT, c BIGINT, d REAL, e FLOAT, f NUMERIC(10,3), g BIT, h VARBINARY(MAX), i NVARCHAR(MAX), j VARCHAR(MAX), k DATETIME2(6))',
            "INSERT INTO #v VALUES (-32768, -2147483648, -9223372036854775808, -3.4e38, 1e-300, -2.3, 1, 0x0001FF, N'Я', 'x', '2020-01-02 03:04:05.123456')",
            'INSERT INTO #v VALUES (NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL)',
        ], 'SELECT * FROM #v'],
        [[
            'CREATE TABLE #v (id INT)',
        ], 'SELECT * FROM #v'],
    ];
    $fetched = [];
    foreach ($cases as [$setup, $select]) {
        $fetched[] = [array_map('base64_encode', $setup), base64_encode($select),
            outcome(static function () use ($setup, $select) {
                $conn = ms();
                foreach ($setup as $statement) {
                    $conn->executeStatement($statement);
                }

                return $conn->executeQuery($select)->fetchAllNumeric();
            }),
            outcome(static function () use ($setup, $select) {
                $conn = ms();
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
        [['CREATE TABLE #t (id INT PRIMARY KEY)', 'INSERT INTO #t VALUES (1)'], 'INSERT INTO #t VALUES (1)'],
        [['CREATE TABLE #t (id INT NOT NULL)'], 'INSERT INTO #t VALUES (NULL)'],
        [['CREATE TABLE #t (v VARCHAR(2))'], "INSERT INTO #t VALUES ('abc')"],
        [['CREATE TABLE #t (v SMALLINT)'], 'INSERT INTO #t VALUES (100000)'],
        [['CREATE TABLE #t (id INT)', 'CREATE UNIQUE INDEX u ON #t (id)', 'INSERT INTO #t VALUES (1)'], 'INSERT INTO #t VALUES (1)'],
        [['CREATE TABLE #t (id INT)', 'CREATE TABLE #u (id INT)'], 'SELECT id FROM #t, #u'],
        [['CREATE TABLE #t (id INT)'], 'CREATE TABLE #t (id INT)'],
        [[], 'DROP TABLE no_table'],
        [[], 'DROP SEQUENCE no_sequence'],
        [[], 'SELECT 1/0'],
        [[], 'SELECT 1; SELECT * FROM no_table'],
        [[], 'SELECT * FROM no_table; SELECT 1'],
        [[], 'SELECT 1; SELECT 2'],
        [[], "RAISERROR('custom', 16, 1)"],
        [[], ''],
        [[], ' '],
    ];
    $errors = [];
    foreach ($errorCases as [$setup, $statement]) {
        $run = static function (callable $f) use ($setup) {
            return outcome(static function () use ($setup, $f) {
                $conn = ms();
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
    $conn = ms();
    $steps = [
        ['statement', "IF OBJECT_ID('rec_t') IS NOT NULL DROP TABLE rec_t"],
        ['lastInsertId'],
        ['statement', 'CREATE TABLE rec_t (id INT IDENTITY PRIMARY KEY, v VARCHAR(10))'],
        ['lastInsertId'],
        ['statement', "INSERT INTO rec_t (v) VALUES ('a'), ('b'), ('c')"],
        ['lastInsertId'],
        ['rowCount', 'SELECT * FROM rec_t WHERE 1 = 0'],
        ['rowCount', 'SELECT * FROM rec_t'],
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
        ['statement', "INSERT INTO rec_t (v) VALUES ('d'); INSERT INTO rec_t (v) VALUES ('e'), ('f')"],
        ['statement', 'SELECT 1'],
        ['statement', 'SET NOCOUNT ON'],
        ['statement', 'SET NOCOUNT OFF'],
        ['lastInsertId'],
        ['statementParams', 'INSERT INTO rec_t (v) VALUES (?)', ['g']],
        ['lastInsertId'],
        ['statementParams', 'UPDATE rec_t SET v = ? WHERE id < ?', ['y', 3]],
        ['statementParams', 'SELECT * FROM rec_t WHERE id = ?', [1]],
        ['queryParams', 'SELECT v FROM rec_t WHERE id = ?', [1]],
        ['queryParams', 'insert into rec_t (v) VALUES (?)', ['h']],
        ['statement', 'DELETE FROM rec_t'],
        ['lastInsertId'],
        ['quote', "a'b"],
        ['quote', "a\\b"],
        ['quote', "a\0b'"],
        ['quote', ''],
        ['quote', 'Я'],
        ['columnName', 'SELECT 1 AS a, 2 AS [b c]', 1],
        ['columnName', 'SELECT 1 AS a', 5],
        ['columnName', 'SELECT 1 AS a', -1],
        ['columnName', 'SELECT 1', 0],
        ['columnName', 'UPDATE rec_t SET v = v', 0],
        ['statement', 'DROP TABLE nope'],
        ['bindNamed', 'SELECT CAST(:foo AS NVARCHAR(10))', 'foo', 'baz'],
        ['bindIndex', 'SELECT CAST(? AS NVARCHAR(10))', 2, 'baz'],
        ['bindIndex', 'SELECT 1', 1, null],
        ['bindIndex', 'SELECT CAST(? AS NVARCHAR(10)), CAST(? AS NVARCHAR(10))', 2, 'baz'],
        ['bindNone', 'SELECT CAST(? AS NVARCHAR(10))'],
        ['bindBinary', 'SELECT CAST(? AS VARBINARY(10))', "a\0b\xff"],
        ['bindBinary', 'SELECT CAST(? AS NVARCHAR(10))', 'ab'],
        ['bindAscii', 'SELECT CAST(? AS VARCHAR(10)), SQL_VARIANT_PROPERTY(?, \'BaseType\')', 'ab'],
        ['bindLob', 'SELECT CAST(? AS VARBINARY(MAX))', 'lob'],
        ['bindLob', 'SELECT CAST(? AS VARBINARY(MAX))', 'string'],
        ['nativeConnection'],
        ['serverVersion'],
        ['begin'],
        ['statement', "INSERT INTO rec_t (v) VALUES ('t')"],
        ['rollBack'],
        ['rowCount', 'SELECT * FROM rec_t'],
        ['fetchAll', 'SELECT COUNT(*) FROM rec_t'],
        ['begin'],
        ['statement', "INSERT INTO rec_t (v) VALUES ('t')"],
        ['commit'],
        ['fetchAll', 'SELECT COUNT(*) FROM rec_t'],
        ['commit'],
        ['rollBack'],
        ['statement', 'BEGIN TRANSACTION'],
        ['statement', 'SELECT * FROM no_table'],
        ['statement', 'SELECT 1'],
        ['statement', 'ROLLBACK'],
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

                    return [$result->rowCount(), $result->columnCount(), $result->fetchAllNumeric()];
                })(),
                'rowCount' => $conn->executeQuery($step[1])->rowCount(),
                'fetchAll' => $conn->executeQuery($step[1])->fetchAllNumeric(),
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
                'nativeConnection' => get_debug_type($conn->getNativeConnection()),
                'serverVersion' => [$conn->getServerVersion(), $conn->fetchOne("SELECT CAST(SERVERPROPERTY('ProductVersion') AS NVARCHAR(128))")],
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

                    return array_map(static fn ($row) => [strlen($row[0]), substr($row[0], 0, 4)], $stmt->executeQuery()->fetchAllNumeric());
                })(),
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
        outcome(static fn () => ms(['dbname' => 'no_such_database'])->executeQuery('SELECT 1')->fetchOne()),
        outcome(static fn () => ms(['password' => 'wrong'])->executeQuery('SELECT 1')->fetchOne()),
        outcome(static fn () => ms(['user' => 'no_such_user'])->executeQuery('SELECT 1')->fetchOne()),
        outcome(static fn () => ms(['dbname' => null])->executeQuery('SELECT DB_NAME()')->fetchOne()),
        outcome(static fn () => ms(['driverOptions' => ['TrustServerCertificate' => 0]])->executeQuery('SELECT 1')->fetchOne()),
        outcome(static fn () => ms(['driverOptions' => ['TrustServerCertificate' => 1, 'APP' => 'dbal app']])->executeQuery('SELECT APP_NAME()')->fetchOne()),
        outcome(static fn () => ms()->executeQuery("SELECT @@TEXTSIZE, @@OPTIONS, SESSIONPROPERTY('ANSI_NULLS'), SESSIONPROPERTY('QUOTED_IDENTIFIER'), @@LANGUAGE, @@DATEFIRST")->fetchNumeric()),
        outcome(static fn () => ms(['port' => 1])->executeQuery('SELECT 1')->fetchOne()),
        outcome(static fn () => ms(['host' => null])->executeQuery('SELECT 1')->fetchOne()),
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
