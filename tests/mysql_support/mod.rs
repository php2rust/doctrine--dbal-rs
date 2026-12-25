//! Helpers of the tests that need a live `MySQL` server: what
//! tests/TestUtil.php gives them when `phpunit.xml` names a `pdo_mysql`
//! database. The server URL is read from `DBAL_TEST_MYSQL_URL` (for
//! example `mysql://root:root@127.0.0.1:3306/doctrine_tests`); without it
//! each test returns early and passes, with a note on stderr. The lock
//! and the database's initialization are `test_util`'s.
//!
//! Upstream: none
#![allow(dead_code)]

use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::{Configuration, DriverManager};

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

/// The server's error for a hexadecimal literal whose bytes are no
/// characters of its character set.
const INVALID_CHARACTER_STRING: i64 = 1300;

/// The server's error for a character set it does not have (`gb18030` on
/// `MariaDB`).
const UNKNOWN_CHARACTER_SET: i64 = 1115;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02X}")).collect()
}

/// `quote()` under the character sets of a connection, as an application
/// uses it: the quoted string goes into SQL, which is `&str`, and the
/// server reads it.
///
/// The server must read every quoted string as one string. When the
/// quoted string is UTF-8, it reaches the server as it is, and the server
/// must read the value itself, or refuse a hexadecimal literal whose
/// bytes are no characters of the set. When it is not UTF-8 (possible
/// only where no ASCII byte is part of a character), the text made from
/// it has other bytes above ASCII, and the server must read a string that
/// ends with the attack.
pub async fn assert_quote_holds(params: &PhpArray, driver: &str) {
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
    let mut wrong = Vec::new();
    for charset in [
        "big5", "cp932", "eucjpms", "euckr", "gb18030", "gb2312", "gbk", "latin1", "sjis", "ujis",
        "utf8mb4",
    ] {
        let mut params = params.clone();
        params.insert("driver", Value::string(driver));
        params.insert("charset", Value::string(charset));
        let connection = DriverManager::get_connection(params, None).unwrap();
        match connection.connect().await {
            Ok(_) => {}
            Err(error) if error.code() == UNKNOWN_CHARACTER_SET => continue,
            Err(error) => {
                wrong.push(format!("{charset}: {error:?}"));
                continue;
            }
        }
        for start in starts {
            let mut value = start.to_vec();
            value.extend_from_slice(ATTACK.as_bytes());
            let quoted = connection.quote(&value).await.unwrap();
            let sql = format!("SELECT HEX({})", quoted.to_string_lossy());
            let read = connection.fetch_one(&sql, &none(), &no_types()).await;
            let holds = match &read {
                Ok(Some(Value::String(read))) if str::from_utf8(quoted.as_bytes()).is_ok() => {
                    read.as_bytes() == hex(&value).as_bytes()
                }
                Ok(Some(Value::String(read))) => {
                    read.as_bytes().ends_with(hex(ATTACK.as_bytes()).as_bytes())
                }
                Ok(_) => false,
                Err(error) => {
                    error.code() == INVALID_CHARACTER_STRING && quoted.as_bytes().starts_with(b"_")
                }
            };
            if !holds {
                wrong.push(format!(
                    "{charset} {}: {quoted} read as {read:?}",
                    hex(&value)
                ));
            }
        }
    }
    assert_eq!(Vec::<String>::new(), wrong);
}
