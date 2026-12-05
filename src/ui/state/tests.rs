use super::*;
use crate::config::ExecutionLogSource;

fn sample_log(
    conn_id: Option<&str>,
    conn_name: Option<&str>,
    source: ExecutionLogSource,
) -> ExecutionLogEntry {
    ExecutionLogEntry {
        timestamp: "2026-12-04 23:30:00".into(),
        elapsed_ms: "1.5 ms".into(),
        sql: Arc::from("SELECT 1;"),
        source,
        conn_id: conn_id.map(str::to_string),
        conn_name: conn_name.map(str::to_string),
        driver: Some("PostgreSQL".into()),
        database: Some("app".into()),
        affected_rows: None,
        row_count: Some(1),
        is_error: false,
        error_message: None,
    }
}

#[test]
fn execution_log_filters_match_connections_and_sources() {
    let pg = sample_log(Some("c-pg"), Some("Prod PG"), ExecutionLogSource::SqlWorkbench);
    let my = sample_log(Some("c-my"), Some("Dev MySQL"), ExecutionLogSource::AlterStructure);
    let quick = sample_log(None, Some("Quick"), ExecutionLogSource::Mcp);

    assert!(ExecutionLogConnFilter::All.matches(&pg));
    assert!(ExecutionLogConnFilter::All.matches(&quick));

    let pg_filter = ExecutionLogConnFilter::Connection {
        id: Some("c-pg".into()),
        name: "Prod PG".into(),
    };
    assert!(pg_filter.matches(&pg));
    assert!(!pg_filter.matches(&my));
    assert!(!pg_filter.matches(&quick));

    let quick_filter = ExecutionLogConnFilter::Connection {
        id: None,
        name: "Quick".into(),
    };
    assert!(quick_filter.matches(&quick));
    assert!(!quick_filter.matches(&pg));

    assert!(ExecutionLogSourceFilter::All.matches(ExecutionLogSource::Mcp));
    assert!(ExecutionLogSourceFilter::DdlAndAdmin.matches(ExecutionLogSource::AlterStructure));
    assert!(ExecutionLogSourceFilter::DdlAndAdmin.matches(ExecutionLogSource::CreateTable));
    assert!(ExecutionLogSourceFilter::DdlAndAdmin.matches(ExecutionLogSource::DatabaseAdmin));
    assert!(!ExecutionLogSourceFilter::DdlAndAdmin.matches(ExecutionLogSource::GridCommit));
    assert!(ExecutionLogSourceFilter::ImportAndRestore.matches(ExecutionLogSource::Import));
    assert!(ExecutionLogSourceFilter::ImportAndRestore.matches(ExecutionLogSource::DumpRestore));
    assert!(ExecutionLogSourceFilter::NoSql.matches(ExecutionLogSource::RedisEditor));
    assert!(ExecutionLogSourceFilter::NoSql.matches(ExecutionLogSource::MongoEditor));
    assert!(ExecutionLogSourceFilter::Mcp.matches(ExecutionLogSource::Mcp));
}
