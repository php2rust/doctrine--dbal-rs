<?php
// Vectors of what libpq adds to the connection parameters
// (scripts/record.sh dbal-pgsql-environment): the PG* variables, the
// service files and the password file. Written to
// tests/data/pgsql_environment.json.
//
// Each case connects through DBAL's pdo_pgsql or pgsql driver, in a
// process of its own with the variables and the files of the case, to a
// mock server. The server refuses TLS, asks for the password in clear and
// then refuses the user. Recorded are the parameters of the startup
// message, the password, and the message of the exception. In a case
// %PORT% is the port of the server and %HOME% the home directory.
//
// No PostgreSQL server is needed.

ini_set('display_errors', 'stderr');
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

if (($argv[1] ?? '') === 'child') {
    [$driver, $params, $variables] = json_decode($argv[2], true);
    // proc_open() leaves out an empty variable; putenv() does not.
    foreach ($variables as $name => $value) {
        putenv("$name=$value");
    }
    $driver = $driver === 'pdo_pgsql'
        ? new Doctrine\DBAL\Driver\PDO\PgSQL\Driver()
        : new Doctrine\DBAL\Driver\PgSQL\Driver();
    try {
        $driver->connect($params);
        echo 'connected';
    } catch (Throwable $e) {
        echo $e->getMessage();
    }
    exit;
}

const HOME = '/tmp/pgsql-environment';

function message(string $tag, string $body): string
{
    return $tag . pack('N', strlen($body) + 4) . $body;
}

function read($connection, int $length): ?string
{
    $bytes = '';
    while (strlen($bytes) < $length) {
        $part = fread($connection, $length - strlen($bytes));
        if ($part === '' || $part === false) {
            return null;
        }
        $bytes .= $part;
    }

    return $bytes;
}

/** One connection of the client; its startup parameters and its password. */
function serve($connection): array
{
    $seen = ['startup' => null, 'password' => null];
    while (($length = read($connection, 4)) !== null) {
        $body = read($connection, unpack('N', $length)[1] - 4);
        if (in_array(unpack('N', $body)[1], [80877103, 80877104], true)) {
            fwrite($connection, 'N');
            continue;
        }
        $words = explode("\0", substr($body, 4, -2));
        foreach (array_chunk($words, 2) as [$name, $value]) {
            $seen['startup'][] = [$name, $value];
        }
        fwrite($connection, message('R', pack('N', 3)));
        if (read($connection, 1) !== null) {
            $seen['password'] = substr(read($connection, unpack('N', read($connection, 4))[1] - 4), 0, -1);
            fwrite($connection, message('E', "SFATAL\0VFATAL\0C28P01\0Mno\0\0"));
        }
        break;
    }

    return $seen;
}

function run(array $case): array
{
    $server = stream_socket_server('tcp://127.0.0.1:0');
    $port = explode(':', stream_socket_get_name($server, false))[1];
    $fill = fn ($text) => is_string($text) ? strtr($text, ['%PORT%' => $port, '%HOME%' => HOME]) : $text;
    is_dir(HOME) || mkdir(HOME);
    foreach (glob(HOME . '/{,.}*', GLOB_BRACE) as $file) {
        is_file($file) && unlink($file);
    }
    foreach ($case['files'] ?? [] as $name => $file) {
        file_put_contents(HOME . "/$name", $fill($file['text']));
        chmod(HOME . "/$name", octdec($file['mode']));
    }
    $child = [$case['driver'], array_map($fill, $case['params']), array_map($fill, $case['variables']) + ['HOME' => HOME]];
    $process = proc_open(
        [PHP_BINARY, '-d', 'display_errors=stderr', __FILE__, 'child', json_encode($child, JSON_PRESERVE_ZERO_FRACTION)],
        [1 => ['pipe', 'w'], 2 => ['pipe', 'w']],
        $pipes,
        '/tmp',
        ['PATH' => getenv('PATH')],
    );
    $seen = [];
    while (true) {
        $ready = [$server];
        $none = null;
        if (stream_select($ready, $none, $none, 0, 50_000)) {
            $connection = stream_socket_accept($server);
            $seen[] = serve($connection);
            fclose($connection);
        } elseif (!proc_get_status($process)['running']) {
            break;
        }
    }
    $text = fn ($pipe) => strtr(stream_get_contents($pipe), [$port => '%PORT%', HOME => '%HOME%']);

    return ['connections' => $seen, 'message' => $text($pipes[1]), 'stderr' => $text($pipes[2])];
}

$server = ['PGHOST' => '127.0.0.1', 'PGPORT' => '%PORT%'];
$user = ['user' => 'u', 'dbname' => 'd'];
$file = fn (string $text, string $mode = '0600') => ['text' => $text, 'mode' => $mode];
$service = fn (string $text) => ['.pg_service.conf' => ['text' => $text, 'mode' => '0644']];
$all = ['PGUSER' => 'eu', 'PGPASSWORD' => 'ep', 'PGDATABASE' => 'ed'];
$in = "[my]\nhost=127.0.0.1\nport=%PORT%\n";

$cases = [
    'variables' => [[], $server + $all],
    'variables and a user' => [['user' => 'u', 'password' => 'p'], $server + $all],
    'variables and a database' => [['user' => 'u', 'password' => 'p', 'dbname' => 'd'], $server + $all],
    'empty variables' => [[], ['PGPORT' => '%PORT%', 'PGHOST' => '127.0.0.1', 'PGUSER' => '', 'PGPASSWORD' => '', 'PGDATABASE' => '', 'PGOPTIONS' => '', 'PGAPPNAME' => '', 'PGTZ' => '', 'PGGEQO' => '', 'PGCONNECT_TIMEOUT' => '', 'PGHOSTADDR' => '']],
    'session variables' => [$user + ['password' => 'p'], $server + ['PGOPTIONS' => '-c geqo=off', 'PGAPPNAME' => 'app', 'PGCLIENTENCODING' => 'LATIN1', 'PGTZ' => 'UTC', 'PGDATESTYLE' => 'ISO', 'PGGEQO' => 'on']],
    'default session variables' => [$user + ['password' => 'p'], $server + ['PGTZ' => 'Default', 'PGDATESTYLE' => 'default', 'PGGEQO' => 'DEFAULT']],
    'application name' => [$user + ['password' => 'p', 'application_name' => 'mine'], $server + ['PGAPPNAME' => 'app']],
    'host address' => [$user + ['password' => 'p', 'host' => 'nohost.invalid'], ['PGHOSTADDR' => '127.0.0.1', 'PGPORT' => '%PORT%']],
    'port is a text' => [$user, ['PGHOST' => '127.0.0.1', 'PGPORT' => 'abc']],
    'port is too large' => [$user, ['PGHOST' => '127.0.0.1', 'PGPORT' => '70000']],
    'port is 0' => [$user, ['PGHOST' => '127.0.0.1', 'PGPORT' => '0']],
    'port with spaces' => [$user + ['password' => 'p'], ['PGHOST' => '127.0.0.1', 'PGPORT' => ' %PORT% ']],
    'timeout is a text' => [$user, $server + ['PGCONNECT_TIMEOUT' => '1x']],
    'timeout' => [$user + ['password' => 'p'], $server + ['PGCONNECT_TIMEOUT' => ' 10 ']],
    'channel binding required' => [$user + ['password' => 'p'], $server + ['PGCHANNELBINDING' => 'require']],
    'channel binding unknown' => [$user + ['password' => 'p'], $server + ['PGCHANNELBINDING' => 'other']],
    'channel binding disabled' => [$user + ['password' => 'p'], $server + ['PGCHANNELBINDING' => 'disable']],
    'two hosts' => [$user + ['password' => 'p'], ['PGHOST' => '127.0.0.1,127.0.0.1', 'PGPORT' => '1,%PORT%']],
    'two hosts, one port' => [$user + ['password' => 'p', 'host' => 'nohost.invalid,127.0.0.1'], ['PGPORT' => '%PORT%']],
    'two hosts, two addresses' => [$user + ['password' => 'p', 'host' => 'a.invalid,b.invalid'], ['PGHOSTADDR' => ',127.0.0.1', 'PGPORT' => '%PORT%']],
    'one host, two addresses' => [$user + ['host' => 'a.invalid'], ['PGHOSTADDR' => '127.0.0.1,127.0.0.1', 'PGPORT' => '%PORT%']],
    'encoding of the system' => [$user + ['password' => 'p'], $server + ['PGCLIENTENCODING' => 'auto']],
    'two hosts, three ports' => [$user, ['PGHOST' => '127.0.0.1,127.0.0.1', 'PGPORT' => '1,2,3']],

    'password file' => [$user, $server, ['.pgpass' => $file("# text\nlocalhost:*:*:u:no\n127.0.0.1:%PORT%:d:u:a\\:b\\\\c\n*:*:*:*:last\n")]],
    'password file, wildcards' => [$user, $server, ['.pgpass' => $file("*:*:*:*:any:rest\n")]],
    'password file, no line' => [$user, $server, ['.pgpass' => $file("*:*:other:u:no\n*:*:*:v:no\nshort\n")]],
    'password file, escapes in a name' => [['user' => 'a:b\\c', 'dbname' => 'd'], $server, ['.pgpass' => $file("*:*:*:a\\:b\\\\c:yes\n")]],
    'password file, line ends' => [$user, $server, ['.pgpass' => $file("*:*:*:x:no\r\n*:*:*:u:yes\r\n")]],
    'password file, empty password' => [$user, $server, ['.pgpass' => $file("*:*:*:u:\n*:*:*:u:later\n")]],
    'password file and PGPASSWORD' => [$user, $server + ['PGPASSWORD' => 'ep'], ['.pgpass' => $file("*:*:*:u:file\n")]],
    'password file and a password' => [$user + ['password' => 'p'], $server, ['.pgpass' => $file("*:*:*:u:file\n")]],
    'password file that others can read' => [$user, $server, ['.pgpass' => $file("*:*:*:u:file\n", '0644')]],
    'PGPASSFILE' => [$user, $server + ['PGPASSFILE' => '%HOME%/pass'], ['pass' => $file('*:*:*:u:file'), '.pgpass' => $file("*:*:*:u:no\n")]],
    'PGPASSFILE is missing' => [$user, $server + ['PGPASSFILE' => '%HOME%/pass'], ['.pgpass' => $file("*:*:*:u:no\n")]],
    'password file, host name before address' => [$user + ['host' => 'nohost.invalid'], ['PGHOSTADDR' => '127.0.0.1', 'PGPORT' => '%PORT%'], ['.pgpass' => $file("127.0.0.1:*:*:u:address\nnohost.invalid:*:*:u:name\n")]],
    'password file, address' => [$user, ['PGHOSTADDR' => '127.0.0.1', 'PGPORT' => '%PORT%'], ['.pgpass' => $file("localhost:*:*:u:local\n127.0.0.1:*:*:u:address\n")]],

    'service' => [[], ['PGSERVICE' => 'my', 'PGUSER' => 'eu', 'PGPASSWORD' => 'ep'], $service("# text\n\n[other]\nhost=x\n[my]\nhost=127.0.0.1\nport=%PORT%\nuser=su\npassword=sp\ndbname=sd\napplication_name=sa\noptions=-c a=b\nuser=second\n\n[z]\nuser=zz\n")],
    'service and parameters' => [$user + ['password' => 'p'], ['PGSERVICE' => 'my'], $service("{$in}user=su\npassword=sp\ndbname=sd\n")],
    'service, spaces' => [$user + ['password' => 'p'], ['PGSERVICE' => 'my'], $service("  [my]  \n  host=127.0.0.1  \n\tport=%PORT%\t\napplication_name= a b \n")],
    'service, space before the sign' => [$user, $server + ['PGSERVICE' => 'my'], $service("[my]\nhost = x\n")],
    'service, all options' => [$user + ['password' => 'p'], ['PGSERVICE' => 'my'], $service("{$in}keepalives=1\nsslsni=0\ntarget_session_attrs=any\ngssencmode=prefer\nkrbsrvname=x\nsslmode=disable\n")],
    'service, empty value' => [$user + ['password' => 'p'], $server + ['PGSERVICE' => 'my', 'PGAPPNAME' => 'app'], $service("[my]\napplication_name=\n")],
    'service is missing' => [$user, $server + ['PGSERVICE' => 'no'], $service("[my]\nhost=x\n")],
    'service name is empty' => [$user + ['password' => 'p'], $server + ['PGSERVICE' => ''], $service("[my]\nhost=x\n")],
    'service without a file' => [$user, $server + ['PGSERVICE' => 'no']],
    'PGSERVICEFILE' => [$user + ['password' => 'p'], ['PGSERVICE' => 'my', 'PGSERVICEFILE' => '%HOME%/services'], ['services' => $file($in)]],
    'PGSERVICEFILE is missing' => [$user, $server + ['PGSERVICE' => 'my', 'PGSERVICEFILE' => '%HOME%/services']],
    'PGSYSCONFDIR' => [$user + ['password' => 'p'], ['PGSERVICE' => 'my', 'PGSYSCONFDIR' => '%HOME%'], ['pg_service.conf' => $file($in)] + $service("[other]\nhost=x\n")],
    'service, no sign' => [$user, $server + ['PGSERVICE' => 'my'], $service("[other]\nhost\n[my]\nhost\n")],
    'service, unknown option' => [$user, $server + ['PGSERVICE' => 'my'], $service("[my]\nother=1\n")],
    'service in a service' => [$user, $server + ['PGSERVICE' => 'my'], $service("[my]\nservice=x\n")],
];

$output = [];
foreach ($cases as $name => $parts) {
    foreach (['pdo_pgsql', 'pgsql'] as $driver) {
        $case = ['name' => $name, 'driver' => $driver, 'params' => $parts[0], 'variables' => $parts[1], 'files' => $parts[2] ?? []];
        $output[] = $case + ['result' => run($case)];
    }
}
echo json_encode(['cases' => $output], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR), "\n";
