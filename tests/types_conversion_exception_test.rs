//! Port of tests/Types/ConversionExceptionTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/ConversionExceptionTest.php

use std::sync::Arc;

use common::{bytes, provider};
use php2rs_compatibility_tools::value::object::StdClass;
use php2rs_compatibility_tools::value::stream::tmpfile;
use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::types::{ConversionException, Previous};
use types_support::provider_value;

use crate::{common, types_support};

/// `self::createStub(Throwable::class)`.
#[derive(Debug)]
struct StubThrowable;

impl std::fmt::Display for StubThrowable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("stub")
    }
}

impl std::error::Error for StubThrowable {}

fn stub_throwable() -> Previous {
    Arc::new(StubThrowable)
}

fn same(a: Option<&Previous>, b: &Previous) -> bool {
    a.is_some_and(|a| Arc::ptr_eq(a, b))
}

#[test]
fn testConversionFailedPreviousException() {
    let previous = stub_throwable();

    let exception = ConversionException::value_not_convertible(
        &"foo".into(),
        "foo",
        None,
        Some(Arc::clone(&previous)),
    )
    .unwrap();

    assert!(same(exception.previous(), &previous));
}

#[test]
fn testConversionFailedInvalidTypeWithScalar() {
    let rows = provider(
        "Types/ConversionExceptionTest",
        "testConversionFailedInvalidTypeWithScalar",
    );
    assert_eq!(rows.len(), 7);
    for (name, args) in rows {
        let scalar_value = provider_value(&args[0]);
        let expected = bytes(&args[1]);
        let exception =
            ConversionException::invalid_type(&scalar_value, "foo", &["bar", "baz"], None);

        let message = exception.message().as_bytes();
        assert!(
            message
                .windows(expected.len())
                .any(|w| w == expected.as_slice()),
            "{name}: {:?} does not contain {:?}",
            exception.message(),
            String::from_utf8_lossy(&expected)
        );
    }
}

/// `nonScalarsProvider()`: `[]`, `new stdClass()` and `tmpfile()`, each
/// with what `get_debug_type()` gives for it in PHP 8.4.
fn non_scalars_provider() -> Vec<(Value, &'static str)> {
    vec![
        (Value::Array(PhpArray::new()), "array"),
        (StdClass::object(PhpArray::new()), "stdClass"),
        (Value::Resource(tmpfile().unwrap()), "resource (stream)"),
    ]
}

#[test]
fn testConversionFailedInvalidTypeWithNonScalar() {
    for (non_scalar, debug_type) in non_scalars_provider() {
        let exception =
            ConversionException::invalid_type(&non_scalar, "foo", &["bar", "baz"], None);

        assert_eq!(
            exception.message().as_bytes(),
            format!(
                "Could not convert PHP value of type {debug_type} to type foo. Expected one of the following types: bar, baz.",
            )
            .as_bytes()
        );
    }
}

#[test]
fn testConversionFailedInvalidTypePreviousException() {
    let previous = stub_throwable();

    let exception = ConversionException::invalid_type(
        &"foo".into(),
        "foo",
        &["bar", "baz"],
        Some(Arc::clone(&previous)),
    );

    assert!(same(exception.previous(), &previous));
}

#[test]
fn testConversionFailedFormatPreservesPreviousException() {
    let previous = stub_throwable();

    let exception = ConversionException::invalid_format(
        b"foo",
        "bar",
        Some("baz"),
        Some(Arc::clone(&previous)),
    );

    assert!(same(exception.previous(), &previous));
}
