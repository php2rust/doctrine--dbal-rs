//! `Doctrine\DBAL\Driver\PgSQL\Result`, over PHP's `PgSql\Result`: the
//! rows are on the client; a fetch moves the row pointer, while
//! `pg_fetch_all()` and `pg_fetch_all_columns()` read all the rows from
//! the first one.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/PgSQL/Result.php

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Value};

use super::exception;
use crate::Exception;
use crate::driver::Result as DriverResult;
use crate::driver::pdo_pgsql::libpq::PgResult;

/// `pg_field_type()`: the name of a built-in type the driver maps (the
/// others stay strings, whatever their name).
fn type_name(oid: u32) -> &'static str {
    match oid {
        16 => "bool",
        17 => "bytea",
        20 => "int8",
        21 => "int2",
        23 => "int4",
        700 => "float4",
        701 => "float8",
        _ => "",
    }
}

/// `hex2bin(substr($value, 2))`: `false` when the hex is not valid.
fn hex2bin(hex: &[u8]) -> Value {
    if !hex.len().is_multiple_of(2) {
        return Value::Bool(false);
    }
    let digit = |c: u8| char::from(c).to_digit(16);
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    for &[high, low] in hex.as_chunks::<2>().0 {
        let (Some(high), Some(low)) = (digit(high), digit(low)) else {
            return Value::Bool(false);
        };
        bytes.extend(u8::try_from(high * 16 + low));
    }
    Value::String(PhpString::from(bytes))
}

/// `mapType($postgresType, $value)`.
fn map_type(oid: u32, value: Option<&Vec<u8>>) -> std::result::Result<Value, Exception> {
    let Some(value) = value else {
        return Ok(Value::Null);
    };
    let text = || Value::String(PhpString::from(value.as_slice()));
    Ok(match type_name(oid) {
        "bool" => match value.as_slice() {
            b"t" => Value::Bool(true),
            b"f" => Value::Bool(false),
            _ => return Err(exception::unexpected_value(value, "bool")),
        },
        "bytea" => hex2bin(value.get(2..).unwrap_or_default()),
        "float4" | "float8" => Value::Float(php_value::numeric::float_cast(&text())),
        "int2" | "int4" | "int8" => Value::Int(php_value::numeric::int_cast(&text())),
        _ => text(),
    })
}

/// `Doctrine\DBAL\Driver\PgSQL\Result`.
pub(super) struct Result {
    /// The result and its row pointer; `None` once it is freed.
    result: Option<(PgResult, usize)>,
}

impl Result {
    pub(super) fn new(result: PgResult) -> Self {
        Self {
            result: Some((result, 0)),
        }
    }

    /// `pg_fetch_row()`: the next row, or `None` (`false`).
    fn next_row(&mut self) -> Option<(&PgResult, usize)> {
        let (result, pointer) = self.result.as_mut()?;
        if *pointer >= result.rows.len() {
            return None;
        }
        *pointer += 1;
        Some((&*result, *pointer - 1))
    }
}

/// `mapNumericRow()`.
fn numeric_row(result: &PgResult, row: usize) -> std::result::Result<PhpArray, Exception> {
    let mut values = Vec::new();
    for (field, value) in result.fields.iter().zip(&result.rows[row]) {
        values.push(map_type(field.type_oid, value.as_ref())?);
    }
    Ok(PhpArray::list(values))
}

/// `pg_fetch_assoc()` and `mapAssociativeRow()`: a later column of the
/// same name wins, and its type maps every value of that name.
fn associative_row(result: &PgResult, row: usize) -> std::result::Result<PhpArray, Exception> {
    let mut texts: Vec<(&[u8], Option<&Vec<u8>>)> = Vec::new();
    let mut types: Vec<(&[u8], u32)> = Vec::new();
    for (field, value) in result.fields.iter().zip(&result.rows[row]) {
        match texts.iter_mut().find(|(name, _)| *name == field.name) {
            Some(entry) => entry.1 = value.as_ref(),
            None => texts.push((&field.name, value.as_ref())),
        }
        match types.iter_mut().find(|(name, _)| *name == field.name) {
            Some(entry) => entry.1 = field.type_oid,
            None => types.push((&field.name, field.type_oid)),
        }
    }
    let mut array = PhpArray::new();
    for (name, value) in texts {
        let oid = types
            .iter()
            .find(|(known, _)| *known == name)
            .map_or(0, |(_, oid)| *oid);
        array.insert(Key::from(PhpString::from(name)), map_type(oid, value)?);
    }
    Ok(array)
}

impl DriverResult for Result {
    fn fetch_numeric(&mut self) -> std::result::Result<Option<PhpArray>, Exception> {
        match self.next_row() {
            Some((result, row)) => numeric_row(result, row).map(Some),
            None => Ok(None),
        }
    }

    fn fetch_associative(&mut self) -> std::result::Result<Option<PhpArray>, Exception> {
        match self.next_row() {
            Some((result, row)) => associative_row(result, row).map(Some),
            None => Ok(None),
        }
    }

    fn fetch_all_numeric(&mut self) -> std::result::Result<Vec<PhpArray>, Exception> {
        let Some((result, _)) = &self.result else {
            return Ok(Vec::new());
        };
        (0..result.rows.len())
            .map(|row| numeric_row(result, row))
            .collect()
    }

    fn fetch_all_associative(&mut self) -> std::result::Result<Vec<PhpArray>, Exception> {
        let Some((result, _)) = &self.result else {
            return Ok(Vec::new());
        };
        (0..result.rows.len())
            .map(|row| associative_row(result, row))
            .collect()
    }

    fn fetch_first_column(&mut self) -> std::result::Result<Vec<Value>, Exception> {
        let Some((result, _)) = &self.result else {
            return Ok(Vec::new());
        };
        let Some(field) = result.fields.first() else {
            return Err(Exception::new(
                Exception::VALUE_ERROR,
                "pg_field_type(): Argument #2 ($field) must be less than the number of fields for this result set",
            ));
        };
        result
            .rows
            .iter()
            .map(|row| map_type(field.type_oid, row.first().and_then(Option::as_ref)))
            .collect()
    }

    fn row_count(&self) -> std::result::Result<i64, Exception> {
        // pg_affected_rows(): atoi(PQcmdTuples()).
        Ok(self.result.as_ref().map_or(0, |(result, _)| {
            result.cmd_tuples().parse::<i64>().unwrap_or(0)
        }))
    }

    fn column_count(&self) -> std::result::Result<usize, Exception> {
        Ok(self
            .result
            .as_ref()
            .map_or(0, |(result, _)| result.fields.len()))
    }

    fn get_column_name(&self, index: i64) -> Option<std::result::Result<PhpString, Exception>> {
        let name = self.result.as_ref().and_then(|(result, _)| {
            usize::try_from(index)
                .ok()
                .and_then(|index| result.fields.get(index))
        });
        Some(
            name.map(|field| PhpString::from(field.name.as_slice()))
                .ok_or_else(|| Exception::invalid_column_index(index, None)),
        )
    }

    fn free(&mut self) {
        self.result = None;
    }

    fn class(&self) -> &'static str {
        "Doctrine\\DBAL\\Driver\\PgSQL\\Result"
    }
}

#[cfg(test)]
mod tests {
    use php2rs_compatibility_tools::value::Value;

    use super::{hex2bin, map_type};

    #[test]
    fn maps_types_as_the_driver() {
        let text = |s: &str| s.as_bytes().to_vec();
        assert_eq!(map_type(16, Some(&text("t"))).unwrap(), Value::Bool(true));
        assert_eq!(
            map_type(701, Some(&text("NaN"))).unwrap(),
            Value::Float(0.0)
        );
        assert_eq!(map_type(20, Some(&text("42"))).unwrap(), Value::Int(42));
        assert_eq!(map_type(25, None).unwrap(), Value::Null);
        assert!(map_type(16, Some(&text("x"))).is_err());
        assert_eq!(hex2bin(b"6869"), Value::from("hi"));
        assert_eq!(hex2bin(b"6"), Value::Bool(false));
    }
}
