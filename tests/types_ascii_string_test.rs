//! Port of tests/Types/AsciiStringTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/AsciiStringTest.php

use php2rs_compatibility_tools::value::{Value, php_array};
use php2rs_doctrine_dbal::ParameterType;
use php2rs_doctrine_dbal::types::{AsciiStringType, Type};
use types_support::StubPlatform;

use crate::types_support;

#[test]
fn testReturnCorrectBindingType() {
    let type_ = AsciiStringType;
    assert_eq!(type_.get_binding_type(), ParameterType::Ascii);
}

#[test]
fn testDelegateToPlatformForSqlDeclaration() {
    let type_ = AsciiStringType;
    let column_definitions = [
        php_array!["length" => 12, "fixed" => true],
        php_array!["length" => 14],
    ];

    for column in column_definitions {
        let platform = StubPlatform::new();
        type_.get_sql_declaration(&column, &platform).unwrap();

        assert_eq!(platform.calls("getAsciiStringTypeDeclarationSQL"), 1);
        assert_eq!(
            platform.arguments("getAsciiStringTypeDeclarationSQL"),
            vec![vec![Value::Array(column)]]
        );
    }
}
