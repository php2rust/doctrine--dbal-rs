//! Helpers of the tests that need a live `MySQL` server: what
//! tests/TestUtil.php gives them when `phpunit.xml` names a `pdo_mysql`
//! database. The server URL is read from `DBAL_TEST_MYSQL_URL` (for
//! example `mysql://root:root@127.0.0.1:3306/doctrine_tests`); without it
//! each test returns early and passes, with a note on stderr. The lock
//! and the database's initialization are `test_util`'s.
//!
//! Upstream: none
#![allow(dead_code)]

use std::fmt::Write as _;

use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::{Configuration, Connection, DriverManager};

use crate::connection_support::{no_types, none};
use crate::test_util::{self, SERVERS, Server, TestConnection};

/// The variable that names the server.
pub const ENV: &str = "DBAL_TEST_MYSQL_URL";

/// A connection to the test database, and the lock the test holds.
pub type Live = TestConnection;

fn server() -> &'static Server {
    SERVERS.iter().find(|server| server.env == ENV).unwrap()
}

/// The connection parameters of `DBAL_TEST_MYSQL_URL`, or `None` (with a
/// note) when it is not set.
pub fn params(test: &str) -> Option<PhpArray> {
    let params = test_util::server_params(server());
    if params.is_none() {
        eprintln!("{test}: skipped, {ENV} is not set (needs a live MySQL server)");
    }
    params
}

/// `TestUtil::getConnection()` with a configuration.
pub async fn mysql_with(test: &str, configuration: Option<Configuration>) -> Option<Live> {
    Some(test_util::connect(params(test)?, configuration).await)
}

/// `TestUtil::getConnection()`: the functional tests' connection, or
/// `None` when no server is named.
pub async fn mysql(test: &str) -> Option<Live> {
    mysql_with(test, None).await
}

/// What an attacker adds to a value: when the quote of the value does not
/// hold, the server reads it as SQL.
const ATTACK: &str = "' OR '1'='1";

/// The server's error for a character set it does not have (`gb18030` on
/// `MariaDB`).
const UNKNOWN_CHARACTER_SET: i64 = 1115;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02X}");
        hex
    })
}

/// `SELECT HEX(<quoted>), ..` for the values, as an application writes
/// it: the quoted strings go into SQL, which is `&str`.
async fn read_quoted(connection: &Connection, values: &[Vec<u8>]) -> Result<Vec<String>, String> {
    let mut literals = Vec::new();
    for value in values {
        let quoted = connection.quote(value).await.unwrap();
        literals.push(format!("HEX({})", quoted.to_string_lossy()));
    }
    let sql = format!("SELECT {}", literals.join(", "));
    let row = connection
        .fetch_numeric(&sql, &none(), &no_types())
        .await
        .map_err(|error| format!("{error:?}"))?
        .ok_or("no row")?;
    Ok(row
        .values()
        .map(|read| read.to_php_string().unwrap_or_default().to_string())
        .collect())
}

/// `quote()` under the character sets of a connection, as an application
/// uses it: the quoted string goes into SQL, which is `&str`, and the
/// server reads it.
///
/// A quoted string is UTF-8 under every set, so it reaches the server as
/// it is, and the server must read the value itself: for attacks, for
/// every string of one byte, and for the strings of two bytes at the
/// edges of the sets' characters.
pub async fn assert_quote_holds(params: &PhpArray, driver: &str, is_async: bool) {
    let starts: [&[u8]; 12] = [
        b"a\\b\"c",
        "\u{4e2d}".as_bytes(),
        "\u{4e2d}\\".as_bytes(),
        "\u{e9}".as_bytes(),
        // Looks like the start of a character in most sets.
        b"\xbf",
        b"\x81",
        // A character of `gbk`, of `sjis` and of `big5`, the last two with
        // a backslash as the second byte.
        b"\xd6\xd0",
        b"\x95\\",
        b"\xa4\\",
        // A character of four bytes of `gb18030`, and the start of one of
        // three bytes of `ujis`.
        b"\x810\x810",
        b"\x8f\xa1",
        b"\xff\0\n",
    ];
    // The first bytes at the edges of the characters of two bytes.
    let firsts = [
        0x7f, 0x80, 0x81, 0x8e, 0x8f, 0x9f, 0xa0, 0xa1, 0xdf, 0xe0, 0xf7, 0xf8, 0xf9, 0xfa, 0xfc,
        0xfd, 0xfe, 0xff,
    ];
    let mut wrong = Vec::new();
    let mut unknown = Vec::new();
    for charset in [
        "ascii", "big5", "binary", "cp1251", "cp932", "eucjpms", "euckr", "gb18030", "gb2312",
        "gbk", "latin1", "sjis", "tis620", "ujis", "utf8", "utf8mb4",
    ] {
        let mut params = params.clone();
        params.insert("driver", Value::string(driver));
        params.insert("charset", Value::string(charset));
        params.insert("async", Value::Bool(is_async));
        let connection = DriverManager::get_connection(params, None).unwrap();
        match connection.connect().await {
            Ok(_) => {}
            Err(error) if error.code() == UNKNOWN_CHARACTER_SET => {
                unknown.push(charset);
                continue;
            }
            Err(error) => {
                wrong.push(format!("{charset}: {error:?}"));
                continue;
            }
        }
        let attacks = starts.iter().map(|start| {
            let mut value = start.to_vec();
            value.extend_from_slice(ATTACK.as_bytes());
            vec![value]
        });
        let one: Vec<Vec<u8>> = (0..=255).map(|byte| vec![byte]).collect();
        let two = firsts
            .iter()
            .map(|&first| (0..=255).map(|second| vec![first, second]).collect());
        for values in attacks.chain([one]).chain(two) {
            let read = read_quoted(&connection, &values).await;
            if read.as_ref().ok() != Some(&values.iter().map(|value| hex(value)).collect()) {
                wrong.push(format!("{charset} {}..: read as {read:?}", hex(&values[0])));
            }
        }
    }
    assert_eq!(
        (Vec::<String>::new(), true),
        (wrong, unknown.iter().all(|name| *name == "gb18030"))
    );
}
