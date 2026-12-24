//! Port of Doctrine\DBAL\Types\TypeRegistry.php.
//!
//! The registry is shared (`Type::getTypeRegistry()` is process-wide), so
//! its maps sit behind a lock and every method takes `&self`. The lock is
//! never held while a type is made or a service is asked for.
//!
//! PHP reads what a class string can do from its reflection; here a
//! [`TypeClass`] tells it ([`TypeConstructor`]).
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Types/TypeRegistry.php

use std::collections::HashSet;
use std::error::Error;
use std::fmt;
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use php2rs_compatibility_tools::value::{Thrown, Value};
use symfony_service_contracts::ServiceProviderInterface;

use super::type_provider::{TypeIterator, TypeProvider};
use super::{
    BUILTIN_TYPES_MAP, Type, TypeArgument, TypeClass, TypeConstructor, TypesException, builtin_type,
};
use crate::schema::TypeObject;

/// `ServiceProviderInterface<Type>`: a container whose service ids are the
/// type names and whose services are [`TypeObject`]s.
pub type TypeServices = Arc<dyn ServiceProviderInterface>;

/// What the registry holds under a lock: both maps in insertion order.
#[derive(Debug, Default)]
struct Maps {
    /// Resolved type objects, keyed by type name. Doubles as the
    /// resolution cache.
    type_objects: Vec<(String, Arc<dyn Type>)>,
    /// Type classes registered by name, not instantiated yet.
    types_map: Vec<(String, TypeClass)>,
}

impl Maps {
    fn object(&self, name: &str) -> Option<Arc<dyn Type>> {
        self.type_objects
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, type_)| Arc::clone(type_))
    }

    fn class(&self, name: &str) -> Option<TypeClass> {
        self.types_map
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, class)| *class)
    }

    fn find_type_name(&self, type_: &Arc<dyn Type>) -> Option<&str> {
        self.type_objects
            .iter()
            .find(|(_, t)| Arc::ptr_eq(t, type_))
            .map(|(name, _)| name.as_str())
    }

    /// Stores a type under the given name, replacing any previous entry,
    /// without the "already exists" guard. Used by the constructor, which
    /// is allowed to override built-in names.
    fn set(&mut self, name: &str, type_: TypeArgument) -> Result<(), TypesException> {
        match type_ {
            TypeArgument::Instance(type_) => {
                // Reject an instance already registered under another name,
                // but allow re-registering it under the same name (used by
                // override()).
                if self.find_type_name(&type_).is_some_and(|n| n != name) {
                    return Err(TypesException::type_already_registered(&type_));
                }
                insert(&mut self.type_objects, name, type_);
                self.types_map.retain(|(n, _)| n != name);
            }
            TypeArgument::Class(class) => {
                validate_class_string(name, &class)?;
                insert(&mut self.types_map, name, class);
                self.type_objects.retain(|(n, _)| n != name);
            }
        }
        Ok(())
    }
}

/// `$map[$name] = $value`: a known key keeps its place.
fn insert<T>(map: &mut Vec<(String, T)>, name: &str, value: T) {
    match map.iter_mut().find(|(n, _)| n == name) {
        Some(entry) => entry.1 = value,
        None => map.push((name.to_owned(), value)),
    }
}

/// Validates that a class string can be used to lazy-load a [`Type`]
/// instance.
fn validate_class_string(name: &str, class: &TypeClass) -> Result<(), TypesException> {
    match class.constructor {
        TypeConstructor::NotAType => Err(TypesException::InvalidArgument(format!(
            "Type class \"{}\" registered for type \"{name}\" must be a subclass of \"Doctrine\\DBAL\\Types\\Type\".",
            class.name
        ))),
        TypeConstructor::NotInstantiable => Err(TypesException::InvalidArgument(format!(
            "Type class \"{}\" registered for type \"{name}\" is not instantiable. Register an instance instead.",
            class.name
        ))),
        TypeConstructor::RequiredParameters => Err(TypesException::TypeArgumentCountError {
            name: name.to_owned(),
            class: class.name.to_owned(),
        }),
        TypeConstructor::New(_) => Ok(()),
    }
}

/// The type registry is responsible for holding a map of all known DBAL
/// types.
///
/// It has all built-in types; the ones it is given come on top.
#[derive(Default)]
pub struct TypeRegistry {
    maps: RwLock<Maps>,
    services: Option<TypeServices>,
}

impl fmt::Debug for TypeRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TypeRegistry")
            .field("maps", &self.maps)
            .field("services", &self.services.is_some())
            .finish()
    }
}

impl TypeRegistry {
    /// `new TypeRegistry()`: the built-in types.
    pub fn new() -> Self {
        Self::default()
    }

    /// `new TypeRegistry($types)`: a name of a built-in type overrides it.
    ///
    /// Classes are validated here, but instantiated on first access.
    pub fn with_types<T: Into<TypeArgument>>(
        types: impl IntoIterator<Item = (String, T)>,
    ) -> Result<Self, TypesException> {
        let mut maps = Maps::default();
        for (name, type_) in types {
            maps.set(&name, type_.into())?;
        }
        Ok(Self {
            maps: RwLock::new(maps),
            services: None,
        })
    }

    /// `new TypeRegistry($serviceProvider)`: the types of a service
    /// container, each service id being the type's name.
    ///
    /// Services are resolved on every access and not memoized, so a
    /// provider may return a fresh instance between requests.
    pub fn with_services(services: TypeServices) -> Self {
        Self {
            maps: RwLock::default(),
            services: Some(services),
        }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "keeps the state of a lock poisoned by a panic elsewhere, as before: PHP has no locks to poison"
    )]
    fn read(&self) -> RwLockReadGuard<'_, Maps> {
        self.maps.read().unwrap_or_else(PoisonError::into_inner)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "keeps the state of a lock poisoned by a panic elsewhere, as before: PHP has no locks to poison"
    )]
    fn write(&self) -> RwLockWriteGuard<'_, Maps> {
        self.maps.write().unwrap_or_else(PoisonError::into_inner)
    }

    fn has_service(&self, name: &str) -> bool {
        self.services
            .as_ref()
            .is_some_and(|services| services.has(name.as_bytes()))
    }

    /// Stores the instance made for `name`, or gives the one that another
    /// thread stored first.
    fn resolved(&self, name: &str, type_: Arc<dyn Type>) -> Arc<dyn Type> {
        let mut maps = self.write();
        if let Some(first) = maps.object(name) {
            return first;
        }
        maps.type_objects
            .push((name.to_owned(), Arc::clone(&type_)));
        type_
    }

    /// Finds a type by the given name.
    pub fn get(&self, name: &str) -> Result<Arc<dyn Type>, TypesException> {
        let class = {
            let maps = self.read();
            if let Some(type_) = maps.object(name) {
                return Ok(type_);
            }
            maps.class(name)
        };
        if let Some(TypeClass {
            constructor: TypeConstructor::New(new),
            ..
        }) = class
        {
            let type_ = new().map_err(TypesException::Thrown)?;
            return Ok(self.resolved(name, type_));
        }
        if let Some(services) = self.services.as_ref().filter(|_| self.has_service(name)) {
            // Resolve the service on every call. The provider may return a
            // fresh instance between requests, so the result is not
            // memoized. Service-backed types are therefore not visible to
            // the deprecated lookupName(), which is removed in DBAL 5.0.
            let service = services
                .get(name.as_bytes())
                .map_err(|e| TypesException::Thrown(thrown(&*e)))?;
            return service_type(name, &service);
        }
        match builtin_type(name) {
            Some(new) => Ok(self.resolved(name, new())),
            None => Err(TypesException::UnknownColumnType(name.to_owned())),
        }
    }

    /// Finds a name for the given type.
    ///
    /// Deprecated upstream since doctrine/dbal 4.6: track the type name
    /// instead of the instance. This method cannot be implemented once a
    /// type instance may be registered under several names.
    pub fn lookup_name(&self, type_: &Arc<dyn Type>) -> Result<String, TypesException> {
        self.read()
            .find_type_name(type_)
            .map(str::to_owned)
            .ok_or_else(|| TypesException::type_not_registered(type_))
    }

    /// Checks if there is a type of the given name.
    pub fn has(&self, name: &str) -> bool {
        let known = {
            let maps = self.read();
            maps.object(name).is_some() || maps.class(name).is_some()
        };
        known || builtin_type(name).is_some() || self.has_service(name)
    }

    /// Registers a custom type to the type map.
    ///
    /// A class is validated here and instantiated on first access.
    pub fn register(
        &self,
        name: &str,
        type_: impl Into<TypeArgument>,
    ) -> Result<(), TypesException> {
        if self.has(name) {
            return Err(TypesException::TypesAlreadyExists(name.to_owned()));
        }
        self.write().set(name, type_.into())
    }

    /// `override()`: overrides an already defined type to use a different
    /// implementation.
    ///
    /// A class is validated here and instantiated on first access.
    pub fn override_type(
        &self,
        name: &str,
        type_: impl Into<TypeArgument>,
    ) -> Result<(), TypesException> {
        if !self.has(name) {
            return Err(TypesException::TypeNotFound(name.to_owned()));
        }
        self.write().set(name, type_.into())
    }

    /// `getIterator()`: yields every known type, keyed by type name.
    ///
    /// Types that have not been resolved yet are instantiated as they are
    /// reached, so stopping the iteration early leaves the remaining ones
    /// untouched.
    pub fn types(&self) -> TypeIterator<'_> {
        let mut names: Vec<String> = BUILTIN_TYPES_MAP
            .iter()
            .map(|(name, _)| (*name).to_owned())
            .collect();
        {
            let maps = self.read();
            names.extend(maps.type_objects.iter().map(|(name, _)| name.clone()));
            names.extend(maps.types_map.iter().map(|(name, _)| name.clone()));
        }
        if let Some(services) = &self.services {
            names.extend(
                services
                    .get_provided_services()
                    .keys()
                    .map(|name| String::from_utf8_lossy(&name.bytes()).into_owned()),
            );
        }
        // The `+` of PHP's arrays: the first of equal keys keeps its place.
        let mut seen = HashSet::new();
        names.retain(|name| seen.insert(name.clone()));
        Box::new(
            names
                .into_iter()
                .map(|name| self.get(&name).map(|type_| (name, type_))),
        )
    }
}

/// The type of a service, else PHP's `InvalidArgumentException`.
fn service_type(name: &str, service: &Value) -> Result<Arc<dyn Type>, TypesException> {
    TypeObject::of(service).cloned().ok_or_else(|| {
        TypesException::InvalidArgument(format!(
            "Service registered for type \"{name}\" must be an instance of \"Doctrine\\DBAL\\Types\\Type\", got \"{}\".",
            service.debug_type()
        ))
    })
}

/// What a container threw, with its class when it tells it.
fn thrown(e: &(dyn Error + Send + Sync + 'static)) -> Thrown {
    e.downcast_ref::<Thrown>()
        .cloned()
        .unwrap_or_else(|| Thrown::new("RuntimeException", e.to_string(), 0))
}

impl TypeProvider for TypeRegistry {
    fn get(&self, name: &str) -> Result<Arc<dyn Type>, TypesException> {
        Self::get(self, name)
    }

    fn has(&self, name: &str) -> bool {
        Self::has(self, name)
    }

    fn types(&self) -> TypeIterator<'_> {
        Self::types(self)
    }

    fn as_type_registry(&self) -> Option<&TypeRegistry> {
        Some(self)
    }
}
