//! Port of tests/Types/TypeTest.php (and its fixture TypeWithConstructor.php) at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/TypeTest.php tests/Types/TypeWithConstructor.php

use std::sync::{Arc, LazyLock};

use common::{bytes, provider};
use php2rs_compatibility_tools::value::{PhpArray, PhpString};
use php2rs_doctrine_dbal::exception::Exception;
use php2rs_doctrine_dbal::platforms::AbstractPlatform;
use php2rs_doctrine_dbal::types::{
    Type, TypeArgument, TypeClass, TypeConstructor, TypesException, add_type, get_type, has_type,
    lookup_name,
};

use crate::common;

/// `TypeWithConstructor`: a type whose constructor requires an argument.
#[derive(Debug)]
pub(crate) struct TypeWithConstructor {
    #[allow(dead_code, reason = "the fixture's public property")]
    requirement: bool,
}

impl TypeWithConstructor {
    pub(crate) const CLASS: TypeClass = TypeClass {
        name: "Doctrine\\DBAL\\Tests\\Types\\TypeWithConstructor",
        constructor: TypeConstructor::RequiredParameters,
    };
}

impl Type for TypeWithConstructor {
    fn class(&self) -> &'static str {
        "Doctrine\\DBAL\\Tests\\Types\\TypeWithConstructor"
    }

    fn get_sql_declaration(
        &self,
        _column: &PhpArray,
        _platform: &dyn AbstractPlatform,
    ) -> Result<PhpString, Exception> {
        Ok(PhpString::default())
    }
}

fn default_types() -> Vec<String> {
    let rows = provider("Types/TypeTest", "testDefaultTypesAreRegistered");
    rows.into_iter()
        .map(|(_, args)| String::from_utf8(bytes(&args[0])).unwrap())
        .collect()
}

#[test]
fn testDefaultTypesAreRegistered() {
    let names = default_types();
    assert_eq!(names.len(), 31);
    assert_eq!(names, php2rs_doctrine_dbal::types::Types::ALL);
    for name in names {
        assert!(has_type(&name), "{name}");
    }
}

#[test]
fn testDefaultTypesReverseLookup() {
    let rows = provider("Types/TypeTest", "testDefaultTypesReverseLookup");
    assert_eq!(rows.len(), 31);
    for (_, args) in rows {
        let name = String::from_utf8(bytes(&args[0])).unwrap();
        let type_ = get_type(&name).unwrap();
        assert_eq!(lookup_name(&type_).unwrap(), name);
    }
}

/// Upstream's tests share the global registry and run in order: this call
/// comes before [`testAddTypeInstance`] registers the name.
static REQUIRES_ARGUMENTS: LazyLock<Result<(), TypesException>> =
    LazyLock::new(|| add_type("some_type", TypeArgument::Class(TypeWithConstructor::CLASS)));

#[test]
fn testAddTypeWhenTypeRequiresArguments() {
    let error = LazyLock::force(&REQUIRES_ARGUMENTS).as_ref().unwrap_err();

    assert!(matches!(
        error,
        TypesException::TypeArgumentCountError { .. }
    ));
    assert_eq!(
        error.message(),
        "Cannot register type \"some_type\" by class \"Doctrine\\DBAL\\Tests\\Types\\TypeWithConstructor\": its constructor has required parameters. Pass an instance."
    );
}

#[test]
fn testAddTypeInstance() {
    LazyLock::force(&REQUIRES_ARGUMENTS);
    assert!(!has_type("some_type"));
    add_type(
        "some_type",
        TypeArgument::Instance(Arc::new(TypeWithConstructor { requirement: true })),
    )
    .unwrap();
    assert!(has_type("some_type"));
}
