<?php
// TLS vectors (scripts/record.sh dbal-tls): what connections through
// pdo_pgsql, pgsql, pdo_mysql and mysqli give on the servers of
// scripts/servers/tls/compose.yaml.
//
// Each case is {"driver", "params", "env", "result"}: the parameters on
// top of the driver's defaults, the environment variables, and
// ["ok", encrypted, user] or ["throws", class, message, code, sqlstate].
// {certs} stands for the directory of the certificates.

namespace {
    error_reporting(E_ALL & ~E_DEPRECATED);
    ini_set('display_errors', 'stderr');
    require __DIR__ . '/lib/typed.php';
    if (!class_exists(Doctrine\Deprecations\Deprecation::class)) {
        eval('namespace Doctrine\Deprecations; final class Deprecation {
            public static function trigger(...$a): void {}
            public static function triggerIfCalledFromOutside(...$a): void {}
        }');
    }
    spl_autoload_register(static function (string $name): void {
        if (str_starts_with($name, 'Doctrine\\DBAL\\')) {
            $file = '/work/upstream/doctrine/dbal/src/' . str_replace('\\', '/', substr($name, 14)) . '.php';
            if (is_file($file)) {
                require_once $file;
            }
        }
    });

    use Doctrine\DBAL\DriverManager;
    use Doctrine\DBAL\Exception\DriverException;

    const DEFAULTS = [
        'pdo_pgsql' => ['host' => 'localhost', 'port' => 5441, 'user' => 'postgres', 'password' => 'postgres', 'dbname' => 'doctrine_tests'],
        'pgsql' => ['host' => 'localhost', 'port' => 5441, 'user' => 'postgres', 'password' => 'postgres', 'dbname' => 'doctrine_tests'],
        'pdo_mysql' => ['host' => '127.0.0.1', 'port' => 3341, 'user' => 'root', 'password' => 'root', 'dbname' => 'doctrine_tests'],
        'mysqli' => ['host' => '127.0.0.1', 'port' => 3341, 'user' => 'root', 'password' => 'root', 'dbname' => 'doctrine_tests'],
    ];

    $cases = [];
    function record(string $driver, array $params, array $env = []): void
    {
        global $cases;
        $real = static function (array $values): array {
            array_walk_recursive($values, static function (&$value): void {
                if (is_string($value)) {
                    $value = str_replace('{certs}', '/certs', $value);
                }
            });
            return $values;
        };
        foreach ($real($env) as $name => $value) {
            putenv("$name=$value");
        }
        // An error that an earlier case left in OpenSSL's queue.
        while (openssl_error_string() !== false) {
        }
        try {
            $connection = DriverManager::getConnection(['driver' => $driver] + $real($params) + DEFAULTS[$driver]);
            if (str_contains($driver, 'pgsql')) {
                [$encrypted, $user] = $connection->fetchNumeric('SELECT ssl, current_user FROM pg_stat_ssl WHERE pid = pg_backend_pid()');
            } else {
                $encrypted = $connection->fetchNumeric("SHOW SESSION STATUS LIKE 'Ssl_cipher'")[1] !== '';
                $user = strstr($connection->fetchOne('SELECT CURRENT_USER()'), '@', true);
            }
            $result = ['ok', $encrypted, $user];
        } catch (Throwable $e) {
            $result = [
                'throws',
                $e::class,
                str_replace('/certs', '{certs}', $e->getMessage()),
                $e->getCode(),
                $e instanceof DriverException ? $e->getSQLState() : null,
            ];
        }
        foreach ($env as $name => $_) {
            putenv($name);
        }
        $cases[] = ['driver' => $driver, 'params' => (object) $params, 'env' => (object) $env, 'result' => $result];
        fprintf(STDERR, "%s %s %s\n    %s\n", $driver, json_encode($params, JSON_UNESCAPED_SLASHES), json_encode($env, JSON_UNESCAPED_SLASHES), json_encode($result, JSON_UNESCAPED_SLASHES));
    }

    // ---- PostgreSQL ---------------------------------------------------------
    $modes = ['disable', 'allow', 'prefer', 'require', 'verify-ca', 'verify-full'];
    $roots = ['ca' => '{certs}/ca.crt', 'other' => '{certs}/other-ca.crt', 'missing' => '{certs}/missing.crt', 'garbage' => '{certs}/garbage.pem'];
    record('pdo_pgsql', []);
    foreach ([5441, 5442, 5443, 5444] as $port) {
        foreach ($modes as $mode) {
            record('pdo_pgsql', ['port' => $port, 'sslmode' => $mode]);
            record('pdo_pgsql', ['port' => $port, 'sslmode' => $mode, 'sslrootcert' => $roots['ca']]);
        }
    }
    foreach ($modes as $mode) {
        foreach (['other', 'missing', 'garbage'] as $root) {
            record('pdo_pgsql', ['sslmode' => $mode, 'sslrootcert' => $roots[$root]]);
        }
        foreach (['plain_user', 'tls_user'] as $user) {
            record('pdo_pgsql', ['sslmode' => $mode, 'user' => $user, 'password' => 'secret']);
            record('pdo_pgsql', ['sslmode' => $mode, 'user' => $user, 'password' => 'wrong']);
        }
    }
    record('pdo_pgsql', ['sslmode' => 'verify-full', 'sslrootcert' => $roots['ca'], 'host' => '127.0.0.1']);
    record('pdo_pgsql', ['sslmode' => 'verify-full', 'sslrootcert' => $roots['ca'], 'host' => '127.0.0.1', 'port' => 5442]);
    $client = ['sslmode' => 'require', 'user' => 'cert_user', 'password' => ''];
    $certificate = ['sslcert' => '{certs}/client.crt', 'sslkey' => '{certs}/client.key'];
    foreach (
        [
            [],
            $certificate,
            ['sslkey' => '{certs}/client-pkcs1.key'] + $certificate,
            ['sslkey' => '{certs}/client-encrypted.key'] + $certificate,
            ['sslkey' => '{certs}/server.key'] + $certificate,
            ['sslkey' => '{certs}/missing.key'] + $certificate,
            ['sslkey' => '{certs}/garbage.pem'] + $certificate,
            ['sslkey' => '{certs}/public.key'] + $certificate,
            ['sslcert' => '{certs}/client.crt'],
            ['sslkey' => '{certs}/client.key'],
            ['sslcert' => '{certs}/missing.crt'] + $certificate,
            ['sslcert' => '{certs}/garbage.pem'] + $certificate,
            ['sslcert' => '{certs}/stranger.crt', 'sslkey' => '{certs}/stranger.key'],
            ['user' => 'tls_user', 'password' => 'secret'] + $certificate,
            ['sslmode' => 'prefer', 'sslkey' => '{certs}/server.key'] + $certificate,
        ] as $params
    ) {
        record('pdo_pgsql', $params + $client);
    }
    foreach (['empty.crl', 'server.crl', 'missing.crl', 'garbage.pem'] as $list) {
        record('pdo_pgsql', ['sslmode' => 'verify-ca', 'sslrootcert' => $roots['ca'], 'sslcrl' => "{certs}/$list"]);
    }
    record('pdo_pgsql', ['sslmode' => 'require', 'sslcrl' => '{certs}/server.crl']);
    foreach ($modes as $mode) {
        foreach ([[], ['sslrootcert' => '{certs}/self-signed.crt'], ['sslrootcert' => $roots['ca']]] as $root) {
            record('pdo_pgsql', ['host' => 'db.test', 'port' => 5445, 'sslmode' => $mode] + $root);
            record('pdo_pgsql', ['host' => 'db.test', 'port' => 5446, 'sslmode' => $mode] + $root);
        }
        record('pdo_pgsql', ['sslmode' => $mode, 'password' => 'wrong']);
        record('pdo_pgsql', ['port' => 5444, 'sslmode' => $mode, 'password' => 'wrong']);
        record('pdo_pgsql', ['sslmode' => $mode, 'dbname' => 'missing']);
        record('pgsql', ['sslmode' => $mode, 'host' => '[::1]']);
        record('pgsql', ['sslmode' => $mode, 'host' => '[::1]'], ['PGSSLROOTCERT' => '{certs}/ca.crt']);
    }
    record('pdo_pgsql', ['port' => 5445, 'host' => '127.0.0.1', 'sslmode' => 'verify-full', 'sslrootcert' => '{certs}/self-signed.crt']);
    record('pdo_pgsql', ['sslmode' => 'nonsense']);
    record('pdo_pgsql', ['sslmode' => '']);
    record('pdo_pgsql', ['sslmode' => 'require', 'password' => 'wrong']);
    record('pdo_pgsql', ['sslmode' => 'require', 'port' => 5449]);
    foreach (
        [
            ['PGSSLMODE' => 'disable'],
            ['PGSSLMODE' => 'nonsense'],
            ['PGSSLMODE' => 'verify-full', 'PGSSLROOTCERT' => '{certs}/ca.crt'],
            ['PGSSLMODE' => 'require', 'PGSSLROOTCERT' => '{certs}/other-ca.crt'],
            ['PGSSLMODE' => 'verify-ca', 'PGSSLROOTCERT' => '{certs}/ca.crt', 'PGSSLCRL' => '{certs}/server.crl'],
            ['HOME' => '{certs}/home'],
            ['HOME' => '{certs}/home', 'PGSSLMODE' => 'verify-full'],
            ['HOME' => '{certs}/other-home', 'PGSSLMODE' => 'require'],
            ['HOME' => '{certs}/other-home', 'PGSSLMODE' => 'prefer'],
        ] as $env
    ) {
        record('pgsql', [], $env);
        record('pdo_pgsql', [], $env);
    }
    record('pgsql', ['user' => 'cert_user', 'password' => ''], ['PGSSLCERT' => '{certs}/client.crt', 'PGSSLKEY' => '{certs}/client.key']);
    record('pgsql', ['user' => 'cert_user', 'password' => ''], ['HOME' => '{certs}/home']);
    record('pgsql', ['sslmode' => 'disable'], ['PGSSLMODE' => 'require']);
    foreach ($modes as $mode) {
        record('pgsql', ['sslmode' => $mode]);
        record('pgsql', ['sslmode' => $mode, 'port' => 5444]);
        record('pgsql', ['sslmode' => $mode, 'user' => 'plain_user', 'password' => 'secret']);
    }

    // ---- MySQL --------------------------------------------------------------
    $key = PDO::MYSQL_ATTR_SSL_KEY;
    $cert = PDO::MYSQL_ATTR_SSL_CERT;
    $ca = PDO::MYSQL_ATTR_SSL_CA;
    $capath = PDO::MYSQL_ATTR_SSL_CAPATH;
    $cipher = PDO::MYSQL_ATTR_SSL_CIPHER;
    $verify = PDO::MYSQL_ATTR_SSL_VERIFY_SERVER_CERT;
    $mysqli = [$key => 'ssl_key', $cert => 'ssl_cert', $ca => 'ssl_ca', $capath => 'ssl_capath', $cipher => 'ssl_cipher'];
    $good = [$ca => '{certs}/ca.crt'];
    $identity = [$cert => '{certs}/client.crt', $key => '{certs}/client.key'];
    $x509 = ['user' => 'cert_user', 'password' => 'secret'];
    $lists = [];
    foreach ([3341, 3342, 3343, 3344] as $port) {
        foreach ([[], $good, [$verify => true], [$verify => false], $good + [$verify => true], $good + [$verify => false]] as $options) {
            $lists[] = [['port' => $port], $options];
        }
    }
    foreach (
        [
            [$ca => ''],
            [$ca => '{certs}/other-ca.crt'],
            [$ca => '{certs}/other-ca.crt', $verify => false],
            [$ca => '{certs}/missing.crt'],
            [$ca => '{certs}/missing.crt', $verify => false],
            [$ca => '{certs}/garbage.pem'],
            [$capath => '{certs}/capath'],
            [$capath => '{certs}/missing'],
            [$capath => '{certs}/capath', $ca => '{certs}/other-ca.crt'],
            [$cipher => 'ECDHE-RSA-AES256-GCM-SHA384'] + $good,
            [$cipher => 'AES128-SHA'] + $good,
            [$cipher => 'nonsense'] + $good,
            [$verify => 0],
            [$verify => 1],
            [$verify => null],
        ] as $options
    ) {
        $lists[] = [[], $options];
    }
    $lists[] = [['host' => 'localhost.localdomain'], $good];
    foreach ([3345 => '{certs}/self-signed.crt', 3346 => '{certs}/ca.crt'] as $port => $authority) {
        $lists[] = [['host' => 'db.test', 'port' => $port], [$ca => $authority]];
        $lists[] = [['port' => $port], [$ca => $authority]];
        $lists[] = [['port' => $port], [$ca => $authority, $verify => false]];
    }
    foreach ([null, 0, 1, '0', '1', ''] as $value) {
        $lists[] = [[], [$ca => '{certs}/other-ca.crt', $verify => $value]];
    }
    $lists[] = [[], [$cipher => 'HIGH']];
    $lists[] = [[], [$cipher => 'HIGH', $verify => false]];
    foreach (['HIGH', 'HIGH:!aNULL', 'nonsense:HIGH', 'ECDHE-RSA-AES128-GCM-SHA256,AES128-SHA', 'TLS_AES_128_GCM_SHA256', '!ALL'] as $ciphers) {
        $lists[] = [[], $good + [$cipher => $ciphers]];
    }
    $lists[] = [$x509, $good + [$cert => '{certs}/client-combined.pem']];
    foreach ([[], $good, $identity, $identity + $good, $identity + $good + [$verify => false],
        [$key => '{certs}/client-pkcs1.key'] + $identity + $good, [$key => '{certs}/client-encrypted.key'] + $identity + $good,
        [$key => '{certs}/server.key'] + $identity + $good, [$key => '{certs}/missing.key'] + $identity + $good,
        [$cert => '{certs}/client.crt'] + $good, [$key => '{certs}/client.key'] + $good,
        [$cert => '{certs}/missing.crt'] + $identity + $good,
        [$cert => '{certs}/stranger.crt', $key => '{certs}/stranger.key'] + $good] as $options) {
        $lists[] = [$x509, $options];
    }
    foreach (['tls_user', 'plain_user'] as $user) {
        foreach ([[], $good, [$verify => false]] as $options) {
            $lists[] = [['user' => $user, 'password' => 'secret'], $options];
            $lists[] = [['user' => $user, 'password' => 'wrong'], $options];
        }
    }
    foreach ($lists as [$params, $options]) {
        record('pdo_mysql', $params + ($options === [] ? [] : ['driverOptions' => $options]));
        if (!array_key_exists($verify, $options)) {
            $secure = [];
            foreach ($options as $attribute => $value) {
                $secure[$mysqli[$attribute]] = $value;
            }
            record('mysqli', $params + $secure);
        }
    }
    foreach ([MYSQLI_CLIENT_SSL, MYSQLI_CLIENT_SSL_DONT_VERIFY_SERVER_CERT, MYSQLI_CLIENT_SSL | MYSQLI_CLIENT_SSL_DONT_VERIFY_SERVER_CERT] as $flags) {
        foreach ([[], ['ssl_ca' => '{certs}/ca.crt'], ['ssl_ca' => '{certs}/other-ca.crt'], ['port' => 3342, 'ssl_ca' => '{certs}/ca.crt'], ['port' => 3344]] as $params) {
            record('mysqli', $params + ['driverOptions' => ['flags' => $flags]]);
        }
    }
    foreach ([true, false] as $value) {
        foreach ([[], ['ssl_ca' => '{certs}/ca.crt'], ['ssl_ca' => '{certs}/other-ca.crt'], ['port' => 3342, 'ssl_ca' => '{certs}/ca.crt']] as $params) {
            record('mysqli', $params + ['driverOptions' => [MYSQLI_OPT_SSL_VERIFY_SERVER_CERT => $value]]);
        }
    }

    foreach ([[], ['port' => 3342], ['port' => 3343], ['ssl_cert' => '{certs}/client.crt', 'ssl_key' => '{certs}/client.key'], ['ssl_capath' => '{certs}/capath']] as $params) {
        foreach ([[], [MYSQLI_OPT_SSL_VERIFY_SERVER_CERT => true], [MYSQLI_OPT_SSL_VERIFY_SERVER_CERT => false]] as $options) {
            record('mysqli', $params + ['driverOptions' => ['flags' => MYSQLI_CLIENT_SSL] + $options]);
        }
    }

    // One case to a line, so that a change shows in a diff.
    echo "[\n", implode(",\n", array_map(static fn (array $case): string => json_encode($case, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR), $cases)), "\n]\n";
}
