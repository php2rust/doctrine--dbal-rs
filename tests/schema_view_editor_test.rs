//! Port of tests/Schema/ViewEditorTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's.
//!
//! Upstream: doctrine/dbal tests/Schema/ViewEditorTest.php

use php2rust_doctrine_dbal::schema::View;
use php2rust_doctrine_dbal::schema::name::OptionallyQualifiedName;
use schema_support::expect_exception;

use crate::schema_support;

#[test]
fn testSetUnquotedName() {
    let view = View::editor()
        .set_unquoted_name("active_users", None)
        .set_sql("SELECT 1")
        .create()
        .unwrap();

    assert_eq!(
        OptionallyQualifiedName::unquoted("active_users", None).unwrap(),
        view.get_object_name().unwrap()
    );
}

#[test]
fn testSetQuotedName() {
    let view = View::editor()
        .set_quoted_name("active_users", None)
        .set_sql("SELECT 1")
        .create()
        .unwrap();

    assert_eq!(
        OptionallyQualifiedName::quoted("active_users", None).unwrap(),
        view.get_object_name().unwrap()
    );
}

#[test]
fn testNameNotSet() {
    let editor = View::editor().set_sql("SELECT 1");

    expect_exception("InvalidViewDefinition", editor.create());
}

#[test]
fn testSqlNotSet() {
    let editor = View::editor().set_unquoted_name("active_users", None);

    expect_exception("InvalidViewDefinition", editor.create());
}

#[test]
fn testEdit() {
    let view = View::editor()
        .set_unquoted_name("active_users", None)
        .set_sql("SELECT 1")
        .create()
        .unwrap();

    assert_eq!(view, view.edit().unwrap().create().unwrap());
}
