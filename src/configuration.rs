//! Port of Doctrine\DBAL\Configuration.php: what the connection reads of
//! it, the result cache (a PSR-6 pool, compared by identity) and the
//! driver middlewares (compared by identity) and the schema manager
//! factory (compared by identity) and the type provider (compared by
//! identity). The schema
//! assets filter is a `Fn(&str) -> bool` (PHP's callable takes the asset
//! name); configurations compare it by identity. The filter sits behind a
//! lock, so `setSchemaAssetsFilter()` works on the configuration that a
//! connection owns, as on PHP's shared object.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Configuration.php

use std::fmt;
use std::sync::{Arc, PoisonError, RwLock};

use crate::Exception;
use crate::cache::CacheItemPool;
use crate::driver::middleware::Middleware;
use crate::schema::SchemaManagerFactory;
use crate::types::{self, TypeProvider};

/// The callable that filters schema assets by name.
pub type SchemaAssetsFilter = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// Configuration container for the Doctrine DBAL.
pub struct Configuration {
    /// The default auto-commit mode for connections.
    auto_commit: bool,
    // Slice SchemaManager: the callable to use to filter schema assets.
    schema_assets_filter: RwLock<SchemaAssetsFilter>,
    /// The cache driver implementation that is used for query result
    /// caching.
    result_cache: Option<Arc<dyn CacheItemPool>>,
    /// The driver middlewares, in the order `DriverManager` applies them.
    middlewares: Vec<Arc<dyn Middleware>>,
    /// The factory of the connection's schema managers (the default one
    /// without it).
    schema_manager_factory: Option<Arc<dyn SchemaManagerFactory>>,
    /// The types of the connection (the global registry without it).
    type_provider: Option<Arc<dyn TypeProvider>>,
}

impl fmt::Debug for Configuration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Configuration")
            .field("auto_commit", &self.auto_commit)
            .finish_non_exhaustive()
    }
}

impl Clone for Configuration {
    fn clone(&self) -> Self {
        Self {
            auto_commit: self.auto_commit,
            schema_assets_filter: RwLock::new(self.get_schema_assets_filter()),
            result_cache: self.result_cache.clone(),
            middlewares: self.middlewares.clone(),
            schema_manager_factory: self.schema_manager_factory.clone(),
            type_provider: self.type_provider.clone(),
        }
    }
}

impl PartialEq for Configuration {
    fn eq(&self, other: &Self) -> bool {
        self.auto_commit == other.auto_commit
            && Arc::ptr_eq(
                &self.get_schema_assets_filter(),
                &other.get_schema_assets_filter(),
            )
            && match (&self.result_cache, &other.result_cache) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
            && self.middlewares.len() == other.middlewares.len()
            && self
                .middlewares
                .iter()
                .zip(&other.middlewares)
                .all(|(a, b)| Arc::ptr_eq(a, b))
            && match (&self.schema_manager_factory, &other.schema_manager_factory) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
            && Arc::ptr_eq(&self.get_type_provider(), &other.get_type_provider())
    }
}

impl Eq for Configuration {}

impl Default for Configuration {
    fn default() -> Self {
        Self::new()
    }
}

impl Configuration {
    pub fn new() -> Self {
        Self {
            auto_commit: true,
            schema_assets_filter: RwLock::new(Arc::new(|_| true)),
            result_cache: None,
            middlewares: Vec::new(),
            schema_manager_factory: None,
            type_provider: None,
        }
    }

    /// Gets the cache driver implementation that is used for query result
    /// caching.
    pub fn get_result_cache(&self) -> Option<&Arc<dyn CacheItemPool>> {
        self.result_cache.as_ref()
    }

    /// Sets the cache driver implementation that is used for query result
    /// caching.
    pub fn set_result_cache(&mut self, cache: Arc<dyn CacheItemPool>) {
        self.result_cache = Some(cache);
    }

    /// `setMiddlewares(array $middlewares)`.
    pub fn set_middlewares(&mut self, middlewares: Vec<Arc<dyn Middleware>>) -> &mut Self {
        self.middlewares = middlewares;
        self
    }

    /// `getMiddlewares()`.
    pub fn get_middlewares(&self) -> &[Arc<dyn Middleware>] {
        &self.middlewares
    }

    /// `getSchemaManagerFactory()`.
    pub fn get_schema_manager_factory(&self) -> Option<&Arc<dyn SchemaManagerFactory>> {
        self.schema_manager_factory.as_ref()
    }

    /// `setSchemaManagerFactory($schemaManagerFactory)`.
    pub fn set_schema_manager_factory(
        &mut self,
        schema_manager_factory: Arc<dyn SchemaManagerFactory>,
    ) -> &mut Self {
        self.schema_manager_factory = Some(schema_manager_factory);
        self
    }

    /// `getTypeProvider()`: the global type registry until
    /// [`Self::set_type_provider`] gives another one.
    pub fn get_type_provider(&self) -> Arc<dyn TypeProvider> {
        match &self.type_provider {
            Some(type_provider) => Arc::clone(type_provider),
            None => Arc::clone(types::global_type_registry()) as Arc<dyn TypeProvider>,
        }
    }

    /// `setTypeProvider($typeProvider)`.
    pub fn set_type_provider(&mut self, type_provider: Arc<dyn TypeProvider>) -> &mut Self {
        self.type_provider = Some(type_provider);
        self
    }

    // Slice SchemaManager.

    /// Sets the callable to use to filter schema assets.
    #[expect(
        clippy::disallowed_methods,
        reason = "a panic while the filter is swapped leaves a whole Arc: PHP has no locks to poison"
    )]
    pub fn set_schema_assets_filter(&self, schema_assets_filter: SchemaAssetsFilter) {
        *self
            .schema_assets_filter
            .write()
            .unwrap_or_else(PoisonError::into_inner) = schema_assets_filter;
    }

    /// Returns the callable to use to filter schema assets.
    #[expect(
        clippy::disallowed_methods,
        reason = "a panic while the filter is swapped leaves a whole Arc: PHP has no locks to poison"
    )]
    pub fn get_schema_assets_filter(&self) -> SchemaAssetsFilter {
        Arc::clone(
            &self
                .schema_assets_filter
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    /// Sets the default auto-commit mode for connections.
    ///
    /// If a connection is in auto-commit mode, then all its SQL statements
    /// will be executed and committed as individual transactions.
    /// Otherwise, its SQL statements are grouped into transactions that are
    /// terminated by a call to either the method commit or the method
    /// rollback. By default, new connections are in auto-commit mode.
    pub fn set_auto_commit(&mut self, auto_commit: bool) {
        self.auto_commit = auto_commit;
    }

    /// Returns the default auto-commit mode for connections.
    pub fn get_auto_commit(&self) -> bool {
        self.auto_commit
    }

    #[expect(
        clippy::unused_self,
        reason = "an instance method in PHP; callers keep its call shape"
    )]
    pub fn get_disable_type_comments(&self) -> bool {
        true
    }

    pub fn set_disable_type_comments(
        &mut self,
        disable_type_comments: bool,
    ) -> Result<&mut Self, Exception> {
        if !disable_type_comments {
            return Err(Exception::invalid_argument(
                "Column comments cannot be enabled anymore.",
            ));
        }
        Ok(self)
    }
}
