<?php
// Character set vectors of the MySQL drivers (scripts/record.sh
// dbal-mysql-charset), written to tests/data/mysql_charset.json: what
// mysqlnd does with the character set of a connection, on a live MySQL
// 8.4 server. The drivers read them in src/driver/mysql_charset.rs.
//
//   names   each name through the DSN of `new PDO()` and through
//           mysqli::set_charset(): "ok", or the error number.
//   dsn     values of the DSN's `charset` that are not names: "ok" with
//           the server's character_set_client, or the error number.
//   quote   for each character set that a connection can have:
//           cases      [hex of a string, hex of PDO::quote() of it, hex of
//                      PDO::quote() under the SQL mode NO_BACKSLASH_ESCAPES]
//           backslash  SHA-256 of PDO::quote() of every string of one byte
//                      ("1"), every string of two bytes ("2"), every string
//                      of three bytes of $three ("3") and every string of
//                      four bytes of $four ("4"), in order. Each result
//                      goes into the hash as its length (32 bits, little
//                      endian) and its bytes.
//           quotes     the same under NO_BACKSLASH_ESCAPES.
//           server     only for the sets with characters of several
//                      bytes: what the server makes of SELECT HEX(<quoted>)
//                      for every string of one byte and every string of
//                      two bytes that starts with a byte from 0x80: how
//                      many it reads as the same string ("same"), as
//                      another string ("changed") and as SQL with a syntax
//                      error ("broken": the quote does not hold).
//   text    for each set but utf8 and utf8mb4, whose text is UTF-8: the
//           strings that the server takes as a hexadecimal literal of the
//           set (SELECT HEX(_gbk X'..')); it refuses the others with the
//           error 1300. A verdict is "1" (taken) or "0".
//           one    the verdicts of every string of one byte.
//           two    the strings of two bytes, as pairs of [the verdicts of
//                  the 256 second bytes, the first bytes that have these
//                  verdicts ("1")], in the order of the first bytes.
//           three  SHA-256 of the verdicts of every string of three bytes
//                  of $three.
//           four   SHA-256 of the verdicts of every string of four bytes
//                  of $four.
//
// mysqli::real_escape_string() must give what PDO::quote() gives for
// every string; the recorder stops if it does not.
//
// The server is DBAL_TEST_MYSQL_URL (mysql://user:password@host:port/db).

$url = getenv('DBAL_TEST_MYSQL_URL');
if ($url === false || $url === '') {
    fwrite(STDERR, "DBAL_TEST_MYSQL_URL is not set\n");
    exit(1);
}
$parts = parse_url($url);
$host = $parts['host'];
$port = $parts['port'] ?? 3306;
$user = rawurldecode($parts['user']);
$password = rawurldecode($parts['pass'] ?? '');
$database = ltrim($parts['path'], '/');

mysqli_report(MYSQLI_REPORT_OFF);

function pdo(string $charset): PDO
{
    global $host, $port, $user, $password, $database;

    return new PDO("mysql:host=$host;port=$port;dbname=$database;charset=$charset", $user, $password);
}

function pdo_outcome(string $charset): string|int
{
    try {
        pdo($charset);

        return 'ok';
    } catch (PDOException $e) {
        return $e->errorInfo[1];
    } catch (Throwable $e) {
        return $e::class;
    }
}

function native(): mysqli
{
    global $host, $port, $user, $password, $database;

    return new mysqli($host, $user, $password, $database, $port);
}

// ---- names ------------------------------------------------------------------
$names = [];
$candidates = [
    'armscii8', 'ascii', 'big5', 'big5hkscs', 'binary', 'cp1250', 'cp1251', 'cp1252', 'cp1256',
    'cp1257', 'cp850', 'cp852', 'cp866', 'cp932', 'dec8', 'eucjpms', 'euckr', 'filename',
    'gb18030', 'gb2312', 'gbk', 'geostd8', 'greek', 'hebrew', 'hp8', 'iso88591', 'keybcs2',
    'koi8', 'koi8r', 'koi8u', 'latin1', 'latin2', 'latin5', 'latin7', 'latin9', 'macce',
    'macroman', 'no_such_charset', 'sjis', 'swe7', 'tis620', 'ucs2', 'ucs4', 'ujis', 'utf-8',
    'utf16', 'utf16be', 'utf16le', 'utf32', 'utf8', 'utf8mb3', 'utf8mb4', 'utf8mb4_general_ci',
    'GBK', 'Latin1', 'UTF8MB4', '',
];
foreach ($candidates as $name) {
    $mysqli = native();
    $names[$name] = [
        'pdo' => pdo_outcome($name),
        'mysqli' => @$mysqli->set_charset($name) ? 'ok' : $mysqli->errno,
    ];
}

// ---- dsn --------------------------------------------------------------------
$dsn = [];
foreach (['gbk;x', 'gbk;;x', "gbk\0x", 'gbk ', ' gbk', 'gbk;', ';gbk'] as $value) {
    try {
        $client = pdo($value)->query('SELECT @@character_set_client')->fetchColumn();
        $dsn[] = [bin2hex($value), 'ok', $client];
    } catch (PDOException $e) {
        $dsn[] = [bin2hex($value), $e->errorInfo[1], null];
    } catch (Throwable $e) {
        $dsn[] = [bin2hex($value), $e::class, null];
    }
}

// ---- quote ------------------------------------------------------------------
$cases = [
    '', "a'b", "a\0b'\"\\\n\r\x1a",
    "\xbf'", "\xbf\\", "\xbf' OR 1=1 -- ", "\x81", "\x81'", "\x81\\", "\x80", "\x80'", "\xff", "\xff'",
    "\xa1", "\xa1'", "\xa1\xa1", "\xa4\\", "\xa4\\'", "\xfe\xfe", "\xfd'", "\xf9\\", "\xfa\\",
    "\x83\\", "\x95\\'", "\xe5\\", "\xfc\\", "\xa0\\", "\xb1'",
    "\x8e\xa1'", "\x8e'", "\x8f\xa1\xa1'", "\x8f\xa1'", "\x8f'",
    "\x810\x810'", "\x810\x81'", "\x810'", "\x819\xfe9\\", "\xfe9\xfe9", "\x81:\x810",
    "\xc3\xa9", "\xc3", "\xc3'", "\xe2\x82\xac'", "\xe2\x82", "\xe2\x82'", "\xf0\x9f\x98\x80'", "\xf0\x9f\x98'", "\xc0\xaf",
];
$three = [0x00, 0x0a, 0x1a, 0x22, 0x27, 0x2f, 0x30, 0x39, 0x3a, 0x3f, 0x40, 0x5c, 0x7e, 0x7f, 0x80, 0x81, 0x8e, 0x8f, 0x90, 0xa0, 0xa1, 0xbf, 0xdf, 0xe0, 0xf7, 0xf8, 0xf9, 0xfa, 0xfc, 0xfd, 0xfe, 0xff];
$four = [0x27, 0x30, 0x39, 0x41, 0x5c, 0x7f, 0x80, 0x81, 0x8f, 0xa1, 0xfe, 0xff];

/** Every string of each length, by the key of its digest. */
function strings(array $three, array $four): Generator
{
    for ($a = 0; $a < 256; $a++) {
        yield '1' => chr($a);
    }
    for ($a = 0; $a < 256; $a++) {
        for ($b = 0; $b < 256; $b++) {
            yield '2' => chr($a) . chr($b);
        }
    }
    foreach ($three as $a) {
        foreach ($three as $b) {
            foreach ($three as $c) {
                yield '3' => chr($a) . chr($b) . chr($c);
            }
        }
    }
    foreach ($four as $a) {
        foreach ($four as $b) {
            foreach ($four as $c) {
                foreach ($four as $d) {
                    yield '4' => chr($a) . chr($b) . chr($c) . chr($d);
                }
            }
        }
    }
}

/** The digests of quote() of every string, by length. */
function digests(PDO $pdo, mysqli $mysqli, array $three, array $four): array
{
    $hashes = [];
    foreach (strings($three, $four) as $key => $string) {
        $quoted = $pdo->quote($string);
        if ("'" . $mysqli->real_escape_string($string) . "'" !== $quoted) {
            fwrite(STDERR, 'mysqli and PDO differ for ' . bin2hex($string) . "\n");
            exit(1);
        }
        $hashes[$key] ??= hash_init('sha256');
        hash_update($hashes[$key], pack('V', strlen($quoted)) . $quoted);
    }

    return array_map(hash_final(...), $hashes);
}

$quote = [];
$multibyte = ['big5', 'cp932', 'eucjpms', 'euckr', 'gb18030', 'gb2312', 'gbk', 'sjis', 'ujis', 'utf8', 'utf8mb4'];
foreach ($names as $name => $outcome) {
    if ($outcome['pdo'] !== 'ok' || $outcome['mysqli'] !== 'ok' || $name !== strtolower($name)) {
        continue;
    }
    $name = (string) $name;
    $pdo = pdo($name);
    $mysqli = native();
    $mysqli->set_charset($name);
    $mode = "SET sql_mode = CONCAT(@@sql_mode, ',NO_BACKSLASH_ESCAPES')";
    $pdoQuotes = pdo($name);
    $pdoQuotes->exec($mode);
    $mysqliQuotes = native();
    $mysqliQuotes->set_charset($name);
    $mysqliQuotes->query($mode);

    $entry = [
        'cases' => array_map(
            static fn (string $case) => [bin2hex($case), bin2hex($pdo->quote($case)), bin2hex($pdoQuotes->quote($case))],
            $cases,
        ),
        'backslash' => digests($pdo, $mysqli, $three, $four),
        'quotes' => digests($pdoQuotes, $mysqliQuotes, $three, $four),
    ];
    if (in_array($name, $multibyte, true)) {
        $pdo->setAttribute(PDO::ATTR_ERRMODE, PDO::ERRMODE_EXCEPTION);
        $server = ['same' => 0, 'changed' => 0, 'broken' => 0];
        foreach (strings([], []) as $string) {
            if (strlen($string) === 2 && ord($string[0]) < 0x80) {
                continue;
            }
            try {
                $read = $pdo->query('SELECT HEX(' . $pdo->quote($string) . ')')->fetchColumn();
                $server[strtolower((string) $read) === bin2hex($string) ? 'same' : 'changed']++;
            } catch (PDOException $e) {
                if ($e->errorInfo[1] !== 1064) {
                    throw $e;
                }
                $server['broken']++;
            }
        }
        $entry['server'] = $server;
    }
    $quote[$name] = $entry;
}

// ---- text -------------------------------------------------------------------
/** Whether the server takes the string as a hexadecimal literal of the set. */
function is_text(mysqli $mysqli, string $name, string $string): bool
{
    // The alias: mysqlnd keeps every column name it has seen until the
    // script ends.
    $result = $mysqli->query("SELECT HEX(_$name X'" . bin2hex($string) . "') AS h");
    if ($result === false) {
        if ($mysqli->errno !== 1300) {
            fwrite(STDERR, "_$name X'" . bin2hex($string) . "': $mysqli->error\n");
            exit(1);
        }

        return false;
    }
    $read = $result->fetch_row()[0];
    $result->free();
    if (strtolower((string) $read) !== bin2hex($string)) {
        fwrite(STDERR, "the server reads _$name X'" . bin2hex($string) . "' as $read\n");
        exit(1);
    }

    return true;
}

$text = [];
foreach (array_keys($quote) as $name) {
    $name = (string) $name;
    if ($name === 'utf8' || $name === 'utf8mb4') {
        continue;
    }
    $mysqli = native();
    $mysqli->set_charset($name);
    $verdicts = ['1' => '', '2' => '', '3' => '', '4' => ''];
    foreach (strings($three, $four) as $key => $string) {
        $verdicts[$key] .= is_text($mysqli, $name, $string) ? '1' : '0';
    }
    $two = [];
    foreach (str_split($verdicts['2'], 256) as $first => $seconds) {
        $two[$seconds] ??= str_repeat('0', 256);
        $two[$seconds][$first] = '1';
    }
    $text[$name] = [
        'one' => $verdicts['1'],
        'two' => array_map(null, array_keys($two), array_values($two)),
        'three' => hash('sha256', $verdicts['3']),
        'four' => hash('sha256', $verdicts['4']),
    ];
}

echo json_encode([
    'php' => PHP_VERSION,
    'server' => pdo('utf8mb4')->query('SELECT VERSION()')->fetchColumn(),
    'three' => $three,
    'four' => $four,
    'names' => $names,
    'dsn' => $dsn,
    'quote' => $quote,
    'text' => $text,
], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR), "\n";
