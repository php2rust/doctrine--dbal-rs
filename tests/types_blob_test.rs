//! Port of tests/Types/BlobTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e. Names and assertions are
//! PHPUnit's; `createStub()`/`createMock()` platforms are
//! `types_support::StubPlatform`.
//!
//! Upstream: doctrine/dbal tests/Types/BlobTest.php

use php2rs_compatibility_tools::value::Value;
use php2rs_doctrine_dbal::types::{BlobType, Type};
use types_support::StubPlatform;

use crate::types_support;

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
