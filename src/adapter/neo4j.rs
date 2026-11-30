use super::doc_common::{
    build_doc_page, build_doc_query_result, json_document_structure, parse_doc_query_spec,
    parse_where_json, require_driver_uri, single_group_objects,
};
use super::*;
use neo4rs::{BoltType, ConfigBuilder, Graph};
use serde_json::{json, Map, Value};
use std::time::Instant;
use tokio::sync::OnceCell;

/// Native pure-Rust Bolt adapter for Neo4j.
pub struct Neo4jAdapter {
    config: ConnectionConfig,
    bolt_uri: String,
    username: String,
    password: String,
    database: String,
    graph: OnceCell<Graph>,
}

impl Neo4jAdapter {
    pub fn new(config: ConnectionConfig) -> AdapterResult<Self> {
        let raw_uri = require_driver_uri(&config)?;
        let parsed = url::Url::parse(raw_uri)
            .map_err(|e| AdapterError::InvalidConfig(format!("无效 Neo4j URI: {e}")))?;
        let host = parsed
            .host_str()
            .ok_or_else(|| AdapterError::InvalidConfig("Neo4j URI 缺少主机地址".into()))?;
        let port = parsed.port().unwrap_or(7687);
        let bolt_uri = format!("{}://{host}:{port}", parsed.scheme());
        let username = config.username.clone();
        let password = config.password.clone();
        let database = if config.database.is_empty() {
            "neo4j".to_string()
        } else {
            config.database.clone()
        };
        Ok(Self {
            config,
            bolt_uri,
            username,
            password,
            database,
            graph: OnceCell::new(),
        })
    }

    async fn get_graph(&self) -> AdapterResult<&Graph> {
        self.graph
            .get_or_try_init(|| async {
                let cfg = ConfigBuilder::default()
                    .uri(&self.bolt_uri)
                    .user(&self.username)
                    .password(&self.password)
                    .db(self.database.as_str())
                    .build()
                    .map_err(|e| AdapterError::Connection(format!("Neo4j 配置错误: {e}")))?;
                Graph::connect(cfg)
                    .await
                    .map_err(|e| AdapterError::Connection(format!("连接 Neo4j 失败: {e}")))
            })
            .await
    }

    async fn fetch_nodes(
        &self,
        label: &str,
        where_map: Map<String, Value>,
        sort: Option<&str>,
        asc: bool,
        offset: usize,
        limit: usize,
    ) -> AdapterResult<Vec<String>> {
        let graph = self.get_graph().await?;
        let mut cypher = String::from("MATCH (n) WHERE $label IN labels(n)");
        let mut params: Vec<(String, BoltType)> = vec![("label".into(), label.into())];
        for (idx, (k, v)) in where_map.iter().enumerate() {
            let p_key = format!("k{idx}");
            let p_val = format!("v{idx}");
            cypher.push_str(&format!(" AND n[${p_key}] = ${p_val}"));
            params.push((p_key, k.as_str().into()));
            params.push((p_val, json_to_bolt(v)));
        }
        cypher.push_str(" RETURN properties(n) AS document");
        if let Some(sort_col) = sort {
            cypher.push_str(&format!(
                " ORDER BY n[$sort] {}",
                if asc { "ASC" } else { "DESC" }
            ));
            params.push(("sort".into(), sort_col.into()));
        }
        cypher.push_str(" SKIP $skip LIMIT $limit");
        params.push(("skip".into(), (offset as i64).into()));
        params.push(("limit".into(), (limit as i64).into()));

        let mut q = neo4rs::query(&cypher);
        for (k, v) in params {
            q = q.param(&k, v);
        }
        let mut stream = graph
            .execute(q)
            .await
            .map_err(|e| AdapterError::Query(format!("Cypher 执行失败: {e}")))?;
        let mut docs = Vec::new();
        while let Some(row) = stream
            .next()
            .await
            .map_err(|e| AdapterError::Query(format!("读取节点失败: {e}")))?
        {
            if let Ok(bt) = row.get::<BoltType>("document") {
                docs.push(bolt_to_json(&bt).to_string());
            }
        }
        Ok(docs)
    }
}

fn json_to_bolt(v: &Value) -> BoltType {
    match v {
        Value::Null => BoltType::Null(neo4rs::BoltNull),
        Value::Bool(b) => (*b).into(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.into()
            } else {
                n.as_f64().unwrap_or(0.0).into()
            }
        }
        Value::String(s) => s.as_str().into(),
        Value::Array(arr) => {
            let items: Vec<BoltType> = arr.iter().map(json_to_bolt).collect();
            BoltType::List(items.into())
        }
        Value::Object(_) => v.to_string().as_str().into(),
    }
}

fn bolt_to_json(v: &BoltType) -> Value {
    match v {
        BoltType::Null(_) => Value::Null,
        BoltType::Boolean(b) => Value::Bool(b.value),
        BoltType::Integer(i) => json!(i.value),
        BoltType::Float(f) => json!(f.value),
        BoltType::String(s) => Value::String(s.value.clone()),
        BoltType::List(l) => Value::Array(l.value.iter().map(bolt_to_json).collect()),
        BoltType::Map(m) => {
            let mut obj = Map::new();
            for (k, val) in &m.value {
                obj.insert(k.value.clone(), bolt_to_json(val));
            }
            Value::Object(obj)
        }
        BoltType::Bytes(b) => Value::String(format!("0x{}", hex::encode(&b.value))),
        other => Value::String(format!("{other:?}")),
    }
}

#[async_trait]
impl DatabaseAdapter for Neo4jAdapter {
    fn driver(&self) -> DbDriver {
        DbDriver::Neo4j
    }

    fn config(&self) -> &ConnectionConfig {
        &self.config
    }

    async fn test_connection(&self) -> AdapterResult<ConnectionTestInfo> {
        let start = Instant::now();
        let graph = self.get_graph().await?;
        let mut stream = graph
            .execute(neo4rs::query(
                "CALL dbms.components() YIELD name, versions RETURN name, versions[0] AS ver",
            ))
            .await
            .map_err(|e| AdapterError::Connection(format!("Neo4j 连接测试失败: {e}")))?;
        let rtt_ms = start.elapsed().as_millis() as u64;
        let ver = if let Ok(Some(row)) = stream.next().await {
            let name = row.get::<String>("name").unwrap_or_else(|_| "Neo4j".into());
            let v = row.get::<String>("ver").unwrap_or_default();
            if v.is_empty() {
                name
            } else {
                format!("{name} {v}")
            }
        } else {
            "Neo4j".to_string()
        };
        Ok(ConnectionTestInfo {
            server_version: ver,
            rtt_ms,
        })
    }

    async fn list_databases(&self) -> AdapterResult<Vec<String>> {
        Ok(vec![self.database.clone()])
    }

    async fn list_schemas(&self) -> AdapterResult<Vec<String>> {
        Ok(vec![self.database.clone()])
    }

    async fn list_schema_objects(&self, _schema: &str) -> AdapterResult<SchemaObjects> {
        let graph = self.get_graph().await?;
        let mut stream = graph
            .execute(neo4rs::query("CALL db.labels() YIELD label RETURN label"))
            .await
            .map_err(|e| AdapterError::Query(format!("读取节点标签失败: {e}")))?;
        let mut items = Vec::new();
        while let Some(row) = stream
            .next()
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?
        {
            if let Ok(label) = row.get::<String>("label") {
                items.push((label, "标签".to_string()));
            }
        }
        items.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(single_group_objects(&self.database, "节点标签", items))
    }

    async fn get_table_structure(&self, _schema: &str, table: &str) -> AdapterResult<TableStructure> {
        Ok(json_document_structure(&self.database, table))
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
            .fetch_nodes(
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
            .fetch_nodes(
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
        Err(AdapterError::Query("Neo4j 不支持 SQL EXPLAIN".into()))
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
