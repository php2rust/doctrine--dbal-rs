//! The character set of a `MySQL` connection, as mysqlnd keeps it for
//! `mysql_real_escape_string()`: the names mysqlnd knows, and the
//! multi-byte characters of each set.
//!
//! The client escapes a string for the character set of its connection,
//! because the server reads the SQL in that set. In `big5`, `gbk`,
//! `gb18030`, `sjis` and `cp932` the second byte of a character can be a
//! `\`. An escape that looks at single bytes makes `0xBF 0x5C 0x27` from
//! `0xBF 0x27`, and the server reads the character `0xBF5C` and then a
//! quote that ends the string. So, as mysqlnd does:
//!
//! - a multi-byte character is copied whole, and
//! - a byte that only looks like the start of one gets a backslash of its
//!   own, which the server takes away again.
//!
//! The set is the one the connection was made with (the `charset`
//! parameter, `mysqli::set_charset()`). A `SET NAMES` statement of the
//! application does not change it, in PHP or here.
//!
//! What each set does is recorded from PHP 8.4 for every string of one and
//! of two bytes and for samples of three and four
//! (`oracle/recorders/doctrine_dbal_mysql_charset.php`,
//! `tests/data/mysql_charset.json`). mysqlnd looks only at single bytes
//! under `utf8` and `utf8mb4`, where no byte of a multi-byte character is
//! an ASCII byte, and so does this module.
//!
//! One difference from mysqlnd, on purpose: under `gb18030` mysqlnd gives
//! no backslash to a byte that only looks like the start of a character,
//! so its `0xBF 0x27` becomes `0xBF 0x5C 0x27`, and the quote ends the
//! string on the server (the recording has the 126 strings of two bytes
//! that do so). Here such a byte gets its backslash, as in the other sets
//! and as `mysql_real_escape_string()` of the `MySQL` C library gives it
//! (`oracle/recorders/mysql_charset_c_api.py`,
//! `tests/data/mysql_charset_c_api.json`). The two agree on every string
//! that is valid `gb18030`.
//!
//! A second difference comes from the SQL of this crate, which is `&str`:
//! it reaches the server as UTF-8, where PHP sends the bytes of its
//! string. A quoted string that is not UTF-8 cannot be put into SQL as it
//! is; made into text first (`to_string_lossy()`), its bytes change, and
//! under the five sets above the changed bytes can take the backslash of
//! an escape as the second byte of a character. `0xE4 0xB8 0xAD 0x27`
//! (UTF-8 for a character and a quote) under `gbk` is escaped as
//! `0xE4 0xB8 0x5C 0xAD 0x5C 0x27`, which is not UTF-8, and as text the
//! server reads it as four characters and a quote that ends the string.
//! So under these sets [`Charset::quote`] gives mysqlnd's quoted string
//! only when it is UTF-8, and it then reaches the server as it is.
//! Otherwise it gives the same string as a hexadecimal literal of the
//! set (`_gbk X'E4B8AD27'`), which is ASCII. The server refuses such a
//! literal when its bytes are not characters of the set. Under the other
//! sets no ASCII byte is part of a character, so text made from a quoted
//! string keeps its escapes, and the string is always mysqlnd's.
//!
//! Upstream: none

/// A character set mysqlnd knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Charset {
    name: &'static str,
    characters: Characters,
}

/// The multi-byte characters of a set, as `mysql_real_escape_string()`
/// reads them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Characters {
    /// The escape looks at single bytes: a set of one byte for each
    /// character, `binary`, and the sets mysqlnd treats so (`utf8`,
    /// `utf8mb4`; `ucs2`, `utf16`, `utf16le` and `utf32`, which the server
    /// refuses for a connection).
    Bytes,
    Big5,
    Gbk,
    Gb18030,
    Gb2312,
    /// `sjis` and `cp932`.
    Sjis,
    Euckr,
    /// `ujis` and `eucjpms`.
    Ujis,
}

/// The names of mysqlnd's character sets (`mysqlnd_find_charset_name()`),
/// in lower case. The server's `utf8mb3` is `utf8` here; mysqlnd does not
/// know the name `utf8mb3`.
const NAMES: [(&str, Characters); 42] = [
    ("armscii8", Characters::Bytes),
    ("ascii", Characters::Bytes),
    ("big5", Characters::Big5),
    ("binary", Characters::Bytes),
    ("cp1250", Characters::Bytes),
    ("cp1251", Characters::Bytes),
    ("cp1256", Characters::Bytes),
    ("cp1257", Characters::Bytes),
    ("cp850", Characters::Bytes),
    ("cp852", Characters::Bytes),
    ("cp866", Characters::Bytes),
    ("cp932", Characters::Sjis),
    ("dec8", Characters::Bytes),
    ("eucjpms", Characters::Ujis),
    ("euckr", Characters::Euckr),
    ("filename", Characters::Bytes),
    ("gb18030", Characters::Gb18030),
    ("gb2312", Characters::Gb2312),
    ("gbk", Characters::Gbk),
    ("geostd8", Characters::Bytes),
    ("greek", Characters::Bytes),
    ("hebrew", Characters::Bytes),
    ("hp8", Characters::Bytes),
    ("keybcs2", Characters::Bytes),
    ("koi8r", Characters::Bytes),
    ("koi8u", Characters::Bytes),
    ("latin1", Characters::Bytes),
    ("latin2", Characters::Bytes),
    ("latin5", Characters::Bytes),
    ("latin7", Characters::Bytes),
    ("macce", Characters::Bytes),
    ("macroman", Characters::Bytes),
    ("sjis", Characters::Sjis),
    ("swe7", Characters::Bytes),
    ("tis620", Characters::Bytes),
    ("ucs2", Characters::Bytes),
    ("ujis", Characters::Ujis),
    ("utf16", Characters::Bytes),
    ("utf16le", Characters::Bytes),
    ("utf32", Characters::Bytes),
    ("utf8", Characters::Bytes),
    ("utf8mb4", Characters::Bytes),
];

impl Default for Charset {
    /// The set of a connection that asks for none.
    fn default() -> Self {
        Self {
            name: "utf8mb4",
            characters: Characters::Bytes,
        }
    }
}

impl Charset {
    /// `mysqlnd_find_charset_name()`: the set with this name, in any case.
    /// `None` is mysqlnd's error 2019.
    pub(crate) fn find(name: &str) -> Option<Self> {
        NAMES
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|&(name, characters)| Self { name, characters })
    }

    /// The name, as `SET NAMES` takes it.
    pub(crate) const fn name(self) -> &'static str {
        self.name
    }

    /// The value as a string literal in SQL that is `&str`.
    ///
    /// It is `PDO::quote()` (mysqlnd's escape in single quotes) when that
    /// can reach the server as it is. Under a set in which a `\` can be
    /// the second byte of a character, a quoted string that is not UTF-8
    /// is written as a hexadecimal literal of the set (see the module).
    pub(crate) fn quote(self, value: &[u8], no_backslash_escapes: bool) -> Vec<u8> {
        let quoted = self.quote_as_mysqlnd(value, no_backslash_escapes);
        if !self.characters.have_ascii_bytes() || str::from_utf8(&quoted).is_ok() {
            return quoted;
        }
        let mut literal = format!("_{} X'", self.name).into_bytes();
        for byte in value {
            literal.extend_from_slice(format!("{byte:02X}").as_bytes());
        }
        literal.push(b'\'');
        literal
    }

    /// `PDO::quote()`: the escaped value in single quotes. With the SQL
    /// mode `NO_BACKSLASH_ESCAPES` of the server only the quotes are
    /// doubled: no character of a set has a quote as one of its bytes.
    fn quote_as_mysqlnd(self, value: &[u8], no_backslash_escapes: bool) -> Vec<u8> {
        let mut quoted = vec![b'\''];
        if no_backslash_escapes {
            for &byte in value {
                if byte == b'\'' {
                    quoted.push(b'\'');
                }
                quoted.push(byte);
            }
        } else {
            quoted.extend(self.escape(value));
        }
        quoted.push(b'\'');
        quoted
    }

    /// `mysql_real_escape_string()`.
    pub(crate) fn escape(self, value: &[u8]) -> Vec<u8> {
        let mut escaped = Vec::with_capacity(value.len() + 2);
        let mut rest = value;
        while let Some((&byte, after)) = rest.split_first() {
            let length = self.characters.length(rest);
            if length > 0 {
                let (character, after) = rest.split_at(length);
                escaped.extend_from_slice(character);
                rest = after;
                continue;
            }
            match byte {
                // Not a character, but the server could read it as the
                // start of one, together with the byte that follows.
                lead if self.characters.starts_character(lead) => {
                    escaped.extend_from_slice(&[b'\\', lead]);
                }
                0 => escaped.extend_from_slice(b"\\0"),
                b'\n' => escaped.extend_from_slice(b"\\n"),
                b'\r' => escaped.extend_from_slice(b"\\r"),
                b'\\' => escaped.extend_from_slice(b"\\\\"),
                b'\'' => escaped.extend_from_slice(b"\\'"),
                b'"' => escaped.extend_from_slice(b"\\\""),
                0x1a => escaped.extend_from_slice(b"\\Z"),
                other => escaped.push(other),
            }
            rest = after;
        }
        escaped
    }
}

impl Characters {
    /// The length of the multi-byte character `bytes` starts with, or 0
    /// when it starts with none.
    const fn length(self, bytes: &[u8]) -> usize {
        match (self, bytes) {
            (Self::Big5, [0xA1..=0xF9, 0x40..=0x7E | 0xA1..=0xFE, ..])
            | (Self::Gbk | Self::Gb18030, [0x81..=0xFE, 0x40..=0x7E | 0x80..=0xFE, ..])
            | (Self::Gb2312, [0xA1..=0xF7, 0xA1..=0xFE, ..])
            | (Self::Sjis, [0x81..=0x9F | 0xE0..=0xFC, 0x40..=0x7E | 0x80..=0xFC, ..])
            // mysqlnd takes every first byte from 0x80 with a second byte
            // of the set.
            | (Self::Euckr, [0x80..=0xFF, 0xA1..=0xFE, ..])
            | (Self::Ujis, [0xA1..=0xFE, 0xA1..=0xFE, ..] | [0x8E, 0xA1..=0xDF, ..]) => 2,
            (Self::Ujis, [0x8F, 0xA1..=0xFE, 0xA1..=0xFE, ..]) => 3,
            (Self::Gb18030, [0x81..=0xFE, b'0'..=b'9', 0x81..=0xFE, b'0'..=b'9', ..]) => 4,
            _ => 0,
        }
    }

    /// Whether an ASCII byte can be the second byte of a character: a `\`
    /// is one in each of these sets.
    const fn have_ascii_bytes(self) -> bool {
        matches!(self, Self::Big5 | Self::Gbk | Self::Gb18030 | Self::Sjis)
    }

    /// Whether a multi-byte character can start with this byte.
    const fn starts_character(self, byte: u8) -> bool {
        match self {
            Self::Bytes => false,
            Self::Big5 => matches!(byte, 0xa1..=0xf9),
            Self::Gbk | Self::Gb18030 => matches!(byte, 0x81..=0xfe),
            Self::Gb2312 => matches!(byte, 0xa1..=0xf7),
            Self::Sjis => matches!(byte, 0x81..=0x9F | 0xE0..=0xFC),
            Self::Euckr => matches!(byte, 0xa1..=0xfe),
            Self::Ujis => matches!(byte, 0x8e | 0x8f | 0xa1..=0xfe),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value as Json};
    use sha2::{Digest as _, Sha256};

    use super::Charset;

    /// `PDO::quote()`, which the recordings hold.
    fn quote(value: &[u8], charset: Charset, no_backslash_escapes: bool) -> Vec<u8> {
        charset.quote_as_mysqlnd(value, no_backslash_escapes)
    }

    /// What mysqlnd does in PHP 8.4 (`scripts/record.sh dbal-mysql-charset`).
    fn mysqlnd() -> Json {
        serde_json::from_str(include_str!("../../tests/data/mysql_charset.json")).unwrap()
    }

    /// What the `MySQL` C library does under `gb18030` (`scripts/record.sh
    /// dbal-mysql-charset-c-api`).
    fn c_api() -> Json {
        serde_json::from_str(include_str!("../../tests/data/mysql_charset_c_api.json")).unwrap()
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn bytes(hex: &Json) -> Vec<u8> {
        let hex = hex.as_str().unwrap();
        (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect()
    }

    /// Every string of `length` bytes of the alphabet, in the order of the
    /// recorders.
    fn strings(length: usize, alphabet: &[u8]) -> Vec<Vec<u8>> {
        let mut strings = vec![Vec::new()];
        for _ in 0..length {
            strings = strings
                .iter()
                .flat_map(|start| {
                    alphabet.iter().map(move |&byte| {
                        let mut string = start.clone();
                        string.push(byte);
                        string
                    })
                })
                .collect();
        }
        strings
    }

    /// The digests of `quote()` as the recorders make them: of every
    /// string of one byte and of two bytes, and of the strings of three
    /// and four bytes of the alphabets `three` and `four` of the recording.
    fn digests(charset: Charset, no_backslash_escapes: bool) -> Json {
        let recording = mysqlnd();
        let alphabet = |key: &str| -> Vec<u8> {
            recording[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|byte| u8::try_from(byte.as_u64().unwrap()).unwrap())
                .collect()
        };
        let every: Vec<u8> = (0..=255).collect();
        let alphabets = [every.clone(), every, alphabet("three"), alphabet("four")];
        let mut digests = Map::new();
        for (length, alphabet) in (1..).zip(&alphabets) {
            let mut hash = Sha256::new();
            for string in strings(length, alphabet) {
                let quoted = quote(&string, charset, no_backslash_escapes);
                hash.update(u32::try_from(quoted.len()).unwrap().to_le_bytes());
                hash.update(&quoted);
            }
            digests.insert(length.to_string(), Json::String(hex(&hash.finalize())));
        }
        Json::Object(digests)
    }

    /// The cases of a recording that `quote()` does not give: `[string,
    /// quoted]`, each as hex. `column` is the place of the quoted string
    /// in a case.
    fn wrong_cases(
        cases: &Json,
        column: usize,
        charset: Charset,
        no_backslash_escapes: bool,
    ) -> Vec<(String, String)> {
        cases
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|case| {
                let quoted = hex(&quote(&bytes(&case[0]), charset, no_backslash_escapes));
                (case[column] != quoted.as_str())
                    .then(|| (case[0].as_str().unwrap().to_owned(), quoted))
            })
            .collect()
    }

    /// SQL is `&str`: under a set with a `\` as the second byte of a
    /// character, a quoted string reaches the server only if it is UTF-8.
    #[test]
    fn a_quoted_string_that_is_not_utf8_is_a_hexadecimal_literal() {
        let gbk = Charset::find("gbk").unwrap();
        let literal = |charset: Charset, value: &[u8]| {
            String::from_utf8_lossy(&charset.quote(value, false)).into_owned()
        };
        assert_eq!(
            [
                // ASCII, and UTF-8 that mysqlnd's escape leaves as UTF-8:
                // the last byte of the character and the backslash are a
                // character of `gbk`.
                "'a\\'b'",
                "'\u{4e2d}\\'",
                // UTF-8 whose last byte only looks like the start of a
                // character of `gbk`: the escape puts a backslash between
                // the bytes of the UTF-8 character.
                "_gbk X'E4B8AD'",
                "_gbk X'E4B8AD27204F5220313D31'",
                // The same text in `gbk`, and bytes that are no character.
                "_gbk X'D6D027'",
                "_gbk X'BF27'",
            ],
            [
                literal(gbk, b"a'b"),
                literal(gbk, "\u{4e2d}\\".as_bytes()),
                literal(gbk, "\u{4e2d}".as_bytes()),
                literal(gbk, "\u{4e2d}' OR 1=1".as_bytes()),
                literal(gbk, b"\xd6\xd0'"),
                literal(gbk, b"\xbf'"),
            ]
        );
        assert_eq!(
            b"_cp932 X'955C27'".to_vec(),
            Charset::find("cp932").unwrap().quote(b"\x95\\'", true)
        );
        // No ASCII byte is part of a character of these sets: the string
        // is mysqlnd's, UTF-8 or not.
        assert_eq!(
            [b"'\xbf\\''".to_vec(), b"'\\\xbf\\''".to_vec()],
            [
                Charset::default().quote(b"\xbf'", false),
                Charset::find("euckr").unwrap().quote(b"\xbf'", false)
            ]
        );
    }

    /// Every literal of the sets with a `\` in a character is UTF-8, so
    /// text made from it has its bytes.
    #[test]
    fn a_literal_of_a_set_with_ascii_bytes_is_utf8() {
        let recording = mysqlnd();
        let alphabet: Vec<u8> = recording["three"]
            .as_array()
            .unwrap()
            .iter()
            .map(|byte| u8::try_from(byte.as_u64().unwrap()).unwrap())
            .collect();
        let every: Vec<u8> = (0..=255).collect();
        let mut values = strings(1, &every);
        values.extend(strings(2, &every));
        values.extend(strings(3, &alphabet));
        let mut wrong = Vec::new();
        for name in ["big5", "cp932", "gb18030", "gbk", "sjis"] {
            let charset = Charset::find(name).unwrap();
            for value in &values {
                for no_backslash_escapes in [false, true] {
                    let literal = charset.quote(value, no_backslash_escapes);
                    let as_mysqlnd = charset.quote_as_mysqlnd(value, no_backslash_escapes);
                    let hexadecimal = format!("_{name} X'{}'", hex(value).to_uppercase());
                    let expected = if str::from_utf8(&as_mysqlnd).is_ok() {
                        as_mysqlnd
                    } else {
                        hexadecimal.into_bytes()
                    };
                    if literal != expected || str::from_utf8(&literal).is_err() {
                        wrong.push(format!("{name} {}", hex(value)));
                    }
                }
            }
        }
        assert_eq!(Vec::<String>::new(), wrong);
    }

    #[test]
    fn knows_the_names_mysqlnd_knows() {
        let recording = mysqlnd();
        let wrong: Vec<&String> = recording["names"]
            .as_object()
            .unwrap()
            .iter()
            // 2019: mysqlnd does not know the name. Every other outcome
            // is the server's.
            .filter(|(name, outcome)| Charset::find(name).is_none() != (outcome["mysqli"] == 2019))
            .map(|(name, _)| name)
            .collect();
        assert_eq!(Vec::<&String>::new(), wrong);
    }

    #[test]
    fn quotes_as_mysqlnd_in_each_character_set() {
        let recording = mysqlnd();
        let mut wrong = Vec::new();
        for (name, recorded) in recording["quote"].as_object().unwrap() {
            if name == "gb18030" {
                continue;
            }
            let charset = Charset::find(name).unwrap();
            for (mode, column, no_backslash_escapes) in
                [("backslash", 1, false), ("quotes", 2, true)]
            {
                for case in wrong_cases(&recorded["cases"], column, charset, no_backslash_escapes) {
                    wrong.push(format!("{name} {mode} {case:?}"));
                }
                if digests(charset, no_backslash_escapes) != recorded[mode] {
                    wrong.push(format!("{name} {mode} digests"));
                }
            }
        }
        assert_eq!(Vec::<String>::new(), wrong);
    }

    /// Under `gb18030` mysqlnd's result is not the one to copy: the
    /// server reads 126 of its quoted strings of two bytes as a string
    /// that ends early, and 630 as another string. The C library's result
    /// holds for all of them.
    #[test]
    fn quotes_as_the_c_library_under_gb18030() {
        let charset = Charset::find("gb18030").unwrap();
        let mysqlnd = &mysqlnd()["quote"]["gb18030"];
        let c_api = &c_api()["gb18030"];
        assert_eq!(
            (126, 630, 0, 0),
            (
                mysqlnd["server"]["broken"].as_u64().unwrap(),
                mysqlnd["server"]["changed"].as_u64().unwrap(),
                c_api["server"]["broken"].as_u64().unwrap(),
                c_api["server"]["changed"].as_u64().unwrap(),
            )
        );

        assert_eq!(
            Vec::<(String, String)>::new(),
            wrong_cases(&c_api["cases"], 1, charset, false)
        );
        assert_eq!(c_api["backslash"], digests(charset, false));
        // `0xBF 0x27`: mysqlnd gives the first byte no backslash.
        assert_eq!(
            ("27bf5c2727", "275cbf5c2727"),
            (
                mysqlnd["cases"][3][1].as_str().unwrap(),
                hex(&quote(b"\xbf'", charset, false)).as_str()
            )
        );

        // With `NO_BACKSLASH_ESCAPES` the two libraries agree.
        assert_eq!(
            Vec::<(String, String)>::new(),
            wrong_cases(&mysqlnd["cases"], 2, charset, true)
        );
        assert_eq!(mysqlnd["quotes"], digests(charset, true));
    }
}
