//! The connections that `oci_pconnect()` and `db2_pconnect()` keep open
//! for the next request.
//!
//! A PHP process serves one request at a time, so its persistent connection
//! has one user. A Rust server runs requests at the same time, each on a
//! thread: a connection goes to another thread only when nothing else uses
//! it, so that two requests are never in one transaction.
//!
//! Upstream: none

use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, ThreadId};

/// A connection that stays open, and the thread that got it last.
struct Entry<K, C> {
    key: K,
    owner: ThreadId,
    connection: Arc<C>,
}

/// The open connections by the arguments that opened them.
pub struct PersistentConnections<K, C>(Mutex<Vec<Entry<K, C>>>);

impl<K: PartialEq + Clone, C> PersistentConnections<K, C> {
    pub const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    /// The connection of `key` that this thread has or that nobody uses,
    /// or else a new one, which stays open. Other threads can connect
    /// while `open` waits for the server.
    pub fn get<E>(&self, key: &K, open: impl FnOnce(&K) -> Result<Arc<C>, E>) -> Result<Arc<C>, E> {
        if let Some(connection) = self.known(key) {
            return Ok(connection);
        }
        let connection = open(key)?;
        self.with(|entries| {
            entries.push(Entry {
                key: key.clone(),
                owner: thread::current().id(),
                connection: Arc::clone(&connection),
            });
        });
        Ok(connection)
    }

    fn known(&self, key: &K) -> Option<Arc<C>> {
        let this = thread::current().id();
        self.with(|entries| {
            let is_free = |entry: &Entry<K, C>| Arc::strong_count(&entry.connection) == 1;
            let same_key = || (0..entries.len()).filter(|&index| entries[index].key == *key);
            // The thread's own first: two DBAL connections of a request
            // share it, as in PHP.
            let index = same_key()
                .find(|&index| entries[index].owner == this)
                .or_else(|| same_key().find(|&index| is_free(&entries[index])))?;
            let entry = &mut entries[index];
            entry.owner = this;
            Some(Arc::clone(&entry.connection))
        })
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "keeps the state of a lock poisoned by a panic elsewhere: PHP has no locks to poison"
    )]
    fn with<T>(&self, f: impl FnOnce(&mut Vec<Entry<K, C>>) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use super::*;

    type Connections = PersistentConnections<&'static str, u32>;

    fn get(connections: &Connections, number: u32) -> Arc<u32> {
        connections
            .get(&"dsn", |_| Ok::<_, Infallible>(Arc::new(number)))
            .unwrap()
    }

    #[test]
    fn a_request_gets_its_own_connection_again() {
        let connections = Connections::new();
        let first = get(&connections, 1);
        assert!(Arc::ptr_eq(&first, &get(&connections, 2)));
    }

    #[test]
    fn a_connection_in_use_does_not_go_to_another_request() {
        let connections = Connections::new();
        let first = get(&connections, 1);
        let other = thread::scope(|scope| scope.spawn(|| *get(&connections, 2)).join().unwrap());
        assert_eq!((1, 2), (*first, other));
    }

    #[test]
    fn the_next_request_gets_a_free_connection() {
        let connections = Connections::new();
        drop(get(&connections, 1));
        let next = thread::scope(|scope| scope.spawn(|| *get(&connections, 2)).join().unwrap());
        assert_eq!(1, next);
    }
}
