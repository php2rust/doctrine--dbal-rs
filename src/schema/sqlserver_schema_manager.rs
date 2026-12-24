//! Port of Doctrine\DBAL\Schema\SQLServerSchemaManager.php: the schema
//! manager for the SQL Server RDBMS.
//!
//! `createComparator()` (with and without a config) and `migrateSchema()`
//! are inherent `async` methods, as for the other managers. PHP's
//! `getCurrentSchemaName()` caches the current schema; here the manager
//! caches it, and the methods that hand rows to
//! `_getPortableTableDefinition()` (which is not `async`) read it once
//! they have a row, where PHP reads it for the first row. The database's
//! collation (`getDatabaseCollation()`) is read once too.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Schema/SQLServerSchemaManager.php

use std::cell::OnceCell;

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};

use super::abstract_schema_manager::{
    AbstractSchemaManager, Row, field, field_text, portable_table_indexes_list,
};
use super::array_map::ArrayMap;
use super::column::Column;
use super::comparator_config::ComparatorConfig;
use super::default_expression::{CurrentTimestamp, DefaultExpressionObject};
use super::foreign_key_constraint::ForeignKeyConstraint;
use super::index::Index;
use super::schema::Schema;
use super::sequence::Sequence;
use super::view::View;
use crate::exception::Exception;
use crate::platforms::sqlite::preg::{group, preg_match};
use crate::platforms::sqlite::{assertion_error, nullable_text, text_value};
use crate::platforms::sqlserver::{Comparator as SQLServerComparator, SQLServerMetadataProvider};
use crate::platforms::{AbstractPlatform, SQLServerPlatform};
use crate::{Connection, ParameterTypes};

type R<T> = Result<T, Exception>;

/// SQL Server Schema Manager.
pub struct SQLServerSchemaManager<'c> {
    connection: &'c Connection,
    platform: &'c SQLServerPlatform,
    database_collation: OnceCell<String>,
    current_schema_name: OnceCell<Option<String>>,
}

impl std::fmt::Debug for SQLServerSchemaManager<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SQLServerSchemaManager")
            .field("platform", &self.platform.class())
            .field("current_schema_name", &self.current_schema_name.get())
            .finish_non_exhaustive()
    }
}

/// `$row[$key]` or `null`.
fn value(row: &Row, key: &str) -> Value {
    field(row, key).cloned().unwrap_or(Value::Null)
}

/// `(bool) $row[$key]`.
fn truthy(row: &Row, key: &str) -> bool {
    field(row, key).is_some_and(Value::is_truthy)
}

/// `(int) $row[$key]`.
fn int(row: &Row, key: &str) -> i64 {
    field(row, key).map_or(0, php_value::ops::to_int)
}

/// `array_change_key_case($row, CASE_LOWER)`.
fn lower_keys(row: &Row) -> Row {
    let mut lowered = PhpArray::new();
    for (key, value) in row.iter() {
        let key = match key {
            Key::Str(s) => Key::from_bytes(&s.as_bytes().to_ascii_lowercase()),
            other @ Key::Int(_) => other.clone(),
        };
        lowered.insert(key, value.clone());
    }
    lowered
}

/// `parseDefaultExpression($value)` (private).
fn parse_default_expression(value: &str) -> R<Value> {
    let mut value = value.to_owned();
    while let Some(matches) = preg_match(r"/^\((.*)\)$/s", &value)? {
        group(&matches, 1).unwrap_or("").clone_into(&mut value);
    }

    if value == "NULL" {
        return Ok(Value::Null);
    }

    if let Some(matches) = preg_match(r"/^'(.*)'$/s", &value)? {
        value = group(&matches, 1).unwrap_or("").replace("''", "'");
    }

    if value == "getdate()" {
        return Ok(DefaultExpressionObject::value(CurrentTimestamp));
    }

    Ok(Value::string(value))
}

/// `getWhereClause($tableName, $schemaColumn, $tableColumn, $params)`:
/// the where clause to filter schema and table name in a query, and its
/// parameters.
fn get_where_clause(
    table_name: Option<&str>,
    schema_column: &str,
    table_column: &str,
) -> (String, Vec<String>) {
    let mut conditions = Vec::new();
    let mut params = Vec::new();

    if let Some(table_name) = table_name {
        let table_name = if table_name.contains('.') {
            // `[$schemaName, $tableName] = explode('.', $tableName)`
            let mut parts = table_name.split('.');
            let schema_name = parts.next().unwrap_or("");
            let table_name = parts.next().unwrap_or("");

            conditions.push(format!("{schema_column} = ?"));
            params.push(schema_name.to_owned());
            table_name
        } else {
            conditions.push(format!("{schema_column} = SCHEMA_NAME()"));
            table_name
        };

        conditions.push(format!("{table_column} = ?"));
        params.push(table_name.to_owned());
    }

    // The "sysdiagrams" table must be ignored as it's internal SQL Server table for Database Diagrams
    conditions.push(format!("{table_column} != 'sysdiagrams'"));

    (conditions.join(" AND "), params)
}

impl<'c> SQLServerSchemaManager<'c> {
    /// `new SQLServerSchemaManager($connection, $platform)`.
    pub fn new(connection: &'c Connection, platform: &'c SQLServerPlatform) -> Self {
        Self {
            connection,
            platform,
            database_collation: OnceCell::new(),
            current_schema_name: OnceCell::new(),
        }
    }

    /// `createComparator()`.
    pub async fn create_comparator(&self) -> R<SQLServerComparator<'c>> {
        self.create_comparator_with(ComparatorConfig::default())
            .await
    }

    /// `createComparator($config)`.
    pub async fn create_comparator_with(
        &self,
        config: ComparatorConfig,
    ) -> R<SQLServerComparator<'c>> {
        Ok(SQLServerComparator::new(
            self.platform,
            &self.get_database_collation().await?,
            config,
        ))
    }

    /// `migrateSchema($newSchema)`.
    pub async fn migrate_schema(&self, new_schema: &Schema) -> R<()> {
        let schema_diff = self
            .create_comparator()
            .await?
            .compare_schemas(&self.introspect_schema().await?, new_schema)?;

        self.alter_schema(&schema_diff).await
    }

    /// `getDatabaseCollation()` (private), read once.
    async fn get_database_collation(&self) -> R<String> {
        if let Some(collation) = self.database_collation.get() {
            return Ok(collation.clone());
        }

        let database_collation = self
            .connection
            .fetch_one(
                &format!(
                    "SELECT collation_name FROM sys.databases WHERE name = {}",
                    self.platform.get_current_database_expression()?
                ),
                &PhpArray::new(),
                &ParameterTypes::new(),
            )
            .await?;

        // a database is always selected, even if omitted in the connection parameters
        let Some(Value::String(database_collation)) = database_collation else {
            return Err(assertion_error("is_string($databaseCollation)"));
        };
        let database_collation = database_collation.to_string_lossy().into_owned();

        let _ = self.database_collation.set(database_collation.clone());
        Ok(database_collation)
    }

    /// The current schema name, read once.
    async fn current_schema(&self) -> R<Option<String>> {
        if let Some(name) = self.current_schema_name.get() {
            return Ok(name.clone());
        }
        let name = self.get_current_schema_name().await?;
        let _ = self.current_schema_name.set(name.clone());
        Ok(name)
    }

    /// Reads the current schema before `_getPortableTableDefinition()`
    /// first needs it (PHP reads it there, for the first row).
    async fn prime_current_schema(&self, rows: &[Row]) -> R<()> {
        if !rows.is_empty() {
            self.current_schema().await?;
        }
        Ok(())
    }

    /// `$schemaName !== $this->getCurrentSchemaName()`, after the cache is
    /// primed.
    fn is_other_schema(&self, schema_name: &Value) -> bool {
        match self.current_schema_name.get() {
            Some(Some(current)) => {
                !matches!(schema_name, Value::String(s) if s.as_bytes() == current.as_bytes())
            }
            _ => true,
        }
    }

    async fn query(&self, sql: &str, params: Vec<String>) -> R<crate::Result<'c>> {
        self.connection
            .execute_query(
                sql,
                &PhpArray::list(params.into_iter().map(Value::from)),
                &ParameterTypes::new(),
            )
            .await
    }
}

impl<'c> AbstractSchemaManager<'c> for SQLServerSchemaManager<'c> {
    type MetadataProvider = SQLServerMetadataProvider<'c>;

    fn connection(&self) -> &'c Connection {
        self.connection
    }

    fn platform(&self) -> &'c dyn AbstractPlatform {
        self.platform
    }

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "preserves the async interface across implementations"
    )]
    async fn create_metadata_provider(&self) -> R<SQLServerMetadataProvider<'c>> {
        Ok(self.platform.create_metadata_provider(self.connection))
    }

    async fn list_schema_names(&self) -> R<Vec<String>> {
        self.connection
            .fetch_first_column(
                "SELECT name
FROM   sys.schemas
WHERE  name NOT IN('guest', 'INFORMATION_SCHEMA', 'sys')",
                &PhpArray::new(),
                &ParameterTypes::new(),
            )
            .await?
            .iter()
            .map(|name| text_value(Some(name)))
            .collect()
    }

    /// Returns a list of all tables in the current database (deprecated).
    async fn list_table_names(&self) -> R<Vec<String>> {
        let database = self.get_database("listTableNames").await?;
        let rows = self
            .select_table_names(&database)
            .await?
            .fetch_all_associative()?;
        self.prime_current_schema(&rows).await?;

        let filter = self
            .connection
            .get_configuration()
            .get_schema_assets_filter();
        let mut names = Vec::new();
        for row in &rows {
            let name = self.get_portable_table_definition(row)?;
            if filter(&name) {
                names.push(name);
            }
        }
        Ok(names)
    }

    async fn fetch_table_columns_by_table(&self, database_name: &str) -> R<ArrayMap<Vec<Row>>> {
        let rows = self.fetch_table_columns(database_name, None).await?;
        self.prime_current_schema(&rows).await?;
        self.group_by_table(rows)
    }

    async fn fetch_index_columns_by_table(&self, database_name: &str) -> R<ArrayMap<Vec<Row>>> {
        let rows = self.fetch_index_columns(database_name, None).await?;
        self.prime_current_schema(&rows).await?;
        self.group_by_table(rows)
    }

    async fn fetch_foreign_key_columns_by_table(
        &self,
        database_name: &str,
    ) -> R<ArrayMap<Vec<Row>>> {
        let rows = self.fetch_foreign_key_columns(database_name, None).await?;
        self.prime_current_schema(&rows).await?;
        self.group_by_table(rows)
    }

    async fn determine_current_schema_name(&self) -> R<Option<String>> {
        let schema_name = self
            .connection
            .fetch_one(
                "SELECT SCHEMA_NAME()",
                &PhpArray::new(),
                &ParameterTypes::new(),
            )
            .await?;
        match schema_name {
            None => Err(assertion_error("$schemaName !== false")),
            Some(name) => nullable_text(Some(&name)),
        }
    }

    fn get_portable_sequence_definition(&self, sequence: &Row) -> R<Sequence> {
        Ok(Sequence::with_options(
            &field_text(sequence, "name")?,
            int(sequence, "increment"),
            int(sequence, "start_value"),
            None,
        ))
    }

    fn get_portable_table_column_definition(&self, table_column: &Row) -> R<Column> {
        let mut db_type = field_text(table_column, "type")?;

        let mut length = int(table_column, "length");

        let mut precision = Value::Null;

        let mut scale = 0;
        let mut fixed = false;

        if !value(table_column, "scale").is_null() {
            scale = int(table_column, "scale");
        }

        if !value(table_column, "precision").is_null() {
            precision = Value::Int(int(table_column, "precision"));
        }

        match db_type.as_str() {
            // Unicode data requires 2 bytes per character
            "nchar" | "ntext" => length /= 2,
            "nvarchar" => {
                if length != -1 {
                    // Unicode data requires 2 bytes per character
                    length /= 2;
                }
            }
            // TEXT type is returned as VARCHAR(MAX) with a length of -1
            "varchar" if length == -1 => {
                "text".clone_into(&mut db_type);
            }
            "varbinary" if length == -1 => {
                "blob".clone_into(&mut db_type);
            }
            _ => {}
        }

        if db_type == "char" || db_type == "nchar" || db_type == "binary" {
            fixed = true;
        }

        let type_ = self.platform.get_doctrine_type_mapping(&db_type)?;

        let mut options = PhpArray::new();
        options.insert("fixed", Value::Bool(fixed));
        options.insert("notnull", Value::Bool(truthy(table_column, "notnull")));
        options.insert("scale", Value::Int(scale));
        options.insert("precision", precision);
        options.insert(
            "autoincrement",
            Value::Bool(truthy(table_column, "autoincrement")),
        );

        if !value(table_column, "comment").is_null() {
            options.insert("comment", value(table_column, "comment"));
        }

        if length != 0 && (type_ == "text" || type_ == "string" || type_ == "binary") {
            options.insert("length", Value::Int(length));
        }

        let mut column = Column::new(&field_text(table_column, "name")?, type_.as_str(), &options)?;

        column.set_type_provider(Some(
            self.connection().get_configuration().get_type_provider(),
        ));

        if let Some(default) = nullable_text(field(table_column, "default"))? {
            let default = parse_default_expression(&default)?;

            column.set_default(default);
            column.set_platform_option(
                SQLServerPlatform::OPTION_DEFAULT_CONSTRAINT_NAME,
                value(table_column, "df_name"),
            );
        }

        column.set_platform_option("collation", value(table_column, "collation"));

        Ok(column)
    }

    async fn get_portable_table_foreign_keys_list(
        &self,
        rows: &[Row],
    ) -> R<Vec<ForeignKeyConstraint>> {
        let mut foreign_keys: ArrayMap<Row> = ArrayMap::new();

        for row in rows {
            let name = field_text(row, "ForeignKey")?;

            if !foreign_keys.contains_key(&name) {
                let mut referenced_table_name = value(row, "ReferenceTableName");

                self.current_schema().await?;
                if self.is_other_schema(&value(row, "ReferenceSchemaName")) {
                    referenced_table_name = Value::string(format!(
                        "{}.{}",
                        field_text(row, "ReferenceSchemaName")?,
                        text_value(Some(&referenced_table_name))?
                    ));
                }

                let mut options = PhpArray::new();
                options.insert(
                    "onUpdate",
                    Value::string(
                        field_text(row, "update_referential_action_desc")?.replace('_', " "),
                    ),
                );
                options.insert(
                    "onDelete",
                    Value::string(
                        field_text(row, "delete_referential_action_desc")?.replace('_', " "),
                    ),
                );

                let mut definition = PhpArray::new();
                definition.insert(
                    "local_columns",
                    Value::Array(PhpArray::list([value(row, "ColumnName")])),
                );
                definition.insert("foreign_table", referenced_table_name);
                definition.insert(
                    "foreign_columns",
                    Value::Array(PhpArray::list([value(row, "ReferenceColumnName")])),
                );
                definition.insert("name", Value::string(name.as_str()));
                definition.insert("options", Value::Array(options));
                foreign_keys.insert(name, definition);
            } else if let Some(definition) = foreign_keys.get_mut(&name) {
                for (list_key, row_key) in [
                    ("local_columns", "ColumnName"),
                    ("foreign_columns", "ReferenceColumnName"),
                ] {
                    if let Some(Value::Array(columns)) = definition.get_mut(&Key::from(list_key)) {
                        let _ = columns.push(value(row, row_key));
                    }
                }
            }
        }

        foreign_keys
            .values()
            .map(|definition| self.get_portable_table_foreign_key_definition(definition))
            .collect()
    }

    fn get_portable_table_indexes_list(
        &self,
        rows: &[Row],
        _table_name: &str,
    ) -> R<ArrayMap<Index>> {
        let portable: Vec<Row> = rows
            .iter()
            .map(|row| {
                let mut row = row.clone();
                row.insert("non_unique", Value::Bool(truthy(&row, "non_unique")));
                row.insert("primary", Value::Bool(truthy(&row, "primary")));
                let flags = if truthy(&row, "flags") {
                    Value::Array(PhpArray::list([value(&row, "flags")]))
                } else {
                    Value::Null
                };
                row.insert("flags", flags);
                row
            })
            .collect();

        portable_table_indexes_list(&portable)
    }

    fn get_portable_table_foreign_key_definition(
        &self,
        table_foreign_key: &Row,
    ) -> R<ForeignKeyConstraint> {
        let names = |key: &str| -> R<Vec<String>> {
            match field(table_foreign_key, key) {
                Some(Value::Array(names)) => {
                    names.values().map(|name| text_value(Some(name))).collect()
                }
                _ => Ok(Vec::new()),
            }
        };
        let options = match field(table_foreign_key, "options") {
            Some(Value::Array(options)) => options.clone(),
            _ => PhpArray::new(),
        };

        ForeignKeyConstraint::new(
            names("local_columns")?,
            &field_text(table_foreign_key, "foreign_table")?,
            names("foreign_columns")?,
            &field_text(table_foreign_key, "name")?,
            options,
        )
    }

    /// `_getPortableTableDefinition($table)` (deprecated): the table name,
    /// qualified unless it is in the current schema.
    fn get_portable_table_definition(&self, table: &Row) -> R<String> {
        if self.is_other_schema(&value(table, "schema_name")) {
            return Ok(format!(
                "{}.{}",
                field_text(table, "schema_name")?,
                field_text(table, "table_name")?
            ));
        }

        field_text(table, "table_name")
    }

    fn get_portable_database_definition(&self, database: &Row) -> R<String> {
        field_text(database, "name")
    }

    fn get_portable_view_definition(&self, view: &Row) -> R<View> {
        Ok(View::new(
            &field_text(view, "name")?,
            &field_text(view, "definition")?,
        ))
    }

    async fn select_table_names(&self, _database_name: &str) -> R<crate::Result<'c>> {
        // The "sysdiagrams" table must be ignored as it's internal SQL Server table for Database Diagrams
        let sql = "SELECT SCHEMA_NAME(schema_id) AS schema_name,
       name AS table_name
FROM sys.tables
WHERE name != 'sysdiagrams'
ORDER BY name";

        self.query(sql, Vec::new()).await
    }

    async fn select_table_columns(
        &self,
        _database_name: &str,
        table_name: Option<&str>,
    ) -> R<crate::Result<'c>> {
        let (where_clause, params) = get_where_clause(table_name, "scm.name", "tbl.name");

        let sql = format!(
            "                SELECT
                          scm.name AS schema_name,
                          tbl.name AS table_name,
                          col.name,
                          type.name AS type,
                          col.max_length AS length,
                          ~col.is_nullable AS notnull,
                          def.definition AS [default],
                          def.name AS df_name,
                          col.scale,
                          col.precision,
                          col.is_identity AS autoincrement,
                          col.collation_name AS collation,
                          -- CAST avoids driver error for sql_variant type
                          CAST(prop.value AS NVARCHAR(MAX)) AS comment
                FROM      sys.columns AS col
                JOIN      sys.types AS type
                ON        col.user_type_id = type.user_type_id
                JOIN      sys.tables AS tbl
                ON        col.object_id = tbl.object_id
                JOIN      sys.schemas AS scm
                ON        tbl.schema_id = scm.schema_id
                LEFT JOIN sys.default_constraints def
                ON        col.default_object_id = def.object_id
                AND       col.object_id = def.parent_object_id
                LEFT JOIN sys.extended_properties AS prop
                ON        tbl.object_id = prop.major_id
                AND       col.column_id = prop.minor_id
                AND       prop.name = 'MS_Description'
                WHERE     {where_clause}
                ORDER BY  scm.name,
                          tbl.name,
                          col.column_id"
        );

        self.query(&sql, params).await
    }

    async fn select_index_columns(
        &self,
        _database_name: &str,
        table_name: Option<&str>,
    ) -> R<crate::Result<'c>> {
        let (where_clause, params) = get_where_clause(table_name, "scm.name", "tbl.name");

        let sql = format!(
            "              SELECT
                       scm.name AS schema_name,
                       tbl.name AS table_name,
                       idx.name AS key_name,
                       col.name AS column_name,
                       ~idx.is_unique AS non_unique,
                       idx.is_primary_key AS [primary],
                       CASE idx.type
                           WHEN '1' THEN 'clustered'
                           WHEN '2' THEN 'nonclustered'
                           ELSE NULL
                       END AS flags
                FROM sys.tables AS tbl
                JOIN sys.schemas AS scm
                  ON tbl.schema_id = scm.schema_id
                JOIN sys.indexes AS idx
                  ON tbl.object_id = idx.object_id
                JOIN sys.index_columns AS idxcol
                  ON idx.object_id = idxcol.object_id
                 AND idx.index_id = idxcol.index_id
                JOIN sys.columns AS col
                  ON idxcol.object_id = col.object_id
                 AND idxcol.column_id = col.column_id
               WHERE {where_clause}
            ORDER BY scm.name,
                     tbl.name,
                     idx.index_id,
                     idxcol.key_ordinal"
        );

        self.query(&sql, params).await
    }

    async fn select_foreign_key_columns(
        &self,
        _database_name: &str,
        table_name: Option<&str>,
    ) -> R<crate::Result<'c>> {
        let (where_clause, params) = get_where_clause(
            table_name,
            "SCHEMA_NAME(f.schema_id)",
            "OBJECT_NAME(f.parent_object_id)",
        );

        let sql = format!(
            "                SELECT
                SCHEMA_NAME(f.schema_id) AS schema_name,
                OBJECT_NAME(f.parent_object_id) AS table_name,
                f.name AS ForeignKey,
                COL_NAME(fc.parent_object_id, fc.parent_column_id) AS ColumnName,
                SCHEMA_NAME(t.schema_id) ReferenceSchemaName,
                OBJECT_NAME(f.referenced_object_id) AS ReferenceTableName,
                COL_NAME(fc.referenced_object_id, fc.referenced_column_id) AS ReferenceColumnName,
                f.delete_referential_action_desc,
                f.update_referential_action_desc
                FROM sys.foreign_keys AS f
                INNER JOIN sys.foreign_key_columns AS fc
                ON f.object_id = fc.constraint_object_id
                INNER JOIN sys.tables AS t
                ON t.object_id = fc.referenced_object_id
                WHERE {where_clause}
                ORDER BY 1,
                         2,
                         3,
                         fc.constraint_column_id"
        );

        self.query(&sql, params).await
    }

    async fn fetch_table_options_by_table(
        &self,
        _database_name: &str,
        table_name: Option<&str>,
    ) -> R<ArrayMap<PhpArray>> {
        let (where_clause, params) = get_where_clause(table_name, "scm.name", "tbl.name");

        let sql = format!(
            "          SELECT
            scm.name AS schema_name,
            tbl.name AS table_name,
            p.value
          FROM
            sys.tables AS tbl
            JOIN sys.schemas AS scm
              ON tbl.schema_id = scm.schema_id
            INNER JOIN sys.extended_properties AS p ON p.major_id=tbl.object_id AND p.minor_id=0 AND p.class=1
          WHERE
              p.name = N'MS_Description'
          AND {where_clause}"
        );

        let rows = self.query(&sql, params).await?.fetch_all_associative()?;
        self.prime_current_schema(&rows).await?;

        let mut table_options = ArrayMap::new();
        for data in rows {
            let data = lower_keys(&data);

            let mut options = PhpArray::new();
            options.insert("comment", value(&data, "value"));
            table_options.insert(self.get_portable_table_definition(&data)?, options);
        }

        Ok(table_options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_where_clause() {
        assert_eq!(
            get_where_clause(None, "s", "t"),
            ("t != 'sysdiagrams'".to_owned(), vec![])
        );
        assert_eq!(
            get_where_clause(Some("dbo.x"), "s", "t"),
            (
                "s = ? AND t = ? AND t != 'sysdiagrams'".to_owned(),
                vec!["dbo".to_owned(), "x".to_owned()]
            )
        );
        assert_eq!(
            get_where_clause(Some("x"), "s", "t").0,
            "s = SCHEMA_NAME() AND t = ? AND t != 'sysdiagrams'"
        );
    }

    #[test]
    fn parses_default_expressions() {
        assert_eq!(
            parse_default_expression("((1))").ok(),
            Some(Value::string("1"))
        );
        assert_eq!(parse_default_expression("(NULL)").ok(), Some(Value::Null));
        assert_eq!(
            parse_default_expression("('it''s')").ok(),
            Some(Value::string("it's"))
        );
    }
}
