//! Port of tests/Types/Exception/TypeAlreadyRegisteredTest.php at doctrine/dbal
//! c435cd7ea33e17d2a89288caf994cf3d4549b879. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/Exception/TypeAlreadyRegisteredTest.php

use php2rust_doctrine_dbal::types::{TypesException, get_type};

#[test]
fn testNew() {
    let exception = TypesException::type_already_registered(&get_type("string").unwrap());

    // '/Type of the class Doctrine\\\DBAL\\\Types\\\StringType@([0-9a-zA-Z]+) is already registered./'
    let message = exception.message();
    let rest = message
        .strip_prefix("Type of the class Doctrine\\DBAL\\Types\\StringType@")
        .unwrap_or_else(|| panic!("{message}"));
    let hash_len = rest.bytes().take_while(u8::is_ascii_alphanumeric).count();
    assert!(hash_len > 0, "{message}");
    let tail = &rest[hash_len..];
    assert!(
        tail.starts_with(" is already registered") && tail.len() == " is already registered.".len(),
        "{message}"
    );
}
