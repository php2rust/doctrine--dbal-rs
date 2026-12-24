//! Port of Doctrine\DBAL\Connections\PrimaryReadReplicaConnection.php.
//! PHP subclasses `Connection`; here a `Connection` built with
//! `PrimaryReadReplicaConnection::new()` (or `DriverManager` with the
//! `wrapperClass` parameter) keeps the primary and replica driver
//! connections, and the methods the subclass overrides connect to the
//! primary first. `array_rand()` picks the replica from a randomly seeded
//! hash, not PHP's generator.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Connections/PrimaryReadReplicaConnection.php

use std::hash::{BuildHasher as _, RandomState};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};

use super::{Connection, StdResult};
use crate::driver::{Connection as DriverConnection, Driver};
use crate::{Configuration, Exception};

/// `$connections` and `$keepReplica`.
#[derive(Default)]
pub(super) struct Replicas {
    primary: Option<Arc<dyn DriverConnection>>,
    replica: Option<Arc<dyn DriverConnection>>,
    keep_replica: bool,
}

#[expect(
    clippy::disallowed_methods,
    reason = "keeps the state of a lock poisoned by a panic elsewhere: PHP has no locks to poison"
)]
pub(super) fn lock(replicas: &Mutex<Replicas>) -> MutexGuard<'_, Replicas> {
    replicas.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `Doctrine\DBAL\Connections\PrimaryReadReplicaConnection`: a primary
/// and read replica connection. It is a [`Connection`]; this type holds
/// its class name and constructor.
pub struct PrimaryReadReplicaConnection;

impl PrimaryReadReplicaConnection {
    pub const CLASS: &'static str = "Doctrine\\DBAL\\Connections\\PrimaryReadReplicaConnection";

    /// `__construct($params, $driver, $config)`: the connection it makes is
    /// a `Connection`.
    #[expect(
        clippy::new_ret_no_self,
        reason = "PHP's constructor of a Connection subclass; the object is a Connection"
    )]
    pub fn new(
        mut params: PhpArray,
        driver: Arc<dyn Driver>,
        config: Option<Configuration>,
    ) -> Result<Connection, Exception> {
        let replica_key = Key::from("replica");
        let primary_key = Key::from("primary");
        let isset = |key: &Key| params.get(key).is_some_and(|value| !value.is_null());
        if !isset(&replica_key) || !isset(&primary_key) {
            return Err(Exception::invalid_argument(
                "primary or replica configuration missing",
            ));
        }
        // count(): an array's length (a scalar counts as one).
        if params
            .get(&replica_key)
            .and_then(Value::as_array)
            .is_some_and(PhpArray::is_empty)
        {
            return Err(Exception::invalid_argument(
                "You have to configure at least one replica.",
            ));
        }

        if let Some(driver_name) = params
            .get(&Key::from("driver"))
            .filter(|value| !value.is_null())
            .cloned()
        {
            if let Some(Value::Array(primary)) = params.get_mut(&primary_key) {
                primary.insert("driver", driver_name.clone());
            }
            if let Some(Value::Array(replicas)) = params.get_mut(&replica_key) {
                let keys: Vec<Key> = replicas.keys().cloned().collect();
                for key in keys {
                    if let Some(Value::Array(replica)) = replicas.get_mut(&key) {
                        replica.insert("driver", driver_name.clone());
                    }
                }
            }
        }

        // ! empty($params['keepReplica'])
        let keep_replica = params
            .get(&Key::from("keepReplica"))
            .is_some_and(Value::is_truthy);

        let mut connection = Connection::new(params, driver, config);
        connection.replicas = Some(Mutex::new(Replicas {
            keep_replica,
            ..Replicas::default()
        }));
        Ok(connection)
    }
}

/// `chooseReplicaConnectionParameters($primary, $replicas)`.
fn choose_replica_connection_parameters(primary: &PhpArray, replicas: &PhpArray) -> PhpArray {
    let count = u64::try_from(replicas.len()).unwrap_or(u64::MAX).max(1);
    let index = RandomState::new().hash_one(0_u8) % count;
    let mut params = replicas
        .values()
        .nth(usize::try_from(index).unwrap_or(0))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let charset = Key::from("charset");
    if params.get(&charset).is_none_or(Value::is_null)
        && let Some(primary_charset) = primary.get(&charset).filter(|value| !value.is_null())
    {
        params.insert(charset, primary_charset.clone());
    }
    params
}

/// The connection's choice (`$connectionName`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Name {
    Primary,
    Replica,
}

impl Connection {
    /// The connection's class: `Connection::CLASS`,
    /// `PrimaryReadReplicaConnection::CLASS`, or the registered wrapper
    /// class that built it (`$connection::class`).
    pub fn class(&self) -> &'static str {
        if let Some(class) = self.class {
            class
        } else if self.replicas.is_some() {
            PrimaryReadReplicaConnection::CLASS
        } else {
            Self::CLASS
        }
    }

    /// `$connection instanceof $className`: the connection's class or
    /// one it extends (a registered wrapper class extends `Connection`).
    pub fn instance_of(&self, class_name: &str) -> bool {
        let class_name = class_name.strip_prefix('\\').unwrap_or(class_name);
        [self.class(), Self::CLASS]
            .iter()
            .any(|class| class.eq_ignore_ascii_case(class_name))
    }

    /// The connection as an object of `class` (a registered wrapper
    /// class), as `new $wrapperClass(...)` makes it.
    pub(crate) fn with_class(mut self, class: &'static str) -> Self {
        self.class = Some(class);
        self
    }

    /// `isConnectedToPrimary()`: `false` on a connection that is not a
    /// `PrimaryReadReplicaConnection`.
    pub fn is_connected_to_primary(&self) -> bool {
        let Some(replicas) = &self.replicas else {
            return false;
        };
        let primary = lock(replicas).primary.clone();
        match (self.driver_connection(), primary) {
            (Some(conn), Some(primary)) => Arc::ptr_eq(&conn, &primary),
            _ => false,
        }
    }

    /// `ensureConnectedToPrimary()`.
    pub async fn ensure_connected_to_primary(&self) -> StdResult<()> {
        self.perform_connect(Some(Name::Primary)).await.map(|_| ())
    }

    /// `ensureConnectedToReplica()`.
    pub async fn ensure_connected_to_replica(&self) -> StdResult<()> {
        self.perform_connect(Some(Name::Replica)).await.map(|_| ())
    }

    /// What the subclass's overrides do first: connect to the primary.
    pub(super) async fn ensure_connected_to_primary_if_replicated(&self) -> StdResult<()> {
        if self.replicas.is_some() {
            self.ensure_connected_to_primary().await?;
        }
        Ok(())
    }

    /// `performConnect($connectionName)`.
    pub(super) async fn perform_connect(
        &self,
        connection_name: Option<Name>,
    ) -> StdResult<Arc<dyn DriverConnection>> {
        let Some(replicas) = &self.replicas else {
            return self.connect().await;
        };
        let requested_connection_change = connection_name.is_some();
        let mut connection_name = connection_name.unwrap_or(Name::Replica);

        // If we have a connection open, and this is not an explicit
        // connection change request, then abort right here, because we are
        // already done. This prevents writes to the replica in case of
        // "keepReplica" option enabled.
        if let Some(conn) = self.driver_connection()
            && !requested_connection_change
        {
            return Ok(conn);
        }

        let force_primary_as_replica = self.get_transaction_nesting_level() > 0;
        if force_primary_as_replica {
            connection_name = Name::Primary;
        }

        {
            let mut replicas = lock(replicas);
            let existing = match connection_name {
                Name::Primary => replicas.primary.clone(),
                Name::Replica => replicas.replica.clone(),
            };
            if let Some(conn) = existing {
                *self.conn() = Some(Arc::clone(&conn));
                if force_primary_as_replica && !replicas.keep_replica {
                    replicas.replica = Some(Arc::clone(&conn));
                }
                return Ok(conn);
            }
        }

        let conn = self.connect_to(connection_name).await?;
        *self.conn() = Some(Arc::clone(&conn));
        let mut replicas = lock(replicas);
        if connection_name == Name::Primary {
            replicas.primary = Some(Arc::clone(&conn));
            // Set replica connection to primary to avoid invalid reads
            if !replicas.keep_replica {
                replicas.replica = Some(Arc::clone(&conn));
            }
        } else {
            replicas.replica = Some(Arc::clone(&conn));
        }
        Ok(conn)
    }

    /// `connectTo($connectionName)`.
    async fn connect_to(&self, connection_name: Name) -> StdResult<Arc<dyn DriverConnection>> {
        let params = self.get_params();
        let primary = params
            .get(&Key::from("primary"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let connection_params = match connection_name {
            Name::Primary => primary,
            Name::Replica => {
                let replicas = params
                    .get(&Key::from("replica"))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                choose_replica_connection_parameters(&primary, &replicas)
            }
        };
        match self.driver.connect(&connection_params).await {
            Ok(connection) => Ok(connection),
            Err(e) => Err(self.convert_if_driver(e, None)),
        }
    }
}
