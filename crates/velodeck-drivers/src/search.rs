use crate::doc_common::{
    build_doc_page, build_doc_query_result, json_document_structure, parse_doc_query_spec,
    parse_where_json, require_driver_uri, single_group_objects,
};
use crate::*;
use velodeck_core::i18n::tr;
use velodeck_core::tf;
use reqwest::Client;
use serde_json::{json, Map, Value};
use std::time::{Duration, Instant};

/// Native HTTP adapter for Elasticsearch and OpenSearch.
pub struct SearchAdapter {
    config: ConnectionConfig,
    client: Client,
    base_url: String,
    username: Option<String>,
    password: Option<String>,
}

impl SearchAdapter {
    pub fn new(config: ConnectionConfig) -> AdapterResult<Self> {
        let raw_uri = require_driver_uri(&config)?;
        let parsed = url::Url::parse(raw_uri).map_err(|e| {
            AdapterError::InvalidConfig(tf!(
                "无效搜索服务 URI: {e}",
                "Invalid search service URI: {e}"
            ))
        })?;
        let http_scheme = if parsed.scheme().to_ascii_lowercase().ends_with("+http")
            || parsed.scheme().eq_ignore_ascii_case("http")
        {
            "http"
        } else {
            "https"
        };
        let host = parsed.host_str().ok_or_else(|| {
            AdapterError::InvalidConfig(
                tr("连接 URI 缺少主机地址", "Connection URI is missing a host").into(),
            )
        })?;
        let port = parsed.port().unwrap_or(9200);
        let path = parsed.path().trim_end_matches('/');
        let base_url = format!("{http_scheme}://{host}:{port}{path}");
        let username = (!parsed.username().is_empty()).then(|| percent_decode(parsed.username()));
        let password = parsed.password().map(percent_decode);
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(4)
            .pool_idle_timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| {
                AdapterError::Connection(tf!(
                    "HTTP 客户端初始化失败: {e}",
                    "Failed to initialize HTTP client: {e}"
                ))
            })?;

        Ok(Self {
            config,
            client,
            base_url,
            username,
            password,
        })
    }

    async fn request_json(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> AdapterResult<Value> {
        let url = format!("{}{}", self.base_url, path);
        let mut req = self.client.request(method, &url);
        if let Some(user) = &self.username {
            req = req.basic_auth(user, self.password.as_deref());
        }
        if let Some(json_body) = body {
            req = req
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(json_body.to_string());
        }
        let resp = req.send().await.map_err(|e| {
            AdapterError::Connection(tf!(
                "连接搜索服务失败: {e}",
                "Failed to connect to search service: {e}"
            ))
        })?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| {
            AdapterError::Query(tf!("读取响应失败: {e}", "Failed to read response: {e}"))
        })?;
        if !status.is_success() {
            return Err(AdapterError::Query(format!("HTTP {status}: {text}")));
        }
        serde_json::from_str(&text)
            .map_err(|e| AdapterError::Query(tf!("解析 JSON 失败: {e}", "Failed to parse JSON: {e}")))
    }

    async fn search_hits(
        &self,
        index: &str,
        where_map: Map<String, Value>,
        sort: Option<&str>,
        asc: bool,
        offset: usize,
        limit: usize,
    ) -> AdapterResult<Vec<String>> {
        if index.is_empty()
            || index.starts_with('_')
            || index.contains('/')
            || index == "."
            || index == ".."
        {
            return Err(AdapterError::Query(
                tr("无效索引名", "Invalid index name").into(),
            ));
        }
        let query = if where_map.is_empty() {
            json!({ "match_all": {} })
        } else {
            Value::Object(where_map)
        };
        let mut body = json!({
            "query": query,
            "from": offset,
            "size": limit,
        });
        if let Some(field) = sort {
            body["sort"] = json!([{ field: if asc { "asc" } else { "desc" } }]);
        }
        let encoded = encode_path_segment(index);
        let resp = self
            .request_json(
                reqwest::Method::POST,
                &format!("/{encoded}/_search"),
                Some(body),
            )
            .await?;
        let hits = resp
            .pointer("/hits/hits")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(hits
            .into_iter()
            .map(|h| serde_json::to_string(&h).unwrap_or_else(|_| h.to_string()))
            .collect())
    }
}

fn encode_path_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[async_trait]
impl DatabaseAdapter for SearchAdapter {
    fn driver(&self) -> DbDriver {
        self.config.driver
    }

    fn config(&self) -> &ConnectionConfig {
        &self.config
    }

    async fn test_connection(&self) -> AdapterResult<ConnectionTestInfo> {
        let start = Instant::now();
        let info = self.request_json(reqwest::Method::GET, "/", None).await?;
        let rtt_ms = start.elapsed().as_millis() as u64;
        let version = info
            .pointer("/version/number")
            .and_then(Value::as_str)
            .map(|v| format!("{} {v}", self.config.driver.display_name()))
            .unwrap_or_else(|| self.config.driver.display_name().to_string());
        Ok(ConnectionTestInfo {
            server_version: version,
            rtt_ms,
        })
    }

    async fn list_databases(&self) -> AdapterResult<Vec<String>> {
        Ok(vec![self.config.database.clone()])
    }

    async fn list_schemas(&self) -> AdapterResult<Vec<String>> {
        Ok(vec![self.config.database.clone()])
    }

    async fn list_schema_objects(&self, _schema: &str) -> AdapterResult<SchemaObjects> {
        let val = self
            .request_json(
                reqwest::Method::GET,
                "/_cat/indices?format=json&h=index,docs.count,store.size",
                None,
            )
            .await?;
        let mut items: Vec<(String, String)> = val
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|item| {
                let name = item.get("index")?.as_str()?.to_string();
                let docs = item
                    .get("docs.count")
                    .and_then(Value::as_str)
                    .unwrap_or("-");
                let size = item
                    .get("store.size")
                    .and_then(Value::as_str)
                    .unwrap_or("-");
                Some((name, format!("{docs} 文档 · {size}")))
            })
            .collect();
        items.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(single_group_objects(&self.config.database, "索引", items))
    }

    async fn get_table_structure(&self, _schema: &str, table: &str) -> AdapterResult<TableStructure> {
        Ok(json_document_structure(&self.config.database, table))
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
            .search_hits(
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
            .search_hits(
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
        Err(AdapterError::Query(
            tr(
                "搜索索引不支持 SQL EXPLAIN",
                "Search indexes do not support SQL EXPLAIN",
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
