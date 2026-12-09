//! `exception::ancestors()`: the classes and interfaces each DBAL exception
//! is an instance of, as PHP's `class_parents()` and `class_implements()`
//! give them for doctrine/dbal's classes, and the same answers as
//! `Exception::is_instance_of()`.
//!
//! Upstream: none

use php2rust_doctrine_dbal::Exception;
use php2rust_doctrine_dbal::exception::ancestors;

fn assert_ancestors(class: &str, expected: &[&str]) {
    let mut actual = ancestors(class);
    actual.sort_unstable();
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    assert_eq!(expected, actual, "{class}");
}

#[test]
fn unique_constraint_violation() {
    assert_ancestors(
        Exception::UNIQUE_CONSTRAINT_VIOLATION_EXCEPTION,
        &[
            Exception::CONSTRAINT_VIOLATION_EXCEPTION,
            Exception::SERVER_EXCEPTION,
            Exception::DRIVER_EXCEPTION,
            r"Doctrine\DBAL\Exception",
            r"Doctrine\DBAL\Driver\Exception",
            "Exception",
            "Throwable",
        ],
    );
}

#[test]
fn deadlock_is_retryable() {
    assert_ancestors(
        Exception::DEADLOCK_EXCEPTION,
        &[
            Exception::SERVER_EXCEPTION,
            Exception::RETRYABLE_EXCEPTION,
            Exception::DRIVER_EXCEPTION,
            r"Doctrine\DBAL\Exception",
            r"Doctrine\DBAL\Driver\Exception",
            "Exception",
            "Throwable",
        ],
    );
}

#[test]
fn column_length_required() {
    assert_ancestors(
        Exception::COLUMN_LENGTH_REQUIRED,
        &[
            r"Doctrine\DBAL\Exception\InvalidColumnType",
            r"Doctrine\DBAL\Exception",
            "LogicException",
            "Exception",
            "Throwable",
        ],
    );
}

#[test]
fn regular_expression_error() {
    assert_ancestors(
        Exception::REGULAR_EXPRESSION_ERROR,
        &[
            Exception::PARSER_EXCEPTION_INTERFACE,
            "RuntimeException",
            "Exception",
            "Throwable",
        ],
    );
}

/// `RegularExpressionError::new()` after `preg_match()` hit
/// `pcre.backtrack_limit` in PHP 8.3: `preg_last_error_msg()` and
/// `preg_last_error()` (`PREG_BACKTRACK_LIMIT_ERROR`).
#[test]
fn regular_expression_error_new() {
    let e = Exception::regular_expression_error("Backtrack limit exhausted", 2);
    assert_eq!(
        (
            Exception::REGULAR_EXPRESSION_ERROR,
            "Backtrack limit exhausted".to_owned(),
            2
        ),
        (e.class(), e.message().to_string(), e.code()),
    );
}

#[test]
fn not_a_dbal_class() {
    assert_ancestors(r"App\Nope", &[]);
}

#[test]
fn is_instance_of_agrees() {
    let e = Exception::new(Exception::UNIQUE_CONSTRAINT_VIOLATION_EXCEPTION, "");
    for parent in ancestors(e.class()) {
        assert!(e.is_instance_of(parent), "{parent}");
    }
    assert!(!e.is_instance_of("LogicException"));
}
