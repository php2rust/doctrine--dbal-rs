//! Port of tests/ConfigurationTest.php.
//!
//! Upstream: doctrine/dbal tests/ConfigurationTest.php

use std::sync::Arc;

use php2rust_doctrine_dbal::Configuration;
use php2rust_doctrine_dbal::types::{TypeProvider, TypeRegistry, get_type_registry};
use types_support::InMemoryTypeProvider;

use crate::types_support;

fn same(a: &Arc<dyn TypeProvider>, b: &Arc<dyn TypeProvider>) -> bool {
    std::ptr::addr_eq(Arc::as_ptr(a), Arc::as_ptr(b))
}

fn set_up() -> Configuration {
    Configuration::new()
}

/// Tests that the default auto-commit mode for connections can be
/// retrieved from the configuration container.
#[test]
fn testReturnsDefaultConnectionAutoCommitMode() {
    assert!(set_up().get_auto_commit());
}

/// Tests that the default auto-commit mode for connections can be set in
/// the configuration container.
#[test]
fn testSetsDefaultConnectionAutoCommitMode() {
    let mut config = set_up();
    config.set_auto_commit(false);
    assert!(!config.get_auto_commit());
}

#[test]
fn testGetTypeProviderReturnsGlobalRegistryByDefault() {
    let registry: Arc<dyn TypeProvider> = Arc::clone(get_type_registry()) as _;
    assert!(same(&registry, &set_up().get_type_provider()));
}

#[test]
fn testSetTypeProviderReplacesRegistry() {
    let mut config = set_up();
    let registry: Arc<dyn TypeProvider> = Arc::new(TypeRegistry::new());
    config.set_type_provider(Arc::clone(&registry));

    assert!(same(&registry, &config.get_type_provider()));
}

#[test]
fn testSetTypeProviderReturnsSelf() {
    let mut config = set_up();
    let expected: *const Configuration = &raw const config;
    let actual: *const Configuration = config.set_type_provider(Arc::new(TypeRegistry::new()));
    assert!(std::ptr::eq(expected, actual));
}

#[test]
fn testAnyTypeProviderImplementationIsAccepted() {
    let mut config = set_up();
    // A hand-written registry is enough: TypeRegistry is what makes the registry substitutable.
    let provider: Arc<dyn TypeProvider> = Arc::new(InMemoryTypeProvider::new([]));
    config.set_type_provider(Arc::clone(&provider));

    assert!(same(&provider, &config.get_type_provider()));
}
