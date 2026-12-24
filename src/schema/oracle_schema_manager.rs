//! Port of Doctrine\DBAL\Schema\OracleSchemaManager.php: the schema
//! manager for the Oracle RDBMS.
//!
//! `createComparator()` (with and without a config) and `migrateSchema()`
//! are inherent `async` methods, as for the other managers; Oracle's
//! comparator is the generic one.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Schema/OracleSchemaManager.php

use php2rs_compatibility_tools::value as php_value;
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
use super::sequence::Sequence;
use super::view::View;
use crate::exception::Exception;
use crate::platforms::oracle::OracleMetadataProvider;
use crate::platforms::sqlite::preg::{group, preg_match};
use crate::platforms::sqlite::{nullable_text, text_value};
use crate::platforms::{AbstractPlatform, OraclePlatform};
use crate::{Connection, ParameterTypes};

type R<T> = Result<T, Exception>;

/// Oracle Schema Manager.
pub struct OracleSchemaManager<'c> {
    connection: &'c Connection,
    platform: &'c OraclePlatform,
}

impl std::fmt::Debug for OracleSchemaManager<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OracleSchemaManager")
            .field("platform", &self.platform.class())
            .finish_non_exhaustive()
    }
}

/// `$row[$key]` or `null`.
fn value(row: &Row, key: &str) -> Value {
    field(row, key).cloned().unwrap_or(Value::Null)
}

/// `(int) $row[$key]`.
fn int(row: &Row, key: &str) -> i64 {
    field(row, key).map_or(0, php_value::ops::to_int)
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

/// `trim()`'s characters.
fn php_trim(value: &str) -> &str {
    value.trim_matches([' ', '\t', '\n', '\r', '\0', '\x0B'])
}

/// `$params` with the owner (and the table) of a dictionary query, and its
/// conditions.
fn conditions(
    owner_column: &str,
    table_column: &str,
    database_name: &str,
    table_name: Option<&str>,
) -> (Vec<String>, PhpArray) {
    let mut conditions = vec![format!("{owner_column} = :OWNER")];
    let mut params = PhpArray::new();
    params.insert("OWNER", Value::string(database_name));

    if let Some(table_name) = table_name {
        conditions.push(format!("{table_column} = :TABLE_NAME"));
        params.insert("TABLE_NAME", Value::string(table_name));
    }

    (conditions, params)
}

impl<'c> OracleSchemaManager<'c> {
    /// `new OracleSchemaManager($connection, $platform)`.
    pub fn new(connection: &'c Connection, platform: &'c OraclePlatform) -> Self {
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

    /// `dropAutoincrement($table)` (`@internal`).
    async fn drop_autoincrement(&self, table: &str) -> R<bool> {
        let sql = self.platform.get_drop_autoincrement_sql(table)?;
        for query in sql {
            self.connection
                .execute_statement(&query, &PhpArray::new(), &ParameterTypes::new())
                .await?;
        }

        Ok(true)
    }

    /// Returns the quoted representation of the given identifier name.
    ///
    /// Quotes non-uppercase identifiers explicitly to preserve case
    /// and thus make references to the particular identifier work.
    fn get_quoted_identifier_name(&self, identifier: &str) -> String {
        if identifier.bytes().any(|byte| byte.is_ascii_lowercase()) {
            return self.platform.quote_single_identifier(identifier);
        }

        identifier.to_owned()
    }

    async fn query(&self, sql: &str, params: &PhpArray) -> R<crate::Result<'c>> {
        self.connection
            .execute_query(sql, params, &ParameterTypes::new())
            .await
    }
}

impl<'c> AbstractSchemaManager<'c> for OracleSchemaManager<'c> {
    type MetadataProvider = OracleMetadataProvider<'c>;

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
    async fn create_metadata_provider(&self) -> R<OracleMetadataProvider<'c>> {
        Ok(self.platform.create_metadata_provider(self.connection))
    }

    fn get_portable_view_definition(&self, view: &Row) -> R<View> {
        let view = lower_keys(view);

        Ok(View::new(
            &self.get_quoted_identifier_name(&field_text(&view, "view_name")?),
            &field_text(&view, "text")?,
        ))
    }

    /// `_getPortableTableDefinition($table)` (deprecated).
    fn get_portable_table_definition(&self, table: &Row) -> R<String> {
        let table = lower_keys(table);

        Ok(self.get_quoted_identifier_name(&field_text(&table, "table_name")?))
    }

    fn get_portable_table_indexes_list(
        &self,
        rows: &[Row],
        _table_name: &str,
    ) -> R<ArrayMap<Index>> {
        let mut index_buffer = Vec::with_capacity(rows.len());
        for row in rows {
            let row = lower_keys(row);

            let mut buffer = PhpArray::new();

            if is(&row, "is_primary", "P") {
                buffer.insert("key_name", Value::string("primary"));
                buffer.insert("primary", Value::Bool(true));
                buffer.insert("non_unique", Value::Bool(false));
            } else {
                buffer.insert(
                    "key_name",
                    Value::string(field_text(&row, "name")?.to_ascii_lowercase()),
                );
                buffer.insert("primary", Value::Bool(false));
                buffer.insert(
                    "non_unique",
                    Value::Bool(!field(&row, "is_unique").is_some_and(Value::is_truthy)),
                );
            }

            buffer.insert(
                "column_name",
                Value::string(self.get_quoted_identifier_name(&field_text(&row, "column_name")?)),
            );
            index_buffer.push(buffer);
        }

        portable_table_indexes_list(&index_buffer)
    }

    fn get_portable_table_column_definition(&self, table_column: &Row) -> R<Column> {
        let table_column = lower_keys(table_column);

        let mut db_type = field_text(&table_column, "data_type")?.to_ascii_lowercase();
        if db_type.starts_with("timestamp(") {
            if db_type.contains("with time zone") {
                "timestamptz".clone_into(&mut db_type);
            } else {
                "timestamp".clone_into(&mut db_type);
            }
        }

        let mut length = Value::Null;
        let mut precision = Value::Null;
        let mut scale = 0;
        let mut fixed = false;

        // Default values returned from database sometimes have trailing spaces.
        let mut data_default = nullable_text(field(&table_column, "data_default"))?
            .map(|default| php_trim(&default).to_owned());

        if matches!(data_default.as_deref(), Some("" | "NULL")) {
            data_default = None;
        }

        if let Some(default) = &data_default {
            // Default values returned from database are represented as literal expressions
            if let Some(matches) = preg_match(r"/^'(.*)'$/s", default)? {
                data_default = Some(group(&matches, 1).unwrap_or("").replace("''", "'"));
            }
        }

        if !value(&table_column, "data_precision").is_null() {
            precision = Value::Int(int(&table_column, "data_precision"));
        }

        if !value(&table_column, "data_scale").is_null() {
            scale = int(&table_column, "data_scale");
        }

        let mut type_ = self.platform.get_doctrine_type_mapping(&db_type)?;

        match db_type.as_str() {
            "number" => {
                if precision.identical(&Value::Int(20)) && scale == 0 {
                    "bigint".clone_into(&mut type_);
                } else if precision.identical(&Value::Int(5)) && scale == 0 {
                    "smallint".clone_into(&mut type_);
                } else if precision.identical(&Value::Int(1)) && scale == 0 {
                    "boolean".clone_into(&mut type_);
                } else if scale > 0 {
                    "decimal".clone_into(&mut type_);
                }
            }
            "float" => {
                if precision.identical(&Value::Int(63)) {
                    "smallfloat".clone_into(&mut type_);
                }
            }
            "varchar" | "varchar2" | "nvarchar2" => {
                length = Value::Int(int(&table_column, "char_length"));
            }
            "raw" => {
                length = Value::Int(int(&table_column, "data_length"));
                fixed = true;
            }
            "char" | "nchar" => {
                length = Value::Int(int(&table_column, "char_length"));
                fixed = true;
            }
            _ => {}
        }

        let mut options = PhpArray::new();
        options.insert("notnull", Value::Bool(is(&table_column, "nullable", "N")));
        options.insert("fixed", Value::Bool(fixed));
        options.insert("default", data_default.map_or(Value::Null, Value::from));
        options.insert("length", length);
        options.insert("precision", precision);
        options.insert("scale", Value::Int(scale));

        if !value(&table_column, "comments").is_null() {
            options.insert("comment", value(&table_column, "comments"));
        }

        let mut column = Column::new(
            &self.get_quoted_identifier_name(&field_text(&table_column, "column_name")?),
            type_.as_str(),
            &options,
        )?;
        column.set_type_provider(Some(
            self.connection().get_configuration().get_type_provider(),
        ));
        Ok(column)
    }

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "preserves the async interface across implementations"
    )]
    async fn get_portable_table_foreign_keys_list(
        &self,
        rows: &[Row],
    ) -> R<Vec<ForeignKeyConstraint>> {
        let mut list: ArrayMap<Row> = ArrayMap::new();
        for row in rows {
            let row = lower_keys(row);
            let constraint_name = field_text(&row, "constraint_name")?;
            if !list.contains_key(&constraint_name) {
                let delete_rule = if is(&row, "delete_rule", "NO ACTION") {
                    Value::Null
                } else {
                    value(&row, "delete_rule")
                };

                let mut definition = PhpArray::new();
                definition.insert(
                    "name",
                    Value::string(self.get_quoted_identifier_name(&constraint_name)),
                );
                definition.insert("local", Value::Array(PhpArray::new()));
                definition.insert("foreign", Value::Array(PhpArray::new()));
                definition.insert("foreignTable", value(&row, "references_table"));
                definition.insert("onDelete", delete_rule);
                definition.insert(
                    "deferrable",
                    Value::Bool(is(&row, "deferrable", "DEFERRABLE")),
                );
                definition.insert("deferred", Value::Bool(is(&row, "deferred", "DEFERRED")));
                list.insert(constraint_name.clone(), definition);
            }

            let local_column = self.get_quoted_identifier_name(&field_text(&row, "local_column")?);
            let foreign_column =
                self.get_quoted_identifier_name(&field_text(&row, "foreign_column")?);

            if let Some(definition) = list.get_mut(&constraint_name) {
                for (key, column) in [("local", local_column), ("foreign", foreign_column)] {
                    if let Some(Value::Array(columns)) = definition.get_mut(&Key::from(key)) {
                        let _ = columns.push(Value::string(column));
                    }
                }
            }
        }

        list.values()
            .map(|definition| self.get_portable_table_foreign_key_definition(definition))
            .collect()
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

        let mut options = PhpArray::new();
        options.insert("onDelete", value(table_foreign_key, "onDelete"));
        options.insert("deferrable", value(table_foreign_key, "deferrable"));
        options.insert("deferred", value(table_foreign_key, "deferred"));

        ForeignKeyConstraint::new(
            names("local")?,
            &self.get_quoted_identifier_name(&field_text(table_foreign_key, "foreignTable")?),
            names("foreign")?,
            &self.get_quoted_identifier_name(&field_text(table_foreign_key, "name")?),
            options,
        )
    }

    fn get_portable_sequence_definition(&self, sequence: &Row) -> R<Sequence> {
        let sequence = lower_keys(sequence);

        Ok(Sequence::with_options(
            &self.get_quoted_identifier_name(&field_text(&sequence, "sequence_name")?),
            int(&sequence, "increment_by"),
            int(&sequence, "min_value"),
            None,
        ))
    }

    fn get_portable_database_definition(&self, database: &Row) -> R<String> {
        let database = lower_keys(database);

        field_text(&database, "username")
    }

    async fn create_database(&self, database: &str) -> R<()> {
        let mut statement = self.platform.get_create_database_sql(database)?;

        if let Some(password) = self.connection.get_params().get(&Key::from("password"))
            && !password.is_null()
        {
            let password = text_value(Some(password))?;
            statement.push_str(" IDENTIFIED BY ");
            statement.push_str(&self.connection.quote_single_identifier(&password).await?);
        }

        self.execute_statement(&statement).await?;

        let statement = format!("GRANT DBA TO {database}");
        self.execute_statement(&statement).await
    }

    async fn drop_table(&self, name: &str) -> R<()> {
        match self.drop_autoincrement(name).await {
            Ok(_) => {}
            Err(e) if e.is_instance_of(Exception::DATABASE_OBJECT_NOT_FOUND_EXCEPTION) => {}
            Err(e) => return Err(e),
        }

        let sql = self.platform.get_drop_table_sql(name);
        self.execute_statement(&sql).await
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
        let sql = "SELECT TABLE_NAME
FROM ALL_TABLES
WHERE OWNER = :OWNER
ORDER BY TABLE_NAME";

        let mut params = PhpArray::new();
        params.insert("OWNER", Value::string(database_name));
        self.query(sql, &params).await
    }

    async fn select_table_columns(
        &self,
        database_name: &str,
        table_name: Option<&str>,
    ) -> R<crate::Result<'c>> {
        let (conditions, params) = conditions("C.OWNER", "C.TABLE_NAME", database_name, table_name);

        let sql = format!(
            "          SELECT
                 C.TABLE_NAME,
                 C.COLUMN_NAME,
                 C.DATA_TYPE,
                 C.DATA_DEFAULT,
                 C.DATA_PRECISION,
                 C.DATA_SCALE,
                 C.CHAR_LENGTH,
                 C.DATA_LENGTH,
                 C.NULLABLE,
                 D.COMMENTS
            FROM ALL_TAB_COLUMNS C
        INNER JOIN ALL_TABLES T
            ON T.OWNER = C.OWNER
            AND T.TABLE_NAME = C.TABLE_NAME
       LEFT JOIN ALL_COL_COMMENTS D
           ON D.OWNER = C.OWNER
                  AND D.TABLE_NAME = C.TABLE_NAME
                  AND D.COLUMN_NAME = C.COLUMN_NAME
           WHERE {}
        ORDER BY C.TABLE_NAME, C.COLUMN_ID",
            conditions.join(" AND ")
        );

        self.query(&sql, &params).await
    }

    async fn select_index_columns(
        &self,
        database_name: &str,
        table_name: Option<&str>,
    ) -> R<crate::Result<'c>> {
        let (conditions, params) = conditions(
            "IND_COL.INDEX_OWNER",
            "IND_COL.TABLE_NAME",
            database_name,
            table_name,
        );

        let sql = format!(
            "          SELECT
                 IND_COL.TABLE_NAME,
                 IND_COL.INDEX_NAME AS NAME,
                 IND.INDEX_TYPE AS TYPE,
                 DECODE(IND.UNIQUENESS, 'NONUNIQUE', 0, 'UNIQUE', 1) AS IS_UNIQUE,
                 IND_COL.COLUMN_NAME,
                 IND_COL.COLUMN_POSITION AS COLUMN_POS,
                 CON.CONSTRAINT_TYPE AS IS_PRIMARY
            FROM ALL_IND_COLUMNS IND_COL
       LEFT JOIN ALL_INDEXES IND
              ON IND.OWNER = IND_COL.INDEX_OWNER
             AND IND.INDEX_NAME = IND_COL.INDEX_NAME
       LEFT JOIN ALL_CONSTRAINTS CON
              ON CON.OWNER = IND_COL.INDEX_OWNER
             AND CON.INDEX_NAME = IND_COL.INDEX_NAME
           WHERE {}
        ORDER BY IND_COL.TABLE_NAME,
                 IND_COL.INDEX_NAME,
                 IND_COL.COLUMN_POSITION",
            conditions.join(" AND ")
        );

        self.query(&sql, &params).await
    }

    async fn select_foreign_key_columns(
        &self,
        database_name: &str,
        table_name: Option<&str>,
    ) -> R<crate::Result<'c>> {
        let (owner, params) =
            conditions("COLS.OWNER", "COLS.TABLE_NAME", database_name, table_name);
        let mut conditions = vec!["ALC.CONSTRAINT_TYPE = 'R'".to_owned()];
        conditions.extend(owner);

        let sql = format!(
            "          SELECT
                 COLS.TABLE_NAME,
                 ALC.CONSTRAINT_NAME,
                 ALC.DELETE_RULE,
                 ALC.DEFERRABLE,
                 ALC.DEFERRED,
                 COLS.COLUMN_NAME LOCAL_COLUMN,
                 COLS.POSITION,
                 R_COLS.TABLE_NAME REFERENCES_TABLE,
                 R_COLS.COLUMN_NAME FOREIGN_COLUMN
            FROM ALL_CONS_COLUMNS COLS
       LEFT JOIN ALL_CONSTRAINTS ALC ON ALC.OWNER = COLS.OWNER AND ALC.CONSTRAINT_NAME = COLS.CONSTRAINT_NAME
       LEFT JOIN ALL_CONS_COLUMNS R_COLS ON R_COLS.OWNER = ALC.R_OWNER AND
                 R_COLS.CONSTRAINT_NAME = ALC.R_CONSTRAINT_NAME AND
                 R_COLS.POSITION = COLS.POSITION
           WHERE {}
        ORDER BY COLS.TABLE_NAME,
                 COLS.CONSTRAINT_NAME,
                 COLS.POSITION",
            conditions.join(" AND ")
        );

        self.query(&sql, &params).await
    }

    async fn fetch_table_options_by_table(
        &self,
        database_name: &str,
        table_name: Option<&str>,
    ) -> R<ArrayMap<PhpArray>> {
        let (conditions, params) = conditions("OWNER", "TABLE_NAME", database_name, table_name);

        let sql = format!(
            "      SELECT TABLE_NAME,
             COMMENTS
        FROM ALL_TAB_COMMENTS
      WHERE {}
   ORDER BY TABLE_NAME",
            conditions.join(" AND ")
        );

        let mut table_options = ArrayMap::new();
        for pair in self
            .connection
            .iterate_key_value(&sql, &params, &ParameterTypes::new())
            .await?
        {
            let (table, comments) = pair?;
            let mut options = PhpArray::new();
            options.insert("comment", comments);
            table_options.insert(text_value(Some(&table))?, options);
        }

        Ok(table_options)
    }
}
