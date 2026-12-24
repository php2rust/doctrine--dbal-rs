//! Port of Doctrine\DBAL\Platforms\Db2\Db2MetadataProvider.php: the Db2
//! metadata of tables, columns, indexes, constraints and views, read from
//! the catalog views of the current user's schema.
//!
//! PHP's generators are the rows collected into a `Vec`.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Platforms/Db2/Db2MetadataProvider.php

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::{PhpArray, Value};

use crate::exception::Exception;
use crate::platforms::sqlite::preg::{group, preg_match};
use crate::platforms::sqlite::{assertion_error, nullable_text, text_value};
use crate::platforms::{AbstractPlatform, DB2Platform, NotSupported};
use crate::schema::exception::unsupported_name_from_non_null_schema_name;
use crate::schema::metadata::{
    DatabaseMetadataRow, ForeignKeyConstraintColumnMetadataRow,
    ForeignKeyConstraintColumnMetadataRowParts, IndexColumnMetadataRow, MetadataProvider,
    PrimaryKeyConstraintColumnRow, SchemaMetadataRow, SequenceMetadataRow, TableColumnMetadataRow,
    TableMetadataRow, UniqueConstraintColumnMetadataRow, ViewMetadataRow,
};
use crate::schema::{Column, IndexType, MatchType, ReferentialAction};
use crate::{Connection, ParameterTypes};

const CLASS: &str = "Doctrine\\DBAL\\Platforms\\Db2\\Db2MetadataProvider";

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

/// `$row[$index]` as the `int` a setter takes.
fn cell_int(row: &PhpArray, index: i64) -> i64 {
    cell(row, index).map_or(0, php_value::ops::to_int)
}

/// `self::REFERENTIAL_ACTIONS[$rule]`.
///
/// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=views-syscatreferences>
fn referential_action(rule: &str) -> Result<ReferentialAction, Exception> {
    match rule {
        "A" => Ok(ReferentialAction::NoAction),
        "C" => Ok(ReferentialAction::Cascade),
        "N" => Ok(ReferentialAction::SetNull),
        "R" => Ok(ReferentialAction::Restrict),
        _ => Err(assertion_error(&format!("Undefined array key \"{rule}\""))),
    }
}

/// `parseDefaultExpression($expression)`.
fn parse_default_expression(expression: Option<&str>) -> Result<Option<String>, Exception> {
    let Some(expression) = expression else {
        return Ok(None);
    };

    if expression == "NULL" {
        return Ok(None);
    }

    if let Some(matches) = preg_match(r"/^'(.*)'$/s", expression)? {
        return Ok(Some(group(&matches, 1).unwrap_or("").replace("''", "'")));
    }

    Ok(Some(expression.to_owned()))
}

/// `buildTableQueryPredicate($relation, $tableName, $params)`: the
/// conditions and the parameters.
///
/// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=registers-current-user>
fn build_table_query_predicate(
    relation: Option<&str>,
    table_name: Option<&str>,
) -> (String, PhpArray) {
    let qualifier = relation.map_or_else(String::new, |relation| format!("{relation}."));

    let mut conditions = vec![format!("{qualifier}TABSCHEMA = CURRENT USER")];
    let mut params = PhpArray::new();

    if let Some(table_name) = table_name {
        conditions.push(format!("{qualifier}TABNAME = ?"));
        let _ = params.push(Value::string(table_name));
    }

    (conditions.join(" AND "), params)
}

/// The Db2 metadata provider.
#[derive(Clone)]
pub struct Db2MetadataProvider<'c> {
    connection: &'c Connection,
    platform: &'c DB2Platform,
}

impl std::fmt::Debug for Db2MetadataProvider<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Db2MetadataProvider")
            .field("platform", &self.platform.class())
            .finish_non_exhaustive()
    }
}

impl<'c> Db2MetadataProvider<'c> {
    /// `@internal` This class can be instantiated only by a database
    /// platform.
    pub fn new(connection: &'c Connection, platform: &'c DB2Platform) -> Self {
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

    /// The rejection of a schema name.
    fn no_schema(schema_name: Option<&str>, name: &str) -> Result<(), Exception> {
        match schema_name {
            Some(schema_name) => Err(unsupported_name_from_non_null_schema_name(
                schema_name,
                &method(name),
            )),
            None => Ok(()),
        }
    }

    /// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=views-syscatcolumns>
    /// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=views-syscattables>
    async fn get_table_columns(&self, table_name: Option<&str>) -> Rows<TableColumnMetadataRow> {
        let (predicate, params) = build_table_query_predicate(Some("C"), table_name);

        let sql = format!(
            "SELECT C.TABNAME,
       C.COLNAME,
       C.TYPENAME,
       C.CODEPAGE,
       C.NULLS,
       C.LENGTH,
       C.SCALE,
       C.REMARKS,
       C.GENERATED,
       C.DEFAULT
FROM SYSCAT.COLUMNS C
         JOIN SYSCAT.TABLES AS T
              ON T.TABSCHEMA = C.TABSCHEMA
                  AND T.TABNAME = C.TABNAME
WHERE {predicate}
  AND T.TYPE = 'T'
ORDER BY C.TABNAME,
         C.COLNO"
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
        let type_name = cell_text(row, 2)?;
        let binary = cell(row, 3).is_some_and(|code_page| code_page.identical(&Value::Int(0)));
        let nulls = cell_nullable(row, 4)?;
        let length = cell_int(row, 5);
        let scale = cell_int(row, 6);
        let remarks = cell_nullable(row, 7)?;
        let generated = cell_nullable(row, 8)?;
        let default = cell_nullable(row, 9)?;

        let mut editor = Column::editor().set_quoted_name(&column_name);

        let mut type_ = self.platform.get_doctrine_type_mapping(&type_name)?;

        match type_name.to_ascii_lowercase().as_str() {
            "varchar" => {
                if binary {
                    "binary".clone_into(&mut type_);
                }

                editor = editor.set_length(Some(length));
            }
            "character" => {
                if binary {
                    "binary".clone_into(&mut type_);
                }

                editor = editor.set_length(Some(length)).set_fixed(true);
            }
            "clob" => {
                editor = editor.set_length(Some(length));
            }
            "decimal" | "double" | "real" => {
                editor = editor.set_precision(Some(length)).set_scale(scale);
            }
            _ => {}
        }

        editor = editor
            .set_type_name(&type_)
            .set_not_null(nulls.as_deref() == Some("N"))
            .set_default_value(
                parse_default_expression(default.as_deref())?.map_or(Value::Null, Value::from),
            )
            .set_autoincrement(generated.as_deref() == Some("D"));

        if let Some(remarks) = remarks {
            editor = editor.set_comment(&remarks);
        }

        Ok(TableColumnMetadataRow::new(
            None,
            &table_name,
            editor.create()?,
        ))
    }

    /// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=views-syscatindexcoluse>
    /// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=views-syscatindexes>
    /// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=views-syscattables>
    async fn get_index_columns(&self, table_name: Option<&str>) -> Rows<IndexColumnMetadataRow> {
        let (predicate, params) = build_table_query_predicate(Some("I"), table_name);

        let sql = format!(
            "SELECT I.TABNAME,
       I.INDNAME,
       I.UNIQUERULE,
       ICU.COLNAME
FROM SYSCAT.INDEXES AS I
         JOIN SYSCAT.TABLES AS T
              ON I.TABSCHEMA = T.TABSCHEMA
                     AND I.TABNAME = T.TABNAME
         JOIN SYSCAT.INDEXCOLUSE AS ICU
              ON I.INDSCHEMA = ICU.INDSCHEMA
                     AND I.INDNAME = ICU.INDNAME
WHERE {predicate}
  AND T.TYPE = 'T'
  AND I.UNIQUERULE != 'P'
ORDER BY I.TABNAME,
    I.INDNAME,
    ICU.COLSEQ"
        );

        self.fetch_all_numeric(&sql, &params)
            .await?
            .iter()
            .map(|row| {
                Ok(IndexColumnMetadataRow::new(
                    None,
                    &cell_text(row, 0)?,
                    &cell_text(row, 1)?,
                    if cell_text(row, 2)? == "D" {
                        IndexType::Regular
                    } else {
                        IndexType::Unique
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
    /// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=views-syscatcoluse>
    /// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=views-syscattabconst>
    async fn get_constraint_columns(
        &self,
        table_name: Option<&str>,
        constraint_type: &str,
    ) -> Rows<PhpArray> {
        let (predicate, params) = build_table_query_predicate(Some("TC"), table_name);

        let sql = format!(
            "SELECT TC.TABNAME,
       TC.CONSTNAME,
       KCU.COLNAME
FROM SYSCAT.TABCONST TC
         JOIN SYSCAT.KEYCOLUSE KCU
              ON KCU.TABSCHEMA = TC.TABSCHEMA
                  AND KCU.TABNAME = TC.TABNAME
                  AND KCU.CONSTNAME = TC.CONSTNAME
WHERE {predicate}
  AND TC.TYPE = '{constraint_type}'
ORDER BY TC.TABNAME,
    TC.CONSTNAME,
    KCU.COLSEQ"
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

    /// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=views-syscatkeycoluse>
    /// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=views-syscatreferences>
    /// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=views-syscattables>
    async fn get_foreign_key_constraint_columns(
        &self,
        table_name: Option<&str>,
    ) -> Rows<ForeignKeyConstraintColumnMetadataRow> {
        let (predicate, params) = build_table_query_predicate(Some("R"), table_name);

        let sql = format!(
            "SELECT R.TABNAME,
       R.CONSTNAME,
       R.REFTABNAME,
       R.UPDATERULE,
       R.DELETERULE,
       PKCU.COLNAME,
       FKCU.COLNAME
FROM SYSCAT.REFERENCES AS R
         JOIN SYSCAT.TABLES AS T
              ON T.TABSCHEMA = R.TABSCHEMA
                  AND T.TABNAME = R.TABNAME
         JOIN SYSCAT.KEYCOLUSE AS PKCU
              ON PKCU.CONSTNAME = R.CONSTNAME
                  AND PKCU.TABSCHEMA = R.TABSCHEMA
                  AND PKCU.TABNAME = R.TABNAME
         JOIN SYSCAT.KEYCOLUSE AS FKCU
              ON FKCU.CONSTNAME = R.REFKEYNAME
                  AND FKCU.TABSCHEMA = R.REFTABSCHEMA
                  AND FKCU.TABNAME = R.REFTABNAME
                  AND FKCU.COLSEQ = PKCU.COLSEQ
WHERE {predicate}
  AND T.TYPE = 'T'
ORDER BY R.TABNAME,
         R.CONSTNAME,
         PKCU.COLSEQ"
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
                    on_update_action: referential_action(&cell_text(&row, 3)?)?,
                    on_delete_action: referential_action(&cell_text(&row, 4)?)?,
                    is_deferrable: false,
                    is_deferred: false,
                    referencing_column_name: &cell_text(&row, 5)?,
                    referenced_column_name: &cell_text(&row, 6)?,
                },
            )?);
        }

        Ok(rows)
    }

    /// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=views-syscattables>
    async fn get_table_options(&self, table_name: Option<&str>) -> Rows<TableMetadataRow> {
        let (predicate, params) = build_table_query_predicate(None, table_name);

        let sql = format!(
            "SELECT TABNAME,
       REMARKS
FROM SYSCAT.TABLES T
WHERE {predicate}
  AND TYPE = 'T'
ORDER BY TABNAME"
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

impl MetadataProvider for Db2MetadataProvider<'_> {
    #[allow(
        clippy::unused_async_trait_impl,
        reason = "preserves the async interface across implementations"
    )]
    async fn get_all_database_names(&self) -> Rows<DatabaseMetadataRow> {
        Err(NotSupported::new(&method("getAllDatabaseNames")).into())
    }

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "preserves the async interface across implementations"
    )]
    async fn get_all_schema_names(&self) -> Rows<SchemaMetadataRow> {
        Err(NotSupported::new(&method("getAllSchemaNames")).into())
    }

    /// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=views-syscattables>
    /// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=registers-current-user>
    async fn get_all_table_names(&self) -> Rows<TableMetadataRow> {
        let sql = "SELECT TABNAME
FROM SYSCAT.TABLES
WHERE TABSCHEMA = CURRENT USER
  AND TYPE = 'T'
ORDER BY TABNAME";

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

    /// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=views-syscatviews>
    /// @link <https://www.ibm.com/docs/en/db2/12.1.0?topic=registers-current-user>
    async fn get_all_views(&self) -> Rows<ViewMetadataRow> {
        let sql = "SELECT VIEWNAME,
       TEXT
FROM SYSCAT.VIEWS
WHERE VIEWSCHEMA = CURRENT USER
ORDER BY VIEWNAME";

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

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "preserves the async interface across implementations"
    )]
    async fn get_all_sequences(&self) -> Rows<SequenceMetadataRow> {
        Err(NotSupported::new(&method("getAllSequences")).into())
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
        assert_eq!(parse_default_expression(Some("NULL")).unwrap(), None);
        assert_eq!(
            parse_default_expression(Some("'it''s'"))
                .unwrap()
                .as_deref(),
            Some("it's")
        );
        assert_eq!(
            parse_default_expression(Some("CURRENT TIMESTAMP"))
                .unwrap()
                .as_deref(),
            Some("CURRENT TIMESTAMP")
        );
    }

    #[test]
    fn builds_the_table_query_predicate() {
        let (predicate, params) = build_table_query_predicate(Some("C"), Some("T"));
        assert_eq!(predicate, "C.TABSCHEMA = CURRENT USER AND C.TABNAME = ?");
        assert_eq!(params.len(), 1);
        let (predicate, params) = build_table_query_predicate(None, None);
        assert_eq!(predicate, "TABSCHEMA = CURRENT USER");
        assert!(params.is_empty());
    }

    #[test]
    fn maps_the_referential_actions() {
        assert_eq!(
            referential_action("A").unwrap(),
            ReferentialAction::NoAction
        );
        assert_eq!(referential_action("C").unwrap(), ReferentialAction::Cascade);
        assert_eq!(referential_action("N").unwrap(), ReferentialAction::SetNull);
        assert_eq!(
            referential_action("R").unwrap(),
            ReferentialAction::Restrict
        );
        assert!(referential_action("X").is_err());
    }
}
