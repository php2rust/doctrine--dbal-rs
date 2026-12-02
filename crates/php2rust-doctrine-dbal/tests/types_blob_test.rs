//! Port of tests/Types/BlobTest.php at doctrine/dbal
//! c435cd7ea33e17d2a89288caf994cf3d4549b879. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/BlobTest.php

use crate::types_support;

use php_value::Value;
use php2rust_doctrine_dbal::types::{BlobType, Type};
use types_support::StubPlatform;

#[test]
fn testBlobNullConvertsToPHPValue() {
    let (platform, type_) = (StubPlatform::new(), BlobType);
    assert!(
        type_
            .convert_to_php_value(&Value::Null, &platform)
            .unwrap()
            .is_null()
    );
}
