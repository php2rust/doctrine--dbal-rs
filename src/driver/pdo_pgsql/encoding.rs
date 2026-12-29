//! The characters of a text in the encoding of the client, as libpq reads
//! them when it quotes a text: it refuses a text that is not valid, because
//! the server could take a quote for a part of a character.
//!
//! Upstream: none

/// The characters of a value up to its first NUL byte. `None` when they are
/// not all valid.
fn characters<'a>(value: &'a [u8], encoding: &str) -> Option<Vec<&'a [u8]>> {
    let end = value.iter().position(|&b| b == 0).unwrap_or(value.len());
    let mut rest = &value[..end];
    let mut characters = Vec::with_capacity(end);
    while let Some(first) = rest.first() {
        let length = if first.is_ascii() {
            1
        } else {
            length(rest, encoding)?
        };
        let (character, next) = rest.split_at_checked(length)?;
        characters.push(character);
        rest = next;
    }
    Some(characters)
}

/// The number of bytes of the first character, which is not an ASCII one.
/// `None` when it is not valid.
fn length(text: &[u8], encoding: &str) -> Option<usize> {
    let valid = |length: usize, is_valid: fn(&[u8]) -> bool| {
        text.get(..length)
            .filter(|character| is_valid(character))
            .map(|_| length)
    };
    let euc = |length| {
        valid(length, |character| {
            matches!(character[1..], [0xa1..=0xfe, ref rest @ ..]
                if rest.iter().all(|byte| (0xa1..=0xfe).contains(byte)))
        })
    };
    match (encoding, text[0]) {
        ("UTF8" | "UNICODE", first) => {
            let length = match first {
                0xc0..=0xdf => 2,
                0xe0..=0xef => 3,
                _ => 4,
            };
            valid(length, |character| str::from_utf8(character).is_ok())
        }
        ("EUC_JP" | "EUC_JIS_2004", 0x8e) => {
            valid(2, |character| matches!(character[1], 0xa1..=0xdf))
        }
        ("EUC_JP" | "EUC_JIS_2004" | "JOHAB", 0x8f) => euc(3),
        ("EUC_JP" | "EUC_JIS_2004" | "EUC_CN" | "EUC_KR", 0xa1..=0xfe) | ("JOHAB", _) => euc(2),
        ("EUC_JP" | "EUC_JIS_2004" | "EUC_CN" | "EUC_KR", _) | ("EUC_TW", 0x8f) => None,
        ("EUC_TW", 0x8e) => euc(4).filter(|_| matches!(text[1], 0xa1..=0xa7)),
        ("EUC_TW", _) => euc(2),
        ("SJIS" | "SHIFT_JIS_2004", 0xa1..=0xdf) => Some(1),
        ("SJIS" | "SHIFT_JIS_2004", 0x81..=0x9f | 0xe0..=0xfc) => valid(
            2,
            |character| matches!(character[1], 0x40..=0x7e | 0x80..=0xfc),
        ),
        ("SJIS" | "SHIFT_JIS_2004", _) | ("GB18030", 0x80 | 0xff) => None,
        ("GB18030", _) if matches!(text.get(1), Some(b'0'..=b'9')) => valid(4, |character| {
            matches!(character[2..], [0x81..=0xfe, b'0'..=b'9'])
        }),
        ("GB18030", _) => valid(
            2,
            |character| matches!(character[1], 0x40..=0x7e | 0x80..=0xfe),
        ),
        ("BIG5" | "GBK" | "UHC", _) => valid(2, |_| true),
        _ => Some(1),
    }
}

/// The characters in `quote`, with `doubled` characters doubled.
fn enclose(characters: &[&[u8]], quote: u8, doubled: &[u8]) -> Vec<u8> {
    let mut quoted = Vec::with_capacity(characters.len() + 2);
    quoted.push(quote);
    for character in characters {
        if let [byte] = character
            && doubled.contains(byte)
        {
            quoted.push(*byte);
        }
        quoted.extend_from_slice(character);
    }
    quoted.push(quote);
    quoted
}

/// `PQescapeStringConn()` inside single quotes: the value up to its first
/// NUL byte, quotes doubled (and backslashes when
/// `standard_conforming_strings` is off).
pub(super) fn quote(value: &[u8], encoding: &str, conforming_strings: bool) -> Option<Vec<u8>> {
    let doubled: &[u8] = if conforming_strings { b"'" } else { b"'\\" };
    Some(enclose(&characters(value, encoding)?, b'\'', doubled))
}

/// `PQescapeLiteral()`: the value up to its first NUL byte in single
/// quotes, quotes doubled; with a backslash, the backslashes are doubled
/// too and the literal is ` E'...'`.
pub(crate) fn escape_literal(value: &[u8], encoding: &str) -> Option<Vec<u8>> {
    let characters = characters(value, encoding)?;
    let literal = enclose(&characters, b'\'', b"'\\");
    if characters.contains(&b"\\".as_slice()) {
        return Some([b" E", literal.as_slice()].concat());
    }
    Some(literal)
}

/// `PQescapeIdentifier()`: the name in double quotes, double quotes
/// doubled.
pub(crate) fn escape_identifier(value: &[u8], encoding: &str) -> Option<Vec<u8>> {
    Some(enclose(&characters(value, encoding)?, b'"', b"\""))
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use serde_json::Value as Json;
    use sha2::{Digest as _, Sha256};

    use super::*;

    const VECTORS: &str = include_str!("../../../tests/data/pgsql_quote.json");

    /// The texts of the recorder (`texts()`).
    fn texts() -> Vec<Vec<u8>> {
        const LEAD: [u8; 23] = [
            0x80, 0x81, 0x84, 0x8e, 0x8f, 0x90, 0xa0, 0xa1, 0xa2, 0xc2, 0xc3, 0xc9, 0xdf, 0xe0,
            0xe2, 0xed, 0xf0, 0xf4, 0xf8, 0xfc, 0xfd, 0xfe, 0xff,
        ];
        const TRAIL: [u8; 23] = [
            0x20, 0x27, 0x30, 0x39, 0x3a, 0x40, 0x5c, 0x7e, 0x7f, 0x80, 0x81, 0x8e, 0x90, 0xa0,
            0xa1, 0xa3, 0xbf, 0xc3, 0xdf, 0xfc, 0xfd, 0xfe, 0xff,
        ];
        const THIRD: [u8; 7] = [0x27, 0x30, 0x40, 0x81, 0xa1, 0xfe, 0xff];
        let mut texts = Vec::new();
        for a in LEAD {
            texts.push(vec![b'a', a]);
            for b in TRAIL {
                texts.push(vec![b'a', a, b]);
                for c in THIRD {
                    texts.push(vec![b'a', a, b, c]);
                    texts.extend(THIRD.map(|d| vec![b'a', a, b, c, d]));
                }
            }
        }
        texts
    }

    #[test]
    fn quotes_as_libpq_does_in_each_encoding() {
        let vectors: Json = serde_json::from_str(VECTORS).unwrap();
        let texts = texts();
        let encodings = vectors["valid"].as_object().unwrap();
        assert_eq!(encodings.len(), 18);
        for (encoding, valid) in encodings {
            let (mut quoted, mut literals) = (Sha256::new(), Sha256::new());
            for (text, valid) in texts.iter().zip(valid.as_str().unwrap().bytes()) {
                let outcome = quote(text, encoding, true);
                assert_eq!(outcome.is_some(), valid == b'1', "{encoding} {text:x?}");
                quoted.update(outcome.unwrap_or_default());
                literals.update(escape_literal(text, encoding).unwrap_or_default());
            }
            let hashes = [quoted, literals].map(|hash| {
                let bytes = hash.finalize();
                bytes.iter().fold(String::new(), |mut hex, byte| {
                    let _ = write!(hex, "{byte:02x}");
                    hex
                })
            });
            assert_eq!(vectors["hashes"][encoding], serde_json::json!(hashes));
        }
        for case in vectors["quoted"].as_array().unwrap() {
            let bytes = |json: &Json| -> Vec<u8> {
                let digits = json.as_str().unwrap();
                (0..digits.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&digits[i..i + 2], 16).unwrap())
                    .collect()
            };
            let text = bytes(&case[1]);
            let quoted = if case[0] == "pgsql" {
                escape_literal(&text, "UTF8")
            } else {
                quote(&text, "UTF8", true)
            };
            let expected = (case[2][0] == "ok").then(|| bytes(&case[2][1]));
            assert_eq!(quoted, expected);
        }
    }

    #[test]
    fn escapes_as_libpq() {
        let literal = |value: &[u8]| escape_literal(value, "UTF8").unwrap();
        assert_eq!(literal(b"it's"), b"'it''s'");
        assert_eq!(literal(b"a\\b"), b" E'a\\\\b'");
        assert_eq!(literal(b"a\0b"), b"'a'");
        assert_eq!(quote(b"a\\'", "UTF8", false).unwrap(), b"'a\\\\'''");
        let identifier = escape_identifier(b"dbal\"1", "UTF8");
        assert_eq!(identifier.unwrap(), b"\"dbal\"\"1\"");
    }
}
