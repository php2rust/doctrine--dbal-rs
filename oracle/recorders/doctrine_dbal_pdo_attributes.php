<?php
// The driverOptions of the PDO drivers, and what one prepare() can hold
// (scripts/record.sh dbal-pdo-attributes): tests/data/pdo_attributes.json,
// keyed by server ("sqlite", "pgsql", "mysql", "mariadb").
//
// Each case is [driver options as a list of [attribute, value], steps,
// outcomes]. A step is [method, SQL or text, values], run on the driver's
// connection. "in" is PDO::inTransaction(). An outcome is a value, or
// {"throws": [class, message, code]}. A case ends with a connection that
// fails; its error is the only outcome.
//
// The server is the first argument, its URL the variable DBAL_TEST_URL.

ini_set('display_errors', 'stderr');
error_reporting(E_ALL & ~E_WARNING & ~E_DEPRECATED);
if (is_file('/demo/vendor/autoload.php')) {
    require '/demo/vendor/autoload.php';
}
spl_autoload_register(static function (string $name): void {
    $prefix = 'Doctrine\\DBAL\\';
    $file = '/work/upstream/doctrine/dbal/src/' . strtr(substr($name, strlen($prefix)), '\\', '/') . '.php';
    if (str_starts_with($name, $prefix) && is_file($file)) {
        require_once $file;
    }
});
// The files of LOAD DATA LOCAL INFILE have relative names.
chdir('/work');

$server = $argv[1];
$is_mysql = $server === 'mysql' || $server === 'mariadb';
$driver = match ($server) {
    'sqlite' => new Doctrine\DBAL\Driver\PDO\SQLite\Driver(),
    'pgsql' => new Doctrine\DBAL\Driver\PDO\PgSQL\Driver(),
    default => new Doctrine\DBAL\Driver\PDO\MySQL\Driver(),
};
if ($server === 'sqlite') {
    $params = ['memory' => true];
} else {
    $url = parse_url(getenv('DBAL_TEST_URL'));
    $params = ['host' => $url['host'], 'port' => $url['port'], 'user' => $url['user'], 'password' => $url['pass'], 'dbname' => ltrim($url['path'], '/')];
}

$fetch = "SELECT 1 AS \"Aa\", 1.5 AS \"bB\", '' AS cc, NULL AS \"DD\", 'x' AS \"Ünï\", 1 = 0 AS f, 1 = 1 AS t";
if ($is_mysql) {
    $fetch = strtr($fetch, '"', '`') . ', 0.5e0 AS d';
}
$read = [['query', $fetch], ['execute', $fetch, []], ['names', $fetch], ['numeric', $fetch], ['one', "SELECT ''"], ['column', 'SELECT 7']];

$cases = [[[], $read]];
// The attributes that change what a fetch gives.
foreach ([0, 1, 2, 3, '1', 'x', true, 1.5, null, [1]] as $value) {
    foreach ([8, 11] as $attribute) {
        $cases[] = [[[$attribute, $value]], [['query', $fetch]]];
    }
}
foreach ([0, 1, 2, '0', '1', 'x', true, false, 1.5, null, [1]] as $value) {
    $cases[] = [[[17, $value]], [['query', $fetch]]];
}
$cases[] = [[[8, 2], [11, 2], [17, true]], $read];
$cases[] = [[[8, 1], [11, 1], [17, true]], $read];
$cases[] = [[[8, 2]], [['query', 'SELECT 1 AS ' . ($is_mysql ? '`A`' : '"A"') . ', 2 AS b, 3 AS a']]];
// The other attributes of every PDO connection.
foreach ([1, 4, 5, 6, 7, 9, 10, 15, 16, 18, 19, 22, 999] as $attribute) {
    foreach ([1, 3, 'x'] as $value) {
        $cases[] = [[[$attribute, $value]], [['query', 'SELECT 1']]];
    }
}
foreach ([0, 1, 2, 'x'] as $value) {
    $cases[] = [[[3, $value]], [['query', 'SELEC']]];
}
$cases[] = [[[13, 1]], []];
$cases[] = [[[13, ['none']]], []];
$cases[] = [[[13, ['PDOStatement']]], [['query', 'SELECT 1']]];
$cases[] = [[[21, 0x20000000]], [['quote', "it's"]]];

if ($server === 'sqlite') {
    $values = [['exec', 'CREATE TABLE a (id INTEGER PRIMARY KEY)'], ['exec', 'INSERT INTO a VALUES (1)'], ['exec', 'INSERT INTO a VALUES (1)'], ['execute', 'INSERT INTO a VALUES (?)', [1]], ['query', 'SELECT id FROM a']];
    foreach ([[], [[2, 0]], [[2, 5]], [[2, -1]], [[2, 'x']], [[1000, 1]], [[1000, 2]], [[1000, 6]], [[1000, 0]], [[1000, 'x']], [[1001, 1]], [[1002, 1]], [[1002, 0]], [[1002, true]], [[1002, 'x']]] as $options) {
        $cases[] = [$options, [['query', 'PRAGMA busy_timeout'], ...$values]];
    }
} elseif ($server === 'pgsql') {
    foreach ([2, 20, 1000] as $attribute) {
        foreach ([0, 1, true, false, 'x', [1]] as $value) {
            $cases[] = [[[$attribute, $value]], [['query', 'SELECT 1'], ['execute', 'SELECT CAST(? AS int) + 1 AS a', [1]]]];
        }
    }
} else {
    $table = [['exec', 'DROP TABLE IF EXISTS pdo_a'], ['exec', 'CREATE TABLE pdo_a (id INT PRIMARY KEY, a VARCHAR(9), f FLOAT, g FLOAT(7,2))']];
    // Several statements in one prepare(), and where the errors are thrown.
    $statements = [
        ...$table,
        ['execute', "INSERT INTO pdo_a VALUES (1, 'a', 3.14159274, 12345.67), (2, 'b;?', 1234567.8, 0.5), (3, NULL, 0.3333333333, 1)", []],
        ['execute', 'SELECT id, f, g FROM pdo_a', []],
        ['execute', 'SELECT id, f, g FROM pdo_a WHERE id > ?', [0]],
        ['execute', 'UPDATE pdo_a SET a = ? WHERE id = ?; UPDATE pdo_a SET a = ? WHERE id > ?', ['x', 1, 'y', 1]],
        ['query', 'SELECT id, a FROM pdo_a'],
        ['execute', "SELECT ? AS a, ';?' AS b; -- ?;\n SELECT ? /* ; ? */; # ;", ['1', '2']],
        ['execute', 'SELECT 5; SELECT 6', []],
        ['execute', 'DELETE FROM pdo_a WHERE id = ?;', [3]],
        ['execute', 'DELETE FROM pdo_a WHERE id = ?; DELETE FROM none WHERE id = ?; DELETE FROM pdo_a', [2, 1]],
        ['query', 'SELECT id, a FROM pdo_a'],
        ['execute', 'SELECT id FROM none; SELECT ?', [1]],
        ['execute', 'SELEC', []],
        ['prepare', 'SELEC ?'],
        ['prepare', 'SELECT * FROM none'],
        ['prepare', 'SELECT 1; SELECT 2'],
        ['prepare', 'SELECT ?; SELECT ?'],
        ['execute', 'SELECT id FROM none WHERE id = ?', [1]],
        ['execute', 'CREATE TEMPORARY TABLE pdo_t (id INT); INSERT INTO pdo_t VALUES (?), (?)', [4, 5]],
        ['query', 'SELECT id FROM pdo_t'],
        ['execute', 'LOCK TABLES pdo_a READ', []],
        ['execute', 'UNLOCK TABLES', []],
    ];
    foreach ([[], [[20, true]], [[20, false]], [[1004, 0]], [[1004, 1]], [[1013, false]], [[1013, true]], [[1000, false]]] as $options) {
        $cases[] = [$options, $statements];
    }
    foreach ([0, 14, 1000, 1013] as $attribute) {
        foreach ([0, 1, '0', '1', 'x', 1.5, null, [1]] as $value) {
            $cases[] = [[[$attribute, $value]], [['query', 'SELECT @@autocommit AS a'], ['query', 'SELECT id FROM pdo_a ORDER BY id']]];
        }
    }
    // The state of the transaction.
    $flow = static fn (string ...$steps): array => array_map(static fn (string $step): array => in_array($step, ['begin', 'commit', 'rollBack', 'in'], true) ? [$step] : ['query', $step], $steps);
    $create = 'CREATE TABLE pdo_b (id INT)';
    foreach ([
        ['begin', 'in', $create, 'in', 'commit', 'in', 'begin', 'DROP TABLE pdo_b', 'in', 'rollBack', 'begin', 'rollBack'],
        ['begin', 'CREATE TABLE pdo_a (id INT)', 'in', 'commit', 'in'],
        ['begin', 'SELEC', 'in', 'commit', 'in'],
        ['START TRANSACTION', 'in', 'begin', 'SELECT 1', 'in', 'commit', 'commit', 'in'],
        ['begin', 'COMMIT', 'in', 'SELECT 1', 'commit', 'rollBack'],
        ['begin', 'SELECT id FROM pdo_a', 'in', 'ROLLBACK', 'in', 'rollBack'],
        ['begin', "INSERT INTO pdo_a (id) VALUES (1)", 'in', 'commit', 'in'],
        ['begin', "INSERT INTO pdo_a (id) VALUES (9)", 'in', 'rollBack', 'in', 'SELECT id FROM pdo_a'],
        ['begin', 'LOCK TABLES pdo_a READ', 'in', 'commit', 'UNLOCK TABLES'],
        ['begin', 'SAVEPOINT a', 'ROLLBACK TO SAVEPOINT a', 'in', 'commit'],
        ['begin', 'COMMIT; SELECT 1', 'in', 'START TRANSACTION; SELECT 1', 'in', 'commit'],
        ['SET autocommit = 0', 'in', 'SELECT 1', 'in', 'begin', 'in', 'begin', 'commit', 'in', 'INSERT INTO pdo_a (id) VALUES (8)', 'in', 'begin', 'rollBack', 'in', 'SET autocommit = 1', 'in'],
    ] as $steps) {
        $cases[] = [[], $flow(...$steps)];
    }
    $cases[] = [[[0, false]], $flow('in', 'INSERT INTO pdo_a (id) VALUES (8)', 'in', 'rollBack', 'in', 'SELECT 1')];
    $cases[] = [[], [['begin'], ['execute', 'CREATE TEMPORARY TABLE pdo_t (id INT)', []], ['in'], ['execute', $create, []], ['in'], ['commit'], ['begin'], ['exec', 'DROP TABLE pdo_b'], ['in'], ['begin'], ['execute', 'SELECT ?', [1]], ['in'], ['execute', 'COMMIT', []], ['in'], ['commit']]];
    // What the connection is made with.
    $cases[] = [[[1002, 'SET @a = 5']], [['query', 'SELECT @a AS a']]];
    $cases[] = [[[1002, 'SELEC']], []];
    $cases[] = [[[1002, 'SET NAMES latin1']], [['query', 'SELECT @@character_set_client AS a']]];
    foreach ([[1003, 1], [1003, 0], [1005, 1], [1005, 0], [1006, 1], [1006, 0], [2, 5], [2, 0]] as $option) {
        $cases[] = [[$option], [...$table, ['query', "SHOW STATUS LIKE 'Compression'"], ['exec', "INSERT INTO pdo_a (id, a) VALUES (1, 'a')"], ['exec', "UPDATE pdo_a SET a = 'a' WHERE id = 1"], ['execute', 'UPDATE pdo_a SET a = ? WHERE id = 1', ['a']], ['query', 'SELECT COUNT (*) AS a FROM pdo_a'], ['query', 'SELECT @@sql_mode LIKE \'%IGNORE_SPACE%\' AS a']]];
    }
    $load = static fn (string $file): array => ['exec', "LOAD DATA LOCAL INFILE '$file' INTO TABLE pdo_a (id, a)"];
    $files = [...$table, $load('tests/fixtures/pdo_attributes/rows.txt'), $load('tests/fixtures/pdo_attributes/inner/rows.txt'), $load('tests/fixtures/pdo_attributes/none.txt'), $load('tests/fixtures/pdo_attributes/inner/../rows.txt'), ['query', 'SELECT id, a FROM pdo_a']];
    foreach ([[], [[1001, true]], [[1001, false]], [[1015, 'tests/fixtures/pdo_attributes/inner']], [[1015, 'tests/fixtures/none']], [[1001, true], [1015, 'tests/fixtures/pdo_attributes/inner']], [[1015, 'tests/fixtures/pdo_attributes']]] as $options) {
        $cases[] = [$options, $files];
    }
}

$fails = static fn (Throwable $e): array => ['throws' => [$e::class, $e->getMessage(), $e->getCode()]];
$out = [];
foreach ($cases as [$options, $steps]) {
    $outcomes = [];
    try {
        $all = [];
        foreach ($options as [$attribute, $value]) {
            $all[$attribute] = $value;
        }
        $connection = $driver->connect($params + ['driverOptions' => $all]);
    } catch (Throwable $e) {
        $out[] = [$options, [], [$fails($e)]];
        continue;
    }
    foreach ($steps as $step) {
        $sql = $step[1] ?? '';
        try {
            $outcomes[] = match ($step[0]) {
                'query' => $connection->query($sql)->fetchAllAssociative(),
                'numeric' => $connection->query($sql)->fetchAllNumeric(),
                'one' => $connection->query($sql)->fetchOne(),
                'column' => $connection->query($sql)->fetchFirstColumn(),
                'names' => (static function () use ($connection, $sql) {
                    $result = $connection->query($sql);

                    return array_map($result->getColumnName(...), range(0, $result->columnCount() - 1));
                })(),
                'exec' => $connection->exec($sql),
                'prepare' => $connection->prepare($sql) !== null,
                'execute' => (static function () use ($connection, $sql, $step) {
                    $statement = $connection->prepare($sql);
                    foreach ($step[2] as $i => $value) {
                        $statement->bindValue($i + 1, $value, is_int($value) ? Doctrine\DBAL\ParameterType::INTEGER : Doctrine\DBAL\ParameterType::STRING);
                    }
                    $result = $statement->execute();

                    return $result->columnCount() > 0 ? $result->fetchAllAssociative() : $result->rowCount();
                })(),
                'quote' => $connection->quote($sql),
                'begin' => $connection->beginTransaction() ?? true,
                'commit' => $connection->commit() ?? true,
                'rollBack' => $connection->rollBack() ?? true,
                'in' => $connection->getNativeConnection()->inTransaction(),
            };
        } catch (Throwable $e) {
            $outcomes[] = $fails($e);
        }
    }
    unset($connection);
    $out[] = [$options, $steps, $outcomes];
}
echo json_encode($out, JSON_THROW_ON_ERROR | JSON_PRESERVE_ZERO_FRACTION | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES), "\n";
