//! A synchronous caller polls a call once and drops it when it is not done.
//! A driver that waits must not start work for such a caller: the server
//! would execute a statement (`BEGIN`, an `INSERT`) whose caller was told
//! that it did not run.
//!
//! Upstream: none

use std::cell::Cell;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

thread_local! {
    /// The call that this thread polls comes from [`poll_now`].
    static POLLED_ONCE: Cell<bool> = const { Cell::new(false) };
}

/// Sets [`POLLED_ONCE`] back at the end of a call, also when it panics.
struct Restore(bool);

impl Drop for Restore {
    fn drop(&mut self) {
        POLLED_ONCE.set(self.0);
    }
}

/// What a synchronous caller can get from `future`: its output when it does
/// not wait, or `None`.
///
/// A driver that blocks always gives its output. A connection with the
/// parameter `async` sends nothing to its server from here, so a call that
/// gives `None` has not executed its next statement.
pub fn poll_now<F: Future>(future: F) -> Option<F::Output> {
    let _restore = Restore(POLLED_ONCE.replace(true));
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => Some(output),
        Poll::Pending => None,
    }
}

/// Whether the caller polls once ([`poll_now`]), so that a driver that has
/// to wait must not start its work.
#[cfg(any(
    feature = "pdo_pgsql",
    feature = "pdo_mysql",
    feature = "mysqli",
    feature = "sqlsrv"
))]
pub(crate) fn is_polled_once() -> bool {
    POLLED_ONCE.get()
}

#[cfg(test)]
mod tests {
    use std::future;

    use super::poll_now;

    #[test]
    fn a_call_that_does_not_wait_gives_its_output() {
        assert_eq!(poll_now(future::ready(1)), Some(1));
    }

    #[test]
    fn a_call_that_waits_gives_none() {
        assert_eq!(poll_now(future::pending::<i32>()), None);
    }
}
