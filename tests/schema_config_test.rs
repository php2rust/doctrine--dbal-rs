//! Port of tests/Schema/SchemaConfigTest.php.
//!
//! Upstream: doctrine/dbal tests/Schema/SchemaConfigTest.php

use std::sync::Arc;

use php2rust_doctrine_dbal::schema::SchemaConfig;
use php2rust_doctrine_dbal::types::TypeProvider;
use types_support::InMemoryTypeProvider;

use crate::types_support;

#[test]
fn testSetTypeProviderReplacesRegistry() {
    let mut config = SchemaConfig::new();
    let registry: Arc<dyn TypeProvider> = Arc::new(InMemoryTypeProvider::new([]));

    assert!(config.get_type_provider().is_none());

    config.set_type_provider(Arc::clone(&registry));

    assert!(Arc::ptr_eq(&registry, &config.get_type_provider().unwrap()));
}
