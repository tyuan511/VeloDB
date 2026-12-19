use crate::doc_common::{
    build_doc_page, build_doc_query_result, json_document_structure, parse_doc_query_spec,
    parse_where_json, require_driver_uri, single_group_objects,
};
use crate::*;
use velodb_core::i18n::tr;
use velodb_core::tf;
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
        let parsed = url::Url::parse(raw_uri).map_err(|e| {
            AdapterError::InvalidConfig(tf!("无效 Neo4j URI: {e}", "Invalid Neo4j URI: {e}"))
        })?;
        let host = parsed.host_str().ok_or_else(|| {
            AdapterError::InvalidConfig(
                tr("Neo4j URI 缺少主机地址", "Neo4j URI is missing a host").into(),
            )
        })?;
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
                    .max_connections(4)
                    .build()
                    .map_err(|e| {
                        AdapterError::Connection(tf!(
                            "Neo4j 配置错误: {e}",
                            "Invalid Neo4j configuration: {e}"
                        ))
                    })?;
                Graph::connect(cfg).await.map_err(|e| {
                    AdapterError::Connection(tf!(
                        "连接 Neo4j 失败: {e}",
                        "Failed to connect to Neo4j: {e}"
                    ))
                })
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
        if label.is_empty() {
            return Ok(Vec::new());
        }
        let graph = self.get_graph().await?;
        let mut params: Vec<(String, BoltType)> = Vec::new();
        // Use label-index scan when `label` is a pure ASCII identifier (immune to
        // Cypher pre-parser Unicode escapes like `\u0060`); otherwise stay parameterized.
        let mut cypher = if label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            format!("MATCH (n:`{label}`) WHERE true")
        } else {
            params.push(("label".into(), label.into()));
            "MATCH (n) WHERE $label IN labels(n)".to_string()
        };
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
        let mut stream = graph.execute(q).await.map_err(|e| {
            AdapterError::Query(tf!(
                "Cypher 执行失败: {e}",
                "Cypher execution failed: {e}"
            ))
        })?;
        let mut docs = Vec::new();
        while let Some(row) = stream.next().await.map_err(|e| {
            AdapterError::Query(tf!("读取节点失败: {e}", "Failed to read node: {e}"))
        })? {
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
        BoltType::Node(n) => {
            let mut props = Map::new();
            for (k, val) in &n.properties.value {
                props.insert(k.value.clone(), bolt_to_json(val));
            }
            let labels: Vec<Value> = n
                .labels
                .value
                .iter()
                .map(bolt_to_json)
                .collect();
            json!({
                "_id": n.id.value,
                "_labels": labels,
                "properties": props,
            })
        }
        BoltType::Relation(r) => {
            let mut props = Map::new();
            for (k, val) in &r.properties.value {
                props.insert(k.value.clone(), bolt_to_json(val));
            }
            json!({
                "_id": r.id.value,
                "_type": r.typ.value,
                "_start": r.start_node_id.value,
                "_end": r.end_node_id.value,
                "properties": props,
            })
        }
        other => Value::String(format!("{other:?}")),
    }
}

fn bolt_cell_to_option(v: &BoltType) -> Option<String> {
    match v {
        BoltType::Null(_) => None,
        BoltType::String(s) => Some(s.value.clone()),
        BoltType::Boolean(b) => Some(b.value.to_string()),
        BoltType::Integer(i) => Some(i.value.to_string()),
        BoltType::Float(f) => Some(f.value.to_string()),
        other => Some(bolt_to_json(other).to_string()),
    }
}

fn strip_cypher_comments_and_strings(cypher: &str) -> String {
    let mut out = String::with_capacity(cypher.len());
    let bytes = cypher.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            out.push(' ');
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            out.push(' ');
        } else if bytes[i] == b'\'' || bytes[i] == b'"' || bytes[i] == b'`' {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() {
                let escaped = i + 1 < bytes.len()
                    && ((quote != b'`' && bytes[i] == b'\\')
                        || (quote == b'`' && bytes[i] == b'`' && bytes[i + 1] == b'`'));
                if escaped {
                    i += 2;
                } else if bytes[i] == quote {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            out.push(' ');
        } else {
            out.push(bytes[i] as char);
            i += 1;
        }
    }
    out
}

pub(crate) fn is_cypher_write_query(cypher: &str) -> bool {
    let cleaned = strip_cypher_comments_and_strings(cypher);
    let upper = cleaned.to_ascii_uppercase();
    let tokens: Vec<&str> = upper
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.')
        .filter(|t| !t.is_empty())
        .collect();
    for (idx, &tok) in tokens.iter().enumerate() {
        if matches!(
            tok,
            "CREATE" | "MERGE" | "DELETE" | "DETACH" | "SET" | "REMOVE" | "DROP" | "FOREACH" | "LOAD"
        ) {
            return true;
        }
        if tok == "CALL" {
            if let Some(&proc_name) = tokens.get(idx + 1) {
                if proc_name.starts_with("DBMS.")
                    || proc_name.starts_with("APOC.")
                    || proc_name.starts_with("DB.CREATE")
                    || proc_name.starts_with("DB.DROP")
                {
                    return true;
                }
            }
        }
    }
    false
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
            .map_err(|e| {
                AdapterError::Connection(tf!(
                    "Neo4j 连接测试失败: {e}",
                    "Neo4j connection test failed: {e}"
                ))
            })?;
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
            .map_err(|e| {
                AdapterError::Query(tf!(
                    "读取节点标签失败: {e}",
                    "Failed to list node labels: {e}"
                ))
            })?;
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
                tr(
                    "请在 JSON 查询中指定具体排序字段",
                    "Please specify a concrete sort field in the JSON query",
                )
                .into(),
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

    async fn execute_sql(&self, sql: &str, read_only_override: bool) -> AdapterResult<QueryResult> {
        let start = Instant::now();
        let trimmed = strip_sql_leading_comments(sql).trim();
        if trimmed.is_empty() {
            return Err(AdapterError::Query(
                tr(
                    "请输入 Cypher 或 JSON 查询",
                    "Please enter a Cypher or JSON query",
                )
                .into(),
            ));
        }
        if trimmed.starts_with('{') {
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
            return Ok(build_doc_query_result(
                docs,
                start.elapsed().as_secs_f64() * 1000.0,
            ));
        }

        if (self.config.read_only || read_only_override) && is_cypher_write_query(trimmed) {
            return Err(AdapterError::ReadOnlyViolation);
        }

        let graph = self.get_graph().await?;
        let mut stream = graph
            .execute(neo4rs::query(trimmed))
            .await
            .map_err(|e| {
                AdapterError::Query(tf!(
                    "Cypher 执行失败: {e}",
                    "Cypher execution failed: {e}"
                ))
            })?;

        let mut columns: Vec<String> = Vec::new();
        let mut rows: Vec<Vec<Option<String>>> = Vec::new();
        while let Some(row) = stream.next().await.map_err(|e| {
            AdapterError::Query(tf!(
                "读取 Cypher 结果失败: {e}",
                "Failed to read Cypher result: {e}"
            ))
        })? {
            let map = row.to_strict::<neo4rs::BoltMap>().map_err(|e| {
                AdapterError::Query(tf!(
                    "解析 Cypher 行失败: {e}",
                    "Failed to parse Cypher row: {e}"
                ))
            })?;
            if columns.is_empty() {
                columns = map.value.keys().map(|k| k.value.clone()).collect();
            } else {
                for k in map.value.keys() {
                    if !columns.contains(&k.value) {
                        columns.push(k.value.clone());
                    }
                }
            }
            let mut values = Vec::with_capacity(columns.len());
            for col in &columns {
                let cell = map
                    .value
                    .iter()
                    .find(|(k, _)| k.value == *col)
                    .and_then(|(_, v)| bolt_cell_to_option(v));
                values.push(cell);
            }
            rows.push(values);
        }

        // Normalize ragged rows if later records introduced extra keys
        let col_count = columns.len();
        for r in &mut rows {
            if r.len() < col_count {
                r.resize(col_count, None);
            }
        }
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        let message = tf!(
            "Cypher 执行成功，返回 {} 行 ({elapsed_ms:.1} ms)",
            "Cypher executed, returned {} rows ({elapsed_ms:.1} ms)",
            rows.len()
        );
        Ok(QueryResult {
            columns,
            column_types: Vec::new(),
            rows: rows.into(),
            affected_rows: 0,
            elapsed_ms,
            message,
        })
    }

    async fn explain_sql(&self, _: &str) -> AdapterResult<ExplainPlan> {
        Err(AdapterError::Query(
            tr(
                "Neo4j 不支持 SQL EXPLAIN",
                "Neo4j does not support SQL EXPLAIN",
            )
            .into(),
        ))
    }

    async fn commit_staged_changes(&self, _: &[StagedChange]) -> AdapterResult<u64> {
        Err(AdapterError::Query(
            tr("此驱动的网格为只读", "Data grid is read-only for this driver").into(),
        ))
    }

    async fn get_server_metrics(&self) -> AdapterResult<ServerMetrics> {
        Err(AdapterError::Query(
            tr(
                "此驱动未提供会话监控",
                "Session monitoring is not available for this driver",
            )
            .into(),
        ))
    }

    async fn cancel_session(&self, _: i32, _: bool) -> AdapterResult<bool> {
        Err(AdapterError::Query(
            tr(
                "此驱动未提供会话管理",
                "Session management is not available for this driver",
            )
            .into(),
        ))
    }

    async fn switch_database(&self, database: &str) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
        crate::switch_database_via_factory(self, database)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cypher_readonly_guard_distinguishes_reads_and_writes() {
        assert!(!is_cypher_write_query(
            "MATCH (u:User) WHERE u.name = 'CREATE' RETURN u LIMIT 20"
        ));
        assert!(!is_cypher_write_query(
            "// DELETE comment\nCALL db.labels() YIELD label RETURN label"
        ));
        assert!(is_cypher_write_query("CREATE (n:User {name: 'Alice'}) RETURN n"));
        assert!(is_cypher_write_query("MATCH (n:User) DETACH DELETE n"));
        assert!(is_cypher_write_query("MATCH (n:User) SET n.active = false"));
        assert!(is_cypher_write_query("MERGE (n:Tag {name: 'rust'})"));
        assert!(is_cypher_write_query("LOAD CSV FROM 'file:///a.csv' AS row RETURN row"));
        assert!(!is_cypher_write_query("MATCH (n:`CREATE`) RETURN n.`DELETE` LIMIT 5"));
        assert!(is_cypher_write_query("CALL dbms.security.createUser('u','p',false)"));
    }
}
