//! Port of Doctrine\DBAL\Types\TypeProvider.php: the types of a
//! connection, by name.
//!
//! PHP's interface extends `Traversable`; here [`TypeProvider::types`]
//! gives the iterator.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Types/TypeProvider.php

use std::fmt;
use std::sync::Arc;

use super::{Type, TypeRegistry, TypesException};

/// The names and types a provider yields. A type that cannot be made is an
/// error at its place.
pub type TypeIterator<'a> =
    Box<dyn Iterator<Item = Result<(String, Arc<dyn Type>), TypesException>> + 'a>;

/// Provides the [`Type`] instances available to a connection, keyed by
/// type name.
///
/// Iterating over a provider yields every type it knows about.
/// Implementations are free to resolve types lazily, so iteration may
/// instantiate them.
pub trait TypeProvider: Send + Sync + fmt::Debug {
    /// Finds a type by the given name.
    fn get(&self, name: &str) -> Result<Arc<dyn Type>, TypesException>;

    /// Checks if there is a type of the given name.
    fn has(&self, name: &str) -> bool;

    /// `getIterator()`.
    fn types(&self) -> TypeIterator<'_>;

    /// `$this instanceof TypeRegistry`.
    fn as_type_registry(&self) -> Option<&TypeRegistry> {
        None
    }
}

/// A `?TypeProvider` property of a schema object: equal when it is the
/// same provider.
#[derive(Debug, Clone, Default)]
pub(crate) struct TypeProviderProperty(pub(crate) Option<Arc<dyn TypeProvider>>);

impl PartialEq for TypeProviderProperty {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl Eq for TypeProviderProperty {}
