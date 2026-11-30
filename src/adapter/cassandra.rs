use super::doc_common::{
    build_doc_page, build_doc_query_result, json_document_structure, parse_doc_query_spec,
    parse_where_json, require_driver_uri, single_group_objects,
};
use super::*;
use scylla::client::session::Session;
use scylla::client::session_builder::SessionBuilder;
use serde_json::{Map, Value};
use std::time::{Duration, Instant};
use tokio::sync::OnceCell;

/// Native pure-Rust CQL adapter for Apache Cassandra & ScyllaDB.
pub struct CassandraAdapter {
    config: ConnectionConfig,
    contact_point: String,
    username: Option<String>,
    password: String,
    keyspace: String,
    session: OnceCell<Session>,
}

impl CassandraAdapter {
    pub fn new(config: ConnectionConfig) -> AdapterResult<Self> {
        let raw_uri = require_driver_uri(&config)?;
        let parsed = url::Url::parse(raw_uri)
            .map_err(|e| AdapterError::InvalidConfig(format!("无效 Cassandra URI: {e}")))?;
        let host = parsed
            .host_str()
            .ok_or_else(|| AdapterError::InvalidConfig("Cassandra URI 缺少主机地址".into()))?;
        let port = parsed.port().unwrap_or(9042);
        let contact_point = format!("{host}:{port}");
        let username = (!config.username.is_empty()).then(|| config.username.clone());
        let password = config.password.clone();
        let keyspace = if config.database.is_empty() {
            "system".to_string()
        } else {
            config.database.clone()
        };
        Ok(Self {
            config,
            contact_point,
            username,
            password,
            keyspace,
            session: OnceCell::new(),
        })
    }

    async fn get_session(&self) -> AdapterResult<&Session> {
        self.session
            .get_or_try_init(|| async {
                let mut builder = SessionBuilder::new()
                    .known_node(&self.contact_point)
                    .connection_timeout(Duration::from_secs(15));
                if let Some(user) = &self.username {
                    builder = builder.user(user, &self.password);
                }
                builder
                    .build()
                    .await
                    .map_err(|e| AdapterError::Connection(format!("连接 Cassandra 失败: {e}")))
            })
            .await
    }

    async fn fetch_rows_json(
        &self,
        table: &str,
        where_map: Map<String, Value>,
        sort: Option<&str>,
        asc: bool,
        offset: usize,
        limit: usize,
    ) -> AdapterResult<Vec<String>> {
        let session = self.get_session().await?;
        let mut cql = format!(
            "SELECT JSON * FROM {}.{}",
            quote_cql_ident(&self.keyspace),
            quote_cql_ident(table)
        );
        if !where_map.is_empty() {
            let conds: Vec<String> = where_map
                .iter()
                .map(|(k, v)| format!("{} = {}", quote_cql_ident(k), cql_literal(v)))
                .collect();
            cql.push_str(" WHERE ");
            cql.push_str(&conds.join(" AND "));
            cql.push_str(" ALLOW FILTERING");
        }
        if let Some(sort_col) = sort {
            cql.push_str(&format!(
                " ORDER BY {} {}",
                quote_cql_ident(sort_col),
                if asc { "ASC" } else { "DESC" }
            ));
        }
        let fetch = offset.saturating_add(limit);
        cql.push_str(&format!(" LIMIT {fetch}"));

        let result = session
            .query_unpaged(cql, &[])
            .await
            .map_err(|e| AdapterError::Query(format!("CQL 查询失败: {e}")))?
            .into_rows_result()
            .map_err(|e| AdapterError::Query(format!("解析 CQL 结果失败: {e}")))?;

        let mut docs = Vec::new();
        for row in result
            .rows::<(String,)>()
            .map_err(|e| AdapterError::Query(format!("读取 JSON 行失败: {e}")))?
        {
            let (json_str,) = row.map_err(|e| AdapterError::Query(e.to_string()))?;
            docs.push(json_str);
        }
        Ok(docs.into_iter().skip(offset).take(limit).collect())
    }
}

fn quote_cql_ident(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

fn cql_literal(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => format!("'{}'", s.replace('\'', "''")),
        other => format!("'{}'", other.to_string().replace('\'', "''")),
    }
}

#[async_trait]
impl DatabaseAdapter for CassandraAdapter {
    fn driver(&self) -> DbDriver {
        DbDriver::Cassandra
    }

    fn config(&self) -> &ConnectionConfig {
        &self.config
    }

    async fn test_connection(&self) -> AdapterResult<ConnectionTestInfo> {
        let start = Instant::now();
        let session = self.get_session().await?;
        let res = session
            .query_unpaged("SELECT release_version FROM system.local", &[])
            .await
            .map_err(|e| AdapterError::Connection(format!("Cassandra 连接测试失败: {e}")))?
            .into_rows_result()
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        let rtt_ms = start.elapsed().as_millis() as u64;
        let ver = res
            .first_row::<(String,)>()
            .ok()
            .map(|(v,)| format!("Cassandra {v}"))
            .unwrap_or_else(|| "Cassandra".to_string());
        Ok(ConnectionTestInfo {
            server_version: ver,
            rtt_ms,
        })
    }

    async fn list_databases(&self) -> AdapterResult<Vec<String>> {
        let session = self.get_session().await?;
        let res = session
            .query_unpaged("SELECT keyspace_name FROM system_schema.keyspaces", &[])
            .await
            .map_err(|e| AdapterError::Query(format!("读取 Keyspace 失败: {e}")))?
            .into_rows_result()
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        let mut ks: Vec<String> = res
            .rows::<(String,)>()
            .map_err(|e| AdapterError::Query(e.to_string()))?
            .filter_map(|r| r.ok().map(|(name,)| name))
            .collect();
        ks.sort();
        if let Some(pos) = ks.iter().position(|k| k == &self.keyspace) {
            let active = ks.remove(pos);
            ks.insert(0, active);
        }
        Ok(ks)
    }

    async fn list_schemas(&self) -> AdapterResult<Vec<String>> {
        Ok(vec![self.keyspace.clone()])
    }

    async fn list_schema_objects(&self, _schema: &str) -> AdapterResult<SchemaObjects> {
        let session = self.get_session().await?;
        let res = session
            .query_unpaged(
                "SELECT table_name FROM system_schema.tables WHERE keyspace_name = ?",
                (&self.keyspace,),
            )
            .await
            .map_err(|e| AdapterError::Query(format!("读取数据表失败: {e}")))?
            .into_rows_result()
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        let mut items: Vec<(String, String)> = res
            .rows::<(String,)>()
            .map_err(|e| AdapterError::Query(e.to_string()))?
            .filter_map(|r| r.ok().map(|(t,)| (t, "宽列表".to_string())))
            .collect();
        items.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(single_group_objects(&self.keyspace, "数据表", items))
    }

    async fn get_table_structure(&self, _schema: &str, table: &str) -> AdapterResult<TableStructure> {
        Ok(json_document_structure(&self.keyspace, table))
    }

    async fn query_table_page(
        &self,
        query: &TableDataQuery,
        _: &[ColumnDef],
    ) -> AdapterResult<TablePage> {
        let start = Instant::now();
        let where_map = parse_where_json(query.where_clause.as_deref())?;
        if query.sort_col.as_deref() == Some("document") {
            return Err(AdapterError::Query(
                "请在 JSON 查询中指定具体排序字段".into(),
            ));
        }
        let docs = self
            .fetch_rows_json(
                &query.table,
                where_map,
                query.sort_col.as_deref(),
                query.sort_asc,
                query.offset,
                query.limit.saturating_add(1),
            )
            .await?;
        Ok(build_doc_page(
            docs,
            query.limit,
            query.offset,
            start.elapsed().as_secs_f64() * 1000.0,
        ))
    }

    async fn execute_sql(&self, sql: &str, _: bool) -> AdapterResult<QueryResult> {
        let start = Instant::now();
        let spec = parse_doc_query_spec(sql)?;
        let docs = self
            .fetch_rows_json(
                &spec.collection,
                spec.filter,
                spec.sort_col.as_deref(),
                spec.sort_asc,
                spec.offset,
                spec.limit,
            )
            .await?;
        Ok(build_doc_query_result(
            docs,
            start.elapsed().as_secs_f64() * 1000.0,
        ))
    }

    async fn explain_sql(&self, _: &str) -> AdapterResult<ExplainPlan> {
        Err(AdapterError::Query("Cassandra 不支持 SQL EXPLAIN".into()))
    }

    async fn commit_staged_changes(&self, _: &[StagedChange]) -> AdapterResult<u64> {
        Err(AdapterError::Query("此驱动的网格为只读".into()))
    }

    async fn get_server_metrics(&self) -> AdapterResult<ServerMetrics> {
        Err(AdapterError::Query("此驱动未提供会话监控".into()))
    }

    async fn cancel_session(&self, _: i32, _: bool) -> AdapterResult<bool> {
        Err(AdapterError::Query("此驱动未提供会话管理".into()))
    }
}
