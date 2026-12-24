//! Port of Doctrine\DBAL\Platforms\Oracle\OracleMetadataProvider.php: the
//! Oracle metadata of users (databases), tables, columns, indexes,
//! constraints, views and sequences, read from the data dictionary views
//! of the current user.
//!
//! PHP's generators are the rows collected into a `Vec`. PHP's `assert()`
//! calls (enabled in DBAL's test suite) fail with an `AssertionError`.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Platforms/Oracle/OracleMetadataProvider.php

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{PhpArray, Value};

use crate::exception::Exception;
use crate::platforms::sqlite::preg::{group, preg_match};
use crate::platforms::sqlite::{assertion_error, nullable_text, text_value};
use crate::platforms::{AbstractPlatform, NotSupported, OraclePlatform};
use crate::schema::exception::unsupported_name_from_non_null_schema_name;
use crate::schema::metadata::{
    DatabaseMetadataRow, ForeignKeyConstraintColumnMetadataRow,
    ForeignKeyConstraintColumnMetadataRowParts, IndexColumnMetadataRow, MetadataProvider,
    PrimaryKeyConstraintColumnRow, SchemaMetadataRow, SequenceMetadataRow, TableColumnMetadataRow,
    TableMetadataRow, UniqueConstraintColumnMetadataRow, ViewMetadataRow,
};
use crate::schema::{Column, IndexType, MatchType, ReferentialAction};
use crate::{Connection, ParameterTypes};

const CLASS: &str = "Doctrine\\DBAL\\Platforms\\Oracle\\OracleMetadataProvider";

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

/// `(int) $row[$index]`.
fn cell_int(row: &PhpArray, index: i64) -> i64 {
    cell(row, index).map_or(0, php_value::ops::to_int)
}

/// `createReferentialAction($value)`.
fn create_referential_action(value: &str) -> Result<ReferentialAction, Exception> {
    ReferentialAction::try_from_value(value).ok_or_else(|| assertion_error("$action !== null"))
}

/// `trim()`'s characters.
fn php_trim(value: &str) -> &str {
    value.trim_matches([' ', '\t', '\n', '\r', '\0', '\x0B'])
}

/// `parseDefaultExpression($expression)`.
fn parse_default_expression(expression: Option<&str>) -> Result<Option<String>, Exception> {
    // Default values returned from the database sometimes have trailing spaces.
    let Some(expression) = expression.map(php_trim) else {
        return Ok(None);
    };

    if expression == "NULL" {
        return Ok(None);
    }

    // Default values returned from the database are represented as literal expressions
    if let Some(matches) = preg_match(r"/^'(.*)'$/s", expression)? {
        return Ok(Some(group(&matches, 1).unwrap_or("").replace("''", "'")));
    }

    Ok(Some(expression.to_owned()))
}

/// `buildTableQueryPredicate($relation, $tableName, $params)`: the
/// conditions and the parameters.
fn build_table_query_predicate(
    relation: Option<&str>,
    table_name: Option<&str>,
) -> (String, PhpArray) {
    let mut conditions = Vec::new();
    let mut params = PhpArray::new();

    if let Some(table_name) = table_name {
        let qualifier = relation.map_or_else(String::new, |relation| format!("{relation}."));
        conditions.push(format!("{qualifier}TABLE_NAME = :TABLE_NAME"));

        params.insert("TABLE_NAME", Value::string(table_name));
    } else {
        conditions.push("1 = 1".to_owned());
    }

    (conditions.join(" AND "), params)
}

/// The Oracle metadata provider.
#[derive(Clone)]
pub struct OracleMetadataProvider<'c> {
    connection: &'c Connection,
    platform: &'c OraclePlatform,
}

impl std::fmt::Debug for OracleMetadataProvider<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OracleMetadataProvider")
            .field("platform", &self.platform.class())
            .finish_non_exhaustive()
    }
}

impl<'c> OracleMetadataProvider<'c> {
    /// `@internal` This class can be instantiated only by a database
    /// platform.
    pub fn new(connection: &'c Connection, platform: &'c OraclePlatform) -> Self {
        Self {
            connection,
            platform,
        }
    }

    async fn fetch_all_numeric(&self, sql: &str, params: &PhpArray) -> Rows<PhpArray> {
        self.connection
            .fetch_all_numeric(sql, params, &ParameterTypes::new())
            .await
    }

    /// The rejection of a schema name (Oracle has none to qualify a table
    /// with).
    fn no_schema(schema_name: Option<&str>, name: &str) -> Result<(), Exception> {
        match schema_name {
            Some(schema_name) => Err(unsupported_name_from_non_null_schema_name(
                schema_name,
                &method(name),
            )),
            None => Ok(()),
        }
    }

    /// @link <https://docs.oracle.com/en/database/oracle/oracle-database/21/refrn/USER_TAB_COLUMNS.html>
    /// @link <https://docs.oracle.com/en/database/oracle/oracle-database/21/refrn/USER_TABLES.html>
    /// @link <https://docs.oracle.com/en/database/oracle/oracle-database/21/refrn/USER_COL_COMMENTS.html>
    async fn get_table_columns(&self, table_name: Option<&str>) -> Rows<TableColumnMetadataRow> {
        let (predicate, params) = build_table_query_predicate(Some("C"), table_name);

        let sql = format!(
            "SELECT C.TABLE_NAME,
       C.COLUMN_NAME,
       C.DATA_TYPE,
       C.DATA_DEFAULT,
       C.DATA_PRECISION,
       C.DATA_SCALE,
       C.CHAR_LENGTH,
       C.DATA_LENGTH,
       C.NULLABLE,
       D.COMMENTS
FROM USER_TAB_COLUMNS C
         INNER JOIN USER_TABLES T
                    ON T.TABLE_NAME = C.TABLE_NAME
         LEFT JOIN USER_COL_COMMENTS D
                   ON D.TABLE_NAME = C.TABLE_NAME
                       AND D.COLUMN_NAME = C.COLUMN_NAME
WHERE {predicate}
ORDER BY C.TABLE_NAME,
         C.COLUMN_ID"
        );

        self.fetch_all_numeric(&sql, &params)
            .await?
            .iter()
            .map(|row| self.create_table_column(row))
            .collect()
    }

    /// `createTableColumn($row)`.
    fn create_table_column(&self, row: &PhpArray) -> Result<TableColumnMetadataRow, Exception> {
        let table_name = cell_text(row, 0)?;
        let column_name = cell_text(row, 1)?;
        let data_type = cell_text(row, 2)?;
        let data_default = cell_nullable(row, 3)?;
        let data_precision = cell(row, 4).filter(|value| !value.is_null());
        let data_scale = cell(row, 5).filter(|value| !value.is_null());
        let character_length = cell_int(row, 6);
        let data_length = cell_int(row, 7);
        let nullable = cell_nullable(row, 8)?;
        let comments = cell_nullable(row, 9)?;

        let mut db_type = data_type.to_ascii_lowercase();
        if db_type.starts_with("timestamp(") {
            if db_type.contains("with time zone") {
                "timestamptz".clone_into(&mut db_type);
            } else {
                "timestamp".clone_into(&mut db_type);
            }
        }

        let mut editor = Column::editor().set_quoted_name(&column_name);

        let precision = data_precision.map(php_value::ops::to_int);
        let scale = data_scale.map_or(0, php_value::ops::to_int);

        let mut type_ = self.platform.get_doctrine_type_mapping(&db_type)?;

        match db_type.as_str() {
            "number" => {
                if precision == Some(20) && scale == 0 {
                    "bigint".clone_into(&mut type_);
                } else if precision == Some(5) && scale == 0 {
                    "smallint".clone_into(&mut type_);
                } else if precision == Some(1) && scale == 0 {
                    "boolean".clone_into(&mut type_);
                } else if scale > 0 {
                    "decimal".clone_into(&mut type_);
                }
            }
            "float" => {
                if precision == Some(63) {
                    "smallfloat".clone_into(&mut type_);
                }
            }
            "varchar" | "varchar2" | "nvarchar2" => {
                editor = editor.set_length(Some(character_length));
            }
            "raw" => {
                editor = editor.set_length(Some(data_length)).set_fixed(true);
            }
            "char" | "nchar" => {
                editor = editor.set_length(Some(character_length)).set_fixed(true);
            }
            _ => {}
        }

        editor = editor
            .set_type_name(&type_)
            .set_precision(precision)
            .set_scale(scale)
            .set_not_null(nullable.as_deref() == Some("N"))
            .set_default_value(
                parse_default_expression(data_default.as_deref())?.map_or(Value::Null, Value::from),
            );

        if let Some(comments) = comments {
            editor = editor.set_comment(&comments);
        }

        Ok(TableColumnMetadataRow::new(
            None,
            &table_name,
            editor.create()?,
        ))
    }

    /// @link <https://docs.oracle.com/en/database/oracle/oracle-database/21/refrn/USER_INDEXES.html>
    /// @link <https://docs.oracle.com/en/database/oracle/oracle-database/21/refrn/USER_CONSTRAINTS.html>
    /// @link <https://docs.oracle.com/en/database/oracle/oracle-database/21/refrn/USER_IND_COLUMNS.html>
    async fn get_index_columns(&self, table_name: Option<&str>) -> Rows<IndexColumnMetadataRow> {
        let (predicate, params) = build_table_query_predicate(Some("I"), table_name);

        let sql = format!(
            "SELECT I.TABLE_NAME,
       I.INDEX_NAME,
       I.UNIQUENESS,
       IC.COLUMN_NAME
FROM USER_INDEXES I
         LEFT JOIN USER_CONSTRAINTS C
                   ON C.INDEX_NAME = I.INDEX_NAME
         JOIN USER_IND_COLUMNS IC
              ON IC.INDEX_NAME = I.INDEX_NAME
WHERE {predicate}
  AND (C.CONSTRAINT_TYPE IS NULL OR C.CONSTRAINT_TYPE != 'P')
ORDER BY I.TABLE_NAME,
         I.INDEX_NAME,
         IC.COLUMN_POSITION"
        );

        self.fetch_all_numeric(&sql, &params)
            .await?
            .iter()
            .map(|row| {
                Ok(IndexColumnMetadataRow::new(
                    None,
                    &cell_text(row, 0)?,
                    &cell_text(row, 1)?,
                    if cell_text(row, 2)? == "UNIQUE" {
                        IndexType::Unique
                    } else {
                        IndexType::Regular
                    },
                    false,
                    None,
                    &cell_text(row, 3)?,
                    None,
                ))
            })
            .collect()
    }

    /// The columns of the constraints of a type (`P` or `U`), in order.
    ///
    /// @link <https://docs.oracle.com/en/database/oracle/oracle-database/21/refrn/USER_CONSTRAINTS.html>
    /// @link <https://docs.oracle.com/en/database/oracle/oracle-database/21/refrn/USER_CONS_COLUMNS.html>
    async fn get_constraint_columns(
        &self,
        table_name: Option<&str>,
        constraint_type: &str,
    ) -> Rows<PhpArray> {
        let (predicate, params) = build_table_query_predicate(Some("C"), table_name);

        let sql = format!(
            "SELECT C.TABLE_NAME,
       C.CONSTRAINT_NAME,
       CC.COLUMN_NAME
FROM USER_CONSTRAINTS C
         JOIN USER_CONS_COLUMNS CC
              ON CC.TABLE_NAME = C.TABLE_NAME
                  AND CC.CONSTRAINT_NAME = C.CONSTRAINT_NAME
WHERE {predicate}
  AND C.CONSTRAINT_TYPE = '{constraint_type}'
ORDER BY C.TABLE_NAME,
    C.CONSTRAINT_NAME,
    CC.POSITION"
        );

        self.fetch_all_numeric(&sql, &params).await
    }

    async fn get_primary_key_constraint_columns(
        &self,
        table_name: Option<&str>,
    ) -> Rows<PrimaryKeyConstraintColumnRow> {
        self.get_constraint_columns(table_name, "P")
            .await?
            .iter()
            .map(|row| {
                Ok(PrimaryKeyConstraintColumnRow::new(
                    None,
                    &cell_text(row, 0)?,
                    Some(&cell_text(row, 1)?),
                    true,
                    &cell_text(row, 2)?,
                ))
            })
            .collect()
    }

    async fn get_unique_constraint_columns(
        &self,
        table_name: Option<&str>,
    ) -> Rows<UniqueConstraintColumnMetadataRow> {
        self.get_constraint_columns(table_name, "U")
            .await?
            .iter()
            .map(|row| {
                UniqueConstraintColumnMetadataRow::new(
                    None,
                    &cell_text(row, 0)?,
                    None,
                    Some(&cell_text(row, 1)?),
                    &cell_text(row, 2)?,
                    Some(false),
                )
            })
            .collect()
    }

    /// @link <https://docs.oracle.com/en/database/oracle/oracle-database/21/refrn/USER_CONSTRAINTS.html>
    /// @link <https://docs.oracle.com/en/database/oracle/oracle-database/21/refrn/USER_CONS_COLUMNS.html>
    async fn get_foreign_key_constraint_columns(
        &self,
        table_name: Option<&str>,
    ) -> Rows<ForeignKeyConstraintColumnMetadataRow> {
        let (predicate, params) = build_table_query_predicate(Some("C"), table_name);

        let sql = format!(
            "SELECT C.TABLE_NAME,
       C.CONSTRAINT_NAME,
       FKC.TABLE_NAME,
       C.DELETE_RULE,
       C.DEFERRABLE,
       C.DEFERRED,
       PKC.COLUMN_NAME,
       FKC.COLUMN_NAME
FROM USER_CONSTRAINTS C
         JOIN USER_CONS_COLUMNS PKC
              ON PKC.CONSTRAINT_NAME = C.CONSTRAINT_NAME
         JOIN USER_CONS_COLUMNS FKC
              ON FKC.CONSTRAINT_NAME = C.R_CONSTRAINT_NAME
                  AND FKC.POSITION = PKC.POSITION
WHERE {predicate}
  AND C.CONSTRAINT_TYPE = 'R'
ORDER BY PKC.TABLE_NAME,
         PKC.CONSTRAINT_NAME,
         PKC.POSITION"
        );

        let mut rows = Vec::new();
        for row in self.fetch_all_numeric(&sql, &params).await? {
            let name = cell_text(&row, 1)?;
            rows.push(ForeignKeyConstraintColumnMetadataRow::new(
                ForeignKeyConstraintColumnMetadataRowParts {
                    referencing_schema_name: None,
                    referencing_table_name: &cell_text(&row, 0)?,
                    id: None,
                    name: Some(&name),
                    referenced_schema_name: None,
                    referenced_table_name: &cell_text(&row, 2)?,
                    match_type: MatchType::Simple,
                    on_update_action: ReferentialAction::NoAction,
                    on_delete_action: create_referential_action(&cell_text(&row, 3)?)?,
                    is_deferrable: cell_nullable(&row, 4)?.as_deref() == Some("DEFERRABLE"),
                    is_deferred: cell_nullable(&row, 5)?.as_deref() == Some("DEFERRED"),
                    referencing_column_name: &cell_text(&row, 6)?,
                    referenced_column_name: &cell_text(&row, 7)?,
                },
            )?);
        }

        Ok(rows)
    }

    /// @link <https://docs.oracle.com/en/database/oracle/oracle-database/21/refrn/USER_TAB_COMMENTS.html>
    async fn get_table_options(&self, table_name: Option<&str>) -> Rows<TableMetadataRow> {
        let (predicate, params) = build_table_query_predicate(None, table_name);

        let sql = format!(
            "SELECT TABLE_NAME,
       COMMENTS
FROM ALL_TAB_COMMENTS
WHERE {predicate}
ORDER BY TABLE_NAME"
        );

        self.fetch_all_numeric(&sql, &params)
            .await?
            .iter()
            .map(|row| {
                let mut options = PhpArray::new();
                options.insert("comment", cell(row, 1).cloned().unwrap_or(Value::Null));
                Ok(TableMetadataRow::new(None, &cell_text(row, 0)?, options))
            })
            .collect()
    }
}

impl MetadataProvider for OracleMetadataProvider<'_> {
    /// @link <https://docs.oracle.com/en/database/oracle/oracle-database/21/refrn/ALL_USERS.html>
    async fn get_all_database_names(&self) -> Rows<DatabaseMetadataRow> {
        let sql = "SELECT USERNAME
FROM ALL_USERS
ORDER BY USERNAME";

        self.connection
            .fetch_first_column(sql, &PhpArray::new(), &ParameterTypes::new())
            .await?
            .iter()
            .map(|database_name| Ok(DatabaseMetadataRow::new(&text_value(Some(database_name))?)))
            .collect()
    }

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "preserves the async interface across implementations"
    )]
    async fn get_all_schema_names(&self) -> Rows<SchemaMetadataRow> {
        Err(NotSupported::new(&method("getAllSchemaNames")).into())
    }

    /// @link <https://docs.oracle.com/en/database/oracle/oracle-database/21/refrn/USER_TABLES.html>
    async fn get_all_table_names(&self) -> Rows<TableMetadataRow> {
        let sql = "SELECT TABLE_NAME
FROM USER_TABLES
ORDER BY TABLE_NAME";

        self.fetch_all_numeric(sql, &PhpArray::new())
            .await?
            .iter()
            .map(|row| {
                Ok(TableMetadataRow::new(
                    None,
                    &cell_text(row, 0)?,
                    PhpArray::new(),
                ))
            })
            .collect()
    }

    async fn get_table_columns_for_all_tables(&self) -> Rows<TableColumnMetadataRow> {
        self.get_table_columns(None).await
    }

    async fn get_table_columns_for_table(
        &self,
        schema_name: Option<&str>,
        table_name: &str,
    ) -> Rows<TableColumnMetadataRow> {
        Self::no_schema(schema_name, "getTableColumnsForTable")?;
        self.get_table_columns(Some(table_name)).await
    }

    async fn get_index_columns_for_all_tables(&self) -> Rows<IndexColumnMetadataRow> {
        self.get_index_columns(None).await
    }

    async fn get_index_columns_for_table(
        &self,
        schema_name: Option<&str>,
        table_name: &str,
    ) -> Rows<IndexColumnMetadataRow> {
        Self::no_schema(schema_name, "getIndexColumnsForTable")?;
        self.get_index_columns(Some(table_name)).await
    }

    async fn get_primary_key_constraint_columns_for_all_tables(
        &self,
    ) -> Rows<PrimaryKeyConstraintColumnRow> {
        self.get_primary_key_constraint_columns(None).await
    }

    async fn get_primary_key_constraint_columns_for_table(
        &self,
        schema_name: Option<&str>,
        table_name: &str,
    ) -> Rows<PrimaryKeyConstraintColumnRow> {
        Self::no_schema(schema_name, "getPrimaryKeyConstraintColumnsForTable")?;
        self.get_primary_key_constraint_columns(Some(table_name))
            .await
    }

    async fn get_unique_constraint_columns_for_all_tables(
        &self,
    ) -> Option<Rows<UniqueConstraintColumnMetadataRow>> {
        Some(self.get_unique_constraint_columns(None).await)
    }

    async fn get_unique_constraint_columns_for_table(
        &self,
        schema_name: Option<&str>,
        table_name: &str,
    ) -> Option<Rows<UniqueConstraintColumnMetadataRow>> {
        if let Err(e) = Self::no_schema(schema_name, "getUniqueConstraintColumnsForTable") {
            return Some(Err(e));
        }
        Some(self.get_unique_constraint_columns(Some(table_name)).await)
    }

    async fn get_foreign_key_constraint_columns_for_all_tables(
        &self,
    ) -> Rows<ForeignKeyConstraintColumnMetadataRow> {
        self.get_foreign_key_constraint_columns(None).await
    }

    async fn get_foreign_key_constraint_columns_for_table(
        &self,
        schema_name: Option<&str>,
        table_name: &str,
    ) -> Rows<ForeignKeyConstraintColumnMetadataRow> {
        Self::no_schema(schema_name, "getForeignKeyConstraintColumnsForTable")?;
        self.get_foreign_key_constraint_columns(Some(table_name))
            .await
    }

    async fn get_table_options_for_all_tables(&self) -> Rows<TableMetadataRow> {
        self.get_table_options(None).await
    }

    async fn get_table_options_for_table(
        &self,
        schema_name: Option<&str>,
        table_name: &str,
    ) -> Rows<TableMetadataRow> {
        Self::no_schema(schema_name, "getTableOptionsForTable")?;
        self.get_table_options(Some(table_name)).await
    }

    /// @link <https://docs.oracle.com/en/database/oracle/oracle-database/21/refrn/USER_VIEWS.html>
    async fn get_all_views(&self) -> Rows<ViewMetadataRow> {
        let sql = "SELECT VIEW_NAME,
       TEXT
FROM USER_VIEWS
ORDER BY VIEW_NAME";

        self.fetch_all_numeric(sql, &PhpArray::new())
            .await?
            .iter()
            .map(|row| {
                Ok(ViewMetadataRow::new(
                    None,
                    &cell_text(row, 0)?,
                    &cell_text(row, 1)?,
                ))
            })
            .collect()
    }

    /// @link <https://docs.oracle.com/en/database/oracle/oracle-database/21/refrn/USER_SEQUENCES.html>
    async fn get_all_sequences(&self) -> Rows<SequenceMetadataRow> {
        let sql = "SELECT SEQUENCE_NAME,
       INCREMENT_BY,
       MIN_VALUE,
       CACHE_SIZE
FROM USER_SEQUENCES
ORDER BY SEQUENCE_NAME";

        let mut sequences = Vec::new();
        for row in self.fetch_all_numeric(sql, &PhpArray::new()).await? {
            let cache_size = cell_int(&row, 3);
            if cache_size <= 0 {
                return Err(assertion_error("$cacheSize > 0"));
            }

            sequences.push(SequenceMetadataRow::new(
                None,
                &cell_text(&row, 0)?,
                cell_int(&row, 1),
                cell_int(&row, 2),
                Some(cache_size),
            ));
        }
        Ok(sequences)
    }

    fn class(&self) -> &str {
        CLASS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_expressions() {
        assert_eq!(parse_default_expression(None).unwrap(), None);
        assert_eq!(parse_default_expression(Some("NULL ")).unwrap(), None);
        assert_eq!(
            parse_default_expression(Some("'it''s' "))
                .unwrap()
                .as_deref(),
            Some("it's")
        );
        assert_eq!(
            parse_default_expression(Some("SYSDATE\n"))
                .unwrap()
                .as_deref(),
            Some("SYSDATE")
        );
    }

    #[test]
    fn builds_the_table_query_predicate() {
        let (predicate, params) = build_table_query_predicate(Some("C"), Some("T"));
        assert_eq!(predicate, "C.TABLE_NAME = :TABLE_NAME");
        assert_eq!(params.len(), 1);
        let (predicate, params) = build_table_query_predicate(None, None);
        assert_eq!(predicate, "1 = 1");
        assert!(params.is_empty());
    }
}
