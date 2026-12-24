//! Port of tests/Driver/Mysqli/ConnectionTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e (the `mysqli` cargo feature).
//! The driver refuses the parameters before it connects, so no server is
//! needed.
//!
//! Upstream: doctrine/dbal tests/Driver/Mysqli/ConnectionTest.php
#![cfg(feature = "mysqli")]

use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::Exception;
use php2rs_doctrine_dbal::driver::Driver as _;
use php2rs_doctrine_dbal::driver::mysqli::Driver;

#[tokio::test]
async fn testHostnameIsRequiredForPersistentConnection() {
    let mut params = PhpArray::new();
    params.insert("persistent", Value::Bool(true));
    let Err(e) = Driver::new().connect(&params).await else {
        panic!("expected HostRequired");
    };
    assert!(e.is_instance_of(Exception::MYSQLI_HOST_REQUIRED), "{e}");
}
