//! How a driver waits for its server: the connection parameter `async`.
//!
//! The code of a driver that has both modes is written once, as futures.
//! In [`Mode::Async`] its sockets are Tokio's, so a query that waits gives
//! its thread back. In [`Mode::Blocking`], the default, its sockets block,
//! so the same futures finish when they are first polled, as synchronous
//! PHP code needs it (doctrine--orm-rs PLAN.md, D1 and D4).
//!
//! Upstream: none

use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;
use std::{future, thread};

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use tokio::runtime::Handle;

use super::BoxFuture;
use super::blocking::blocking;
use super::poll_now::is_polled_once;
use crate::Exception;

/// How a connection waits for its server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Each call blocks its thread and finishes at the first poll.
    Blocking,
    /// Each call gives its thread back while it waits.
    Async,
}

impl Mode {
    /// The mode that the connection parameter `async` asks for.
    ///
    /// # Errors
    ///
    /// A `LogicException` for the async mode outside a Tokio runtime, where
    /// Tokio's sockets would panic.
    pub fn of(params: &PhpArray) -> Result<Self, Exception> {
        if !params
            .get(&Key::from("async"))
            .is_some_and(Value::is_truthy)
        {
            return Ok(Self::Blocking);
        }
        if Handle::try_current().is_err() {
            return Err(Exception::new(
                Exception::LOGIC_EXCEPTION,
                "The connection parameter \"async\" needs a Tokio runtime.",
            ));
        }
        Ok(Self::Async)
    }

    /// The future of a driver call that does `work` in this mode. In the
    /// async mode it does not start while a synchronous caller polls it
    /// ([`super::poll_now`]).
    pub fn run<'a, T: 'a>(self, work: impl Future<Output = T> + Send + 'a) -> BoxFuture<'a, T> {
        match self {
            Self::Blocking => blocking(move || complete(work)),
            Self::Async => Box::pin(async move {
                future::poll_fn(|context| {
                    if is_polled_once() {
                        context.waker().wake_by_ref();
                        return Poll::Pending;
                    }
                    Poll::Ready(())
                })
                .await;
                work.await
            }),
        }
    }

    /// As [`Self::run`], for `work` that sends nothing to the server: a
    /// synchronous caller gets its result too.
    pub fn run_locally<'a, T: 'a>(
        self,
        work: impl Future<Output = T> + Send + 'a,
    ) -> BoxFuture<'a, T> {
        match self {
            Self::Blocking => self.run(work),
            Self::Async => Box::pin(work),
        }
    }
}

/// Wakes a thread that [`complete`] parked.
struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Runs `work` to the end on this thread. On a blocking socket it only
/// waits here for another thread to give back the connection.
pub(crate) fn complete<T>(work: impl Future<Output = T>) -> T {
    // Without Tokio's budget for a task: a task that has used it up would
    // get no more of it inside this one poll, and wait forever.
    let mut work = pin!(tokio::task::unconstrained(work));
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    loop {
        match work.as_mut().poll(&mut context) {
            Poll::Ready(value) => return value,
            Poll::Pending => thread::park(),
        }
    }
}
