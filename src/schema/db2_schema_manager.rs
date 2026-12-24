//! Port of Doctrine\DBAL\Schema\DB2SchemaManager.php: the schema manager
//! for Db2.
//!
//! `createComparator()` (with and without a config) and `migrateSchema()`
//! are inherent `async` methods, as for the other managers; Db2's
//! comparator is the generic one.
//!
//! @link <https://www.ibm.com/docs/en/db2/11.5?topic=sql-catalog-views>
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Schema/DB2SchemaManager.php

use php2rs_compatibility_tools::value::{Key, PhpArray, Value};

use super::abstract_schema_manager::{
    AbstractSchemaManager, Row, field, field_text, portable_table_indexes_list,
};
use super::array_map::ArrayMap;
use super::column::Column;
use super::comparator::Comparator;
use super::comparator_config::ComparatorConfig;
use super::foreign_key_constraint::ForeignKeyConstraint;
use super::identifier::Identifier;
use super::index::Index;
use super::schema::Schema;
use super::view::View;
use crate::exception::Exception;
use crate::platforms::db2::Db2MetadataProvider;
use crate::platforms::sqlite::preg::{group, preg_match};
use crate::platforms::sqlite::{nullable_text, text_value};
use crate::platforms::{AbstractPlatform, DB2Platform};
use crate::{Connection, ParameterTypes};

type R<T> = Result<T, Exception>;

/// Db2 Schema Manager.
pub struct DB2SchemaManager<'c> {
    connection: &'c Connection,
    platform: &'c DB2Platform,
}

impl std::fmt::Debug for DB2SchemaManager<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DB2SchemaManager")
            .field("platform", &self.platform.class())
            .finish_non_exhaustive()
    }
}

/// `$row[$key]` or `null`.
fn value(row: &Row, key: &str) -> Value {
    field(row, key).cloned().unwrap_or(Value::Null)
}

/// `$row[$key] === $text`.
fn is(row: &Row, key: &str, text: &str) -> bool {
    matches!(field(row, key), Some(Value::String(s)) if s.as_bytes() == text.as_bytes())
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

/// The schema (and the table) conditions of a catalog query, and its
/// parameters.
fn conditions(
    schema_column: &str,
    table_column: &str,
    database_name: &str,
    table_name: Option<&str>,
) -> (String, PhpArray) {
    let mut conditions = vec![format!("{schema_column} = ?")];
    let mut params = PhpArray::new();
    let _ = params.push(Value::string(database_name));

    if let Some(table_name) = table_name {
        conditions.push(format!("{table_column} = ?"));
        let _ = params.push(Value::string(table_name));
    }

    (conditions.join(" AND "), params)
}

impl<'c> DB2SchemaManager<'c> {
    /// `new DB2SchemaManager($connection, $platform)`.
    pub fn new(connection: &'c Connection, platform: &'c DB2Platform) -> Self {
        Self {
            connection,
            platform,
        }
    }

    /// `createComparator()`.
    pub fn create_comparator(&self) -> Comparator<'c> {
        self.create_comparator_with(ComparatorConfig::default())
    }

    /// `createComparator($config)`.
    pub fn create_comparator_with(&self, config: ComparatorConfig) -> Comparator<'c> {
        Comparator::new(self.platform, config)
    }

    /// `migrateSchema($newSchema)`.
    pub async fn migrate_schema(&self, new_schema: &Schema) -> R<()> {
        let schema_diff = self
            .create_comparator()
            .compare_schemas(&self.introspect_schema().await?, new_schema)?;

        self.alter_schema(&schema_diff).await
    }

    async fn query(&self, sql: &str, params: &PhpArray) -> R<crate::Result<'c>> {
        self.connection
            .execute_query(sql, params, &ParameterTypes::new())
            .await
    }
}

impl<'c> AbstractSchemaManager<'c> for DB2SchemaManager<'c> {
    type MetadataProvider = Db2MetadataProvider<'c>;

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
    async fn create_metadata_provider(&self) -> R<Db2MetadataProvider<'c>> {
        Ok(self.platform.create_metadata_provider(self.connection))
    }

    fn get_portable_table_column_definition(&self, table_column: &Row) -> R<Column> {
        let table_column = lower_keys(table_column);

        let mut length = Value::Null;
        let mut precision = Value::Null;
        let mut default = Value::Null;
        let mut scale = Value::Int(0);
        let mut fixed = false;

        if let Some(text) = nullable_text(field(&table_column, "default"))?
            && text != "NULL"
        {
            default = Value::string(text.as_str());

            if let Some(matches) = preg_match(r"/^'(.*)'$/s", &text)? {
                default = Value::string(group(&matches, 1).unwrap_or("").replace("''", "'"));
            }
        }

        let type_name = field_text(&table_column, "typename")?;
        let mut type_ = self.platform.get_doctrine_type_mapping(&type_name)?;
        let binary = value(&table_column, "codepage").identical(&Value::Int(0));

        match type_name.to_ascii_lowercase().as_str() {
            "varchar" => {
                if binary {
                    "binary".clone_into(&mut type_);
                }

                length = value(&table_column, "length");
            }
            "character" => {
                if binary {
                    "binary".clone_into(&mut type_);
                }

                length = value(&table_column, "length");
                fixed = true;
            }
            "clob" => {
                length = value(&table_column, "length");
            }
            "decimal" | "double" | "real" => {
                scale = value(&table_column, "scale");
                precision = value(&table_column, "length");
            }
            _ => {}
        }

        let mut options = PhpArray::new();
        options.insert("length", length);
        options.insert("fixed", Value::Bool(fixed));
        options.insert("default", default);
        options.insert(
            "autoincrement",
            Value::Bool(field(&table_column, "autoincrement").is_some_and(Value::is_truthy)),
        );
        options.insert("notnull", Value::Bool(is(&table_column, "nulls", "N")));

        if !value(&table_column, "comment").is_null() {
            options.insert("comment", value(&table_column, "comment"));
        }

        if !scale.is_null() && !precision.is_null() {
            options.insert("scale", scale);
            options.insert("precision", precision);
        }

        let mut column = Column::new(
            &field_text(&table_column, "colname")?,
            type_.as_str(),
            &options,
        )?;
        column.set_type_provider(Some(
            self.connection().get_configuration().get_type_provider(),
        ));
        Ok(column)
    }

    /// `_getPortableTableDefinition($table)` (deprecated).
    fn get_portable_table_definition(&self, table: &Row) -> R<String> {
        let table = lower_keys(table);

        field_text(&table, "name")
    }

    fn get_portable_table_indexes_list(
        &self,
        rows: &[Row],
        _table_name: &str,
    ) -> R<ArrayMap<Index>> {
        let rows: Vec<Row> = rows
            .iter()
            .map(|row| {
                let mut row = lower_keys(row);
                let primary = field(&row, "primary").is_some_and(Value::is_truthy);
                row.insert("primary", Value::Bool(primary));
                row
            })
            .collect();

        portable_table_indexes_list(&rows)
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

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "preserves the async interface across implementations"
    )]
    async fn get_portable_table_foreign_keys_list(
        &self,
        rows: &[Row],
    ) -> R<Vec<ForeignKeyConstraint>> {
        let mut foreign_keys: ArrayMap<Row> = ArrayMap::new();

        for row in rows {
            let row = lower_keys(row);
            let index_name = field_text(&row, "index_name")?;

            if let Some(foreign_key) = foreign_keys.get_mut(&index_name) {
                for (key, column) in [
                    ("local_columns", value(&row, "local_column")),
                    ("foreign_columns", value(&row, "foreign_column")),
                ] {
                    if let Some(Value::Array(columns)) = foreign_key.get_mut(&Key::from(key)) {
                        let _ = columns.push(column);
                    }
                }
            } else {
                let mut options = PhpArray::new();
                options.insert("onUpdate", value(&row, "on_update"));
                options.insert("onDelete", value(&row, "on_delete"));

                let mut foreign_key = PhpArray::new();
                foreign_key.insert(
                    "local_columns",
                    Value::Array(PhpArray::list([value(&row, "local_column")])),
                );
                foreign_key.insert("foreign_table", value(&row, "foreign_table"));
                foreign_key.insert(
                    "foreign_columns",
                    Value::Array(PhpArray::list([value(&row, "foreign_column")])),
                );
                foreign_key.insert("name", value(&row, "index_name"));
                foreign_key.insert("options", Value::Array(options));
                foreign_keys.insert(index_name, foreign_key);
            }
        }

        foreign_keys
            .values()
            .map(|foreign_key| self.get_portable_table_foreign_key_definition(foreign_key))
            .collect()
    }

    fn get_portable_view_definition(&self, view: &Row) -> R<View> {
        let view = lower_keys(view);

        let text = field_text(&view, "text")?;
        let sql = text
            .find(" AS ")
            .map_or("", |position| &text[position + 4..]);

        Ok(View::new(&field_text(&view, "name")?, sql))
    }

    /// `normalizeName($name)` (deprecated).
    fn normalize_name(&self, name: &str) -> String {
        let identifier = Identifier::new(name, false);

        if identifier.is_quoted() {
            identifier.get_name()
        } else {
            name.to_ascii_uppercase()
        }
    }

    async fn select_table_names(&self, database_name: &str) -> R<crate::Result<'c>> {
        let sql = "SELECT TABNAME AS NAME
FROM SYSCAT.TABLES
WHERE TYPE = 'T'
  AND TABSCHEMA = ?";

        let mut params = PhpArray::new();
        let _ = params.push(Value::string(database_name));
        self.query(sql, &params).await
    }

    async fn select_table_columns(
        &self,
        database_name: &str,
        table_name: Option<&str>,
    ) -> R<crate::Result<'c>> {
        let (conditions, params) =
            conditions("C.TABSCHEMA", "C.TABNAME", database_name, table_name);

        let sql = format!(
            "SELECT
       C.TABNAME AS NAME,
       C.COLNAME,
       C.TYPENAME,
       C.CODEPAGE,
       C.NULLS,
       C.LENGTH,
       C.SCALE,
       C.REMARKS AS COMMENT,
       CASE
           WHEN C.GENERATED = 'D' THEN 1
           ELSE 0
           END   AS AUTOINCREMENT,
       C.DEFAULT
FROM SYSCAT.COLUMNS C
         JOIN SYSCAT.TABLES AS T
              ON T.TABSCHEMA = C.TABSCHEMA
                  AND T.TABNAME = C.TABNAME
 WHERE {conditions}
   AND T.TYPE = 'T'
ORDER BY C.TABNAME, C.COLNO"
        );

        self.query(&sql, &params).await
    }

    async fn select_index_columns(
        &self,
        database_name: &str,
        table_name: Option<&str>,
    ) -> R<crate::Result<'c>> {
        let (conditions, params) =
            conditions("IDX.TABSCHEMA", "IDX.TABNAME", database_name, table_name);

        let sql = format!(
            "      SELECT
             IDX.TABNAME AS NAME,
             IDX.INDNAME AS KEY_NAME,
             IDXCOL.COLNAME AS COLUMN_NAME,
             CASE
                 WHEN IDX.UNIQUERULE = 'P' THEN 1
                 ELSE 0
             END AS PRIMARY,
             CASE
                 WHEN IDX.UNIQUERULE = 'D' THEN 1
                 ELSE 0
             END AS NON_UNIQUE
        FROM SYSCAT.INDEXES AS IDX
        JOIN SYSCAT.TABLES AS T
          ON IDX.TABSCHEMA = T.TABSCHEMA AND IDX.TABNAME = T.TABNAME
        JOIN SYSCAT.INDEXCOLUSE AS IDXCOL
          ON IDX.INDSCHEMA = IDXCOL.INDSCHEMA AND IDX.INDNAME = IDXCOL.INDNAME
       WHERE {conditions}
         AND T.TYPE = 'T'
    ORDER BY IDX.TABNAME,
             IDX.INDNAME,
             IDXCOL.COLSEQ"
        );

        self.query(&sql, &params).await
    }

    async fn select_foreign_key_columns(
        &self,
        database_name: &str,
        table_name: Option<&str>,
    ) -> R<crate::Result<'c>> {
        let (conditions, params) =
            conditions("R.TABSCHEMA", "R.TABNAME", database_name, table_name);

        let sql = format!(
            "      SELECT
             R.TABNAME AS NAME,
             FKCOL.COLNAME AS LOCAL_COLUMN,
             R.REFTABNAME AS FOREIGN_TABLE,
             PKCOL.COLNAME AS FOREIGN_COLUMN,
             R.CONSTNAME AS INDEX_NAME,
             CASE
                 WHEN R.UPDATERULE = 'R' THEN 'RESTRICT'
             END AS ON_UPDATE,
             CASE
                 WHEN R.DELETERULE = 'C' THEN 'CASCADE'
                 WHEN R.DELETERULE = 'N' THEN 'SET NULL'
                 WHEN R.DELETERULE = 'R' THEN 'RESTRICT'
             END AS ON_DELETE
        FROM SYSCAT.REFERENCES AS R
         JOIN SYSCAT.TABLES AS T
              ON T.TABSCHEMA = R.TABSCHEMA
                  AND T.TABNAME = R.TABNAME
         JOIN SYSCAT.KEYCOLUSE AS FKCOL
              ON FKCOL.CONSTNAME = R.CONSTNAME
                  AND FKCOL.TABSCHEMA = R.TABSCHEMA
                  AND FKCOL.TABNAME = R.TABNAME
         JOIN SYSCAT.KEYCOLUSE AS PKCOL
              ON PKCOL.CONSTNAME = R.REFKEYNAME
                  AND PKCOL.TABSCHEMA = R.REFTABSCHEMA
                  AND PKCOL.TABNAME = R.REFTABNAME
                  AND PKCOL.COLSEQ = FKCOL.COLSEQ
      WHERE {conditions}
        AND T.TYPE = 'T'
   ORDER BY R.TABNAME,
            R.CONSTNAME,
            FKCOL.COLSEQ"
        );

        self.query(&sql, &params).await
    }

    async fn fetch_table_options_by_table(
        &self,
        database_name: &str,
        table_name: Option<&str>,
    ) -> R<ArrayMap<PhpArray>> {
        let (conditions, params) = conditions("TABSCHEMA", "TABNAME", database_name, table_name);

        let sql = format!(
            "      SELECT TABNAME,
             REMARKS
        FROM SYSCAT.TABLES
      WHERE {conditions}
        AND TYPE = 'T'
   ORDER BY TABNAME"
        );

        let mut table_options = ArrayMap::new();
        for pair in self
            .connection
            .iterate_key_value(&sql, &params, &ParameterTypes::new())
            .await?
        {
            let (table, remarks) = pair?;
            let mut options = PhpArray::new();
            options.insert("comment", remarks);
            table_options.insert(text_value(Some(&table))?, options);
        }

        Ok(table_options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_conditions() {
        let (predicate, params) = conditions("C.TABSCHEMA", "C.TABNAME", "DB2INST1", Some("T"));
        assert_eq!(predicate, "C.TABSCHEMA = ? AND C.TABNAME = ?");
        assert_eq!(params.len(), 2);
        let (predicate, params) = conditions("TABSCHEMA", "TABNAME", "DB2INST1", None);
        assert_eq!(predicate, "TABSCHEMA = ?");
        assert_eq!(params.len(), 1);
    }
}
