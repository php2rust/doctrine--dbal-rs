//! The oci8 driver (`Doctrine\DBAL\Driver\OCI8\Driver`, the `oci8` cargo
//! feature), and its helpers.
//!
//! It works on what the Oracle Call Interface gives PHP's oci8 extension
//! (`abstract_oracle_driver::oci_client`, over Oracle's thin client).
//!
//! `connect()` passes `user`, `password` and the Easy Connect string of
//! the parameters to `oci_connect()` (`oci_pconnect()` when `persistent`,
//! `oci_new_connect()` with the `exclusive` driver option; not both):
//! `oci_connect()` gives the open connection of the same arguments again,
//! `oci_pconnect()` the process's. Without `charset` the client speaks
//! `US7ASCII` (a character outside ASCII is `?`); any `charset` is spoken
//! as UTF-8. `sessionMode` only tells connections apart.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Driver/OCI8/Driver.php

#[cfg(feature = "oci8")]
mod connection;
mod convert_positional_to_named_placeholders;
#[cfg(feature = "oci8")]
pub mod exception;
mod execution_mode;
mod initialize_session;
#[cfg(feature = "oci8")]
mod result;
#[cfg(feature = "oci8")]
mod statement;

pub use convert_positional_to_named_placeholders::ConvertPositionalToNamedPlaceholders;
#[cfg(feature = "oci8")]
pub use driver::*;
pub use execution_mode::ExecutionMode;
pub use initialize_session::InitializeSession;

#[cfg(feature = "oci8")]
mod driver {
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

    use php2rs_compatibility_tools::value::{Key, PhpArray, Value};

    use super::exception::{connection_failed, for_persistent_and_exclusive};
    use super::{ExecutionMode, connection};
    use crate::driver::abstract_oracle_driver::AbstractOracleDriver;
    use crate::driver::abstract_oracle_driver::oci_client::{ConnectOptions, OciConnection};
    use crate::driver::api::ExceptionConverter;
    use crate::driver::blocking::blocking;
    use crate::driver::{
        BoxFuture, Connection as DriverConnection, Driver as DriverInterface, NativeConnection,
        PlatformBox,
    };
    use crate::{Exception, ServerVersionProvider};

    /// An oci8 connection resource: the session (and its transaction).
    #[derive(Debug)]
    pub struct Oci8Connection {
        pub(crate) client: OciConnection,
    }

    /// What a DBAL connection and its statements share: the connection
    /// resource, and the connection's execution mode.
    #[derive(Debug, Clone)]
    pub(crate) struct Handle {
        pub(crate) resource: Arc<Mutex<Oci8Connection>>,
        mode: Arc<Mutex<ExecutionMode>>,
    }

    impl Handle {
        /// The execution mode, for one call.
        #[expect(
            clippy::disallowed_methods,
            reason = "keeps the state of a lock poisoned by a panic elsewhere: PHP has no locks to poison"
        )]
        pub(crate) fn mode(&self) -> MutexGuard<'_, ExecutionMode> {
            self.mode.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    /// `$nativeConnection` is an oci8 connection resource.
    pub fn is_oci8(native_connection: &NativeConnection) -> bool {
        native_connection.is::<Mutex<Oci8Connection>>()
    }

    /// The connection, for one call. No lock is held across an await.
    #[expect(
        clippy::disallowed_methods,
        reason = "keeps the state of a lock poisoned by a panic elsewhere: PHP has no locks to poison"
    )]
    pub(crate) fn lock(native: &Mutex<Oci8Connection>) -> MutexGuard<'_, Oci8Connection> {
        native.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `$params[$key] ?? ''` as the text PHP passes.
    pub(crate) fn param_text(params: &PhpArray, key: &str) -> String {
        params
            .get(&Key::from(key))
            .and_then(Value::to_php_string)
            .map_or_default(|text| text.to_string_lossy().into_owned())
    }

    /// The arguments of `oci_connect()`: user, password, connection
    /// string, charset and session mode.
    type ConnectKey = [String; 5];

    /// The connections `oci_connect()` gives again for the same arguments
    /// while they are open.
    static SHARED: Mutex<Vec<(ConnectKey, Weak<Mutex<Oci8Connection>>)>> = Mutex::new(Vec::new());

    /// The connections of `oci_pconnect()`: open for the process.
    static PERSISTENT: Mutex<Vec<(ConnectKey, Arc<Mutex<Oci8Connection>>)>> =
        Mutex::new(Vec::new());

    #[expect(
        clippy::disallowed_methods,
        reason = "keeps the state of a lock poisoned by a panic elsewhere: PHP has no locks to poison"
    )]
    fn registry<T>(registry: &Mutex<T>) -> MutexGuard<'_, T> {
        registry.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A new session (`oci_new_connect()`).
    fn open(key: &ConnectKey) -> Result<Arc<Mutex<Oci8Connection>>, Exception> {
        let [user, password, connect_string, charset, _] = key.clone();
        let client = OciConnection::connect(&ConnectOptions {
            user,
            password,
            connect_string,
            charset,
        })
        .map_err(|error| connection_failed(&error))?;
        Ok(Arc::new(Mutex::new(Oci8Connection { client })))
    }

    /// `oci_connect()`: the open connection of the same arguments, or a
    /// new one.
    fn shared(key: &ConnectKey) -> Result<Arc<Mutex<Oci8Connection>>, Exception> {
        let mut shared = registry(&SHARED);
        shared.retain(|(_, connection)| connection.strong_count() > 0);
        if let Some(connection) = shared
            .iter()
            .find(|(known, _)| known == key)
            .and_then(|(_, connection)| connection.upgrade())
        {
            return Ok(connection);
        }
        let connection = open(key)?;
        shared.push((key.clone(), Arc::downgrade(&connection)));
        Ok(connection)
    }

    /// `oci_pconnect()`: the process's connection of the same arguments,
    /// or a new one kept open.
    fn persistent(key: &ConnectKey) -> Result<Arc<Mutex<Oci8Connection>>, Exception> {
        let mut persistent = registry(&PERSISTENT);
        if let Some((_, connection)) = persistent.iter().find(|(known, _)| known == key) {
            return Ok(Arc::clone(connection));
        }
        let connection = open(key)?;
        persistent.push((key.clone(), Arc::clone(&connection)));
        Ok(connection)
    }

    /// `Doctrine\DBAL\Driver\OCI8\Driver`.
    #[derive(Debug, Clone, Copy, Default)]
    pub struct Driver;

    impl Driver {
        pub const CLASS: &'static str = "Doctrine\\DBAL\\Driver\\OCI8\\Driver";

        pub fn new() -> Self {
            Self
        }
    }

    impl AbstractOracleDriver for Driver {}

    impl DriverInterface for Driver {
        fn class(&self) -> &str {
            Self::CLASS
        }

        fn connect<'a>(
            &'a self,
            params: &'a PhpArray,
        ) -> BoxFuture<'a, Result<Arc<dyn DriverConnection>, Exception>> {
            blocking(move || {
                let connect_string = self.get_easy_connect_string(params)?;

                let persistent = params
                    .get(&Key::from("persistent"))
                    .is_some_and(Value::is_truthy);
                let exclusive = match params.get(&Key::from("driverOptions")) {
                    Some(Value::Array(options)) => options
                        .get(&Key::from("exclusive"))
                        .is_some_and(Value::is_truthy),
                    _ => false,
                };
                if persistent && exclusive {
                    return Err(for_persistent_and_exclusive());
                }

                // `OCI_NO_AUTO_COMMIT` (0) when not set.
                let session_mode = params
                    .get(&Key::from("sessionMode"))
                    .and_then(Value::to_php_string)
                    .map_or_else(
                        || "0".to_owned(),
                        |mode| mode.to_string_lossy().into_owned(),
                    );
                let key: ConnectKey = [
                    param_text(params, "user"),
                    param_text(params, "password"),
                    connect_string.to_string_lossy().into_owned(),
                    param_text(params, "charset"),
                    session_mode,
                ];
                let resource = if persistent {
                    self::persistent(&key)?
                } else if exclusive {
                    open(&key)?
                } else {
                    shared(&key)?
                };
                Ok(Arc::new(connection::Connection::new(Handle {
                    resource,
                    mode: Arc::new(Mutex::new(ExecutionMode::new())),
                })) as Arc<dyn DriverConnection>)
            })
        }

        fn get_database_platform<'a>(
            &'a self,
            _version_provider: &'a dyn ServerVersionProvider,
        ) -> BoxFuture<'a, Result<PlatformBox, Exception>> {
            self.oracle_database_platform()
        }

        fn get_exception_converter(&self) -> Arc<dyn ExceptionConverter> {
            self.oracle_exception_converter()
        }
    }
}
