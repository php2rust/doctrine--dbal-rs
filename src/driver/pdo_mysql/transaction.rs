//! `PDO::inTransaction()` on the `mysql` crate.
//!
//! PDO reads the state in the status that the server sends with each
//! answer, so it sees a `COMMIT` that runs as a statement and the implicit
//! commit of a `CREATE TABLE`. The crate keeps that status to itself, but
//! gives the changes that the server reports about the session, and
//! `session_track_transaction_info` makes the state of the transaction one
//! of them (`MySQL` 5.7, `MariaDB` 10.3).
//!
//! The server reports a change only with the answer of a statement without
//! rows, and the crate gives only the last answer of several. `MySQL` also
//! reports the end of the transaction for a `CREATE TEMPORARY TABLE`, which
//! does not end it, and reports nothing more until the next one starts. What
//! can be unknown after a statement is asked for when somebody needs it.
//!
//! Upstream: none

use mysql::prelude::Queryable as _;
use mysql::session_state_change::SessionStateChange;
use mysql::{Conn, SessionStateInfo};

const TRACK: &str = "SET SESSION session_track_transaction_info = 'STATE'";

/// Whether the server can know more than the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Known {
    Yes,
    /// A statement with rows can start a transaction when `autocommit` is
    /// off. The server reports the change with its next answer.
    Reported,
    /// The answers of several statements are lost, or the end that the
    /// server reported can be none.
    No,
}

/// The state of the transaction.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about the server's session"
)]
#[derive(Debug)]
pub(super) struct Transaction {
    active: bool,
    autocommit: bool,
    /// Whether the server reports the changes. If not, only the
    /// connection's own methods change the state.
    tracked: bool,
    known: Known,
}

impl Transaction {
    /// The state of a new connection.
    pub fn new(connection: &mut Conn) -> Self {
        let autocommit = connection
            .query_first::<bool, _>("SELECT @@autocommit")
            .ok()
            .flatten()
            .unwrap_or(true);
        Self {
            active: false,
            autocommit,
            tracked: connection.query_drop(TRACK).is_ok(),
            known: Known::Yes,
        }
    }

    /// Sets the state after a method of the connection.
    pub const fn set(&mut self, active: bool) {
        self.active = active;
        self.known = Known::Yes;
    }

    /// Reads the changes that came with the answer of a statement.
    /// `several`: its SQL can hold more than one.
    #[expect(clippy::fn_params_excessive_bools, reason = "two facts about the SQL")]
    pub fn read(&mut self, connection: &Conn, rows: bool, several: bool) {
        if !self.tracked {
            return;
        }
        let changes = connection.session_state_changes().unwrap_or_default();
        let mut reported = false;
        for change in changes
            .iter()
            .filter_map(|info| SessionStateInfo::decode(info).ok())
        {
            match change {
                SessionStateChange::TransactionState(state) => {
                    // `T` is an explicit transaction and `I` an implicit one.
                    let active = matches!(state.as_bytes().first(), Some(b'T' | b'I'));
                    self.known = if self.active && !active && self.autocommit {
                        Known::No
                    } else {
                        self.active = active;
                        Known::Yes
                    };
                    reported = true;
                }
                SessionStateChange::SystemVariables(variables) => {
                    for variable in variables {
                        if variable.name_bytes() == b"autocommit" {
                            self.autocommit = variable.value_bytes() == b"ON";
                        }
                    }
                }
                _ => {}
            }
        }
        if several && !reported {
            self.known = Known::No;
        } else if rows && !self.autocommit && self.known == Known::Yes {
            self.known = Known::Reported;
        }
    }

    /// Whether a transaction is active. `connection` is `None` while it has
    /// other work, and the answer is then the last known one.
    pub fn is_active(&mut self, connection: Option<&mut Conn>) -> bool {
        if self.known != Known::Yes
            && let Some(connection) = connection
        {
            self.ask(connection);
        }
        self.active
    }

    fn ask(&mut self, connection: &mut Conn) {
        if self.known == Known::No {
            if let Ok(Some(autocommit)) = connection.query_first("SELECT @@autocommit") {
                self.autocommit = autocommit;
            }
            if self.autocommit {
                // Outside a transaction the server forgets a savepoint at
                // once, and does not know the one to release.
                let name = "DOCTRINE_DBAL_IN_TRANSACTION";
                self.active = connection.query_drop(format!("SAVEPOINT {name}")).is_ok()
                    && connection
                        .query_drop(format!("RELEASE SAVEPOINT {name}"))
                        .is_ok();
                // The server may not report the end of an active one.
                if !self.active {
                    self.known = Known::Yes;
                }
                return;
            }
        }
        self.known = Known::Yes;
        if connection.query_drop(TRACK).is_ok() {
            self.read(connection, false, false);
        }
    }
}
