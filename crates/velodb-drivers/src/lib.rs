pub mod cassandra;
pub mod clickhouse;
mod doc_common;
pub mod mongo;
pub mod mysql;
pub mod neo4j;
pub mod postgres;
pub mod redis;
pub mod search;
pub mod sqlite;
pub mod sqlserver;
pub mod ssh_tunnel;

use async_trait::async_trait;
use std::sync::Arc;
pub use velodb_core::*;

/// Helper for adapters whose `switch_database` creates a new adapter targeting `database`.
pub(crate) fn switch_database_via_factory(
    adapter: &dyn DatabaseAdapter,
    database: &str,
) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
    let mut cfg = adapter.config().clone();
    cfg.database = database.to_string();
    create_adapter(cfg)
}

pub fn is_query_read_only(driver: DbDriver, sql: &str) -> bool {
    match driver {
        DbDriver::Postgres | DbDriver::Supabase | DbDriver::Cockroachdb => {
            is_sql_read_only_for_dialect(sql, SqlReadDialect::Postgres)
        }
        DbDriver::Mysql | DbDriver::Mariadb => {
            is_sql_read_only_for_dialect(sql, SqlReadDialect::Mysql)
        }
        DbDriver::Clickhouse => is_sql_read_only_for_dialect(sql, SqlReadDialect::Clickhouse),
        DbDriver::Sqlserver => is_sql_read_only_for_dialect(sql, SqlReadDialect::Sqlserver),
        DbDriver::Sqlite => is_sql_read_only_for_dialect(sql, SqlReadDialect::Sqlite),
        DbDriver::Mongodb => mongo::is_mongo_read_only_query(sql),
        DbDriver::Redis | DbDriver::Valkey => redis::is_redis_read_only_query(sql),
        DbDriver::Neo4j => {
            let trimmed = strip_sql_leading_comments(sql).trim();
            trimmed.starts_with('{') || !neo4j::is_cypher_write_query(trimmed)
        }
        DbDriver::Cassandra => {
            let trimmed = strip_sql_leading_comments(sql).trim();
            trimmed.starts_with('{') || !cassandra::is_cql_write_query(trimmed)
        }
        DbDriver::Elasticsearch | DbDriver::Opensearch => true,
    }
}

/// Factory function creating the appropriate `DatabaseAdapter` for the given `ConnectionConfig`.
pub fn create_adapter(config: ConnectionConfig) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
    match config.driver {
        DbDriver::Postgres | DbDriver::Supabase | DbDriver::Cockroachdb => {
            Ok(Arc::new(postgres::PostgresAdapter::new(config)?))
        }
        DbDriver::Sqlite => Ok(Arc::new(sqlite::SqliteAdapter::new(config)?)),
        DbDriver::Mysql | DbDriver::Mariadb => Ok(Arc::new(mysql::MySqlAdapter::new(config)?)),
        DbDriver::Sqlserver => Ok(Arc::new(sqlserver::SqlServerAdapter::new(config)?)),
        DbDriver::Clickhouse => Ok(Arc::new(clickhouse::ClickHouseAdapter::new(config)?)),
        DbDriver::Mongodb => Ok(Arc::new(mongo::MongoAdapter::new(config)?)),
        DbDriver::Redis | DbDriver::Valkey => Ok(Arc::new(redis::RedisAdapter::new(config)?)),
        DbDriver::Elasticsearch | DbDriver::Opensearch => {
            Ok(Arc::new(search::SearchAdapter::new(config)?))
        }
        DbDriver::Neo4j => Ok(Arc::new(neo4j::Neo4jAdapter::new(config)?)),
        DbDriver::Cassandra => Ok(Arc::new(cassandra::CassandraAdapter::new(config)?)),
    }
}

struct TunneledAdapter {
    inner: Arc<dyn DatabaseAdapter>,
    original_config: ConnectionConfig,
    _tunnel: Arc<ssh_tunnel::SshTunnelGuard>,
}

#[async_trait]
impl DatabaseAdapter for TunneledAdapter {
    fn driver(&self) -> DbDriver {
        self.inner.driver()
    }

    fn config(&self) -> &ConnectionConfig {
        &self.original_config
    }

    async fn test_connection(&self) -> AdapterResult<ConnectionTestInfo> {
        self.inner.test_connection().await
    }

    async fn list_databases(&self) -> AdapterResult<Vec<String>> {
        self.inner.list_databases().await
    }

    async fn list_schemas(&self) -> AdapterResult<Vec<String>> {
        self.inner.list_schemas().await
    }

    async fn list_schema_objects(&self, schema: &str) -> AdapterResult<SchemaObjects> {
        self.inner.list_schema_objects(schema).await
    }

    async fn get_table_structure(&self, schema: &str, table: &str) -> AdapterResult<TableStructure> {
        self.inner.get_table_structure(schema, table).await
    }

    async fn query_table_page(
        &self,
        query: &TableDataQuery,
        columns: &[ColumnDef],
    ) -> AdapterResult<TablePage> {
        self.inner.query_table_page(query, columns).await
    }

    async fn query_table_data(&self, query: &TableDataQuery) -> AdapterResult<TableDataResult> {
        self.inner.query_table_data(query).await
    }

    async fn execute_sql(&self, sql: &str, read_only_override: bool) -> AdapterResult<QueryResult> {
        self.inner.execute_sql(sql, read_only_override).await
    }

    async fn open_sql_session(&self) -> AdapterResult<Arc<dyn SqlSession>> {
        self.inner.open_sql_session().await
    }

    async fn explain_sql(&self, sql: &str) -> AdapterResult<ExplainPlan> {
        self.inner.explain_sql(sql).await
    }

    async fn commit_staged_changes(&self, changes: &[StagedChange]) -> AdapterResult<u64> {
        self.inner.commit_staged_changes(changes).await
    }

    async fn get_server_metrics(&self) -> AdapterResult<ServerMetrics> {
        self.inner.get_server_metrics().await
    }

    async fn cancel_session(&self, pid: i32, terminate: bool) -> AdapterResult<bool> {
        self.inner.cancel_session(pid, terminate).await
    }

    async fn cancel_active_queries(&self) -> AdapterResult<usize> {
        self.inner.cancel_active_queries().await
    }

    async fn switch_database(&self, database: &str) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
        let inner = self.inner.switch_database(database).await?;
        let mut original_config = self.original_config.clone();
        original_config.database = database.to_string();
        Ok(Arc::new(TunneledAdapter {
            inner,
            original_config,
            _tunnel: Arc::clone(&self._tunnel),
        }))
    }
}

/// Async adapter factory that establishes an SSH port-forwarding tunnel when configured.
pub async fn create_adapter_async(
    config: ConnectionConfig,
) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
    if let Some((tunneled_cfg, guard)) = ssh_tunnel::open_tunnel_for_config(&config).await? {
        let inner = create_adapter(tunneled_cfg)?;
        return Ok(Arc::new(TunneledAdapter {
            inner,
            original_config: config,
            _tunnel: Arc::new(guard),
        }));
    }
    create_adapter(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_examples_open_native_adapters_and_survive_storage() {
        for driver in DbDriver::ALL {
            let config = ConnectionConfig::from_uri(driver.uri_placeholder()).unwrap();
            assert_eq!(config.driver, driver);
            let restored: ConnectionConfig =
                serde_json::from_value(serde_json::to_value(config).unwrap()).unwrap();
            assert_eq!(create_adapter(restored).unwrap().driver(), driver);
            assert!(CATEGORIES.contains(&driver.profile().category));
        }
        assert!(DbDriver::Sqlserver.matches_search("Azure SQL"));
        assert!(DbDriver::Clickhouse.matches_search("olap ch"));
        assert!(DbDriver::Mongodb.matches_search("ATLAS"));
        assert!(!DbDriver::Mongodb.matches_search("键值"));
    }
}
