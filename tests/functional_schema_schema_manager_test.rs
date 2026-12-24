//! Port of tests/Functional/Schema/SchemaManagerTest.php on the
//! functional tests' connection (`tests/test_util`: `pdo_sqlite` in
//! memory, or a server). Names and assertions are PHPUnit's; a data
//! provider's (or `TestWith`'s) cases run in one test, in order, without
//! the cases that upstream marks incomplete or skipped on the platform.
//! The tests that upstream skips on both `SQLite` and `MySQL` (schemas,
//! sequences) run on the other servers (`tests/servers_support`).
//!
//! Upstream: doctrine/dbal tests/Functional/Schema/SchemaManagerTest.php

use php2rust_doctrine_dbal::schema::metadata::MetadataProvider;
use php2rust_doctrine_dbal::schema::name::{Identifier, OptionallyQualifiedName, UnqualifiedName};
use php2rust_doctrine_dbal::schema::{
    AbstractSchemaManager, Column, ForeignKeyConstraint, Index, IndexType, Schema, Sequence, Table,
    UniqueConstraint,
};
use php2rust_doctrine_dbal::types::Types;
use php2rust_doctrine_dbal::{Connection, Exception, deprecations};
use schema_manager_support::{
    assert_index_equals, assert_unique_constraint_list_equals, column, drop_and_create_schema,
    drop_and_create_table, drop_table_if_exists, exec, foreign_key, index, platform, primary_key,
    schema_manager, to_quoted_unqualified_name,
};
use servers_support::{On, for_each};

use crate::{schema_manager_support, servers_support, test_util};

const LINK_6768: &str = "https://github.com/doctrine/dbal/pull/6768";
const NOT_SUPPORTED: &str = "Doctrine\\DBAL\\Platforms\\Exception\\NotSupported";
const UNSUPPORTED_NAME: &str = "Doctrine\\DBAL\\Schema\\Exception\\UnsupportedName";

/// `testAutoIncrementColumnIntrospection(false)` and `(true)`; the `false`
/// case is marked incomplete on `SQLite` (doctrine/dbal#6844).
#[tokio::test]
async fn testAutoIncrementColumnIntrospection() {
    for autoincrement in [false, true] {
        auto_increment_column_introspection(autoincrement).await;
    }
}

async fn auto_increment_column_introspection(autoincrement: bool) {
    let test = "testAutoIncrementColumnIntrospection";
    let connection = test_util::connection().await;
    let sm = schema_manager(&connection).await;
    if !platform(&connection).await.supports_identity_columns() {
        test_util::mark_test_skipped(
            test,
            "This test is only supported on platforms that have autoincrement",
        );
        return;
    }
    if !autoincrement && test_util::is_sqlite(&connection).await {
        test_util::mark_test_skipped(test, "See https://github.com/doctrine/dbal/issues/6844");
        return;
    }

    let table = Table::editor()
        .set_unquoted_name("test_autoincrement", None)
        .set_columns(vec![
            column("id", Types::INTEGER)
                .set_autoincrement(autoincrement)
                .create()
                .unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let table = sm
        .introspect_table_by_unquoted_name("test_autoincrement", None)
        .await
        .unwrap();

    assert_eq!(
        autoincrement,
        table.get_column("id").unwrap().get_autoincrement()
    );
}

/// `testAutoIncrementColumnInCompositePrimaryKeyIntrospection(false)` and
/// `(true)`; the `true` case is skipped on `SQLite`.
#[tokio::test]
async fn testAutoIncrementColumnInCompositePrimaryKeyIntrospection() {
    for autoincrement in [false, true] {
        auto_increment_column_in_composite_primary_key_introspection(autoincrement).await;
    }
}

async fn auto_increment_column_in_composite_primary_key_introspection(autoincrement: bool) {
    let test = "testAutoIncrementColumnInCompositePrimaryKeyIntrospection";
    let connection = test_util::connection().await;
    let sm = schema_manager(&connection).await;
    if !platform(&connection).await.supports_identity_columns() {
        test_util::mark_test_skipped(
            test,
            "This test is only supported on platforms that have autoincrement",
        );
        return;
    }
    if autoincrement && test_util::is_sqlite(&connection).await {
        test_util::mark_test_skipped(
            test,
            "SQLite does not support auto-increment columns as part of composite primary key constraint",
        );
        return;
    }

    let table = Table::editor()
        .set_unquoted_name("test_autoincrement", None)
        .set_columns(vec![
            column("id1", Types::INTEGER)
                .set_autoincrement(autoincrement)
                .create()
                .unwrap(),
            column("id2", Types::INTEGER).create().unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id1", "id2"]))
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    let table = sm
        .introspect_table_by_unquoted_name("test_autoincrement", None)
        .await
        .unwrap();

    assert_eq!(
        autoincrement,
        table.get_column("id1").unwrap().get_autoincrement()
    );
    assert!(!table.get_column("id2").unwrap().get_autoincrement());
}

#[tokio::test]
async fn testIntrospectTableWithDotInName() {
    for quoted in [false, true] {
        let connection = test_util::connection().await;
        let sm = schema_manager(&connection).await;
        let platform = platform(&connection).await;
        if platform.supports_schemas() {
            test_util::mark_test_skipped(
                "testIntrospectTableWithDotInName",
                "DBAL 4.x will fail to introspect this table on a platform that supports schemas",
            );
            return;
        }

        let name = "example.com";
        let normalized_name = platform
            .get_unquoted_identifier_folding()
            .fold_unquoted_identifier(name);
        let quoted_name = platform.quote_single_identifier(&normalized_name);

        // create the table manually since identifiers with dots are not
        // supported in DBAL 4.x
        let sql = format!("CREATE TABLE {quoted_name} (s VARCHAR(16))");

        drop_table_if_exists(&connection, &quoted_name).await;
        exec(&connection, &sql).await;

        deprecations::enable_tracking_deprecations();
        let before = deprecations::count(LINK_6768);
        let table = if quoted {
            let table = sm.introspect_table(&quoted_name).await.unwrap();
            assert_eq!(before, deprecations::count(LINK_6768));
            table
        } else {
            let table = sm.introspect_table(name).await.unwrap();
            assert!(deprecations::count(LINK_6768) > before);
            table
        };
        deprecations::disable();

        assert_eq!(1, table.get_columns().len(), "{quoted}");
    }
}

#[tokio::test]
async fn testIntrospectTableWithInvalidName() {
    let connection = test_util::connection().await;
    let sm = schema_manager(&connection).await;
    let table = Table::editor()
        .set_quoted_name("example", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .create()
        .unwrap();

    drop_and_create_table(&connection, &table).await;

    deprecations::enable_tracking_deprecations();
    let before = deprecations::count(LINK_6768);
    let table = sm.introspect_table("\"example").await.unwrap();
    assert!(deprecations::count(LINK_6768) > before);
    deprecations::disable();

    assert_eq!(1, table.get_columns().len());
}

#[tokio::test]
async fn testChangeColumnNullability() {
    for not_null in [true, false] {
        let connection = test_util::connection().await;
        let sm = schema_manager(&connection).await;
        let table = Table::editor()
            .set_unquoted_name("change_column_nullability", None)
            .set_columns(vec![
                column("id", Types::INTEGER).create().unwrap(),
                column("val", Types::INTEGER)
                    .set_not_null(!not_null)
                    .create()
                    .unwrap(),
            ])
            .create()
            .unwrap();

        drop_and_create_table(&connection, &table).await;

        let table = sm
            .introspect_table_by_unquoted_name("change_column_nullability", None)
            .await
            .unwrap();

        let new_table = table
            .edit()
            .unwrap()
            .modify_column_by_unquoted_name("val", |editor| editor.set_not_null(not_null))
            .create()
            .unwrap();

        let diff = sm
            .create_comparator()
            .await
            .unwrap()
            .compare_tables(&table, &new_table)
            .unwrap();
        assert!(!diff.is_empty());

        sm.alter_table(&diff).await.unwrap();

        assert_eq!(
            not_null,
            sm.introspect_table_by_unquoted_name("change_column_nullability", None)
                .await
                .unwrap()
                .get_column("val")
                .unwrap()
                .get_notnull(),
            "{not_null}"
        );
    }
}

#[tokio::test]
async fn testDropForeignKey() {
    let connection = test_util::connection().await;
    let sm = schema_manager(&connection).await;
    drop_table_if_exists(&connection, "orders").await;
    drop_table_if_exists(&connection, "articles").await;

    let articles = Table::editor()
        .set_unquoted_name("articles", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    let orders = Table::editor()
        .set_unquoted_name("orders", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("article_id", Types::INTEGER).create().unwrap(),
        ])
        .set_foreign_key_constraints(vec![foreign_key(
            Some("articles_fk"),
            &["article_id"],
            "articles",
            &["id"],
        )])
        .create()
        .unwrap();

    sm.create_table(&articles).await.unwrap();
    sm.create_table(&orders).await.unwrap();

    sm.drop_foreign_key("articles_fk", "orders").await.unwrap();

    assert!(
        sm.introspect_table_by_unquoted_name("orders", None)
            .await
            .unwrap()
            .get_foreign_keys()
            .is_empty()
    );
}

#[tokio::test]
async fn testReplaceIndexBackingForeignKey() {
    let connection = test_util::connection().await;
    let sm = schema_manager(&connection).await;
    drop_table_if_exists(&connection, "index_replacement_child").await;
    drop_table_if_exists(&connection, "index_replacement_parent").await;

    let parent_table = Table::editor()
        .set_unquoted_name("index_replacement_parent", None)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    // The unique index spans exactly the referencing column of the foreign
    // key, so no implicit index is created, and it remains the only index
    // covering the constraint.
    let child_table = Table::editor()
        .set_unquoted_name("index_replacement_child", None)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("parent_id", Types::INTEGER).create().unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .set_indexes(vec![
            Index::editor()
                .set_unquoted_name("uniq_parent_id")
                .set_unquoted_column_names(&["parent_id"])
                .set_type(IndexType::Unique)
                .create()
                .unwrap(),
        ])
        .set_foreign_key_constraints(vec![foreign_key(
            Some("fk_index_replacement"),
            &["parent_id"],
            "index_replacement_parent",
            &["id"],
        )])
        .create()
        .unwrap();

    sm.create_table(&parent_table).await.unwrap();
    sm.create_table(&child_table).await.unwrap();

    let old_table = sm
        .introspect_table_by_unquoted_name("index_replacement_child", None)
        .await
        .unwrap();

    let new_index = index("idx_parent_id", &["parent_id"]);

    let new_table = old_table
        .edit()
        .unwrap()
        .set_indexes(vec![new_index.clone()])
        .create()
        .unwrap();

    let diff = sm
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(&old_table, &new_table)
        .unwrap();
    sm.alter_table(&diff).await.unwrap();

    let table = sm
        .introspect_table_by_unquoted_name("index_replacement_child", None)
        .await
        .unwrap();
    assert!(!table.has_index("uniq_parent_id"));
    assert_index_equals(&new_index, table.get_index("idx_parent_id").unwrap());
}

/// `createTableWithIndex($tableName, $indexName)`.
async fn create_table_with_index(
    connection: &Connection,
    table_name: OptionallyQualifiedName,
    index_name: UnqualifiedName,
) {
    let platform = platform(connection).await;

    let table = Table::editor()
        .set_name(table_name)
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_indexes(vec![
            Index::editor()
                .set_name(Some(index_name))
                .set_unquoted_column_names(&["id"])
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    drop_table_if_exists(
        connection,
        &table.get_object_name().unwrap().to_sql(platform),
    )
    .await;
    schema_manager(connection)
        .await
        .create_table(&table)
        .await
        .unwrap();
}

#[tokio::test]
async fn testIntrospectTableIndexes() {
    // quotedAndUnquotedIndexIntrospection()
    for quoted in [false, true] {
        let connection = test_util::connection().await;
        let sm = schema_manager(&connection).await;
        let (table_name, index_name) = if quoted {
            (
                OptionallyQualifiedName::quoted("Orders", None).unwrap(),
                UnqualifiedName::quoted("Orders_index").unwrap(),
            )
        } else {
            (
                OptionallyQualifiedName::unquoted("Orders", None).unwrap(),
                UnqualifiedName::unquoted("Orders_index").unwrap(),
            )
        };
        create_table_with_index(&connection, table_name, index_name).await;

        let indexes = if quoted {
            sm.introspect_table_indexes_by_quoted_name("Orders", None)
                .await
                .unwrap()
        } else {
            sm.introspect_table_indexes_by_unquoted_name("Orders", None)
                .await
                .unwrap()
        };
        assert!(!indexes.is_empty(), "{quoted}");
    }
}

/// `createTableWithUniqueConstraint($tableName, $uniqueConstraint)`.
async fn create_table_with_unique_constraint(
    connection: &Connection,
    table_name: OptionallyQualifiedName,
    unique_constraint: &UniqueConstraint,
) {
    let platform = platform(connection).await;

    let columns = unique_constraint
        .get_column_names()
        .unwrap()
        .iter()
        .map(|column_name| {
            Column::editor()
                .set_name(column_name.clone())
                .set_type_name(Types::INTEGER)
                .create()
                .unwrap()
        })
        .collect();

    let table = Table::editor()
        .set_name(table_name)
        .set_columns(columns)
        .set_unique_constraints(vec![unique_constraint.clone()])
        .create()
        .unwrap();

    drop_table_if_exists(
        connection,
        &table.get_object_name().unwrap().to_sql(platform),
    )
    .await;
    schema_manager(connection)
        .await
        .create_table(&table)
        .await
        .unwrap();
}

#[tokio::test]
async fn testIntrospectTableUniqueConstraints() {
    // quotedAndUnquotedUniqueConstraintIntrospection()
    for quoted in [false, true] {
        let connection = test_util::connection().await;
        if test_util::instance_of(&connection, "AbstractMySQLPlatform").await {
            test_util::mark_test_skipped(
                "testIntrospectTableUniqueConstraints",
                "MySQL and MariaDB introspect unique constraints as indexes.",
            );
            return;
        }
        let sm = schema_manager(&connection).await;
        let (table_name, unique_constraint) = if quoted {
            (
                OptionallyQualifiedName::quoted("Enrollments", None).unwrap(),
                UniqueConstraint::editor()
                    .set_quoted_name("UQ_StudentCourse")
                    .set_quoted_column_names(&["StudentId", "CourseId"])
                    .create()
                    .unwrap(),
            )
        } else {
            (
                OptionallyQualifiedName::unquoted("Enrollments", None).unwrap(),
                UniqueConstraint::editor()
                    .set_unquoted_name("UQ_StudentCourse")
                    .set_unquoted_column_names(&["StudentId", "CourseId"])
                    .create()
                    .unwrap(),
            )
        };
        create_table_with_unique_constraint(&connection, table_name, &unique_constraint).await;

        let actual = if quoted {
            sm.introspect_table_unique_constraints_by_quoted_name("Enrollments", None)
                .await
                .unwrap()
        } else {
            sm.introspect_table_unique_constraints_by_unquoted_name("Enrollments", None)
                .await
                .unwrap()
        };
        assert_unique_constraint_list_equals(
            &[&unique_constraint],
            &actual.iter().collect::<Vec<_>>(),
        );
    }
}

/// `createUniqueConstraint()`.
fn create_unique_constraint() -> UniqueConstraint {
    UniqueConstraint::editor()
        .set_unquoted_name("UQ_StudentCourse")
        .set_column_names(vec![
            UnqualifiedName::unquoted("StudentId").unwrap(),
            UnqualifiedName::quoted("CourseId").unwrap(),
        ])
        .create()
        .unwrap()
}

/// `findTable($tables, $name)`.
async fn find_table<'t>(
    connection: &Connection,
    tables: &'t [Table],
    name: &OptionallyQualifiedName,
) -> Option<&'t Table> {
    let folding = platform(connection).await.get_unquoted_identifier_folding();
    let expected_name = name.get_unqualified_name();
    tables.iter().find(|table| {
        table
            .get_object_name()
            .unwrap()
            .get_unqualified_name()
            .equals(expected_name, folding)
    })
}

#[tokio::test]
async fn testIntrospectAllTablesUniqueConstraintsOnSchemalessPlatform() {
    let connection = test_util::connection().await;
    let sm = schema_manager(&connection).await;
    if platform(&connection).await.supports_schemas() {
        test_util::mark_test_skipped(
            "testIntrospectAllTablesUniqueConstraintsOnSchemalessPlatform",
            "Platform supports schemas.",
        );
        return;
    }
    if test_util::instance_of(&connection, "AbstractMySQLPlatform").await {
        test_util::mark_test_skipped(
            "testIntrospectAllTablesUniqueConstraintsOnSchemalessPlatform",
            "MySQL and MariaDB introspect unique constraints as indexes.",
        );
        return;
    }

    let unique_constraint = create_unique_constraint();
    let table_name = OptionallyQualifiedName::unquoted("Enrollments", None).unwrap();

    create_table_with_unique_constraint(&connection, table_name.clone(), &unique_constraint).await;

    let tables = sm.introspect_tables().await.unwrap();
    let table = find_table(&connection, &tables, &table_name).await;
    assert!(table.is_some());

    assert_unique_constraint_list_equals(
        &[&unique_constraint],
        &table
            .unwrap()
            .get_unique_constraints()
            .values()
            .collect::<Vec<_>>(),
    );
}

/// `createTablesWithForeignKey(...)`.
async fn create_tables_with_foreign_key(
    connection: &Connection,
    referenced_table_name: OptionallyQualifiedName,
    referencing_table_name: OptionallyQualifiedName,
    index_name: UnqualifiedName,
    foreign_key_name: UnqualifiedName,
) {
    let platform = platform(connection).await;
    let sm = schema_manager(connection).await;

    let referenced_table = Table::editor()
        .set_name(referenced_table_name.clone())
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    let referencing_table = Table::editor()
        .set_name(referencing_table_name)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("article_id", Types::INTEGER).create().unwrap(),
        ])
        // Create the index explicitly to prevent the implicit one, whose
        // name is auto-generated.
        .set_indexes(vec![
            Index::editor()
                .set_name(Some(index_name))
                .set_unquoted_column_names(&["article_id"])
                .create()
                .unwrap(),
        ])
        .set_foreign_key_constraints(vec![
            ForeignKeyConstraint::editor()
                .set_name(Some(foreign_key_name))
                .set_unquoted_referencing_column_names(&["article_id"])
                .set_referenced_table_name(referenced_table_name)
                .set_unquoted_referenced_column_names(&["id"])
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    drop_table_if_exists(
        connection,
        &referencing_table
            .get_object_name()
            .unwrap()
            .to_sql(platform),
    )
    .await;
    drop_table_if_exists(
        connection,
        &referenced_table.get_object_name().unwrap().to_sql(platform),
    )
    .await;

    sm.create_table(&referenced_table).await.unwrap();
    sm.create_table(&referencing_table).await.unwrap();
}

#[tokio::test]
async fn testIntrospectTableForeignKeyConstraints() {
    // quotedAndUnquotedForeignKeyIntrospection()
    for quoted in [false, true] {
        let connection = test_util::connection().await;
        let sm = schema_manager(&connection).await;
        let optionally_qualified = |name: &str| {
            if quoted {
                OptionallyQualifiedName::quoted(name, None).unwrap()
            } else {
                OptionallyQualifiedName::unquoted(name, None).unwrap()
            }
        };
        let unqualified = |name: &str| {
            if quoted {
                UnqualifiedName::quoted(name).unwrap()
            } else {
                UnqualifiedName::unquoted(name).unwrap()
            }
        };
        create_tables_with_foreign_key(
            &connection,
            optionally_qualified("Articles"),
            optionally_qualified("Orders"),
            unqualified("Orders_article_id_index"),
            unqualified("Articles_fk"),
        )
        .await;

        let foreign_keys = if quoted {
            sm.introspect_table_foreign_key_constraints_by_quoted_name("Orders", None)
                .await
                .unwrap()
        } else {
            sm.introspect_table_foreign_key_constraints_by_unquoted_name("Orders", None)
                .await
                .unwrap()
        };
        assert!(!foreign_keys.is_empty(), "{quoted}");
    }
}

#[tokio::test]
async fn testIntrospectSchemaNamesOnSchemalessPlatform() {
    let connection = test_util::connection().await;
    let sm = schema_manager(&connection).await;
    if platform(&connection).await.supports_schemas() {
        test_util::mark_test_skipped(
            "testIntrospectSchemaNamesOnSchemalessPlatform",
            "The platform supports schemas.",
        );
        return;
    }

    let e = sm.introspect_schema_names().await.unwrap_err();
    assert!(e.is_instance_of(NOT_SUPPORTED), "{e}");
}

#[tokio::test]
async fn testIntrospectSequencesWithoutSequenceSupport() {
    let connection = test_util::connection().await;
    let sm = schema_manager(&connection).await;
    if platform(&connection).await.supports_sequences() {
        test_util::mark_test_skipped(
            "testIntrospectSequencesWithoutSequenceSupport",
            "The platform supports sequences.",
        );
        return;
    }

    let e = sm.introspect_sequences().await.unwrap_err();
    assert!(e.is_instance_of(NOT_SUPPORTED), "{e}");
}

#[tokio::test]
async fn testCreateSequenceWithoutSequenceSupport() {
    let connection = test_util::connection().await;
    let sm = schema_manager(&connection).await;
    if platform(&connection).await.supports_sequences() {
        test_util::mark_test_skipped(
            "testCreateSequenceWithoutSequenceSupport",
            "The platform supports sequences.",
        );
        return;
    }

    let e = sm
        .create_sequence(
            &Sequence::editor()
                .set_unquoted_name("s", None)
                .create()
                .unwrap(),
        )
        .await
        .unwrap_err();
    assert!(e.is_instance_of(NOT_SUPPORTED), "{e}");
}

#[tokio::test]
async fn testIntrospectionWithSchemaNameWithoutSchemaSupport() {
    let connection = test_util::connection().await;
    if platform(&connection).await.supports_schemas() {
        test_util::mark_test_skipped(
            "testIntrospectionWithSchemaNameWithoutSchemaSupport",
            "The platform supports schemas.",
        );
        return;
    }
    let sm = schema_manager(&connection).await;
    let provider = sm.create_metadata_provider().await.unwrap();
    assert_unsupported_name(&provider, Some("billing"), "orders").await;
}

/// Upstream skips it on the platforms without schemas.
#[tokio::test]
async fn testIntrospectionWithoutSchemaNameWithSchemaSupport() {
    let test = "testIntrospectionWithoutSchemaNameWithSchemaSupport";
    for_each(test, WITH_SCHEMAS, async |connection| {
        assert!(platform(&connection).await.supports_schemas());
        let sm = schema_manager(&connection).await;
        let provider = sm.create_metadata_provider().await.unwrap();
        assert_unsupported_name(&provider, None, "orders").await;
    })
    .await;
}

/// The cases of `perTableIntrospectionProvider()`: each throws
/// `UnsupportedName`.
async fn assert_unsupported_name(
    provider: &impl MetadataProvider,
    schema_name: Option<&str>,
    table_name: &str,
) {
    let check = |case: &str, result: Result<usize, Exception>| {
        let e = result.unwrap_err();
        assert!(e.is_instance_of(UNSUPPORTED_NAME), "{case}: {e}");
    };

    check(
        "columns",
        provider
            .get_table_columns_for_table(schema_name, table_name)
            .await
            .map(|rows| rows.len()),
    );
    check(
        "indexes",
        provider
            .get_index_columns_for_table(schema_name, table_name)
            .await
            .map(|rows| rows.len()),
    );
    check(
        "primary key constraint",
        provider
            .get_primary_key_constraint_columns_for_table(schema_name, table_name)
            .await
            .map(|rows| rows.len()),
    );
    check(
        "unique constraints",
        provider
            .get_unique_constraint_columns_for_table(schema_name, table_name)
            .await
            .unwrap()
            .map(|rows| rows.len()),
    );
    check(
        "foreign key constraints",
        provider
            .get_foreign_key_constraint_columns_for_table(schema_name, table_name)
            .await
            .map(|rows| rows.len()),
    );
    check(
        "options",
        provider
            .get_table_options_for_table(schema_name, table_name)
            .await
            .map(|rows| rows.len()),
    );
}

#[tokio::test]
async fn testIntrospectionDistinguishesTablesWhoseNamesDifferOnlyInCase() {
    let connection = test_util::connection().await;
    let sm = schema_manager(&connection).await;
    let id = Column::editor()
        .set_quoted_name("id")
        .set_type_name(Types::INTEGER)
        .create()
        .unwrap();

    let lower_column = Column::editor()
        .set_quoted_name("lower_only")
        .set_type_name(Types::INTEGER)
        .create()
        .unwrap();

    let upper_column = Column::editor()
        .set_quoted_name("UPPER_ONLY")
        .set_type_name(Types::INTEGER)
        .create()
        .unwrap();

    let lower_table = Table::editor()
        .set_quoted_name("contract", None)
        .set_columns(vec![id.clone(), lower_column.clone()])
        .create()
        .unwrap();

    let upper_table = Table::editor()
        .set_quoted_name("CONTRACT", None)
        .set_columns(vec![id.clone(), upper_column.clone()])
        .create()
        .unwrap();

    let platform = platform(&connection).await;
    let upper_sql = upper_table.get_object_name().unwrap().to_sql(platform);
    let lower_sql = lower_table.get_object_name().unwrap().to_sql(platform);
    drop_table_if_exists(&connection, &upper_sql).await;
    drop_table_if_exists(&connection, &lower_sql).await;

    sm.create_table(&lower_table).await.unwrap();

    match sm.create_table(&upper_table).await {
        Ok(()) => {}
        Err(e) if e.is_instance_of(Exception::TABLE_EXISTS_EXCEPTION) => {
            sm.drop_table(&lower_sql).await.unwrap();
            test_util::mark_test_skipped(
                "testIntrospectionDistinguishesTablesWhoseNamesDifferOnlyInCase",
                "The database compares table names case-insensitively.",
            );
            return;
        }
        Err(e) => panic!("{e}"),
    }

    let names = |columns: &[Column]| -> Vec<UnqualifiedName> {
        columns
            .iter()
            .map(|column| to_quoted_unqualified_name(&column.get_object_name().unwrap()))
            .collect()
    };
    let lower = sm
        .introspect_table_columns_by_quoted_name("contract", None)
        .await;
    let upper = sm
        .introspect_table_columns_by_quoted_name("CONTRACT", None)
        .await;

    // Leaving tables whose names differ only in case behind would poison
    // the schema for the other tests that use introspectSchema(), since a
    // Schema cannot represent such tables.
    sm.drop_table(&upper_sql).await.unwrap();
    sm.drop_table(&lower_sql).await.unwrap();

    assert_eq!(names(&[id.clone(), lower_column]), names(&lower.unwrap()));
    assert_eq!(names(&[id, upper_column]), names(&upper.unwrap()));
}

/// The platforms that support schemas.
const WITH_SCHEMAS: &[On] = &[On::PgSql, On::SqlSrv];

/// The platforms that support sequences (`DB2Platform` does not).
const WITH_SEQUENCES: &[On] = &[On::PgSql, On::SqlSrv, On::Oracle];

fn name(unqualified_name: Identifier, qualifier: Option<Identifier>) -> OptionallyQualifiedName {
    OptionallyQualifiedName::new(unqualified_name, qualifier)
}

fn quoted(value: &str) -> Identifier {
    Identifier::quoted(value).unwrap()
}

fn unquoted(value: &str) -> Identifier {
    Identifier::unquoted(value).unwrap()
}

#[tokio::test]
async fn testEmptyDiffRegardlessOfForeignTableQuotes() {
    let test = "testEmptyDiffRegardlessOfForeignTableQuotes";
    for_each(test, WITH_SCHEMAS, async |connection| {
        // dataEmptyDiffRegardlessOfForeignTableQuotes()
        for foreign_table_name in [
            name(unquoted("user"), Some(unquoted("other_schema"))),
            name(quoted("user"), Some(unquoted("other_schema"))),
            name(quoted("user"), Some(quoted("other_schema"))),
        ] {
            empty_diff_regardless_of_foreign_table_quotes(&connection, foreign_table_name).await;
        }
    })
    .await;
}

async fn empty_diff_regardless_of_foreign_table_quotes(
    connection: &Connection,
    foreign_table_name: OptionallyQualifiedName,
) {
    let case = foreign_table_name.to_string();
    let other_schema = UnqualifiedName::unquoted("other_schema").unwrap();
    drop_and_create_schema(connection, &other_schema).await;

    let table_foreign = Table::editor()
        .set_name(foreign_table_name.clone())
        .set_columns(vec![column("id", Types::INTEGER).create().unwrap()])
        .set_primary_key_constraint(primary_key(&["id"]))
        .create()
        .unwrap();

    drop_and_create_table(connection, &table_foreign).await;

    let table_to = Table::editor()
        .set_unquoted_name("other_table", Some("other_schema"))
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("user_id", Types::INTEGER).create().unwrap(),
        ])
        .set_primary_key_constraint(primary_key(&["id"]))
        .set_foreign_key_constraints(vec![
            ForeignKeyConstraint::editor()
                .set_unquoted_referencing_column_names(&["user_id"])
                .set_referenced_table_name(foreign_table_name)
                .set_unquoted_referenced_column_names(&["id"])
                .set_unquoted_name("fk_user_id")
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    drop_and_create_table(connection, &table_to).await;

    let sm = schema_manager(connection).await;
    let schema_from = sm.introspect_schema().await.unwrap();
    let table_from = schema_from.get_table("other_schema.other_table").unwrap();

    let diff = sm
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(table_from, &table_to)
        .unwrap();
    assert!(diff.is_empty(), "{case}");
}

#[tokio::test]
async fn testDropIndexInAnotherSchema() {
    let test = "testDropIndexInAnotherSchema";
    for_each(test, WITH_SCHEMAS, async |connection| {
        // dataDropIndexInAnotherSchema()
        for table_name in [
            // default schema
            name(unquoted("some_table"), None),
            // unquoted schema
            name(unquoted("some_table"), Some(unquoted("other_schema"))),
            // quoted schema
            name(unquoted("some_table"), Some(quoted("other_schema"))),
            // reserved schema
            name(unquoted("some_table"), Some(unquoted("case"))),
        ] {
            drop_index_in_another_schema(&connection, table_name).await;
        }
    })
    .await;
}

async fn drop_index_in_another_schema(
    connection: &Connection,
    table_name: OptionallyQualifiedName,
) {
    let case = table_name.to_string();
    let other_schema = UnqualifiedName::unquoted("other_schema").unwrap();
    drop_and_create_schema(connection, &other_schema).await;
    let reserved_schema = UnqualifiedName::quoted("case").unwrap();
    drop_and_create_schema(connection, &reserved_schema).await;

    let table_from = Table::editor()
        .set_name(table_name)
        .set_columns(vec![
            column("id", Types::INTEGER).create().unwrap(),
            column("name", Types::STRING)
                .set_length(Some(32))
                .create()
                .unwrap(),
        ])
        .set_indexes(vec![
            Index::editor()
                .set_unquoted_name("some_table_name_unique_index")
                .set_unquoted_column_names(&["name"])
                .set_type(IndexType::Unique)
                .create()
                .unwrap(),
        ])
        .create()
        .unwrap();

    drop_and_create_table(connection, &table_from).await;

    let table_to = table_from
        .edit()
        .unwrap()
        .drop_index_by_unquoted_name("some_table_name_unique_index")
        .create()
        .unwrap();

    let sm = schema_manager(connection).await;
    let diff = sm
        .create_comparator()
        .await
        .unwrap()
        .compare_tables(&table_from, &table_to)
        .unwrap();
    assert!(!diff.is_empty(), "{case}");

    sm.alter_table(&diff).await.unwrap();
    let table_final = sm.introspect_table(&case).await.unwrap();
    assert!(table_final.get_indexes().is_empty(), "{case}");
}

#[tokio::test]
async fn testIntrospectTableUniqueConstraintsInNonDefaultSchema() {
    let test = "testIntrospectTableUniqueConstraintsInNonDefaultSchema";
    for_each(test, WITH_SCHEMAS, async |connection| {
        let other_schema = UnqualifiedName::unquoted("other_schema").unwrap();
        drop_and_create_schema(&connection, &other_schema).await;

        let unique_constraint = create_unique_constraint();
        let table_name = name(unquoted("Enrollments"), Some(unquoted("other_schema")));
        create_table_with_unique_constraint(&connection, table_name, &unique_constraint).await;

        let sm = schema_manager(&connection).await;
        let actual = sm
            .introspect_table_unique_constraints_by_unquoted_name(
                "Enrollments",
                Some("other_schema"),
            )
            .await
            .unwrap();
        assert_unique_constraint_list_equals(
            &[&unique_constraint],
            &actual.iter().collect::<Vec<_>>(),
        );
    })
    .await;
}

#[tokio::test]
async fn testIntrospectAllTablesUniqueConstraintsInNonDefaultSchema() {
    let test = "testIntrospectAllTablesUniqueConstraintsInNonDefaultSchema";
    for_each(test, WITH_SCHEMAS, async |connection| {
        let other_schema = UnqualifiedName::unquoted("other_schema").unwrap();
        drop_and_create_schema(&connection, &other_schema).await;

        let unique_constraint = create_unique_constraint();
        let table_name = name(unquoted("Enrollments"), Some(unquoted("other_schema")));
        create_table_with_unique_constraint(&connection, table_name.clone(), &unique_constraint)
            .await;

        let sm = schema_manager(&connection).await;
        let tables = sm.introspect_tables().await.unwrap();
        let table = find_table(&connection, &tables, &table_name).await;
        assert!(table.is_some());

        assert_unique_constraint_list_equals(
            &[&unique_constraint],
            &table
                .unwrap()
                .get_unique_constraints()
                .values()
                .collect::<Vec<_>>(),
        );
    })
    .await;
}

/// `findSequence($sequences, $name)`.
async fn find_sequence(
    connection: &Connection,
    sequences: Vec<Sequence>,
    name: &str,
) -> Option<Sequence> {
    let expected_name = unquoted(name);
    let folding = platform(connection).await.get_unquoted_identifier_folding();
    sequences.into_iter().find(|sequence| {
        sequence
            .get_object_name()
            .unwrap()
            .get_unqualified_name()
            .equals(&expected_name, folding)
    })
}

#[tokio::test]
async fn testAlterSequence() {
    for_each("testAlterSequence", WITH_SEQUENCES, async |connection| {
        assert!(platform(&connection).await.supports_sequences());
        let sm = schema_manager(&connection).await;
        let name = "alter_sequence_test_seq";

        sm.create_sequence(
            &Sequence::editor()
                .set_unquoted_name(name, None)
                .set_allocation_size(1)
                .create()
                .unwrap(),
        )
        .await
        .unwrap();

        let sequences = sm.introspect_sequences().await.unwrap();
        let sequence = find_sequence(&connection, sequences, name).await.unwrap();
        let object_name = sequence.get_object_name().unwrap();

        let old_schema = Schema::editor().add_sequence(sequence).create().unwrap();
        let new_schema = Schema::editor()
            .add_sequence(
                Sequence::editor()
                    .set_name(object_name)
                    .set_allocation_size(5)
                    .create()
                    .unwrap(),
            )
            .create()
            .unwrap();

        let diff = sm
            .create_comparator()
            .await
            .unwrap()
            .compare_schemas(&old_schema, &new_schema)
            .unwrap();
        assert!(!diff.is_empty());

        sm.alter_schema(&diff).await.unwrap();

        let sequences = sm.introspect_sequences().await.unwrap();
        let sequence = find_sequence(&connection, sequences, name).await.unwrap();
        assert_eq!(5, sequence.get_allocation_size());
    })
    .await;
}
