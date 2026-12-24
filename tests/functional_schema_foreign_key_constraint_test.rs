//! Port of tests/Functional/Schema/ForeignKeyConstraintTest.php on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server). A data provider's cases run in one test, in
//! order, without the `RESTRICT` case that upstream marks incomplete on
//! `SQLite`. testDeferrabilityIntrospection, marked incomplete on
//! `SQLite` altogether, runs on `PostgreSQL` and Oracle
//! (`tests/servers_support`).
//!
//! Upstream: doctrine/dbal tests/Functional/Schema/ForeignKeyConstraintTest.php

use connection_support::array;
use php2rs_compatibility_tools::value::vectors::phpunit_equals;
use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_doctrine_dbal::Connection;
use php2rs_doctrine_dbal::schema::{
    AbstractSchemaManager, ForeignKeyConstraint, ForeignKeyConstraintEditor, ReferentialAction,
    Table,
};
use php2rs_doctrine_dbal::types::Types;
use schema_manager_support::{
    assert_foreign_key_constraint_list_equals, column, drop_table_if_exists, foreign_key,
    primary_key, schema_manager,
};
use servers_support::{On, for_each};

use crate::{connection_support, schema_manager_support, servers_support, test_util};

#[tokio::test]
async fn testUnnamedForeignKeyConstraint() {
    let connection = test_util::connection().await;
    drop_table_if_exists(&connection, "users").await;
    drop_table_if_exists(&connection, "roles").await;
    drop_table_if_exists(&connection, "teams").await;

    let roles = Table::editor()
        .set_unquoted_name("roles", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    let teams = Table::editor()
        .set_unquoted_name("teams", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    let users = Table::editor()
        .set_unquoted_name("users", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("role_id", Types::INTEGER).create().unwrap(),
            column("team_id", Types::INTEGER).create().unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .set_foreign_key_constraints(vec![
            foreign_key(None, &["role_id"], "roles", &["id"]),
            foreign_key(None, &["team_id"], "teams", &["id"]),
        ])
        .create()
        .unwrap();

    let sm = schema_manager(&connection).await;
    sm.create_table(&roles).await.unwrap();
    sm.create_table(&teams).await.unwrap();
    sm.create_table(&users).await.unwrap();

    let table = sm
        .introspect_table_by_unquoted_name("users", None)
        .await
        .unwrap();
    assert_eq!(2, table.get_foreign_keys().len());
}

#[tokio::test]
async fn testColumnIntrospection() {
    let connection = test_util::connection().await;
    drop_table_if_exists(&connection, "users").await;
    drop_table_if_exists(&connection, "roles").await;
    drop_table_if_exists(&connection, "teams").await;

    let roles = Table::editor()
        .set_unquoted_name("roles", None)
        .set_columns(vec![
            column("r_id1", Types::INTEGER).create().unwrap(),
            column("r_id2", Types::INTEGER).create().unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["r_id1", "r_id2"]))
        .create()
        .unwrap();

    let teams = Table::editor()
        .set_unquoted_name("teams", None)
        .set_columns(vec![
            column("t_id1", Types::INTEGER).create().unwrap(),
            column("t_id2", Types::INTEGER).create().unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["t_id1", "t_id2"]))
        .create()
        .unwrap();

    let foreign_key_constraints = vec![
        foreign_key(
            Some("fk_roles"),
            &["role_id1", "role_id2"],
            "roles",
            &["r_id1", "r_id2"],
        ),
        foreign_key(
            Some("fk_teams"),
            &["team_id1", "team_id2"],
            "teams",
            &["t_id1", "t_id2"],
        ),
    ];

    let users = Table::editor()
        .set_unquoted_name("users", None)
        .set_columns(vec![
            column("u_id1", Types::INTEGER).create().unwrap(),
            column("u_id2", Types::INTEGER).create().unwrap(),
            column("role_id1", Types::INTEGER).create().unwrap(),
            column("role_id2", Types::INTEGER).create().unwrap(),
            column("team_id1", Types::INTEGER).create().unwrap(),
            column("team_id2", Types::INTEGER).create().unwrap(),
        ])
        .set_foreign_key_constraints(foreign_key_constraints.clone())
        .set_primary_key_constraint(primary_key(&["u_id1", "u_id2"]))
        .create()
        .unwrap();

    let sm = schema_manager(&connection).await;
    sm.create_table(&roles).await.unwrap();
    sm.create_table(&teams).await.unwrap();
    sm.create_table(&users).await.unwrap();

    let table = sm.introspect_table("users").await.unwrap();

    assert_foreign_key_constraint_list_equals(
        &foreign_key_constraints.iter().collect::<Vec<_>>(),
        &table.get_foreign_keys().values().collect::<Vec<_>>(),
    );
}

/// `referentialActionProvider()` without `RESTRICT`, whose introspection
/// upstream marks incomplete on `SQLite` and `MySQL`.
const ACTIONS: [ReferentialAction; 4] = [
    ReferentialAction::Cascade,
    ReferentialAction::NoAction,
    ReferentialAction::SetDefault,
    ReferentialAction::SetNull,
];

/// `testReferentialActionIntrospection($setter, $action, $getter)`.
async fn test_referential_action_introspection(
    connection: &Connection,
    setter: impl FnOnce(ForeignKeyConstraintEditor, ReferentialAction) -> ForeignKeyConstraintEditor,
    action: ReferentialAction,
    getter: impl FnOnce(&ForeignKeyConstraint) -> ReferentialAction,
) {
    drop_table_if_exists(connection, "users").await;
    drop_table_if_exists(connection, "roles").await;

    let roles = Table::editor()
        .set_unquoted_name("roles", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    let editor = ForeignKeyConstraint::editor()
        .set_unquoted_referencing_column_names(&["role_id"])
        .set_unquoted_referenced_table_name("roles", None)
        .set_unquoted_referenced_column_names(&["id"]);

    let editor = setter(editor, action);

    let users = Table::editor()
        .set_unquoted_name("users", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("role_id", Types::INTEGER)
                .set_not_null(false)
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .set_foreign_key_constraints(vec![editor.create().unwrap()])
        .create()
        .unwrap();

    let sm = schema_manager(connection).await;
    sm.create_table(&roles).await.unwrap();
    sm.create_table(&users).await.unwrap();

    let constraints = sm.list_table_foreign_keys("users").await.unwrap();
    assert_eq!(1, constraints.len());

    assert_eq!(action, getter(&constraints[0]), "{}", action.value());
}

/// `platformSupportsReferentialAction($platform, $action)` (the platforms
/// of `ACTIONS`' exclusion of `RESTRICT`).
async fn platform_supports_referential_action(
    connection: &Connection,
    action: ReferentialAction,
) -> bool {
    if test_util::instance_of(connection, "SQLServerPlatform").await {
        return true;
    }
    if test_util::instance_of(connection, "OraclePlatform").await {
        return action != ReferentialAction::SetDefault;
    }
    if test_util::instance_of(connection, "DB2Platform").await {
        return action != ReferentialAction::SetDefault;
    }
    if test_util::is_mysql(connection).await
        && !test_util::instance_of(connection, "MySQL80Platform").await
    {
        return !matches!(
            action,
            ReferentialAction::SetDefault | ReferentialAction::SetNull | ReferentialAction::Cascade
        );
    }
    true
}

/// `platformSupportsOnUpdateAction($platform, $action)`.
async fn platform_supports_on_update_action(
    connection: &Connection,
    action: ReferentialAction,
) -> bool {
    if test_util::instance_of(connection, "OraclePlatform").await {
        return false;
    }
    if test_util::instance_of(connection, "DB2Platform").await {
        return !matches!(
            action,
            ReferentialAction::Cascade | ReferentialAction::SetDefault | ReferentialAction::SetNull
        );
    }
    platform_supports_referential_action(connection, action).await
}

#[tokio::test]
async fn testOnUpdateIntrospection() {
    for action in ACTIONS {
        let connection = test_util::connection().await;
        if !platform_supports_on_update_action(&connection, action).await {
            test_util::mark_test_skipped(
                "testOnUpdateIntrospection",
                &format!("the platform does not support ON UPDATE {}", action.value()),
            );
            continue;
        }
        test_referential_action_introspection(
            &connection,
            ForeignKeyConstraintEditor::set_on_update_action,
            action,
            |constraint| constraint.get_on_update_action().unwrap(),
        )
        .await;
    }
}

#[tokio::test]
async fn testOnDeleteIntrospection() {
    for action in ACTIONS {
        let connection = test_util::connection().await;
        if !platform_supports_referential_action(&connection, action).await {
            test_util::mark_test_skipped(
                "testOnDeleteIntrospection",
                &format!("the platform does not support ON DELETE {}", action.value()),
            );
            continue;
        }
        test_referential_action_introspection(
            &connection,
            ForeignKeyConstraintEditor::set_on_delete_action,
            action,
            |constraint| constraint.get_on_delete_action().unwrap(),
        )
        .await;
    }
}

/// The options of `deferrabilityOptionsProvider()`, in order.
fn deferrability(deferrable: Option<bool>, deferred: Option<bool>) -> PhpArray {
    array(
        [("deferrable", deferrable), ("deferred", deferred)]
            .into_iter()
            .filter_map(|(option, value)| Some((option, Value::Bool(value?)))),
    )
}

#[tokio::test]
async fn testDeferrabilityIntrospection() {
    let test = "testDeferrabilityIntrospection";
    for_each(test, &[On::PgSql, On::Oracle], async |connection| {
        // deferrabilityOptionsProvider()
        for (deferrable, deferred, expected_deferrable, expected_deferred) in [
            (None, None, false, false),
            // INITIALLY IMMEDIATE implies NOT DEFERRABLE
            (None, Some(false), false, false),
            // INITIALLY DEFERRED implies DEFERRABLE
            (None, Some(true), true, true),
            // NOT DEFERRABLE implies INITIALLY IMMEDIATE
            (Some(false), None, false, false),
            (Some(false), Some(false), false, false),
            // DEFERRABLE implies INITIALLY IMMEDIATE
            (Some(true), None, true, false),
            (Some(true), Some(false), true, false),
            (Some(true), Some(true), true, true),
        ] {
            let options = deferrability(deferrable, deferred);
            let expected = [
                ("deferrable", expected_deferrable),
                ("deferred", expected_deferred),
            ];
            deferrability_introspection(&connection, options, expected).await;
        }
    })
    .await;
}

async fn deferrability_introspection(
    connection: &Connection,
    options: PhpArray,
    expected_options: [(&str, bool); 2],
) {
    drop_table_if_exists(connection, "users").await;
    drop_table_if_exists(connection, "roles").await;

    let roles = Table::editor()
        .set_unquoted_name("roles", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    let case = format!("{options:?}");
    let users = Table::editor()
        .set_unquoted_name("users", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("role_id", Types::INTEGER).create().unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .set_foreign_key_constraints(vec![
            ForeignKeyConstraint::new(["role_id"], "roles", ["id"], "", options).unwrap(),
        ])
        .create()
        .unwrap();

    let sm = schema_manager(connection).await;
    sm.create_table(&roles).await.unwrap();
    sm.create_table(&users).await.unwrap();

    let table = sm.introspect_table("users").await.unwrap();

    let constraints: Vec<&ForeignKeyConstraint> = table.get_foreign_keys().values().collect();
    assert_eq!(1, constraints.len(), "{case}");

    // assertEquals() of the expected options and the actual ones among them
    let actual_options = constraints[0].get_options();
    for (option, expected) in expected_options {
        assert!(
            actual_options
                .get(&option.into())
                .is_some_and(|actual| phpunit_equals(&Value::Bool(expected), actual)),
            "{case}: {option}: {actual_options:?}"
        );
    }
}
