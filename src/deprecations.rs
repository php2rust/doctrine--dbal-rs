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
//! the package (an application or a test).
//!
//! Upstream: none

use std::fmt::{self, Display};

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
