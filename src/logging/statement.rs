//! Port of Doctrine\DBAL\Logging\Statement.php. The logged types are
//! `ParameterType` enum cases (`php_value` enum objects), as PHP logs them.
//!
//! Doctrine source copyright (c) Doctrine Project; distributed under MIT.
//!
//! Upstream: doctrine/dbal src/Logging/Statement.php

use std::sync::Arc;

use php2rs_compatibility_tools::value::object::EnumCase;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
use psr_log::{LoggerInterface, context};

use crate::driver::middleware::AbstractStatementMiddleware;
use crate::driver::{BoxFuture, Result as ResultInterface, Statement as StatementInterface};
use crate::{Exception, ParameterType};

/// `final class Statement extends AbstractStatementMiddleware`.
pub struct Statement {
    parent: AbstractStatementMiddleware,
    logger: Arc<dyn LoggerInterface>,
    sql: String,
    params: PhpArray,
    types: PhpArray,
}

impl Statement {
    /// `__construct($statement, $logger, $sql)` (internal: its connection
    /// makes it).
    pub fn new(
        statement: Box<dyn StatementInterface>,
        logger: Arc<dyn LoggerInterface>,
        sql: String,
    ) -> Self {
        Self {
            parent: AbstractStatementMiddleware::new(statement),
            logger,
            sql,
            params: PhpArray::new(),
            types: PhpArray::new(),
        }
    }
}

/// A `ParameterType` case as PHP holds it: an enum object.
pub fn parameter_type_value(r#type: ParameterType) -> Value {
    Value::Object(EnumCase::new("Doctrine\\DBAL\\ParameterType", r#type.name(), None).object())
}

impl StatementInterface for Statement {
    fn bind_value(
        &mut self,
        param: &Key,
        value: Value,
        r#type: ParameterType,
    ) -> Result<(), Exception> {
        self.params.insert(param.clone(), value.clone());
        self.types
            .insert(param.clone(), parameter_type_value(r#type));
        self.parent.bind_value(param, value, r#type)
    }

    fn execute(&mut self) -> BoxFuture<'_, Result<Box<dyn ResultInterface>, Exception>> {
        self.logger.debug(
            "Executing statement: {sql} (parameters: {params}, types: {types})",
            context([
                ("sql", Value::string(self.sql.as_str())),
                ("params", Value::Array(self.params.clone())),
                ("types", Value::Array(self.types.clone())),
            ]),
        );
        self.parent.execute()
    }
}
