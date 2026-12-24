//! Port of Doctrine\DBAL\Platforms\SQLServer\SQLServerMetadataProvider.php:
//! the SQL Server metadata of databases, schemas, tables, columns,
//! indexes, constraints, views and sequences, read from the catalog
//! views.
//!
//! PHP's generators are the rows collected into a `Vec`. PHP's `assert()`
//! calls (enabled in DBAL's test suite) fail with an `AssertionError`.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Platforms/SQLServer/SQLServerMetadataProvider.php

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{PhpArray, Value};

use crate::exception::Exception;
use crate::platforms::sqlite::preg::{group, preg_match};
use crate::platforms::sqlite::{assertion_error, nullable_text, text_value};
use crate::platforms::{AbstractPlatform, SQLServerPlatform};
use crate::schema::exception::unsupported_name_from_null_schema_name;
use crate::schema::metadata::{
    DatabaseMetadataRow, ForeignKeyConstraintColumnMetadataRow,
    ForeignKeyConstraintColumnMetadataRowParts, IndexColumnMetadataRow, MetadataProvider,
    PrimaryKeyConstraintColumnRow, SchemaMetadataRow, SequenceMetadataRow, TableColumnMetadataRow,
    TableMetadataRow, UniqueConstraintColumnMetadataRow, ViewMetadataRow,
};
use crate::schema::{Column, IndexType, MatchType, ReferentialAction};
use crate::{Connection, ParameterTypes};

const CLASS: &str = "Doctrine\\DBAL\\Platforms\\SQLServer\\SQLServerMetadataProvider";

type Rows<T> = Result<Vec<T>, Exception>;

fn method(name: &str) -> String {
    format!("{CLASS}::{name}")
}

/// `$row[$index]`.
fn cell(row: &PhpArray, index: i64) -> Option<&Value> {
    row.get(&index.into())
}

fn cell_text(row: &PhpArray, index: i64) -> Result<String, Exception> {
    text_value(cell(row, index))
}

fn cell_nullable(row: &PhpArray, index: i64) -> Result<Option<String>, Exception> {
    nullable_text(cell(row, index))
}

fn cell_value(row: &PhpArray, index: i64) -> Value {
    cell(row, index).cloned().unwrap_or(Value::Null)
}

/// `(bool) $row[$index]`.
fn cell_bool(row: &PhpArray, index: i64) -> bool {
    cell(row, index).is_some_and(Value::is_truthy)
}

/// `(int) $row[$index]`.
fn cell_int(row: &PhpArray, index: i64) -> i64 {
    cell(row, index).map_or(0, php_value::ops::to_int)
}

/// `createReferentialAction($value)`.
fn create_referential_action(value: &str) -> Result<ReferentialAction, Exception> {
    ReferentialAction::try_from_value(&value.replace('_', " "))
        .ok_or_else(|| assertion_error("$action !== null"))
}

/// `parseDefaultExpression($value)` of the metadata provider: a string,
/// `CURRENT_TIMESTAMP` for `getdate()`, or null.
fn parse_default_expression(
    platform: &SQLServerPlatform,
    value: &str,
) -> Result<Option<String>, Exception> {
    let mut value = value.to_owned();
    while let Some(matches) = preg_match(r"/^\((.*)\)$/s", &value)? {
        group(&matches, 1).unwrap_or("").clone_into(&mut value);
    }

    if value == "NULL" {
        return Ok(None);
    }

    if let Some(matches) = preg_match(r"/^'(.*)'$/s", &value)? {
        value = group(&matches, 1).unwrap_or("").replace("''", "'");
    }

    if value == "getdate()" {
        return Ok(Some(platform.get_current_timestamp_sql()));
    }

    Ok(Some(value))
}

fn build_schema_name_predicate(column_name: &str) -> String {
    format!(
        "{column_name} NOT LIKE 'db\\_%' AND {column_name} NOT IN ('guest', 'INFORMATION_SCHEMA', 'sys')"
    )
}

fn build_table_name_predicate(column_name: &str) -> String {
    // The "sysdiagrams" table must be ignored as it's internal SQL Server table for Database Diagrams
    format!("{column_name} != 'sysdiagrams'")
}

/// `buildTableQueryPredicate()`: the conditions and the parameters.
fn build_table_query_predicate(
    schema_relation: &str,
    schema_name: Option<&str>,
    table_relation: &str,
    table_name: Option<&str>,
) -> Result<(String, Vec<String>), Exception> {
    if table_name.is_none() != schema_name.is_none() {
        return Err(assertion_error(
            "($tableName === null) === ($schemaName === null)",
        ));
    }

    let mut conditions = Vec::new();
    let mut params = Vec::new();

    if let (Some(table_name), Some(schema_name)) = (table_name, schema_name) {
        conditions.push(format!("{schema_relation}.name = ?"));
        params.push(schema_name.to_owned());

        conditions.push(format!("{table_relation}.name = ?"));
        params.push(table_name.to_owned());
    }

    conditions.push(build_schema_name_predicate(&format!(
        "{schema_relation}.name"
    )));
    conditions.push(build_table_name_predicate(&format!(
        "{table_relation}.name"
    )));

    Ok((conditions.join(" AND "), params))
}

/// The SQL Server metadata provider.
#[derive(Clone)]
pub struct SQLServerMetadataProvider<'c> {
    connection: &'c Connection,
    platform: &'c SQLServerPlatform,
}

impl std::fmt::Debug for SQLServerMetadataProvider<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SQLServerMetadataProvider")
            .field("platform", &self.platform.class())
            .finish_non_exhaustive()
    }
}

impl<'c> SQLServerMetadataProvider<'c> {
    /// `@internal` This class can be instantiated only by a database
    /// platform.
    pub fn new(connection: &'c Connection, platform: &'c SQLServerPlatform) -> Self {
        Self {
            connection,
            platform,
        }
    }

    async fn fetch_all_numeric(&self, sql: &str, params: &[String]) -> Rows<PhpArray> {
        let params = PhpArray::list(params.iter().map(|p| Value::string(p.as_str())));
        self.connection
            .fetch_all_numeric(sql, &params, &ParameterTypes::new())
            .await
    }

    async fn fetch_first_column(&self, sql: &str) -> Rows<Value> {
        self.connection
            .fetch_first_column(sql, &PhpArray::new(), &ParameterTypes::new())
            .await
    }

    /// @link <https://learn.microsoft.com/en-us/sql/relational-databases/system-catalog-views/extended-properties-catalog-views-sys-extended-properties>
    async fn get_table_columns(
        &self,
        schema_name: Option<&str>,
        table_name: Option<&str>,
    ) -> Rows<TableColumnMetadataRow> {
        let (predicate, params) =
            build_table_query_predicate("scm", schema_name, "tbl", table_name)?;

        let sql = format!(
            "SELECT scm.name,
       tbl.name,
       col.name,
       type.name,
       col.max_length,
       col.is_nullable,
       def.definition,
       def.name,
       col.precision,
       col.scale,
       col.is_identity,
       col.collation_name,
       -- CAST avoids driver error for sql_variant type
       CAST(prop.value AS NVARCHAR(MAX))
FROM sys.columns AS col
         JOIN sys.types AS type
              ON col.user_type_id = type.user_type_id
         JOIN sys.tables AS tbl
              ON col.object_id = tbl.object_id
         JOIN sys.schemas AS scm
              ON tbl.schema_id = scm.schema_id
         LEFT JOIN sys.default_constraints def
                   ON col.default_object_id = def.object_id
                       AND col.object_id = def.parent_object_id
         LEFT JOIN sys.extended_properties AS prop
                   ON tbl.object_id = prop.major_id
                       AND col.column_id = prop.minor_id
                       AND prop.name = N'MS_Description'
WHERE {predicate}
ORDER BY scm.name,
         tbl.name,
         col.column_id"
        );

        self.fetch_all_numeric(&sql, &params)
            .await?
            .iter()
            .map(|row| self.create_table_column(row))
            .collect()
    }

    /// `createTableColumn($row)`.
    fn create_table_column(&self, row: &PhpArray) -> Result<TableColumnMetadataRow, Exception> {
        let schema_name = cell_text(row, 0)?;
        let table_name = cell_text(row, 1)?;
        let column_name = cell_text(row, 2)?;
        let mut db_type = cell_text(row, 3)?;
        let mut length = cell_int(row, 4);
        let is_nullable = cell_bool(row, 5);
        let default_expression = cell_nullable(row, 6)?;
        let default_constraint_name = cell_nullable(row, 7)?;
        let precision = cell_value(row, 8);
        let scale = cell_value(row, 9);
        let is_identity = cell_bool(row, 10);
        let collation_name = cell_nullable(row, 11)?;
        let description = cell_nullable(row, 12)?;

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

        let type_ = self.platform.get_doctrine_type_mapping(&db_type)?;

        let mut editor = Column::editor()
            .set_quoted_name(&column_name)
            .set_type_name(&self.platform.get_doctrine_type_mapping(&db_type)?)
            .set_not_null(!is_nullable)
            .set_autoincrement(is_identity);

        if !precision.is_null() {
            editor = editor.set_precision(Some(php_value::ops::to_int(&precision)));
        }

        if !scale.is_null() {
            editor = editor.set_scale(php_value::ops::to_int(&scale));
        }

        if db_type == "char" || db_type == "nchar" || db_type == "binary" {
            editor = editor.set_fixed(true);
        }

        if let Some(description) = description {
            editor = editor.set_comment(&description);
        }

        if length != 0 && (type_ == "text" || type_ == "string" || type_ == "binary") {
            editor = editor.set_length(Some(length));
        }

        if let Some(default_expression) = default_expression {
            editor = editor
                .set_default_value(
                    parse_default_expression(self.platform, &default_expression)?
                        .map_or(Value::Null, Value::from),
                )
                .set_default_constraint_name(default_constraint_name.as_deref());
        }

        editor = editor.set_collation(collation_name.as_deref());

        Ok(TableColumnMetadataRow::new(
            Some(&schema_name),
            &table_name,
            editor.create()?,
        ))
    }

    async fn get_index_columns(
        &self,
        schema_name: Option<&str>,
        table_name: Option<&str>,
    ) -> Rows<IndexColumnMetadataRow> {
        let (predicate, params) = build_table_query_predicate("s", schema_name, "t", table_name)?;

        let sql = format!(
            "SELECT s.name,
       t.name,
       i.name,
       i.is_unique,
       i.type,
       c.name
FROM sys.tables AS t
         JOIN sys.schemas AS s
              ON t.schema_id = s.schema_id
         JOIN sys.indexes AS i
              ON t.object_id = i.object_id
         JOIN sys.index_columns AS idxcol
              ON i.object_id = idxcol.object_id
                  AND i.index_id = idxcol.index_id
         JOIN sys.columns AS c
              ON idxcol.object_id = c.object_id
                  AND idxcol.column_id = c.column_id
WHERE {predicate}
  AND i.is_primary_key = 0
ORDER BY s.name,
         t.name,
         i.name,
         idxcol.key_ordinal"
        );

        self.fetch_all_numeric(&sql, &params)
            .await?
            .iter()
            .map(|row| {
                Ok(IndexColumnMetadataRow::new(
                    Some(&cell_text(row, 0)?),
                    &cell_text(row, 1)?,
                    &cell_text(row, 2)?,
                    if cell_bool(row, 3) {
                        IndexType::Unique
                    } else {
                        IndexType::Regular
                    },
                    cell_int(row, 4) == 1,
                    None,
                    &cell_text(row, 5)?,
                    None,
                ))
            })
            .collect()
    }

    async fn get_primary_key_constraint_columns(
        &self,
        schema_name: Option<&str>,
        table_name: Option<&str>,
    ) -> Rows<PrimaryKeyConstraintColumnRow> {
        let (predicate, params) = build_table_query_predicate("s", schema_name, "t", table_name)?;

        let sql = format!(
            "SELECT s.name,
       t.name,
       i.name,
       i.type,
       c.name
FROM sys.schemas s
         INNER JOIN sys.tables t
                    ON t.schema_id = s.schema_id
         INNER JOIN sys.indexes i
                    ON i.object_id = t.object_id
                        AND i.is_primary_key = 1
         INNER JOIN sys.index_columns ic
                    ON ic.object_id = t.object_id
                        AND ic.index_id = i.index_id
         INNER JOIN sys.columns c
                    ON c.object_id = t.object_id
                        AND c.column_id = ic.column_id
WHERE {predicate}
ORDER BY s.name,
         t.name,
         ic.key_ordinal"
        );

        self.fetch_all_numeric(&sql, &params)
            .await?
            .iter()
            .map(|row| {
                Ok(PrimaryKeyConstraintColumnRow::new(
                    Some(&cell_text(row, 0)?),
                    &cell_text(row, 1)?,
                    Some(&cell_text(row, 2)?),
                    cell_int(row, 3) == 1,
                    &cell_text(row, 4)?,
                ))
            })
            .collect()
    }

    async fn get_unique_constraint_columns(
        &self,
        schema_name: Option<&str>,
        table_name: Option<&str>,
    ) -> Rows<UniqueConstraintColumnMetadataRow> {
        let (predicate, params) = build_table_query_predicate("s", schema_name, "t", table_name)?;

        let sql = format!(
            "SELECT s.name,
       t.name,
       i.name,
       c.name,
       i.type
FROM sys.schemas s
         INNER JOIN sys.tables t
                    ON t.schema_id = s.schema_id
         INNER JOIN sys.indexes i
                    ON i.object_id = t.object_id
                        AND i.is_unique_constraint = 1
         INNER JOIN sys.index_columns ic
                    ON ic.object_id = t.object_id
                        AND ic.index_id = i.index_id
         INNER JOIN sys.columns c
                    ON c.object_id = t.object_id
                        AND c.column_id = ic.column_id
WHERE {predicate}
ORDER BY s.name,
         t.name,
         i.name,
         ic.key_ordinal"
        );

        self.fetch_all_numeric(&sql, &params)
            .await?
            .iter()
            .map(|row| {
                UniqueConstraintColumnMetadataRow::new(
                    Some(&cell_text(row, 0)?),
                    &cell_text(row, 1)?,
                    None,
                    Some(&cell_text(row, 2)?),
                    &cell_text(row, 3)?,
                    Some(cell_int(row, 4) == 1),
                )
            })
            .collect()
    }

    async fn get_foreign_key_constraint_columns(
        &self,
        schema_name: Option<&str>,
        table_name: Option<&str>,
    ) -> Rows<ForeignKeyConstraintColumnMetadataRow> {
        let (predicate, params) =
            build_table_query_predicate("pks", schema_name, "pkt", table_name)?;

        let sql = format!(
            "SELECT pks.name,
       pkt.name,
       fk.name,
       fks.name,
       fkt.name,
       fk.update_referential_action_desc,
       fk.delete_referential_action_desc,
       pkc.name,
       fkc.name
FROM sys.foreign_keys AS fk
         JOIN sys.foreign_key_columns AS c
              ON fk.object_id = c.constraint_object_id
         JOIN sys.tables AS pkt
              ON pkt.object_id = fk.parent_object_id
         JOIN sys.schemas AS pks
              ON pks.schema_id = pkt.schema_id
         JOIN sys.columns AS pkc
              ON pkc.object_id = c.parent_object_id
                  AND pkc.column_id = c.parent_column_id
         JOIN sys.tables AS fkt
              ON fkt.object_id = fk.referenced_object_id
         JOIN sys.schemas AS fks
              ON fks.schema_id = fkt.schema_id
         JOIN sys.columns AS fkc
              ON fkc.object_id = c.referenced_object_id
                  AND fkc.column_id = c.referenced_column_id
WHERE {predicate}
ORDER BY pks.name,
         pkt.name,
         fk.name,
         c.constraint_column_id"
        );

        let mut rows = Vec::new();
        for row in self.fetch_all_numeric(&sql, &params).await? {
            let name = cell_text(&row, 2)?;
            rows.push(ForeignKeyConstraintColumnMetadataRow::new(
                ForeignKeyConstraintColumnMetadataRowParts {
                    referencing_schema_name: Some(&cell_text(&row, 0)?),
                    referencing_table_name: &cell_text(&row, 1)?,
                    id: None,
                    name: Some(&name),
                    referenced_schema_name: Some(&cell_text(&row, 3)?),
                    referenced_table_name: &cell_text(&row, 4)?,
                    match_type: MatchType::Simple,
                    on_update_action: create_referential_action(&cell_text(&row, 5)?)?,
                    on_delete_action: create_referential_action(&cell_text(&row, 6)?)?,
                    is_deferrable: false,
                    is_deferred: false,
                    referencing_column_name: &cell_text(&row, 7)?,
                    referenced_column_name: &cell_text(&row, 8)?,
                },
            )?);
        }

        Ok(rows)
    }

    async fn get_table_options(
        &self,
        schema_name: Option<&str>,
        table_name: Option<&str>,
    ) -> Rows<TableMetadataRow> {
        let (predicate, params) =
            build_table_query_predicate("scm", schema_name, "tbl", table_name)?;

        let sql = format!(
            "SELECT scm.name,
       tbl.name,
       p.value
FROM sys.tables AS tbl
         JOIN sys.schemas AS scm
              ON tbl.schema_id = scm.schema_id
         LEFT JOIN sys.extended_properties AS p
              ON p.major_id = tbl.object_id
                  AND p.minor_id = 0
                  AND p.class = 1
                  AND p.name = N'MS_Description'
WHERE {predicate}"
        );

        self.fetch_all_numeric(&sql, &params)
            .await?
            .iter()
            .map(|row| {
                let mut options = PhpArray::new();
                options.insert("comment", cell_value(row, 2));
                Ok(TableMetadataRow::new(
                    Some(&cell_text(row, 0)?),
                    &cell_text(row, 1)?,
                    options,
                ))
            })
            .collect()
    }
}

impl MetadataProvider for SQLServerMetadataProvider<'_> {
    async fn get_all_database_names(&self) -> Rows<DatabaseMetadataRow> {
        let sql = "SELECT name
FROM sys.databases
ORDER BY name";

        self.fetch_first_column(sql)
            .await?
            .iter()
            .map(|database_name| Ok(DatabaseMetadataRow::new(&text_value(Some(database_name))?)))
            .collect()
    }

    async fn get_all_schema_names(&self) -> Rows<SchemaMetadataRow> {
        let sql = "SELECT name
FROM sys.schemas
WHERE name NOT LIKE 'db_%'
  AND name NOT IN ('guest', 'INFORMATION_SCHEMA', 'sys')";

        self.fetch_first_column(sql)
            .await?
            .iter()
            .map(|schema_name| Ok(SchemaMetadataRow::new(&text_value(Some(schema_name))?)))
            .collect()
    }

    async fn get_all_table_names(&self) -> Rows<TableMetadataRow> {
        let sql = format!(
            "SELECT s.name,
       t.name
FROM sys.tables AS t
         JOIN sys.schemas AS s
              ON t.schema_id = s.schema_id
WHERE {}
  AND {}
ORDER BY s.name,
         t.name",
            build_schema_name_predicate("s.name"),
            build_table_name_predicate("t.name"),
        );

        self.fetch_all_numeric(&sql, &[])
            .await?
            .iter()
            .map(|row| {
                Ok(TableMetadataRow::new(
                    Some(&cell_text(row, 0)?),
                    &cell_text(row, 1)?,
                    PhpArray::new(),
                ))
            })
            .collect()
    }

    async fn get_table_columns_for_all_tables(&self) -> Rows<TableColumnMetadataRow> {
        self.get_table_columns(None, None).await
    }

    async fn get_table_columns_for_table(
        &self,
        schema_name: Option<&str>,
        table_name: &str,
    ) -> Rows<TableColumnMetadataRow> {
        let Some(schema_name) = schema_name else {
            return Err(unsupported_name_from_null_schema_name(&method(
                "getTableColumnsForTable",
            )));
        };
        self.get_table_columns(Some(schema_name), Some(table_name))
            .await
    }

    async fn get_index_columns_for_all_tables(&self) -> Rows<IndexColumnMetadataRow> {
        self.get_index_columns(None, None).await
    }

    async fn get_index_columns_for_table(
        &self,
        schema_name: Option<&str>,
        table_name: &str,
    ) -> Rows<IndexColumnMetadataRow> {
        let Some(schema_name) = schema_name else {
            return Err(unsupported_name_from_null_schema_name(&method(
                "getIndexColumnsForTable",
            )));
        };
        self.get_index_columns(Some(schema_name), Some(table_name))
            .await
    }

    async fn get_primary_key_constraint_columns_for_all_tables(
        &self,
    ) -> Rows<PrimaryKeyConstraintColumnRow> {
        self.get_primary_key_constraint_columns(None, None).await
    }

    async fn get_primary_key_constraint_columns_for_table(
        &self,
        schema_name: Option<&str>,
        table_name: &str,
    ) -> Rows<PrimaryKeyConstraintColumnRow> {
        let Some(schema_name) = schema_name else {
            return Err(unsupported_name_from_null_schema_name(&method(
                "getPrimaryKeyConstraintColumnsForTable",
            )));
        };
        self.get_primary_key_constraint_columns(Some(schema_name), Some(table_name))
            .await
    }

    async fn get_unique_constraint_columns_for_all_tables(
        &self,
    ) -> Option<Rows<UniqueConstraintColumnMetadataRow>> {
        Some(self.get_unique_constraint_columns(None, None).await)
    }

    async fn get_unique_constraint_columns_for_table(
        &self,
        schema_name: Option<&str>,
        table_name: &str,
    ) -> Option<Rows<UniqueConstraintColumnMetadataRow>> {
        let Some(schema_name) = schema_name else {
            return Some(Err(unsupported_name_from_null_schema_name(&method(
                "getUniqueConstraintColumnsForTable",
            ))));
        };
        Some(
            self.get_unique_constraint_columns(Some(schema_name), Some(table_name))
                .await,
        )
    }

    async fn get_foreign_key_constraint_columns_for_all_tables(
        &self,
    ) -> Rows<ForeignKeyConstraintColumnMetadataRow> {
        self.get_foreign_key_constraint_columns(None, None).await
    }

    async fn get_foreign_key_constraint_columns_for_table(
        &self,
        schema_name: Option<&str>,
        table_name: &str,
    ) -> Rows<ForeignKeyConstraintColumnMetadataRow> {
        let Some(schema_name) = schema_name else {
            return Err(unsupported_name_from_null_schema_name(&method(
                "getForeignKeyConstraintColumnsForTable",
            )));
        };
        self.get_foreign_key_constraint_columns(Some(schema_name), Some(table_name))
            .await
    }

    async fn get_table_options_for_all_tables(&self) -> Rows<TableMetadataRow> {
        self.get_table_options(None, None).await
    }

    async fn get_table_options_for_table(
        &self,
        schema_name: Option<&str>,
        table_name: &str,
    ) -> Rows<TableMetadataRow> {
        let Some(schema_name) = schema_name else {
            return Err(unsupported_name_from_null_schema_name(&method(
                "getTableOptionsForTable",
            )));
        };
        self.get_table_options(Some(schema_name), Some(table_name))
            .await
    }

    /// @link <https://learn.microsoft.com/en-us/sql/relational-databases/system-catalog-views/sys-views-transact-sql>
    async fn get_all_views(&self) -> Rows<ViewMetadataRow> {
        let sql = format!(
            "SELECT s.name,
       v.name,
       m.definition
FROM sys.views v
         JOIN sys.schemas s
              ON v.schema_id = s.schema_id
         JOIN sys.sql_modules m
              ON v.object_id = m.object_id
WHERE {}
ORDER BY s.name,
         v.name",
            build_schema_name_predicate("s.name"),
        );

        self.fetch_all_numeric(&sql, &[])
            .await?
            .iter()
            .map(|row| {
                Ok(ViewMetadataRow::new(
                    Some(&cell_text(row, 0)?),
                    &cell_text(row, 1)?,
                    &cell_text(row, 2)?,
                ))
            })
            .collect()
    }

    /// @link <https://learn.microsoft.com/en-us/sql/relational-databases/system-catalog-views/sys-sequences-transact-sql>
    async fn get_all_sequences(&self) -> Rows<SequenceMetadataRow> {
        let sql = "SELECT scm.name,
       seq.name,
       seq.increment,
       seq.start_value
FROM sys.sequences AS seq
         JOIN sys.schemas AS scm
              ON scm.schema_id = seq.schema_id";

        self.fetch_all_numeric(sql, &[])
            .await?
            .iter()
            .map(|row| {
                Ok(SequenceMetadataRow::new(
                    Some(&cell_text(row, 0)?),
                    &cell_text(row, 1)?,
                    cell_int(row, 2),
                    cell_int(row, 3),
                    None,
                ))
            })
            .collect()
    }

    fn class(&self) -> &str {
        CLASS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_table_query_predicate() {
        let (sql, params) =
            build_table_query_predicate("s", Some("dbo"), "t", Some("x")).unwrap_or_default();
        assert_eq!(
            sql,
            "s.name = ? AND t.name = ? AND s.name NOT LIKE 'db\\_%' AND s.name NOT IN ('guest', 'INFORMATION_SCHEMA', 'sys') AND t.name != 'sysdiagrams'"
        );
        assert_eq!(params, vec!["dbo".to_owned(), "x".to_owned()]);
        assert!(build_table_query_predicate("s", None, "t", Some("x")).is_err());
    }

    #[test]
    fn parses_default_expressions() {
        let platform = SQLServerPlatform::new();
        let parse = |value| parse_default_expression(&platform, value).ok();
        assert_eq!(parse("((1))"), Some(Some("1".to_owned())));
        assert_eq!(parse("(NULL)"), Some(None));
        assert_eq!(parse("('it''s')"), Some(Some("it's".to_owned())));
        assert_eq!(
            parse("(getdate())"),
            Some(Some("CURRENT_TIMESTAMP".to_owned()))
        );
    }
}
