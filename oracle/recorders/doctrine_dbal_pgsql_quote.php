<?php
// Vectors of quote() on PostgreSQL (scripts/record.sh dbal-pgsql-quote):
// PDO::quote() and pg_escape_literal() in each encoding of the client,
// written to tests/data/pgsql_quote.json.
//
//   valid   for each encoding, one digit for each text: 1 when both
//           functions quote it, 0 when both refuse it. The texts are, in
//           this order, "a" and then: each LEAD byte alone; with each
//           TRAIL byte; with each TRAIL byte and each of THIRD; and with
//           TRAIL, THIRD and THIRD.
//   hashes  for each encoding, the SHA-256 of what PDO::quote() and
//           pg_escape_literal() give for all these texts, joined.
//   quoted  the outcome of some texts in UTF-8, with DBAL's exception.
//
// The server is DBAL_TEST_PGSQL_URL (postgres://user:password@host:port/db).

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

const LEAD = [0x80, 0x81, 0x84, 0x8e, 0x8f, 0x90, 0xa0, 0xa1, 0xa2, 0xc2, 0xc3, 0xc9, 0xdf, 0xe0, 0xe2, 0xed, 0xf0, 0xf4, 0xf8, 0xfc, 0xfd, 0xfe, 0xff];
const TRAIL = [0x20, 0x27, 0x30, 0x39, 0x3a, 0x40, 0x5c, 0x7e, 0x7f, 0x80, 0x81, 0x8e, 0x90, 0xa0, 0xa1, 0xa3, 0xbf, 0xc3, 0xdf, 0xfc, 0xfd, 0xfe, 0xff];
const THIRD = [0x27, 0x30, 0x40, 0x81, 0xa1, 0xfe, 0xff];
const ENCODINGS = ['UTF8', 'SQL_ASCII', 'LATIN1', 'WIN1252', 'KOI8R', 'ISO_8859_5', 'EUC_JP', 'EUC_JIS_2004', 'EUC_CN', 'EUC_KR', 'EUC_TW', 'SJIS', 'SHIFT_JIS_2004', 'BIG5', 'GBK', 'UHC', 'JOHAB', 'GB18030'];

function texts(): Generator
{
    foreach (LEAD as $a) {
        yield 'a' . chr($a);
        foreach (TRAIL as $b) {
            yield 'a' . chr($a) . chr($b);
            foreach (THIRD as $c) {
                yield 'a' . chr($a) . chr($b) . chr($c);
                foreach (THIRD as $d) {
                    yield 'a' . chr($a) . chr($b) . chr($c) . chr($d);
                }
            }
        }
    }
}

$url = parse_url(getenv('DBAL_TEST_PGSQL_URL'));
$params = ['host' => $url['host'], 'port' => $url['port'], 'user' => $url['user'], 'password' => $url['pass'], 'dbname' => ltrim($url['path'], '/')];
$drivers = [
    'pdo_pgsql' => (new Doctrine\DBAL\Driver\PDO\PgSQL\Driver())->connect($params),
    'pgsql' => (new Doctrine\DBAL\Driver\PgSQL\Driver())->connect($params),
];
$pdo = $drivers['pdo_pgsql']->getNativeConnection();
$pgsql = $drivers['pgsql']->getNativeConnection();

$valid = [];
$hashes = [];
foreach (ENCODINGS as $encoding) {
    // Not every one has a conversion for the encoding of the database.
    if (@pg_set_client_encoding($pgsql, $encoding) !== 0) {
        fwrite(STDERR, "$encoding is not available\n");
        continue;
    }
    $pdo->exec("SET client_encoding = '$encoding'");
    $digits = '';
    $all = ['', ''];
    foreach (texts() as $text) {
        $first = $pdo->quote($text);
        $second = @pg_escape_literal($pgsql, $text);
        if (($first === false) !== ($second === false)) {
            throw new Exception("$encoding " . bin2hex($text));
        }
        $all[0] .= $first;
        $all[1] .= $second;
        $digits .= $first === false ? '0' : '1';
    }
    $valid[$encoding] = $digits;
    $hashes[$encoding] = array_map(static fn ($text) => hash('sha256', $text), $all);
}
pg_set_client_encoding($pgsql, 'UTF8');
$pdo->exec("SET client_encoding = 'UTF8'");

$quoted = [];
foreach (["it's", "a\\b", "\u{e9}'", "a\0\xc3", "a\xc3", "a\xc3'", "\xff", ''] as $text) {
    foreach ($drivers as $name => $connection) {
        try {
            $outcome = ['ok', bin2hex(@$connection->quote($text))];
        } catch (Throwable $e) {
            $outcome = ['throws', $e::class, $e->getMessage()];
        }
        $quoted[] = [$name, bin2hex($text), $outcome];
    }
}

echo json_encode(['valid' => $valid, 'hashes' => $hashes, 'quoted' => $quoted], JSON_PRETTY_PRINT | JSON_THROW_ON_ERROR), "\n";
