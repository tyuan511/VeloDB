use super::doc_common::{
    build_doc_page, build_doc_query_result, json_document_structure, parse_doc_query_spec,
    parse_where_json, require_driver_uri, single_group_objects,
};
use super::*;
use futures_util::TryStreamExt;
use mongodb::bson::{doc, Bson, Document};
use mongodb::Client;
use serde_json::{Map, Value};
use std::time::{Duration, Instant};
use tokio::sync::OnceCell;

/// Native official Rust driver adapter for MongoDB (including Atlas `mongodb+srv://`).
pub struct MongoAdapter {
    config: ConnectionConfig,
    uri: String,
    client: OnceCell<Client>,
}

impl MongoAdapter {
    pub fn new(config: ConnectionConfig) -> AdapterResult<Self> {
        let uri = require_driver_uri(&config)?.to_string();
        Ok(Self {
            config,
            uri,
            client: OnceCell::new(),
        })
    }

    async fn get_client(&self) -> AdapterResult<&Client> {
        self.client
            .get_or_try_init(|| async {
                let mut opts = mongodb::options::ClientOptions::parse(&self.uri)
                    .await
                    .map_err(|e| AdapterError::Connection(format!("MongoDB URI 解析失败: {e}")))?;
                opts.server_selection_timeout = Some(Duration::from_secs(15));
                Client::with_options(opts)
                    .map_err(|e| AdapterError::Connection(format!("初始化 MongoDB 客户端失败: {e}")))
            })
            .await
    }

    fn active_db_name(&self) -> &str {
        if self.config.database.is_empty() {
            "test"
        } else {
            &self.config.database
        }
    }

    async fn fetch_docs(
        &self,
        collection: &str,
        where_map: Map<String, Value>,
        sort: Option<&str>,
        asc: bool,
        offset: usize,
        limit: usize,
    ) -> AdapterResult<Vec<String>> {
        let client = self.get_client().await?;
        let db = client.database(self.active_db_name());
        let filter: Document = if where_map.is_empty() {
            Document::new()
        } else {
            mongodb::bson::to_document(&Value::Object(where_map))
                .map_err(|e| AdapterError::Query(format!("无效筛选条件: {e}")))?
        };
        let coll = db.collection::<Document>(collection);
        let mut find = coll
            .find(filter)
            .skip(offset as u64)
            .limit(limit as i64);
        if let Some(field) = sort {
            find = find.sort(doc! { field: if asc { 1 } else { -1 } });
        }
        let mut cursor = find
            .await
            .map_err(|e| AdapterError::Query(format!("查询集合失败: {e}")))?;
        let mut docs = Vec::new();
        while let Some(doc) = cursor
            .try_next()
            .await
            .map_err(|e| AdapterError::Query(format!("读取文档失败: {e}")))?
        {
            let json_val = Bson::Document(doc).into_relaxed_extjson();
            docs.push(serde_json::to_string(&json_val).unwrap_or_else(|_| json_val.to_string()));
        }
        Ok(docs)
    }
}

#[async_trait]
impl DatabaseAdapter for MongoAdapter {
    fn driver(&self) -> DbDriver {
        DbDriver::Mongodb
    }

    fn config(&self) -> &ConnectionConfig {
        &self.config
    }

    async fn test_connection(&self) -> AdapterResult<ConnectionTestInfo> {
        let start = Instant::now();
        let client = self.get_client().await?;
        let db = client.database(self.active_db_name());
        db.run_command(doc! { "ping": 1 })
            .await
            .map_err(|e| AdapterError::Connection(format!("MongoDB Ping 失败: {e}")))?;
        let rtt_ms = start.elapsed().as_millis() as u64;
        let ver = db
            .run_command(doc! { "buildInfo": 1 })
            .await
            .ok()
            .and_then(|d| d.get_str("version").ok().map(|v| format!("MongoDB {v}")))
            .unwrap_or_else(|| "MongoDB".to_string());
        Ok(ConnectionTestInfo {
            server_version: ver,
            rtt_ms,
        })
    }

    async fn list_databases(&self) -> AdapterResult<Vec<String>> {
        let client = self.get_client().await?;
        let mut dbs = client
            .list_database_names()
            .await
            .map_err(|e| AdapterError::Query(format!("列举数据库失败: {e}")))?;
        let active = self.active_db_name();
        if let Some(pos) = dbs.iter().position(|d| d == active) {
            let item = dbs.remove(pos);
            dbs.insert(0, item);
        } else {
            dbs.insert(0, active.to_string());
        }
        Ok(dbs)
    }

    async fn list_schemas(&self) -> AdapterResult<Vec<String>> {
        Ok(vec![self.active_db_name().to_string()])
    }

    async fn list_schema_objects(&self, _schema: &str) -> AdapterResult<SchemaObjects> {
        let client = self.get_client().await?;
        let db = client.database(self.active_db_name());
        let mut names = db
            .list_collection_names()
            .await
            .map_err(|e| AdapterError::Query(format!("列举集合失败: {e}")))?;
        names.sort();
        let items = names.into_iter().map(|n| (n, "集合".to_string())).collect();
        Ok(single_group_objects(self.active_db_name(), "集合", items))
    }

    async fn get_table_structure(&self, _schema: &str, table: &str) -> AdapterResult<TableStructure> {
        Ok(json_document_structure(self.active_db_name(), table))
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
            .fetch_docs(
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
            .fetch_docs(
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
        Err(AdapterError::Query("MongoDB 不支持 SQL EXPLAIN".into()))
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
