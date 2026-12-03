//! The placeholders of a statement as `sp_prepexec` takes them: ODBC turns
//! each `?` outside literals, quoted names and comments into `@P1`,
//! `@P2`...; PDO first turns each `:name` into a `?` (one name used twice
//! is one value).
//!
//! Upstream: none

use crate::sql::{Parser, Visitor};

/// The SQL with `@Pn` placeholders, the number of each `:name`, and the
/// number of placeholders.
#[derive(Debug, Default)]
pub(crate) struct Converted {
    /// The SQL as sent.
    pub sql: String,
    /// The placeholder of each name (PDO only).
    pub names: Vec<(Vec<u8>, usize)>,
    /// The number of placeholders.
    pub count: usize,
}

struct Scanner {
    sql: Vec<u8>,
    names: Vec<(Vec<u8>, usize)>,
    count: usize,
    /// Whether `:name` is a placeholder (PDO) or SQL text (ODBC).
    named: bool,
}

impl Visitor for Scanner {
    type Error = std::convert::Infallible;

    fn accept_positional_parameter(&mut self, _sql: &[u8]) -> Result<(), Self::Error> {
        self.count += 1;
        self.sql
            .extend_from_slice(format!("@P{}", self.count).as_bytes());
        Ok(())
    }

    fn accept_named_parameter(&mut self, sql: &[u8]) -> Result<(), Self::Error> {
        if !self.named {
            self.sql.extend_from_slice(sql);
            return Ok(());
        }
        let index = if let Some((_, index)) = self.names.iter().find(|(name, _)| name == sql) {
            *index
        } else {
            self.count += 1;
            self.names.push((sql.to_vec(), self.count));
            self.count
        };
        self.sql.extend_from_slice(format!("@P{index}").as_bytes());
        Ok(())
    }

    fn accept_other(&mut self, sql: &[u8]) -> Result<(), Self::Error> {
        self.sql.extend_from_slice(sql);
        Ok(())
    }
}

/// Converts the placeholders of the SQL (`named`: PDO's `:name` too).
pub(crate) fn convert(sql: &str, named: bool) -> Converted {
    let mut scanner = Scanner {
        sql: Vec::with_capacity(sql.len()),
        names: Vec::new(),
        count: 0,
        named,
    };
    let Ok(()) = Parser::new(false).parse(sql.as_bytes(), &mut scanner);
    Converted {
        // Only ASCII placeholders are replaced in UTF-8 text.
        sql: String::from_utf8(scanner.sql).unwrap_or_else(|_| sql.to_owned()),
        names: scanner.names,
        count: scanner.count,
    }
}

#[cfg(test)]
mod tests {
    use super::convert;

    #[test]
    fn converts_placeholders() {
        let converted = convert("SELECT ?, '?', [a?], ? -- ?", false);
        assert_eq!(converted.sql, "SELECT @P1, '?', [a?], @P2 -- ?");
        assert_eq!(converted.count, 2);
        assert_eq!(convert("SELECT :a", false).sql, "SELECT :a");
        let named = convert("SELECT :a, :b, :a", true);
        assert_eq!(named.sql, "SELECT @P1, @P2, @P1");
        assert_eq!(named.count, 2);
    }
}
