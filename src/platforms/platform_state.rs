//! The state an `AbstractPlatform` keeps between calls (its
//! `$doctrineTypeMapping`, `$_keywords` and `$typeProvider` properties), and the argument
//! types the trait's schema methods take.
//!
//! Upstream: none

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};

use php2rs_compatibility_tools::value::{PhpArray, PhpString, Value};

use super::keywords::KeywordList;
use crate::exception::Exception;
use crate::schema::{ForeignKeyConstraint, Index, UniqueConstraint};
use crate::types::TypeProvider;

/// The mutable part of a platform (PHP's instance properties), shared
/// through `&self` as PHP objects are.
#[derive(Debug, Default)]
pub struct PlatformState {
    type_mapping: Mutex<Option<BTreeMap<String, String>>>,
    keywords: OnceLock<Arc<KeywordList>>,
    type_provider: RwLock<Option<Arc<dyn TypeProvider>>>,
}

impl PlatformState {
    pub fn new() -> Self {
        Self::default()
    }

    /// `$this->doctrineTypeMapping`, initialized by `init` on first use.
    #[expect(
        clippy::disallowed_methods,
        reason = "keeps the state of a lock poisoned by a panic elsewhere, as before: PHP has no locks to poison"
    )]
    pub(crate) fn with_type_mapping<T>(
        &self,
        init: impl FnOnce() -> Result<BTreeMap<String, String>, Exception>,
        f: impl FnOnce(&mut BTreeMap<String, String>) -> T,
    ) -> Result<T, Exception> {
        let mut guard = self
            .type_mapping
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if guard.is_none() {
            *guard = Some(init()?);
        }
        match guard.as_mut() {
            Some(mapping) => Ok(f(mapping)),
            None => Err(Exception::new(Exception::UNSUPPORTED, "type mapping")),
        }
    }

    /// `$this->typeProvider = $typeProvider`.
    #[expect(
        clippy::disallowed_methods,
        reason = "a panic while the provider is swapped leaves a whole Arc: PHP has no locks to poison"
    )]
    pub(crate) fn set_type_provider(&self, type_provider: Arc<dyn TypeProvider>) {
        *self
            .type_provider
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(type_provider);
    }

    /// `$this->typeProvider`.
    #[expect(
        clippy::disallowed_methods,
        reason = "a panic while the provider is swapped leaves a whole Arc: PHP has no locks to poison"
    )]
    pub(crate) fn type_provider(&self) -> Option<Arc<dyn TypeProvider>> {
        self.type_provider
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// `$this->_keywords ??= $create()`.
    pub(crate) fn keywords(&self, create: impl FnOnce() -> KeywordList) -> Arc<KeywordList> {
        Arc::clone(self.keywords.get_or_init(|| Arc::new(create())))
    }
}

/// The `$options` array `_getCreateTableSQL()` takes: the table's options
/// with the keys `buildCreateTableSQL()` adds (`None`: the key is not
/// set).
#[derive(Debug, Clone, Default)]
pub struct CreateTableOptions {
    /// The table's own options (`comment`, `alter`, `without_rowid`, ...).
    pub table: PhpArray,
    /// `primary`: the quoted primary key column names.
    pub primary: Option<Vec<String>>,
    /// `primary_index`.
    pub primary_index: Option<Index>,
    /// `indexes`.
    pub indexes: Option<Vec<Index>>,
    /// `uniqueConstraints`.
    pub unique_constraints: Option<Vec<UniqueConstraint>>,
    /// `foreignKeys`.
    pub foreign_keys: Option<Vec<ForeignKeyConstraint>>,
}

/// A PHP string as UTF-8 text (identifiers and SQL here are `String`s).
pub(crate) fn utf8(s: &PhpString) -> Result<String, Exception> {
    match s.to_str() {
        Some(text) => Ok(text.to_owned()),
        None => Err(Exception::new(
            Exception::UNSUPPORTED,
            "a string that is not UTF-8",
        )),
    }
}

/// `$value` passed to a `string` parameter of `method` under
/// `strict_types`.
pub(crate) fn string_argument(
    value: &Value,
    method: &str,
    position: usize,
    parameter: &str,
) -> Result<String, Exception> {
    match value {
        Value::String(s) => utf8(s),
        other => Err(Exception::new(
            Exception::TYPE_ERROR,
            format!(
                "{method}(): Argument #{position} (${parameter}) must be of type string, {} given",
                other.value_name()
            ),
        )),
    }
}

/// `'...' . $value`: the string conversion of a value concatenated into
/// SQL.
pub(crate) fn concat_value(value: &Value) -> Result<String, Exception> {
    match value.to_php_string_or_stringable() {
        Some(s) => utf8(&s),
        None => Err(Exception::new(
            Exception::UNSUPPORTED,
            format!("string conversion of {}", value.debug_type()),
        )),
    }
}
