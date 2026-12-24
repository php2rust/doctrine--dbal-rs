//! Port of tests/Functional/LikeWildcardsEscapingTest.php at doctrine/dbal
//! 1b56fbfb22704712786fea81ff4bb156fcc6427e, on the functional
//! tests' connection (`tests/test_util`: `pdo_sqlite` in memory, or a
//! server).
//!
//! Upstream: doctrine/dbal tests/Functional/LikeWildcardsEscapingTest.php

use php2rs_compatibility_tools::value::Value;
use schema_manager_support::platform;

use crate::{schema_manager_support, test_util};

#[tokio::test]
async fn testFetchLikeExpressionResult() {
    let connection = test_util::connection().await;
    let string = "_25% off_ your next purchase \\o/ [$̲̅(̲̅5̲̅)̲̅$̲̅] (^̮^)";
    let escape_char = "!";
    let database_platform = platform(&connection).await;

    let mut statement = connection
        .prepare(&database_platform.get_dummy_select_sql(&format!(
            "(CASE WHEN '{string}' LIKE '{}' ESCAPE '{escape_char}' THEN 1 ELSE 0 END)",
            database_platform.escape_string_for_like(string, escape_char),
        )))
        .await
        .unwrap();
    let mut result = statement.execute_query().await.unwrap();

    // (bool) $result->fetchOne()
    let value = result.fetch_one().unwrap().unwrap_or(Value::Bool(false));
    assert!(value.is_truthy());
}
