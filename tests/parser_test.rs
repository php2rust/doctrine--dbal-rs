//! ParserTest.php at doctrine/dbal c435cd7ea33e17d2a89288caf994cf3d4549b879.
//! Names and assertions are PHPUnit's; the provider rows are upstream's,
//! recorded by running its providers (tests/data/php.json).
//!
//! Upstream: doctrine/dbal tests/SQL/ParserTest.php

use std::convert::Infallible;

use common::{bool, bytes, provider};
use php2rust_doctrine_dbal::sql::{Parser, Visitor};

use crate::common;

/// The test class is the visitor: parameters are kept as `{%s}`.
#[derive(Default)]
struct ParserTest {
    result: Vec<u8>,
}

impl Visitor for ParserTest {
    type Error = Infallible;

    fn accept_positional_parameter(&mut self, sql: &[u8]) -> Result<(), Infallible> {
        self.result.push(b'{');
        self.result.extend_from_slice(sql);
        self.result.push(b'}');
        Ok(())
    }

    fn accept_named_parameter(&mut self, sql: &[u8]) -> Result<(), Infallible> {
        self.result.push(b'{');
        self.result.extend_from_slice(sql);
        self.result.push(b'}');
        Ok(())
    }

    fn accept_other(&mut self, sql: &[u8]) -> Result<(), Infallible> {
        self.result.extend_from_slice(sql);
        Ok(())
    }
}

fn assert_parsed(my_sql_string_escaping: bool, sql: &[u8], expected: &[u8], name: &str) {
    let mut test = ParserTest::default();
    let Ok(()) = Parser::new(my_sql_string_escaping).parse(sql, &mut test);
    assert_eq!(
        String::from_utf8_lossy(&test.result),
        String::from_utf8_lossy(expected),
        "{name}"
    );
}

fn rows(method: &str, expected: usize) -> Vec<(String, Vec<serde_json::Value>)> {
    let rows = provider("SQL/ParserTest", method);
    assert_eq!(rows.len(), expected, "{method} rows");
    rows
}

#[test]
fn testStatementsWithParameters() {
    for (name, args) in rows("testStatementsWithParameters", 72) {
        assert_parsed(bool(&args[0]), &bytes(&args[1]), &bytes(&args[2]), &name);
    }
}

#[test]
fn testStatementsWithoutParameters() {
    for (name, args) in rows("testStatementsWithoutParameters", 20) {
        let sql = bytes(&args[1]);
        assert_parsed(bool(&args[0]), &sql, &sql, &name);
    }
}

#[test]
fn testAnsiEscaping() {
    for (name, args) in rows("testAnsiEscaping", 2) {
        assert_parsed(false, &bytes(&args[0]), &bytes(&args[1]), &name);
    }
}

#[test]
fn testMySQLEscaping() {
    for (name, args) in rows("testMySQLEscaping", 2) {
        assert_parsed(true, &bytes(&args[0]), &bytes(&args[1]), &name);
    }
}

/// `getLargeStatements()`: the rows, and their names.
fn large_statements() -> Vec<(String, String, String)> {
    let row = |name: &str, sql: String, expected: String| (name.to_owned(), sql, expected);
    let mut rows = Vec::new();

    let unterminated_comment = format!("/* {}", "a*b ".repeat(1000));
    rows.push(row(
        "Unterminated multi-line comment",
        format!("{unterminated_comment}FROM foo WHERE bar = ? AND baz = :baz"),
        format!("{unterminated_comment}FROM foo WHERE bar = {{?}} AND baz = {{:baz}}"),
    ));

    let comment = format!("/*{}\n */", "\n * ? :note".repeat(20000));
    rows.push(row(
        "Multi-line comment with many asterisks",
        format!("{comment} SELECT ?"),
        format!("{comment} SELECT {{?}}"),
    ));

    let comments = format!(
        "/*{}\n */\nCREATE TABLE foo (bar INT);\n",
        "\n * note".repeat(220)
    )
    .repeat(30);
    rows.push(row(
        "Adjacent multi-line comments",
        format!("{comments}SELECT :bar"),
        format!("{comments}SELECT {{:bar}}"),
    ));

    let identifier = format!("[{}]", "x".repeat(65536));
    rows.push(row(
        "Bracket identifier",
        format!("SELECT {identifier} FROM foo WHERE bar = ?"),
        format!("SELECT {identifier} FROM foo WHERE bar = {{?}}"),
    ));

    let identifiers = format!("[{}]", "x".repeat(1024)).repeat(64);
    rows.push(row(
        "Adjacent bracket identifiers",
        format!("SELECT {identifiers} FROM foo WHERE bar = ?"),
        format!("SELECT {identifiers} FROM foo WHERE bar = {{?}}"),
    ));

    for count in [62, 63, 64, 65, 66, 128, 129] {
        let tokens = "`foo`".repeat(count);
        rows.push(row(
            &format!("Parameter after {count} tokens"),
            format!("{tokens}? {tokens}:bar"),
            format!("{tokens}{{?}} {tokens}{{:bar}}"),
        ));
    }

    let columns = "`foo`, ".repeat(1_048_576);
    rows.push(row(
        "Multi-megabyte statement",
        format!("SELECT {columns}? FROM foo"),
        format!("SELECT {columns}{{?}} FROM foo"),
    ));
    rows
}

/// `getLargeMySQLStatements()`.
fn large_my_sql_statements() -> [(&'static str, String, String); 2] {
    let literal = |quote: char| {
        format!(
            "{quote}{}{quote}",
            format!("{}\\{quote}", "x".repeat(62)).repeat(2048)
        )
    };
    let single_quoted = literal('\'');
    let double_quoted = literal('"');
    let literals = vec![format!("'{}'", "lorem \\' ipsum \\\\ dolor ".repeat(48)); 64].join(", ");
    [
        (
            "String literals",
            format!(
                "SELECT {single_quoted}, {double_quoted} FROM foo WHERE bar = ? AND baz = :baz"
            ),
            format!(
                "SELECT {single_quoted}, {double_quoted} FROM foo WHERE bar = {{?}} AND baz = {{:baz}}"
            ),
        ),
        (
            "Adjacent string literals",
            format!("SELECT {literals} FROM foo WHERE bar = ?"),
            format!("SELECT {literals} FROM foo WHERE bar = {{?}}"),
        ),
    ]
}

#[test]
fn testLargeStatements() {
    for (name, sql, expected) in large_statements() {
        for (mode, my_sql_string_escaping) in [("ANSI", false), ("MySQL", true)] {
            assert_parsed(
                my_sql_string_escaping,
                sql.as_bytes(),
                expected.as_bytes(),
                &format!("{mode}: {name}"),
            );
        }
    }
    for (name, sql, expected) in large_my_sql_statements() {
        assert_parsed(
            true,
            sql.as_bytes(),
            expected.as_bytes(),
            &format!("MySQL: {name}"),
        );
    }
}
