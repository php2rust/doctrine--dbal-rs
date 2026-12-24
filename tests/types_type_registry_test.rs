//! Port of tests/Types/TypeRegistryTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/TypeRegistryTest.php tests/Types/CountingContainer.php

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use php2rs_compatibility_tools::value::object::StdClass;
use php2rs_compatibility_tools::value::{PhpArray, Thrown, Value};
use php2rs_doctrine_dbal::schema::TypeObject;
use php2rs_doctrine_dbal::types::{
    BinaryType, BlobType, StringType, TextType, Type, TypeClass, TypeConstructor, TypeIterator,
    TypeRegistry, Types, TypesException, get_type_registry,
};
use psr_container::{ContainerInterface, Throwable};
use symfony_service_contracts::ServiceProviderInterface;

use crate::types_type_test::TypeWithConstructor;

const TEST_TYPE_NAME: &str = "test";
const OTHER_TEST_TYPE_NAME: &str = "other";

/// `BlobType::class`.
const BLOB_TYPE: TypeClass = TypeClass {
    name: "Doctrine\\DBAL\\Types\\BlobType",
    constructor: TypeConstructor::New(|| Ok(Arc::new(BlobType))),
};

/// `TextType::class`.
const TEXT_TYPE: TypeClass = TypeClass {
    name: "Doctrine\\DBAL\\Types\\TextType",
    constructor: TypeConstructor::New(|| Ok(Arc::new(TextType))),
};

struct Fixture {
    registry: TypeRegistry,
    test_type: Arc<dyn Type>,
    other_test_type: Arc<dyn Type>,
}

fn set_up() -> Fixture {
    let test_type: Arc<dyn Type> = Arc::new(BlobType);
    let other_test_type: Arc<dyn Type> = Arc::new(BinaryType);

    let registry = TypeRegistry::with_types([
        (TEST_TYPE_NAME.to_owned(), Arc::clone(&test_type)),
        (
            OTHER_TEST_TYPE_NAME.to_owned(),
            Arc::clone(&other_test_type),
        ),
    ])
    .unwrap();

    Fixture {
        registry,
        test_type,
        other_test_type,
    }
}

fn text_type() -> Arc<dyn Type> {
    Arc::new(TextType)
}

#[test]
fn testGet() {
    let f = set_up();
    assert!(Arc::ptr_eq(
        &f.test_type,
        &f.registry.get(TEST_TYPE_NAME).unwrap()
    ));
    assert!(Arc::ptr_eq(
        &f.other_test_type,
        &f.registry.get(OTHER_TEST_TYPE_NAME).unwrap()
    ));

    assert!(f.registry.get("unknown").is_err());
}

#[test]
fn testGetReturnsSameInstances() {
    let f = set_up();
    for (name, message) in [
        (Types::DATE_MUTABLE, "Built-in type"),
        (TEST_TYPE_NAME, "Custom type"),
    ] {
        assert!(
            Arc::ptr_eq(
                &f.registry.get(name).unwrap(),
                &f.registry.get(name).unwrap()
            ),
            "{message}"
        );
    }
}

#[test]
fn testLookupName() {
    let f = set_up();
    assert_eq!(
        f.registry.lookup_name(&f.test_type).unwrap(),
        TEST_TYPE_NAME
    );
    assert_eq!(
        f.registry.lookup_name(&f.other_test_type).unwrap(),
        OTHER_TEST_TYPE_NAME
    );

    assert!(matches!(
        f.registry.lookup_name(&text_type()),
        Err(TypesException::TypeNotRegistered(_))
    ));
}

#[test]
fn testHas() {
    let f = set_up();
    assert!(f.registry.has(Types::DATE_MUTABLE));
    assert!(f.registry.has(TEST_TYPE_NAME));
    assert!(f.registry.has(OTHER_TEST_TYPE_NAME));
    assert!(!f.registry.has("unknown"));
}

#[test]
fn testRegister() {
    let f = set_up();
    let new_type = text_type();

    f.registry.register("some", Arc::clone(&new_type)).unwrap();

    assert!(f.registry.has("some"));
    assert!(Arc::ptr_eq(&new_type, &f.registry.get("some").unwrap()));
}

#[test]
fn testRegisterWithAlreadyRegisteredName() {
    let f = set_up();
    f.registry.register("some", text_type()).unwrap();

    assert!(f.registry.register("some", text_type()).is_err());
}

#[test]
fn testRegisterWithAlreadyRegisteredInstance() {
    let f = set_up();
    let new_type = text_type();

    f.registry.register("type1", Arc::clone(&new_type)).unwrap();
    assert!(f.registry.register("type2", new_type).is_err());
}

#[test]
fn testConstructorWithDuplicateInstance() {
    let new_type = text_type();

    assert!(
        TypeRegistry::with_types([
            ("a".to_owned(), Arc::clone(&new_type)),
            ("b".to_owned(), new_type),
        ])
        .is_err()
    );
}

#[test]
fn testOverride() {
    let f = set_up();
    let base_type = text_type();
    let override_type: Arc<dyn Type> = Arc::new(StringType);

    f.registry.register("some", base_type).unwrap();
    f.registry
        .override_type("some", Arc::clone(&override_type))
        .unwrap();

    assert!(Arc::ptr_eq(
        &override_type,
        &f.registry.get("some").unwrap()
    ));
}

#[test]
fn testOverrideAllowsExistingInstance() {
    let f = set_up();
    let type_ = text_type();

    f.registry.register("some", Arc::clone(&type_)).unwrap();
    f.registry
        .override_type("some", Arc::clone(&type_))
        .unwrap();

    assert!(Arc::ptr_eq(&type_, &f.registry.get("some").unwrap()));
}

#[test]
fn testOverrideWithUnknownType() {
    let f = set_up();
    assert!(f.registry.override_type("unknown", text_type()).is_err());
}

#[test]
fn testOverrideWithAlreadyRegisteredInstance() {
    let f = set_up();
    let new_type = text_type();

    f.registry.register("first", Arc::clone(&new_type)).unwrap();
    f.registry
        .register("second", Arc::new(StringType) as Arc<dyn Type>)
        .unwrap();

    assert!(f.registry.override_type("second", new_type).is_err());
}

/// Port of tests/Types/CountingContainer.php: a simple service provider
/// that records how many times each service is resolved.
#[derive(Default)]
struct CountingContainer {
    services: Vec<(String, Arc<dyn Type>)>,
    resolved: Mutex<BTreeMap<String, usize>>,
}

impl CountingContainer {
    fn new<const N: usize>(services: [(&str, Arc<dyn Type>); N]) -> Arc<Self> {
        Arc::new(Self {
            services: services
                .into_iter()
                .map(|(id, type_)| (id.to_owned(), type_))
                .collect(),
            resolved: Mutex::default(),
        })
    }

    fn resolved(&self) -> BTreeMap<String, usize> {
        self.resolved.lock().unwrap().clone()
    }

    fn service(&self, id: &[u8]) -> Option<&(String, Arc<dyn Type>)> {
        self.services.iter().find(|(name, _)| name.as_bytes() == id)
    }
}

impl ContainerInterface for CountingContainer {
    fn get(&self, id: &[u8]) -> Result<Value, Throwable> {
        let Some((name, type_)) = self.service(id) else {
            return Err(Arc::new(Thrown::new(
                "InvalidArgumentException",
                format!("Service \"{}\" not found.", String::from_utf8_lossy(id)),
                0,
            )));
        };
        *self
            .resolved
            .lock()
            .unwrap()
            .entry(name.clone())
            .or_default() += 1;
        Ok(TypeObject::value(Arc::clone(type_)))
    }

    fn has(&self, id: &[u8]) -> bool {
        self.service(id).is_some()
    }
}

impl ServiceProviderInterface for CountingContainer {
    fn get_provided_services(&self) -> PhpArray {
        self.services
            .iter()
            .map(|(id, type_)| (id.as_str(), Value::from(type_.class())))
            .collect()
    }
}

fn blob_type() -> Arc<dyn Type> {
    Arc::new(BlobType)
}

fn find(types: TypeIterator<'_>, name: &str) -> Option<Arc<dyn Type>> {
    types
        .map(Result::unwrap)
        .find(|(n, _)| n == name)
        .map(|(_, type_)| type_)
}

#[test]
fn testOverrideBuiltinTypeThatWasNeverResolved() {
    let f = set_up();
    let replacement = text_type();

    // The built-in was never instantiated, so it only exists as a class name
    f.registry
        .override_type(Types::STRING, Arc::clone(&replacement))
        .unwrap();

    assert!(Arc::ptr_eq(
        &replacement,
        &f.registry.get(Types::STRING).unwrap()
    ));
    assert_eq!(f.registry.lookup_name(&replacement).unwrap(), Types::STRING);
    assert!(Arc::ptr_eq(
        &replacement,
        &find(f.registry.types(), Types::STRING).unwrap()
    ));
}

#[test]
fn testRegisterBuiltinTypeNameThrows() {
    let f = set_up();
    assert!(f.registry.register(Types::STRING, text_type()).is_err());
}

#[test]
fn testRegisterByClassNameInstantiatesLazily() {
    let f = set_up();
    f.registry.register("lazy", BLOB_TYPE).unwrap();

    // has() reports the type without instantiating it.
    assert!(f.registry.has("lazy"));

    let first = f.registry.get("lazy").unwrap();
    assert_eq!(first.class(), BLOB_TYPE.name);

    // The same instance is returned on every access.
    assert!(Arc::ptr_eq(&first, &f.registry.get("lazy").unwrap()));
}

#[test]
fn testConstructorAcceptsClassStrings() {
    let registry = TypeRegistry::with_types([("lazy".to_owned(), BLOB_TYPE)]).unwrap();

    assert_eq!(registry.get("lazy").unwrap().class(), BLOB_TYPE.name);
}

#[test]
fn testRegisterByInvalidClassNameThrows() {
    let f = set_up();
    let std_class = TypeClass {
        name: "stdClass",
        constructor: TypeConstructor::NotAType,
    };
    let error = f.registry.register("invalid", std_class).unwrap_err();
    assert_eq!(error.class(), "InvalidArgumentException");
}

#[test]
fn testRegisterByClassNameWithRequiredConstructorThrows() {
    let f = set_up();
    assert!(matches!(
        f.registry
            .register("needs_args", TypeWithConstructor::CLASS),
        Err(TypesException::TypeArgumentCountError { .. })
    ));
}

#[test]
fn testOverrideByClassNameInstantiatesLazily() {
    let f = set_up();
    f.registry.register("some", BLOB_TYPE).unwrap();
    f.registry.override_type("some", TEXT_TYPE).unwrap();

    assert_eq!(f.registry.get("some").unwrap().class(), TEXT_TYPE.name);
}

#[test]
fn testOverrideProviderBackedTypeByClassNameDoesNotResolveIt() {
    let container = CountingContainer::new([("money", blob_type())]);
    let registry = TypeRegistry::with_services(Arc::clone(&container) as _);

    registry.override_type("money", TEXT_TYPE).unwrap();

    assert!(
        container.resolved().is_empty(),
        "Overriding must not resolve the replaced service."
    );
    assert_eq!(registry.get("money").unwrap().class(), TEXT_TYPE.name);
    assert!(
        container.resolved().is_empty(),
        "The class-string override must not hit the provider."
    );
}

#[test]
fn testIteration() {
    let f = set_up();

    // Built-in types plus the two registered in setUp()
    assert!(f.registry.types().count() > 2);
    assert!(Arc::ptr_eq(
        &f.test_type,
        &find(f.registry.types(), TEST_TYPE_NAME).unwrap()
    ));
    assert!(Arc::ptr_eq(
        &f.other_test_type,
        &find(f.registry.types(), OTHER_TEST_TYPE_NAME).unwrap()
    ));
}

#[test]
fn testIterationYieldsEverySourceExactlyOnce() {
    // A provider service overriding a built-in name is the case most likely to be yielded twice.
    let registry =
        TypeRegistry::with_services(CountingContainer::new([(Types::STRING, blob_type())]));
    let names = || -> Vec<String> { registry.types().map(|entry| entry.unwrap().0).collect() };

    let first = names();
    for name in &first {
        assert_eq!(first.iter().filter(|n| *n == name).count(), 1, "{name}");
    }
    assert!(first.iter().any(|name| name == Types::STRING));
    assert!(first.iter().any(|name| name == Types::INTEGER));

    // Iterating again yields the same names in the same order.
    assert_eq!(first, names());
}

#[test]
fn testIterationIsLazy() {
    // The service shadows the first built-in name, so it is the first key yielded. Stopping the
    // iteration right away must resolve only that service and leave the rest untouched.
    let container =
        CountingContainer::new([(Types::ASCII_STRING, blob_type()), ("other", text_type())]);
    let registry = TypeRegistry::with_services(Arc::clone(&container) as _);

    registry.types().next().unwrap().unwrap();

    // Only the type actually consumed is resolved; the rest, including every other built-in, is untouched.
    assert_eq!(
        container.resolved().len(),
        1,
        "Stopping early must not resolve the remaining services."
    );
}

#[test]
fn testProviderOverridesBuiltinType() {
    let custom = blob_type();
    let registry = TypeRegistry::with_services(CountingContainer::new([(
        Types::STRING,
        Arc::clone(&custom),
    )]));

    assert!(Arc::ptr_eq(&custom, &registry.get(Types::STRING).unwrap()));
}

#[test]
fn testProviderIsLazy() {
    let container = CountingContainer::new([("money", blob_type())]);

    let registry = TypeRegistry::with_services(Arc::clone(&container) as _);
    assert!(
        container.resolved().is_empty(),
        "Provider must not be called during construction."
    );

    assert!(registry.has("money"));
    assert!(
        container.resolved().is_empty(),
        "Provider must not be called by has()."
    );

    registry.get("money").unwrap();
    registry.get("money").unwrap();
    assert_eq!(
        container.resolved(),
        BTreeMap::from([("money".to_owned(), 2)]),
        "Provider must be called on every get()."
    );
}

#[test]
fn testProviderBuiltinTypesStillAvailable() {
    let container = CountingContainer::new([("money", blob_type())]);

    let registry = TypeRegistry::with_services(Arc::clone(&container) as _);

    assert_eq!(
        registry.get(Types::STRING).unwrap().class(),
        "Doctrine\\DBAL\\Types\\StringType"
    );
    assert!(
        container.resolved().is_empty(),
        "Built-in types must not be resolved from the provider."
    );
}

#[test]
fn testProviderUnknownTypeThrowsUnknownColumnType() {
    let registry = TypeRegistry::with_services(CountingContainer::new([]));

    assert!(matches!(
        registry.get("unknown"),
        Err(TypesException::UnknownColumnType(_))
    ));
}

/// The anonymous provider of `testProviderFailureIsRethrown()` and
/// `testProviderReturningNonTypeThrows()`.
struct MoneyProvider {
    class: &'static str,
    get: fn() -> Result<Value, Throwable>,
}

impl ContainerInterface for MoneyProvider {
    fn get(&self, _id: &[u8]) -> Result<Value, Throwable> {
        (self.get)()
    }

    fn has(&self, _id: &[u8]) -> bool {
        true
    }
}

impl ServiceProviderInterface for MoneyProvider {
    fn get_provided_services(&self) -> PhpArray {
        std::iter::once(("money", Value::from(self.class))).collect()
    }
}

#[test]
fn testProviderFailureIsRethrown() {
    let failure = || Thrown::new("RuntimeException", "boom", 0);
    let registry = TypeRegistry::with_services(Arc::new(MoneyProvider {
        class: "mixed",
        get: || Err(Arc::new(Thrown::new("RuntimeException", "boom", 0))),
    }));

    // The service exists but could not be instantiated: the original error must not be
    // masked as an unknown type.
    match registry.get("money") {
        Err(TypesException::Thrown(caught)) => assert_eq!(caught, failure()),
        other => panic!("Expected the provider exception to be rethrown, got {other:?}"),
    }

    // A failed resolution must not drop the type: has() stays true.
    assert!(registry.has("money"));
}

#[test]
fn testProviderReturningNonTypeThrows() {
    let registry = TypeRegistry::with_services(Arc::new(MoneyProvider {
        class: "stdClass",
        get: || Ok(StdClass::object(PhpArray::new())),
    }));

    let error = registry.get("money").unwrap_err();
    assert_eq!(error.class(), "InvalidArgumentException");
}

#[test]
fn testOverrideProviderBackedTypeDoesNotResolveIt() {
    let container = CountingContainer::new([("money", blob_type())]);
    let registry = TypeRegistry::with_services(Arc::clone(&container) as _);

    let replacement = text_type();
    registry
        .override_type("money", Arc::clone(&replacement))
        .unwrap();

    assert!(
        container.resolved().is_empty(),
        "Overriding must not instantiate the replaced service."
    );
    assert!(Arc::ptr_eq(&replacement, &registry.get("money").unwrap()));
}

#[test]
fn testIterationResolvesProviderBackedTypes() {
    let type_ = blob_type();
    let registry =
        TypeRegistry::with_services(CountingContainer::new([("money", Arc::clone(&type_))]));

    assert!(Arc::ptr_eq(
        &type_,
        &find(registry.types(), "money").unwrap()
    ));
    assert!(find(registry.types(), Types::STRING).is_some());
}

#[test]
fn testEmptyProvider() {
    let registry = TypeRegistry::with_services(CountingContainer::new([]));

    assert_eq!(
        registry.get(Types::STRING).unwrap().class(),
        "Doctrine\\DBAL\\Types\\StringType"
    );
    assert!(!registry.has("money"));
}

#[test]
fn testUnknownTypeThrowsUnknownColumnType() {
    let f = set_up();
    assert!(matches!(
        f.registry.get("unknown"),
        Err(TypesException::UnknownColumnType(_))
    ));
}

#[test]
fn testBuiltinTypesAvailableByDefault() {
    const FUNCTION: &str = "testBuiltinTypesAvailableByDefault";
    let own_type: Arc<dyn Type> = Arc::new(StringType);
    get_type_registry().register(FUNCTION, own_type).unwrap();
    let registry = TypeRegistry::new();

    // Types from the singleton registry are not registered in a new instance
    assert!(!registry.has(FUNCTION));

    // Check that all the constants from Types are registered by default
    for type_name in Types::ALL {
        assert!(
            registry.has(type_name),
            "Built-in type \"{type_name}\" is not registered by default."
        );
    }
}
