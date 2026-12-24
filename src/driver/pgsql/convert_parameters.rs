//! `Doctrine\DBAL\Driver\PgSQL\ConvertParameters`: turns `?` and
//! `:name` into `$1`, `$2`... and maps each parameter to its position.
//!
//! `@internal`. The SQL is bytes, as the parser gives it.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PgSQL/ConvertParameters.php

use std::convert::Infallible;

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::Key;

use crate::sql::Visitor;

/// `final class ConvertParameters implements Visitor`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConvertParameters {
    buffer: Vec<Vec<u8>>,
    /// `array<array-key, int>`, in insertion order.
    parameter_map: Vec<(Key, i64)>,
}

impl ConvertParameters {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `getSQL()`.
    #[must_use]
    pub fn get_sql(&self) -> Vec<u8> {
        self.buffer.concat()
    }

    /// `getParameterMap()`: the position of each parameter.
    #[must_use]
    pub fn get_parameter_map(&self) -> &[(Key, i64)] {
        &self.parameter_map
    }

    /// `count($this->parameterMap) + 1`.
    fn next_position(&self) -> i64 {
        i64::try_from(self.parameter_map.len()).unwrap_or(i64::MAX) + 1
    }

    /// `$this->parameterMap[$key] = $position`: a key that is there keeps
    /// its place.
    fn set(&mut self, key: Key, position: i64) {
        match self.parameter_map.iter_mut().find(|(k, _)| *k == key) {
            Some(entry) => entry.1 = position,
            None => self.parameter_map.push((key, position)),
        }
    }
}

impl Visitor for ConvertParameters {
    type Error = Infallible;

    fn accept_positional_parameter(&mut self, _sql: &[u8]) -> Result<(), Self::Error> {
        let position = self.next_position();
        self.set(Key::Int(position), position);
        self.buffer.push(format!("${position}").into_bytes());
        Ok(())
    }

    fn accept_named_parameter(&mut self, sql: &[u8]) -> Result<(), Self::Error> {
        let position = self.next_position();
        self.set(Key::from(php_value::PhpString::from(sql)), position);
        self.buffer.push(format!("${position}").into_bytes());
        Ok(())
    }

    fn accept_other(&mut self, sql: &[u8]) -> Result<(), Self::Error> {
        self.buffer.push(sql.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use php2rs_compatibility_tools::value::Key;

    use super::ConvertParameters;
    use crate::sql::Parser;

    #[test]
    fn converts_positional_and_named_parameters() {
        let mut visitor = ConvertParameters::new();
        let Ok(()) = Parser::new(false).parse(b"SELECT ?, :a, ':b', :a", &mut visitor);
        assert_eq!(visitor.get_sql(), b"SELECT $1, $2, ':b', $3");
        assert_eq!(
            visitor.get_parameter_map(),
            &[(Key::Int(1), 1), (Key::from(":a"), 3)]
        );
    }
}
