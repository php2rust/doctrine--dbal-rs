//! Several statements in one `prepare()`.
//!
//! PDO writes the values into the SQL (`ATTR_EMULATE_PREPARES`, its
//! default), so `execute()` can run several statements, separated by `;`.
//! The server prepares one statement at a time. Here each statement is
//! prepared and run on its own, with its part of the values.
//!
//! Upstream: none

use std::ops::Range;

/// The statements of `sql`: where each one is, without the `;`. Comments
/// and blanks alone are no statement.
pub(super) fn statements(sql: &str, no_backslash_escapes: bool) -> Vec<Range<usize>> {
    let bytes = sql.as_bytes();
    let mut found = Vec::new();
    let mut start = 0;
    let mut has_code = false;
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let rest = &bytes[at..];
        at += match byte {
            b';' => {
                if has_code {
                    found.push(start..at);
                }
                (start, has_code) = (at + 1, false);
                1
            }
            b'\'' | b'"' | b'`' => {
                has_code = true;
                quoted(rest, byte != b'`' && !no_backslash_escapes)
            }
            b'#' => line(rest),
            b'-' if is_dash_comment(rest) => line(rest),
            b'/' if rest.starts_with(b"/*") => {
                // The server runs what is in `/*! */`, and `MariaDB` in
                // `/*M! */`.
                has_code |= rest[2..].starts_with(b"!") || rest[2..].starts_with(b"M!");
                let end = rest[2..].windows(2).position(|end| end == b"*/");
                end.map_or(rest.len(), |end| end + 4)
            }
            _ => {
                has_code |= !byte.is_ascii_whitespace();
                1
            }
        };
    }
    if has_code {
        found.push(start..bytes.len());
    }
    found
}

/// `--` starts a comment only before a blank, a control character or the
/// end.
fn is_dash_comment(text: &[u8]) -> bool {
    text.starts_with(b"--")
        && text
            .get(2)
            .is_none_or(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control())
}

/// The length of a line.
fn line(text: &[u8]) -> usize {
    text.iter()
        .position(|byte| *byte == b'\n')
        .unwrap_or(text.len())
}

/// The length of a quoted text. A doubled quote reads as two texts.
fn quoted(text: &[u8], escapes: bool) -> usize {
    let mut at = 1;
    while let Some(byte) = text.get(at) {
        match byte {
            b'\\' if escapes => at += 2,
            byte if *byte == text[0] => return at + 1,
            _ => at += 1,
        }
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits() {
        let cases: [(&str, &[&str]); 12] = [
            ("", &[]),
            (" ; -- a;\n # b;\n/* c; */", &[]),
            ("SELECT 1", &["SELECT 1"]),
            ("SELECT 1; ", &["SELECT 1"]),
            ("a;b", &["a", "b"]),
            ("a ';' \";\" `;`; b", &["a ';' \";\" `;`", " b"]),
            (r"a '\';'; b", &[r"a '\';'", " b"]),
            ("a ''';'; b", &["a ''';'", " b"]),
            ("a `\\`; b", &["a `\\`", " b"]),
            ("a -- ;\n; b --;", &["a -- ;\n", " b --"]),
            ("a /* ; */; /*! b; */", &["a /* ; */", " /*! b; */"]),
            ("a /* ;", &["a /* ;"]),
        ];
        for (sql, expected) in cases {
            let found: Vec<&str> = statements(sql, false)
                .into_iter()
                .map(|range| &sql[range])
                .collect();
            assert_eq!(expected, found, "{sql}");
        }
    }

    #[test]
    fn a_backslash_can_be_a_character() {
        assert_eq!(2, statements(r"a '\'; b", true).len());
        assert_eq!(1, statements(r"a '\'; b", false).len());
    }
}
