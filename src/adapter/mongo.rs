use super::doc_common::{
    build_doc_page, json_document_structure, parse_doc_query_spec, parse_where_json,
    require_driver_uri, single_group_objects,
};
use super::*;
use crate::i18n::tr;
use crate::tf;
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
                    .map_err(|e| {
                        AdapterError::Connection(tf!(
                            "MongoDB URI 解析失败: {e}",
                            "Failed to parse MongoDB URI: {e}"
                        ))
                    })?;
                opts.server_selection_timeout = Some(Duration::from_secs(15));
                opts.max_pool_size = Some(4);
                opts.max_idle_time = Some(Duration::from_secs(60));
                Client::with_options(opts).map_err(|e| {
                    AdapterError::Connection(tf!(
                        "初始化 MongoDB 客户端失败: {e}",
                        "Failed to initialize MongoDB client: {e}"
                    ))
                })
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
    ) -> AdapterResult<Vec<Value>> {
        let client = self.get_client().await?;
        let db = client.database(self.active_db_name());
        let filter: Document = if where_map.is_empty() {
            Document::new()
        } else {
            json_value_to_bson_doc(&Value::Object(where_map))
                .map_err(|e| AdapterError::Query(tf!("无效筛选条件: {e}", "Invalid filter: {e}")))?
        };
        let coll = db.collection::<Document>(collection);
        let sort_doc = match sort {
            Some("_id") => doc! { "_id": if asc { 1 } else { -1 } },
            Some(field) => doc! { field: if asc { 1 } else { -1 }, "_id": 1 },
            None => doc! { "_id": 1 },
        };
        let find = coll
            .find(filter)
            .sort(sort_doc)
            .skip(offset as u64)
            .limit(limit as i64);
        let mut cursor = find.await.map_err(|e| {
            AdapterError::Query(tf!(
                "查询集合失败: {e}",
                "Failed to query collection: {e}"
            ))
        })?;
        let mut docs = Vec::with_capacity(limit.min(512));
        while let Some(doc) = cursor.try_next().await.map_err(|e| {
            AdapterError::Query(tf!("读取文档失败: {e}", "Failed to read document: {e}"))
        })? {
            docs.push(Bson::Document(doc).into_relaxed_extjson());
        }
        Ok(docs)
    }
}

fn infer_bson_type(val: &Value) -> &'static str {
    match val {
        Value::Null => "Null",
        Value::Bool(_) => "Boolean",
        Value::Number(_) => "Number",
        Value::String(_) => "String",
        Value::Array(_) => "Array",
        Value::Object(map) => {
            if map.contains_key("$oid") {
                "ObjectId"
            } else if map.contains_key("$date") {
                "Date"
            } else if map.contains_key("$numberDecimal") || map.contains_key("$numberLong") {
                "Number"
            } else {
                "JSON"
            }
        }
    }
}

fn format_mongo_cell(val: &Value) -> Option<String> {
    match val {
        Value::Null => None,
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) => Some(s.clone()),
        Value::Object(map) => {
            if let Some(oid) = map.get("$oid").and_then(Value::as_str) {
                return Some(oid.to_string());
            }
            if let Some(date) = map.get("$date") {
                if let Some(s) = date.as_str() {
                    return Some(s.to_string());
                }
                if let Some(ms) = date
                    .get("$numberLong")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<i64>().ok())
                {
                    if let Some(dt) = chrono::DateTime::from_timestamp_millis(ms) {
                        return Some(dt.to_rfc3339());
                    }
                }
            }
            if let Some(dec) = map
                .get("$numberDecimal")
                .or_else(|| map.get("$numberLong"))
                .and_then(Value::as_str)
            {
                return Some(dec.to_string());
            }
            Some(serde_json::to_string(val).unwrap_or_else(|_| val.to_string()))
        }
        Value::Array(_) => Some(serde_json::to_string(val).unwrap_or_else(|_| val.to_string())),
    }
}

fn infer_mongo_columns_values(docs: &[Value]) -> Vec<(String, String)> {
    let mut field_order: Vec<String> = Vec::new();
    let mut field_types: std::collections::HashMap<String, &'static str> =
        std::collections::HashMap::new();
    for val in docs {
        if let Some(map) = val.as_object() {
            for (k, v) in map {
                if !field_types.contains_key(k) {
                    field_order.push(k.clone());
                    field_types.insert(k.clone(), infer_bson_type(v));
                } else if field_types.get(k.as_str()).copied() == Some("Null") && !v.is_null() {
                    field_types.insert(k.clone(), infer_bson_type(v));
                }
            }
        }
    }
    // Always put `_id` first
    if let Some(pos) = field_order.iter().position(|f| f == "_id") {
        let id_col = field_order.remove(pos);
        field_order.insert(0, id_col);
    }
    field_order
        .into_iter()
        .map(|name| {
            let data_type = field_types
                .get(name.as_str())
                .copied()
                .unwrap_or("String")
                .to_string();
            (name, data_type)
        })
        .collect()
}

fn project_mongo_values<'a>(
    docs: &[Value],
    col_names: impl Iterator<Item = &'a str> + Clone,
) -> RowStore {
    let mut store = RowStore::with_capacity(docs.len(), 8, docs.len().saturating_mul(64));
    for val in docs {
        let map = val.as_object();
        store.push_row_iter(
            col_names
                .clone()
                .map(|col_name| map.and_then(|m| m.get(col_name)).and_then(format_mongo_cell)),
        );
    }
    store
}

fn build_mongo_query_result_values(docs: &[Value], elapsed_ms: f64) -> QueryResult {
    let inferred = infer_mongo_columns_values(docs);
    if inferred.is_empty() {
        let raw_docs = docs
            .iter()
            .map(|v| serde_json::to_string(v).unwrap_or_else(|_| v.to_string()))
            .collect();
        return super::doc_common::build_doc_query_result(raw_docs, elapsed_ms);
    }
    let columns: Vec<String> = inferred.iter().map(|(n, _)| n.clone()).collect();
    let column_types: Vec<String> = inferred.into_iter().map(|(_, t)| t).collect();
    let rows = project_mongo_values(docs, columns.iter().map(String::as_str));
    let count = rows.len() as u64;
    QueryResult {
        columns,
        column_types,
        rows,
        affected_rows: count,
        elapsed_ms,
        message: tf!(
            "✓ 返回 {count} 条记录 ({elapsed_ms:.1} ms)",
            "✓ Returned {count} records ({elapsed_ms:.1} ms)"
        ),
    }
}

#[cfg(test)]
fn build_mongo_query_result(docs: &[String], elapsed_ms: f64) -> QueryResult {
    let parsed: Vec<Value> = docs
        .iter()
        .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
        .collect();
    build_mongo_query_result_values(&parsed, elapsed_ms)
}

fn parse_mongo_id_bson(raw: &Value) -> Bson {
    match raw {
        Value::String(s) => {
            if let Ok(oid) = mongodb::bson::oid::ObjectId::parse_str(s.trim()) {
                Bson::ObjectId(oid)
            } else {
                Bson::String(s.clone())
            }
        }
        Value::Object(map) => {
            if let Some(oid_str) = map.get("$oid").and_then(Value::as_str) {
                if let Ok(oid) = mongodb::bson::oid::ObjectId::parse_str(oid_str.trim()) {
                    return Bson::ObjectId(oid);
                }
            }
            mongodb::bson::to_bson(raw).unwrap_or(Bson::Null)
        }
        other => mongodb::bson::to_bson(other).unwrap_or(Bson::Null),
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

    async fn switch_database(&self, database: &str) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
        let mut config = self.config.clone();
        config.database = database.to_string();
        let client = OnceCell::new();
        if let Some(existing) = self.client.get() {
            let _ = client.set(existing.clone());
        }
        Ok(Arc::new(Self {
            config,
            uri: self.uri.clone(),
            client,
        }))
    }

    async fn test_connection(&self) -> AdapterResult<ConnectionTestInfo> {
        let start = Instant::now();
        let client = self.get_client().await?;
        let db = client.database(self.active_db_name());
        db.run_command(doc! { "ping": 1 }).await.map_err(|e| {
            AdapterError::Connection(tf!("MongoDB Ping 失败: {e}", "MongoDB ping failed: {e}"))
        })?;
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
        let mut dbs = client.list_database_names().await.map_err(|e| {
            AdapterError::Query(tf!(
                "列举数据库失败: {e}",
                "Failed to list databases: {e}"
            ))
        })?;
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
        let mut names = db.list_collection_names().await.map_err(|e| {
            AdapterError::Query(tf!(
                "列举集合失败: {e}",
                "Failed to list collections: {e}"
            ))
        })?;
        names.sort();
        let counts = futures_util::future::join_all(names.iter().map(|name| {
            let coll = db.collection::<Document>(name);
            async move { coll.estimated_document_count().await.ok() }
        }))
        .await;
        let items = names
            .into_iter()
            .zip(counts)
            .map(|(name, count)| {
                let meta = count
                    .map(|c| format!("{c} 文档"))
                    .unwrap_or_else(|| "集合".to_string());
                (name, meta)
            })
            .collect();
        Ok(single_group_objects(self.active_db_name(), "集合", items))
    }

    async fn get_table_structure(&self, _schema: &str, table: &str) -> AdapterResult<TableStructure> {
        let docs_fut = self.fetch_docs(table, Map::new(), None, true, 0, 50);
        let idx_fut = async {
            let mut indexes = Vec::new();
            if let Ok(client) = self.get_client().await {
                let coll = client.database(self.active_db_name()).collection::<Document>(table);
                if let Ok(mut cursor) = coll.list_indexes().await {
                    while let Ok(Some(idx)) = cursor.try_next().await {
                        let name = idx
                            .options
                            .as_ref()
                            .and_then(|o| o.name.clone())
                            .unwrap_or_else(|| "index".to_string());
                        let unique = idx
                            .options
                            .as_ref()
                            .and_then(|o| o.unique)
                            .unwrap_or(false)
                            || name == "_id_";
                        let cols: Vec<String> = idx.keys.keys().cloned().collect();
                        indexes.push(IndexDef {
                            name,
                            columns: cols.join(", "),
                            is_unique: unique,
                            method: "B-Tree".to_string(),
                            size: String::new(),
                            scans: String::new(),
                        });
                    }
                }
            }
            indexes
        };
        let (docs_res, indexes) = tokio::join!(docs_fut, idx_fut);
        let docs = docs_res.unwrap_or_default();
        let inferred = infer_mongo_columns_values(&docs);
        if inferred.is_empty() {
            return Ok(json_document_structure(self.active_db_name(), table));
        }
        let columns: Vec<ColumnDef> = inferred
            .into_iter()
            .map(|(name, data_type)| {
                let is_pk = name == "_id";
                ColumnDef {
                    name,
                    data_type,
                    is_pk,
                    is_auto_increment: false,
                    fk_table: None,
                    fk_column: None,
                    nullable: !is_pk,
                    default_expr: None,
                    comment: None,
                    enum_values: Vec::new(),
                }
            })
            .collect();
        Ok(TableStructure {
            schema: self.active_db_name().to_string(),
            table: table.to_string(),
            columns: columns.into(),
            indexes,
            constraints: Vec::new(),
            ddl: String::new(),
        })
    }

    async fn query_table_page(
        &self,
        query: &TableDataQuery,
        columns: &[ColumnDef],
    ) -> AdapterResult<TablePage> {
        let start = Instant::now();
        let where_map = parse_where_json(query.where_clause.as_deref())?;
        let where_empty = where_map.is_empty();
        if query.sort_col.as_deref() == Some("document") {
            return Err(AdapterError::Query(
                tr(
                    "请在 JSON 查询中指定具体排序字段",
                    "Please specify a concrete sort field in the JSON query",
                )
                .into(),
            ));
        }
        let docs_fut = self.fetch_docs(
            &query.table,
            where_map,
            query.sort_col.as_deref(),
            query.sort_asc,
            query.offset,
            query.limit.saturating_add(1),
        );
        let est_fut = async {
            if !where_empty {
                return 0i64;
            }
            if let Ok(client) = self.get_client().await {
                let coll = client
                    .database(self.active_db_name())
                    .collection::<Document>(&query.table);
                coll.estimated_document_count()
                    .await
                    .ok()
                    .and_then(|n| i64::try_from(n).ok())
                    .filter(|&n| n > 0)
                    .unwrap_or(0)
            } else {
                0
            }
        };
        let (docs_res, est_total) = tokio::join!(docs_fut, est_fut);
        let mut docs = docs_res?;
        let is_single_doc_col = columns.is_empty()
            || (columns.len() == 1 && columns[0].name == "document");
        let has_more = docs.len() > query.limit;
        if is_single_doc_col {
            let raw_docs = docs
                .into_iter()
                .map(|v| serde_json::to_string(&v).unwrap_or_else(|_| v.to_string()))
                .collect();
            let mut page = build_doc_page(
                raw_docs,
                query.limit,
                query.offset,
                start.elapsed().as_secs_f64() * 1000.0,
            );
            if has_more {
                page.total_estimate = est_total;
            }
            return Ok(page);
        }
        docs.truncate(query.limit);
        let total_estimate = if !has_more {
            (query.offset + docs.len()) as i64
        } else {
            est_total
        };
        let rows = project_mongo_values(&docs, columns.iter().map(|c| c.name.as_str()));
        Ok(TablePage {
            rows,
            has_more,
            total_estimate,
            elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
        })
    }

    async fn execute_sql(&self, sql: &str, read_only_override: bool) -> AdapterResult<QueryResult> {
        let start = Instant::now();
        if let Ok(val) = serde_json::from_str::<Value>(sql) {
            // Support shorthand {"collection":"orders","aggregate":[...]} as well as {"op":"aggregate",...}
            if let Some(agg_val) = val.get("aggregate").filter(|v| v.is_array() && val.get("op").is_none()) {
                let collection = val
                    .get("collection")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| {
                        AdapterError::Query(
                            tr("缺少 collection 字段", "Missing 'collection' field").into(),
                        )
                    })?;
                return self
                    .run_aggregate(collection, agg_val, read_only_override, start)
                    .await;
            }
            if let Some(op) = val.get("op").and_then(Value::as_str) {
                let is_read_op = matches!(op, "find_one" | "count" | "countDocuments" | "aggregate");
                if !is_read_op && (self.config.read_only || read_only_override) {
                    return Err(AdapterError::ReadOnlyViolation);
                }
                let collection = val
                    .get("collection")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| {
                        AdapterError::Query(
                            tr("缺少 collection 字段", "Missing 'collection' field").into(),
                        )
                    })?;
                if op == "aggregate" {
                    let pipeline_val = val
                        .get("pipeline")
                        .or_else(|| val.get("aggregate"))
                        .ok_or_else(|| {
                            AdapterError::Query(
                                tr("缺少 pipeline 数组字段", "Missing 'pipeline' array field")
                                    .into(),
                            )
                        })?;
                    return self
                        .run_aggregate(collection, pipeline_val, read_only_override, start)
                        .await;
                }
                let client = self.get_client().await?;
                let db = client.database(self.active_db_name());
                match op {
                    "count" | "countDocuments" => {
                        let filter_doc = match val.get("filter") {
                            None | Some(Value::Null) => Document::new(),
                            Some(v) => json_value_to_bson_doc(v).map_err(|e| {
                                AdapterError::Query(tf!(
                                    "filter 无效: {e}",
                                    "Invalid filter: {e}"
                                ))
                            })?,
                        };
                        let total = db
                            .collection::<Document>(collection)
                            .count_documents(filter_doc)
                            .await
                            .map_err(|e| {
                                AdapterError::Query(tf!(
                                    "统计文档数失败: {e}",
                                    "Failed to count documents: {e}"
                                ))
                            })?;
                        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
                        let mut rows = RowStore::new();
                        rows.push_row_iter([Some(total.to_string())]);
                        return Ok(QueryResult {
                            columns: vec!["count".into()],
                            column_types: vec!["Number".into()],
                            rows,
                            affected_rows: total,
                            elapsed_ms,
                            message: tf!(
                                "✓ 集合 {collection} 共 {total} 条匹配文档 ({elapsed_ms:.1} ms)",
                                "✓ {total} matching documents in {collection} ({elapsed_ms:.1} ms)"
                            ),
                        });
                    }
                    "find_one" => {
                        let id_val = val.get("id").ok_or_else(|| {
                            AdapterError::Query(tr("缺少 id 字段", "Missing 'id' field").into())
                        })?;
                        let id_bson = parse_mongo_id_bson(id_val);
                        let found = db
                            .collection::<Document>(collection)
                            .find_one(doc! { "_id": id_bson })
                            .await
                            .map_err(|e| {
                                AdapterError::Query(tf!(
                                    "读取文档失败: {e}",
                                    "Failed to read document: {e}"
                                ))
                            })?
                            .ok_or_else(|| {
                                AdapterError::Query(
                                    tr(
                                        "未找到匹配该 _id 的文档",
                                        "No document found matching this _id",
                                    )
                                    .into(),
                                )
                            })?;
                        let json_val = Bson::Document(found).into_relaxed_extjson();
                        let rendered =
                            serde_json::to_string_pretty(&json_val).unwrap_or_else(|_| json_val.to_string());
                        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
                        let mut rows = RowStore::new();
                        rows.push_row_iter([Some(rendered)]);
                        return Ok(QueryResult {
                            columns: vec!["document".into()],
                            column_types: vec!["JSON".into()],
                            rows,
                            affected_rows: 1,
                            elapsed_ms,
                            message: tr("✓ 已加载文档", "✓ Document loaded").into(),
                        });
                    }
                    "insert_one" => {
                        let doc_val = val.get("document").ok_or_else(|| {
                            AdapterError::Query(
                                tr("缺少 document 字段", "Missing 'document' field").into(),
                            )
                        })?;
                        let doc = json_value_to_bson_doc(doc_val).map_err(|e| {
                            AdapterError::Query(tf!(
                                "文档 JSON 无效: {e}",
                                "Invalid document JSON: {e}"
                            ))
                        })?;
                        let res = db
                            .collection::<Document>(collection)
                            .insert_one(doc)
                            .await
                            .map_err(|e| {
                                AdapterError::Query(tf!(
                                    "插入文档失败: {e}",
                                    "Failed to insert document: {e}"
                                ))
                            })?;
                        let id_str = format!("{}", res.inserted_id);
                        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
                        let mut rows = RowStore::new();
                        rows.push_row_iter([Some(id_str.as_str())]);
                        return Ok(QueryResult {
                            columns: vec!["inserted_id".into()],
                            column_types: vec!["String".into()],
                            rows,
                            affected_rows: 1,
                            elapsed_ms,
                            message: tf!(
                                "✓ 已插入文档 ({id_str})",
                                "✓ Inserted document ({id_str})"
                            ),
                        });
                    }
                    "replace_one" => {
                        let id_val = val.get("id").ok_or_else(|| {
                            AdapterError::Query(tr("缺少 id 字段", "Missing 'id' field").into())
                        })?;
                        let doc_val = val.get("document").ok_or_else(|| {
                            AdapterError::Query(
                                tr("缺少 document 字段", "Missing 'document' field").into(),
                            )
                        })?;
                        let mut doc = json_value_to_bson_doc(doc_val).map_err(|e| {
                            AdapterError::Query(tf!(
                                "文档 JSON 无效: {e}",
                                "Invalid document JSON: {e}"
                            ))
                        })?;
                        let id_bson = parse_mongo_id_bson(id_val);
                        doc.remove("_id");
                        let res = db
                            .collection::<Document>(collection)
                            .replace_one(doc! { "_id": id_bson }, doc)
                            .await
                            .map_err(|e| {
                                AdapterError::Query(tf!(
                                    "更新文档失败: {e}",
                                    "Failed to update document: {e}"
                                ))
                            })?;
                        if res.matched_count == 0 {
                            return Err(AdapterError::Query(
                                tr(
                                    "未找到匹配该 _id 的文档，未执行更新",
                                    "No document found matching this _id; update skipped",
                                )
                                .into(),
                            ));
                        }
                        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
                        let mut rows = RowStore::new();
                        rows.push_row_iter([
                            Some(res.matched_count.to_string()),
                            Some(res.modified_count.to_string()),
                        ]);
                        return Ok(QueryResult {
                            columns: vec!["matched".into(), "modified".into()],
                            column_types: vec!["Number".into(), "Number".into()],
                            rows,
                            affected_rows: res.modified_count,
                            elapsed_ms,
                            message: tf!(
                                "✓ 已更新 {} 条文档",
                                "✓ Updated {} document(s)",
                                res.modified_count
                            ),
                        });
                    }
                    "delete_one" => {
                        let id_val = val.get("id").ok_or_else(|| {
                            AdapterError::Query(tr("缺少 id 字段", "Missing 'id' field").into())
                        })?;
                        let id_bson = parse_mongo_id_bson(id_val);
                        let res = db
                            .collection::<Document>(collection)
                            .delete_one(doc! { "_id": id_bson })
                            .await
                            .map_err(|e| {
                                AdapterError::Query(tf!(
                                    "删除文档失败: {e}",
                                    "Failed to delete document: {e}"
                                ))
                            })?;
                        if res.deleted_count == 0 {
                            return Err(AdapterError::Query(
                                tr(
                                    "未找到匹配该 _id 的文档，未执行删除",
                                    "No document found matching this _id; delete skipped",
                                )
                                .into(),
                            ));
                        }
                        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
                        let mut rows = RowStore::new();
                        rows.push_row_iter([Some(res.deleted_count.to_string())]);
                        return Ok(QueryResult {
                            columns: vec!["deleted".into()],
                            column_types: vec!["Number".into()],
                            rows,
                            affected_rows: res.deleted_count,
                            elapsed_ms,
                            message: tf!(
                                "✓ 已删除 {} 条文档",
                                "✓ Deleted {} document(s)",
                                res.deleted_count
                            ),
                        });
                    }
                    "create_collection" => {
                        db.create_collection(collection).await.map_err(|e| {
                            AdapterError::Query(tf!(
                                "新建集合失败: {e}",
                                "Failed to create collection: {e}"
                            ))
                        })?;
                        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
                        return Ok(QueryResult {
                            columns: Vec::new(),
                            column_types: Vec::new(),
                            rows: RowStore::new(),
                            affected_rows: 1,
                            elapsed_ms,
                            message: tf!(
                                "✓ 已创建集合 {collection}",
                                "✓ Created collection {collection}"
                            ),
                        });
                    }
                    "drop_collection" => {
                        db.collection::<Document>(collection)
                            .drop()
                            .await
                            .map_err(|e| {
                                AdapterError::Query(tf!(
                                    "删除集合失败: {e}",
                                    "Failed to drop collection: {e}"
                                ))
                            })?;
                        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
                        return Ok(QueryResult {
                            columns: Vec::new(),
                            column_types: Vec::new(),
                            rows: RowStore::new(),
                            affected_rows: 1,
                            elapsed_ms,
                            message: tf!(
                                "✓ 已删除集合 {collection}",
                                "✓ Dropped collection {collection}"
                            ),
                        });
                    }
                    other => {
                        return Err(AdapterError::Query(tf!(
                            "不支持的 MongoDB 操作: {other}",
                            "Unsupported MongoDB operation: {other}"
                        )));
                    }
                }
            }
        }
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
        Ok(build_mongo_query_result_values(
            &docs,
            start.elapsed().as_secs_f64() * 1000.0,
        ))
    }

    async fn explain_sql(&self, _: &str) -> AdapterResult<ExplainPlan> {
        Err(AdapterError::Query(
            tr(
                "MongoDB 不支持 SQL EXPLAIN",
                "MongoDB does not support SQL EXPLAIN",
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
}

impl MongoAdapter {
    async fn run_aggregate(
        &self,
        collection: &str,
        pipeline_val: &Value,
        read_only_override: bool,
        start: Instant,
    ) -> AdapterResult<QueryResult> {
        let (pipeline, is_write) = parse_mongo_aggregate_pipeline(pipeline_val)?;
        if is_write && (self.config.read_only || read_only_override) {
            return Err(AdapterError::ReadOnlyViolation);
        }
        let client = self.get_client().await?;
        let db = client.database(self.active_db_name());
        let mut cursor = db
            .collection::<Document>(collection)
            .aggregate(pipeline)
            .await
            .map_err(|e| AdapterError::Query(tf!("Aggregate 失败: {e}", "Aggregate failed: {e}")))?;
        let mut docs = Vec::new();
        let mut truncated = false;
        while let Some(doc) = cursor.try_next().await.map_err(|e| {
            AdapterError::Query(tf!(
                "读取聚合结果失败: {e}",
                "Failed to read aggregation results: {e}"
            ))
        })? {
            if docs.len() >= 1000 {
                truncated = true;
                break;
            }
            docs.push(Bson::Document(doc).into_relaxed_extjson());
        }
        let mut res = build_mongo_query_result_values(&docs, start.elapsed().as_secs_f64() * 1000.0);
        if truncated {
            res.message
                .push_str(tr("（仅显示前 1000 条）", " (showing first 1000 records)"));
        }
        Ok(res)
    }
}

/// Convert a JSON object into a BSON `Document`, decoding MongoDB Extended JSON v2
/// (`$oid`, `$date`, `$numberDecimal`, `$binary`, etc.) while keeping regular query operators intact.
fn json_value_to_bson_doc(val: &Value) -> Result<Document, String> {
    let map = val
        .as_object()
        .ok_or_else(|| tr("需要 JSON 对象", "JSON object required").to_string())?;
    Document::try_from(map.clone()).map_err(|e| e.to_string())
}

fn parse_mongo_aggregate_pipeline(val: &Value) -> AdapterResult<(Vec<Document>, bool)> {
    let arr = val.as_array().ok_or_else(|| {
        AdapterError::Query(
            tr(
                "aggregate/pipeline 必须是阶段对象数组",
                "aggregate/pipeline must be an array of stage objects",
            )
            .into(),
        )
    })?;
    let mut pipeline = Vec::with_capacity(arr.len());
    let mut is_write = false;
    for (idx, stage) in arr.iter().enumerate() {
        let doc = json_value_to_bson_doc(stage).map_err(|e| {
            AdapterError::Query(tf!(
                "聚合第 {} 阶段无效: {e}",
                "Invalid aggregation stage {}: {e}",
                idx + 1
            ))
        })?;
        if doc.contains_key("$out") || doc.contains_key("$merge") {
            is_write = true;
        }
        pipeline.push(doc);
    }
    Ok((pipeline, is_write))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_mongo_object_id_and_scalar_ids() {
        let oid = parse_mongo_id_bson(&json!("507f1f77bcf86cd799439011"));
        assert!(matches!(oid, Bson::ObjectId(_)));
        let wrapped = parse_mongo_id_bson(&json!({"$oid": "507f1f77bcf86cd799439011"}));
        assert_eq!(oid, wrapped);
        let str_id = parse_mongo_id_bson(&json!("custom-id-123"));
        assert_eq!(str_id, Bson::String("custom-id-123".into()));
    }

    #[test]
    fn builds_mongo_query_result_with_expanded_columns() {
        let docs = vec![
            json!({
                "slug": "velodb-architecture",
                "_id": {"$oid": "6b0faf586344260282d7dffd"},
                "published": true,
                "views": 42
            })
            .to_string(),
            json!({
                "_id": {"$oid": "6b0faf586344260282d7dffe"},
                "title": "Second"
            })
            .to_string(),
        ];
        let res = build_mongo_query_result(&docs, 3.5);
        assert_eq!(res.columns, vec!["_id", "slug", "published", "views", "title"]);
        assert_eq!(
            res.column_types,
            vec!["ObjectId", "String", "Boolean", "Number", "String"]
        );
        assert_eq!(res.rows.len(), 2);
        assert_eq!(
            res.rows.get(0).unwrap(),
            vec![
                Some("6b0faf586344260282d7dffd".into()),
                Some("velodb-architecture".into()),
                Some("true".into()),
                Some("42".into()),
                None
            ]
        );
        assert_eq!(
            res.rows.get(1).unwrap(),
            vec![
                Some("6b0faf586344260282d7dffe".into()),
                None,
                None,
                None,
                Some("Second".into())
            ]
        );
    }

    #[test]
    fn parses_mongo_aggregate_pipeline_and_flags_write_stages() {
        let (pipe, is_write) = parse_mongo_aggregate_pipeline(&json!([
            {"$match": {"status": "paid"}},
            {"$group": {"_id": "$currency", "total": {"$sum": "$amount"}}}
        ]))
        .expect("valid pipeline");
        assert_eq!(pipe.len(), 2);
        assert!(!is_write);

        let (_, write_flag) = parse_mongo_aggregate_pipeline(&json!([
            {"$match": {}},
            {"$out": "archive_orders"}
        ]))
        .expect("write pipeline");
        assert!(write_flag);

        // Extended JSON ($oid, $date) must decode into real BSON types inside documents and pipelines.
        let decoded = json_value_to_bson_doc(&json!({
            "userId": {"$oid": "507f1f77bcf86cd799439011"},
            "createdAt": {"$date": "2026-01-01T00:00:00Z"},
            "status": "paid"
        }))
        .expect("extjson doc");
        assert!(matches!(decoded.get("userId"), Some(Bson::ObjectId(_))));
        assert!(matches!(decoded.get("createdAt"), Some(Bson::DateTime(_))));

        let (ext_pipe, _) = parse_mongo_aggregate_pipeline(&json!([
            {"$match": {"userId": {"$oid": "507f1f77bcf86cd799439011"}, "amount": {"$gte": 10}}}
        ]))
        .expect("extjson pipeline");
        let match_doc = ext_pipe[0].get_document("$match").unwrap();
        assert!(matches!(match_doc.get("userId"), Some(Bson::ObjectId(_))));
        assert_eq!(match_doc.get_document("amount").unwrap().get_i64("$gte").ok().or_else(|| match_doc.get_document("amount").unwrap().get_i32("$gte").ok().map(i64::from)), Some(10));
    }
}
