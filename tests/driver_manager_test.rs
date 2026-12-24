//! Port of tests/DriverManagerTest.php. The `databaseUrlProvider` rows are
//! upstream's, recorded (tests/data/connection.json).
//! `testCustomWrapper`'s `createStub(Connection::class)` is a class that
//! extends `Connection` and overrides nothing, registered as a wrapper
//! class.
//!
//! Upstream: doctrine/dbal tests/DriverManagerTest.php

use connection_support::{array, data, s};
use php2rs_compatibility_tools::value::vectors::{decode, phpunit_equals};
use php2rs_compatibility_tools::value::{Key, Value};
use php2rs_doctrine_dbal::tools::DsnParser;
use php2rs_doctrine_dbal::{
    Connection, DriverManager, WrapperClass, is_connection_class, register_wrapper_class,
};

use crate::connection_support;

#[test]
fn testCheckParams() {
    let e = DriverManager::get_connection(array::<&str>([]), None).unwrap_err();
    assert!(e.is_instance_of("Doctrine\\DBAL\\Exception"));
}

#[test]
fn testInvalidDriver() {
    let e =
        DriverManager::get_connection(array([("driver", s("invalid_driver"))]), None).unwrap_err();
    assert!(e.is_instance_of("Doctrine\\DBAL\\Exception"));
}

#[test]
fn testDefaultWrapper() {
    let conn = DriverManager::get_connection(
        array([
            ("driver", s("pdo_sqlite")),
            ("memory", Value::Bool(true)),
            ("wrapperClass", s(Connection::CLASS)),
        ]),
        None,
    );
    assert!(conn.is_ok());
}

/// The class of `createStub(Connection::class)`.
const CONNECTION_STUB: &str = "MockObject_Connection_4f2c1d0e";

#[test]
fn testCustomWrapper() {
    register_wrapper_class(WrapperClass {
        name: CONNECTION_STUB,
        construct: |params, driver, config| Ok(Connection::new(params, driver, config)),
    });
    let wrapper_class = CONNECTION_STUB;

    let options = array([
        ("driver", s("sqlite3")),
        ("memory", Value::Bool(true)),
        ("wrapperClass", s(wrapper_class)),
    ]);

    let conn = DriverManager::get_connection(options, None).unwrap();
    assert!(conn.instance_of(wrapper_class));
    assert_eq!(conn.class(), wrapper_class);
    assert!(conn.instance_of(Connection::CLASS));
    assert!(is_connection_class(b"\\mockobject_connection_4F2C1D0E"));
    assert!(!is_connection_class(b"stdClass"));
}

#[test]
fn testInvalidWrapperClass() {
    let e = DriverManager::get_connection(
        array([
            ("driver", s("pdo_sqlite")),
            ("memory", Value::Bool(true)),
            ("wrapperClass", s("stdClass")),
        ]),
        None,
    )
    .unwrap_err();
    assert!(e.is_instance_of("Doctrine\\DBAL\\Exception"));
}

#[test]
fn testInvalidDriverClass() {
    let e =
        DriverManager::get_connection(array([("driverClass", s("stdClass"))]), None).unwrap_err();
    assert!(e.is_instance_of("Doctrine\\DBAL\\Exception"));
}

#[test]
fn testValidDriverClass() {
    let driver_class = "Doctrine\\DBAL\\Driver\\PDO\\MySQL\\Driver";
    let conn =
        DriverManager::get_connection(array([("driverClass", s(driver_class))]), None).unwrap();
    assert_eq!(conn.get_driver().class(), driver_class);
}

#[test]
fn testDatabaseUrl() {
    let rows = data()["providers"]["DriverManagerTest"]["testDatabaseUrl"]["rows"]
        .as_array()
        .unwrap();
    assert_ne!(rows.as_slice(), &[] as &[serde_json::Value]);
    for row in rows {
        let name = row[0].as_str().unwrap();
        let args = row[1].as_array().unwrap();
        let Value::String(url) = decode(&args[0]).unwrap() else {
            panic!("url");
        };
        let Value::Array(mut params) = decode(&args[1]).unwrap() else {
            panic!("params");
        };
        let expected = decode(&args[2]).unwrap();
        let parser = DsnParser::new([("mysql", "pdo_mysql"), ("sqlite", "pdo_sqlite")]);
        // array_merge($params, $parser->parse($url))
        for (key, value) in parser.parse(url.as_bytes()).unwrap().iter() {
            params.insert(key.clone(), value.clone());
        }
        let conn = DriverManager::get_connection(params, None);
        let Value::Array(expected) = expected else {
            let e = conn.unwrap_err();
            assert!(e.is_instance_of("Doctrine\\DBAL\\Exception"), "{name}: {e}");
            continue;
        };
        let conn = conn.unwrap_or_else(|e| panic!("{name}: {e}"));
        let params = conn.get_params();
        for (key, value) in expected.iter() {
            if *key == Key::from("driver") || *key == Key::from("driverClass") {
                let class = value.as_string().unwrap().to_string_lossy().into_owned();
                assert_eq!(conn.get_driver().class(), class, "{name}");
            } else {
                let actual = params.get(key).cloned().unwrap_or(Value::Null);
                assert!(
                    phpunit_equals(value, &actual),
                    "{name}: {key:?} expected {value:?}, got {actual:?}"
                );
            }
        }
    }
}
