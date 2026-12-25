//! The server's messages, from the `tracing` events of tiberius.
//!
//! The crate's streams give the first error only. It also reports every
//! error, with its number, as an event while it reads the response, and
//! the text of every informational message. Of those only the one that
//! follows many errors is taken: the others have no number, and look like
//! the crate's own notes. A subscriber of this module
//! collects them on the thread that reads; it is active only during the
//! call. A program that is built without these events
//! (`tracing/release_max_level_off`) gets the first error alone.
//!
//! Upstream: none

use std::cell::RefCell;
use std::fmt::Debug;
use std::pin::pin;
use std::sync::OnceLock;
use std::{future, mem};

use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::span::{Attributes, Id, Record};
use tracing::{Dispatch, Event, Level, Metadata, Subscriber, dispatcher};

/// The module of tiberius that reads the server's tokens.
const TOKENS: &str = "tiberius::tds::stream::token";

/// Message 3621, which the server sends after an error that ended a
/// statement.
pub(super) const TERMINATED: &str = "The statement has been terminated.";

thread_local! {
    static MESSAGES: RefCell<Vec<Message>> = const { RefCell::new(Vec::new()) };
}

/// A message of the server.
#[derive(Debug)]
pub(super) enum Message {
    /// An error: its number and text.
    Error { code: u32, text: String },
    /// The informational message [`TERMINATED`].
    Terminated,
}

/// Runs a call and collects the messages it reads, for [`take`]. The thread
/// can poll other calls while this one waits, so the call keeps its messages
/// between two polls.
pub(super) async fn capture<T>(call: impl Future<Output = T>) -> T {
    // With a single dispatcher `tracing` asks only the reading thread's
    // default whether an event is wanted, and keeps the answer: an event
    // first met outside a call would stay off. With two it asks them all.
    static COLLECTORS: OnceLock<[Dispatch; 2]> = OnceLock::new();
    let [collector, _] =
        COLLECTORS.get_or_init(|| [Dispatch::new(Collector), Dispatch::new(Collector)]);
    let mut call = pin!(call);
    let mut own = Vec::new();
    future::poll_fn(|context| {
        MESSAGES.with(|current| mem::swap(&mut *current.borrow_mut(), &mut own));
        let result = dispatcher::with_default(collector, || call.as_mut().poll(context));
        MESSAGES.with(|current| mem::swap(&mut *current.borrow_mut(), &mut own));
        result
    })
    .await
}

/// The messages since the last call.
pub(super) fn take() -> Vec<Message> {
    MESSAGES.with(|messages| mem::take(&mut *messages.borrow_mut()))
}

/// The subscriber: it takes the two events and nothing else.
struct Collector;

impl Subscriber for Collector {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.is_event()
            && metadata.target() == TOKENS
            && matches!(*metadata.level(), Level::ERROR | Level::DEBUG)
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(LevelFilter::DEBUG)
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let message = if *event.metadata().level() == Level::ERROR {
            Message::Error {
                code: fields.code,
                text: fields.text,
            }
        } else if fields.text == TERMINATED {
            Message::Terminated
        } else {
            return;
        };
        MESSAGES.with(|messages| messages.borrow_mut().push(message));
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// The fields of an event.
#[derive(Default)]
struct Fields {
    code: u32,
    text: String,
}

impl Visit for Fields {
    fn record_u64(&mut self, field: &Field, value: u64) {
        if field.name() == "code" {
            self.code = u32::try_from(value).unwrap_or(0);
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == "message" {
            self.text = format!("{value:?}");
        }
    }
}
