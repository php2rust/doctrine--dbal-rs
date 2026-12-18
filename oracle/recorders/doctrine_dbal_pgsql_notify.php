<?php
// pgsql notify vectors (scripts/record.sh dbal-pgsql-notify), as typed JSON
// (lib/typed.php): what the pgsql extension (libpq) gives on a live
// PostgreSQL 17 server for LISTEN/NOTIFY and an asynchronous query, on the
// native connection of the pgsql driver (PgSql\Connection), written to
// tests/data/pgsql_notify.json.
//
//   cases  name => the outcome of each step, in order. A step's outcome is
//          the typed value it returns or ["throws", class, message].
//
// A process ID is written as "<own pid>" (pg_get_pid() of the connection
// that waits), "<sender pid>" (of the other connection) or "<pid>" (any
// other positive int); a PgSql\Result as "<result>".
//
// The server is DBAL_TEST_PGSQL_URL (postgres://user:password@host:port/db).

require __DIR__ . '/lib/typed.php';

$url = getenv('DBAL_TEST_PGSQL_URL');
if ($url === false || $url === '') {
    fwrite(STDERR, "DBAL_TEST_PGSQL_URL is not set\n");
    exit(1);
}
$parts = parse_url($url);
$connectionString = sprintf(
    "host=%s port=%d dbname=%s user=%s password=%s",
    $parts['host'],
    $parts['port'] ?? 5432,
    ltrim($parts['path'] ?? '/postgres', '/') ?: 'postgres',
    urldecode($parts['user'] ?? ''),
    urldecode($parts['pass'] ?? ''),
);

function connect(): PgSql\Connection
{
    global $connectionString;

    return pg_connect($connectionString, PGSQL_CONNECT_FORCE_NEW);
}

/// The outcomes of the steps, each a callable on (own, sender), with the
/// process IDs and results masked.
function steps(array $steps, bool $sender = true): array
{
    $own = connect();
    $other = $sender ? connect() : null;
    $pids = [pg_get_pid($own), $other !== null ? pg_get_pid($other) : null];
    $out = [];
    foreach ($steps as $step) {
        $out[] = typed_call(static function () use ($step, $own, $other, $pids) {
            $value = $step($own, $other);
            if ($value instanceof PgSql\Result) {
                return '<result>';
            }
            if (is_array($value)) {
                return array_map(static fn ($v) => is_int($v) && $v > 1 ? match ($v) {
                    $pids[0] => '<own pid>',
                    $pids[1] => '<sender pid>',
                    default => '<pid>',
                } : $v, $value);
            }

            return $value;
        });
    }

    return $out;
}

$listen = static fn ($c) => pg_query($c, 'LISTEN "queue_table"') !== false;

$cases = [
    // Nothing to take.
    'idle' => steps([
        static fn ($c) => pg_get_notify($c),
        static fn ($c) => pg_get_notify($c, PGSQL_ASSOC),
        static fn ($c) => pg_get_notify($c, 0),
        static fn ($c) => pg_connection_status($c) === PGSQL_CONNECTION_OK,
        static fn ($c) => pg_consume_input($c),
        static fn ($c) => is_int(pg_get_pid($c)) && pg_get_pid($c) > 0,
    ], false),
    // A notification of the other connection, with and without a payload.
    'from_sender' => steps([
        $listen,
        static fn ($c, $s) => pg_query($s, "SELECT pg_notify('queue_table', 'default')") !== false,
        static fn ($c, $s) => pg_query($s, 'NOTIFY "queue_table"') !== false,
        static function ($c) {
            usleep(200000);

            return pg_get_notify($c, PGSQL_ASSOC);
        },
        static fn ($c) => pg_get_notify($c, PGSQL_ASSOC),
        static fn ($c) => pg_get_notify($c, PGSQL_ASSOC),
    ]),
    // The fetch modes.
    'modes' => steps([
        $listen,
        static fn ($c, $s) => pg_query($s, "SELECT pg_notify('queue_table', 'a')") !== false,
        static fn ($c, $s) => pg_query($s, "SELECT pg_notify('queue_table', 'b')") !== false,
        static fn ($c, $s) => pg_query($s, "SELECT pg_notify('queue_table', 'c')") !== false,
        static function ($c) {
            usleep(200000);

            return pg_get_notify($c);
        },
        static fn ($c) => pg_get_notify($c, PGSQL_NUM),
        static fn ($c) => pg_get_notify($c, PGSQL_BOTH),
    ]),
    // A notification that arrives while the connection runs a query: the
    // query's result is not disturbed, the notification is kept.
    'during_query' => steps([
        $listen,
        static fn ($c) => pg_fetch_row(pg_query($c, "SELECT '1'::text FROM (SELECT pg_notify('queue_table', 'own')) AS n")),
        static fn ($c, $s) => pg_query($s, "SELECT pg_notify('queue_table', 'sender')") !== false,
        static function ($c) {
            usleep(200000);

            return pg_fetch_row(pg_query($c, "SELECT '2'::text"));
        },
        static fn ($c) => pg_get_notify($c, PGSQL_ASSOC),
        static fn ($c) => pg_get_notify($c, PGSQL_ASSOC),
        static fn ($c) => pg_get_notify($c, PGSQL_ASSOC),
    ]),
    // Waiting on the socket.
    'wait' => steps([
        $listen,
        static function ($c) {
            $read = [pg_socket($c)];
            $write = $except = null;

            return stream_select($read, $write, $except, 0, 100000);
        },
        static function ($c, $s) {
            pg_send_query($s, "SELECT pg_sleep(0.3); SELECT pg_notify('queue_table', 'default')");
            $read = [pg_socket($c)];
            $write = $except = null;
            $started = hrtime(true);
            $ready = stream_select($read, $write, $except, 10, 0);
            $elapsed = (hrtime(true) - $started) / 1e9;

            return [$ready, $elapsed >= 0.25, $elapsed < 5];
        },
        static fn ($c) => pg_get_notify($c, PGSQL_ASSOC),
        static fn ($c, $s) => pg_get_result($s),
        static fn ($c, $s) => pg_get_result($s),
        static fn ($c, $s) => pg_get_result($s),
    ]),
    // An asynchronous query: the send returns before the query ends; its
    // results are taken one at a time; a second send while they are not
    // all taken.
    'send_query' => steps([
        static function ($c) {
            $started = hrtime(true);
            $sent = pg_send_query($c, "SELECT pg_sleep(0.3); SELECT '1'::text; SELECT * FROM no_table; SELECT 2");

            return [$sent, (hrtime(true) - $started) / 1e9 < 0.25];
        },
        static fn ($c) => @pg_send_query($c, 'SELECT 3'),
        static fn ($c) => pg_fetch_row(pg_get_result($c)),
        static fn ($c) => pg_fetch_row(pg_get_result($c)),
        static fn ($c) => pg_get_result($c),
        static fn ($c) => pg_get_result($c),
        static fn ($c) => pg_fetch_row(pg_query($c, "SELECT '4'::text")),
    ], false),
    // The server ends the connection while it waits.
    'terminated' => steps([
        $listen,
        static fn ($c, $s) => pg_query($s, sprintf('SELECT pg_terminate_backend(%d, 5000)', pg_get_pid($c))) !== false,
        static function ($c) {
            usleep(100000);

            return pg_consume_input($c);
        },
        static fn ($c) => pg_connection_status($c),
        static fn ($c) => pg_get_notify($c, PGSQL_ASSOC),
        static fn ($c) => pg_connection_status($c),
        static fn ($c) => pg_consume_input($c),
    ]),
    // A closed connection.
    'closed' => steps([
        static fn ($c) => pg_close($c),
        static fn ($c) => pg_close($c),
        static fn ($c) => pg_get_notify($c, PGSQL_ASSOC),
        static fn ($c) => pg_connection_status($c),
        static fn ($c) => pg_consume_input($c),
        static fn ($c) => pg_get_pid($c),
        static function ($c) {
            $read = [pg_socket($c)];
            $write = $except = null;

            return stream_select($read, $write, $except, 0, 0);
        },
        static fn ($c) => pg_send_query($c, 'SELECT 1'),
        static fn ($c) => pg_get_result($c),
        static fn ($c) => pg_query($c, 'SELECT 1'),
    ], false),
];

echo json_encode(['cases' => $cases], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES), "\n";
