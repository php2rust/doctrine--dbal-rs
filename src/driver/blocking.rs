//! How the drivers of this port run their work: at the first poll, without
//! holding up the other tasks of an asynchronous server.
//!
//! The clients behind the drivers block their thread, because a lazy load
//! has to finish where PHP code reads a property (doctrine--orm-rs
//! PLAN.md, D1 and D4). On a worker of tokio's multi-thread runtime that
//! would also stop every task that waits for the same worker, so the worker
//! first hands them to another thread.
//!
//! Upstream: none

use tokio::runtime::{Handle, RuntimeFlavor};
use tokio::task::block_in_place;

use super::BoxFuture;

/// A future that does `work`, which can block, when it is first polled.
///
/// Outside a runtime, and on a current-thread runtime, which has no other
/// thread for the tasks, `work` just blocks the thread.
///
/// # Panics
///
/// The future panics in a `tokio::task::LocalSet` on a multi-thread
/// runtime, as [`block_in_place`] does: its tasks cannot move.
pub fn blocking<'a, T>(work: impl FnOnce() -> T + Send + 'a) -> BoxFuture<'a, T> {
    Box::pin(async move {
        let on_multi_thread_runtime = Handle::try_current()
            .is_ok_and(|handle| handle.runtime_flavor() == RuntimeFlavor::MultiThread);
        if on_multi_thread_runtime {
            block_in_place(work)
        } else {
            work()
        }
    })
}
