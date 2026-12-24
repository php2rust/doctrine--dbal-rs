//! What the port reports to doctrine/deprecations
//! ([`Deprecation`]), as the package `doctrine/dbal`.
//!
//! A deprecation is triggered from functions that give no `Thrown` of an
//! error handler: what a handler throws for a deprecation is dropped here,
//! where PHP lets it leave the function. The place the deprecated function
//! was called from is not known (`native code:0` in the message).
//! `Deprecation::triggerIfCalledFromOutside()` is raised only by the
//! public entry points; the package's own code calls internal variants
//! that do not raise it, which gives PHP's result for callers outside
//! the package (an application or a test). A method that the package's own
//! code calls too is `#[track_caller]` and asks
//! [`trigger_if_caller_is_outside()`], which looks at the caller's file, as
//! PHP looks at the backtrace.
//!
//! Upstream: none

use std::fmt::{self, Display};
use std::panic::Location;

pub use php2rust_doctrine_deprecations::Deprecation;

/// The message, built only when a backend uses it.
struct Message<F>(F);

impl<F: Fn() -> String> Display for Message<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&(self.0)())
    }
}

/// `Deprecation::enableTrackingDeprecations()`.
pub fn enable_tracking_deprecations() {
    Deprecation::enable_tracking_deprecations();
}

/// `Deprecation::disable()`.
pub fn disable() {
    Deprecation::disable();
}

/// How many times the deprecation `link` was triggered on this thread
/// while it was not disabled.
pub fn count(link: &str) -> i64 {
    Deprecation::count(link)
}

/// `Deprecation::trigger('doctrine/dbal', $link, $message, ...)`.
#[track_caller]
pub(crate) fn trigger(link: &str, message: impl Fn() -> String) {
    let _ = Deprecation::trigger("doctrine/dbal", link, Message(message));
}

/// `Deprecation::triggerIfCalledFromOutside('doctrine/dbal', ...)`: called
/// by a public method that the package's own code reaches through an
/// internal path, so that only an application's (or a test's) call
/// triggers it, as in PHP.
#[track_caller]
pub(crate) fn trigger_if_called_from_outside(link: &str, message: impl Fn() -> String) {
    trigger(link, message);
}

/// `Deprecation::triggerIfCalledFromOutside('doctrine/dbal', ...)` in a
/// `#[track_caller]` method: triggers unless this package's own source has
/// the call.
///
/// The body of such a method must not call another one: that would see the
/// first method's caller. The body is a function of its own then.
#[track_caller]
pub(crate) fn trigger_if_caller_is_outside(link: &str, message: impl Fn() -> String) {
    // The path of this file without its name: the package's `src`
    // directory, as the compiler writes the path of each caller.
    let source = file!().trim_end_matches("deprecations.rs");
    if !Location::caller().file().starts_with(source) {
        trigger(link, message);
    }
}
