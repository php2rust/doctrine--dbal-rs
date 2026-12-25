//! The character sets and collations of the server, read in advance. The
//! comparator asks for them in synchronous code, which cannot wait for a
//! connection with the parameter `async`.
//!
//! Upstream: none

use std::collections::HashMap;

use php2rs_compatibility_tools::value::PhpArray;

use super::{CharsetMetadataProvider, CollationMetadataProvider};
use crate::exception::Exception;
use crate::platforms::sqlite::nullable_text;
use crate::{Connection, ParameterTypes};

/// The answer of the server for each name, by the name in lower case: the
/// server compares the names without their case.
pub(crate) struct LoadedMetadataProvider(HashMap<String, Option<String>>);

impl LoadedMetadataProvider {
    /// The default collation of each character set.
    pub async fn charsets(connection: &Connection) -> Result<Self, Exception> {
        Self::load(
            connection,
            "SELECT CHARACTER_SET_NAME, DEFAULT_COLLATE_NAME FROM information_schema.CHARACTER_SETS",
        )
        .await
    }

    /// The character set of each collation.
    pub async fn collations(connection: &Connection) -> Result<Self, Exception> {
        Self::load(
            connection,
            "SELECT COLLATION_NAME, CHARACTER_SET_NAME FROM information_schema.COLLATIONS",
        )
        .await
    }

    async fn load(connection: &Connection, sql: &str) -> Result<Self, Exception> {
        let rows = connection
            .fetch_all_numeric(sql, &PhpArray::new(), &ParameterTypes::new())
            .await?;
        let mut answers = HashMap::with_capacity(rows.len());
        for row in rows {
            let mut columns = row.values();
            if let Some(name) = nullable_text(columns.next())? {
                answers.insert(name.to_ascii_lowercase(), nullable_text(columns.next())?);
            }
        }
        Ok(Self(answers))
    }

    fn get(&self, name: &str) -> Option<String> {
        self.0.get(&name.to_ascii_lowercase()).cloned().flatten()
    }
}

impl CharsetMetadataProvider for LoadedMetadataProvider {
    fn get_default_charset_collation(&self, charset: &str) -> Result<Option<String>, Exception> {
        Ok(self.get(charset))
    }
}

impl CollationMetadataProvider for LoadedMetadataProvider {
    fn get_collation_charset(&self, collation: &str) -> Result<Option<String>, Exception> {
        Ok(self.get(collation))
    }
}
