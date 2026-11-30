use super::doc_common::{
    build_doc_page, build_doc_query_result, json_document_structure, parse_doc_query_spec,
    parse_where_json, require_driver_uri, single_group_objects,
};
use super::*;
use ::redis as redis_rs;
use ::redis::aio::MultiplexedConnection;
use serde_json::{json, Map, Value};
use std::time::Instant;
use tokio::sync::Mutex;

/// Native async adapter for Redis and Valkey.
pub struct RedisAdapter {
    config: ConnectionConfig,
    redis_url: String,
    conn: Mutex<Option<MultiplexedConnection>>,
}

impl RedisAdapter {
    pub fn new(config: ConnectionConfig) -> AdapterResult<Self> {
        let raw_uri = require_driver_uri(&config)?;
        let parsed = url::Url::parse(raw_uri)
            .map_err(|e| AdapterError::InvalidConfig(format!("无效 Redis URI: {e}")))?;
        let scheme = match parsed.scheme().to_ascii_lowercase().as_str() {
            "rediss" | "valkeys" => "rediss",
            _ => "redis",
        };
        let rest = raw_uri
            .split_once("://")
            .map(|(_, r)| r)
            .ok_or_else(|| AdapterError::InvalidConfig("Redis URI 缺少 ://".into()))?;
        let mut redis_url = format!("{scheme}://{rest}");
        // Ensure active database index from config is reflected when switched.
        if let Ok(mut u) = url::Url::parse(&redis_url) {
            if !config.database.is_empty() {
                u.set_path(&format!("/{}", config.database));
            }
            redis_url = u.to_string();
        }
        Ok(Self {
            config,
            redis_url,
            conn: Mutex::new(None),
        })
    }

    async fn get_conn(&self) -> AdapterResult<MultiplexedConnection> {
        let mut guard = self.conn.lock().await;
        if let Some(c) = guard.as_ref() {
            return Ok(c.clone());
        }
        let client = redis_rs::Client::open(self.redis_url.as_str())
            .map_err(|e| AdapterError::Connection(format!("Redis 客户端配置错误: {e}")))?;
        let conn = client
            .get_multiplexed_async_connection()
            .await
            .map_err(|e| AdapterError::Connection(format!("连接 Redis 失败: {e}")))?;
        *guard = Some(conn.clone());
        Ok(conn)
    }

    async fn scan_keys(
        &self,
        table: &str,
        where_map: &Map<String, Value>,
        sort: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> AdapterResult<Vec<String>> {
        if table != "keys" || sort.is_some() {
            return Err(AdapterError::Query(
                r#"键浏览支持 {"match":"prefix:*","type":"string"}"#.into(),
            ));
        }
        for key in where_map.keys() {
            if key != "match" && key != "type" {
                return Err(AdapterError::Query(
                    r#"键浏览支持 {"match":"prefix:*","type":"string"}"#.into(),
                ));
            }
        }
        let pattern = where_map.get("match").and_then(Value::as_str);
        let key_type = where_map.get("type").and_then(Value::as_str);

        let mut conn = self.get_conn().await?;
        let target = offset.saturating_add(limit);
        let mut cursor: u64 = 0;
        let mut matched: Vec<Vec<u8>> = Vec::new();

        loop {
            let mut cmd = redis_rs::cmd("SCAN");
            cmd.arg(cursor).arg("COUNT").arg(200);
            if let Some(pat) = pattern {
                if !pat.is_empty() {
                    cmd.arg("MATCH").arg(pat);
                }
            }
            if let Some(t) = key_type {
                if !t.is_empty() {
                    cmd.arg("TYPE").arg(t);
                }
            }
            let (next_cursor, batch): (u64, Vec<Vec<u8>>) = cmd
                .query_async(&mut conn)
                .await
                .map_err(|e| AdapterError::Query(format!("SCAN 失败: {e}")))?;
            matched.extend(batch);
            cursor = next_cursor;
            if cursor == 0 || matched.len() >= target {
                break;
            }
        }

        let slice: Vec<Vec<u8>> = matched.into_iter().skip(offset).take(limit).collect();
        if slice.is_empty() {
            return Ok(Vec::new());
        }

        let mut pipe = redis_rs::pipe();
        for key in &slice {
            pipe.cmd("TYPE").arg(key).cmd("TTL").arg(key);
        }
        let attrs: Vec<redis_rs::Value> = pipe
            .query_async(&mut conn)
            .await
            .map_err(|e| AdapterError::Query(format!("读取键属性失败: {e}")))?;

        let mut docs = Vec::with_capacity(slice.len());
        for (idx, key) in slice.iter().enumerate() {
            let key_str = String::from_utf8_lossy(key).into_owned();
            let ktype = attrs
                .get(idx * 2)
                .map(redis_value_to_json)
                .unwrap_or(Value::String("unknown".into()));
            let ttl = attrs
                .get(idx * 2 + 1)
                .map(redis_value_to_json)
                .unwrap_or(Value::from(-1));
            let obj = json!({
                "key": key_str,
                "type": ktype,
                "ttl": ttl,
            });
            docs.push(obj.to_string());
        }
        Ok(docs)
    }

    async fn run_readonly_command(&self, argv: &[Value], start: Instant) -> AdapterResult<QueryResult> {
        if argv.is_empty() {
            return Err(AdapterError::Query(r#"示例：{"command":["GET","key"]}"#.into()));
        }
        let mut args = Vec::with_capacity(argv.len());
        for v in argv {
            match v {
                Value::String(s) => args.push(s.clone()),
                Value::Number(n) => args.push(n.to_string()),
                _ => {
                    return Err(AdapterError::Query(
                        r#"示例：{"command":["GET","key"]}"#.into(),
                    ))
                }
            }
        }
        let name = args[0].to_ascii_uppercase();
        const ALLOWED: &[&str] = &[
            "GET", "MGET", "TYPE", "TTL", "PTTL", "EXISTS", "STRLEN", "HGET", "HMGET", "HGETALL",
            "HSCAN", "LLEN", "LRANGE", "SCARD", "SMEMBERS", "SSCAN", "ZCARD", "ZRANGE", "SCAN",
            "XLEN", "XRANGE", "DBSIZE", "PING", "INFO",
        ];
        if !ALLOWED.contains(&name.as_str()) {
            return Err(AdapterError::Query("此工作台仅提供只读 Redis 命令".into()));
        }
        let mut conn = self.get_conn().await?;
        let mut cmd = redis_rs::cmd(&name);
        for arg in &args[1..] {
            cmd.arg(arg);
        }
        let val: redis_rs::Value = cmd
            .query_async(&mut conn)
            .await
            .map_err(|e| AdapterError::Query(format!("命令执行失败: {e}")))?;
        let rendered = redis_value_to_json(&val).to_string();
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        Ok(QueryResult {
            columns: vec!["result".to_string()],
            column_types: vec!["JSON".to_string()],
            rows: vec![vec![Some(rendered)]],
            affected_rows: 1,
            elapsed_ms,
            message: format!("✓ 命令 {name} 执行完成 ({elapsed_ms:.1} ms)"),
        })
    }
}

fn redis_value_to_json(val: &redis_rs::Value) -> Value {
    match val {
        redis_rs::Value::Nil => Value::Null,
        redis_rs::Value::Int(i) => json!(i),
        redis_rs::Value::BulkString(bytes) => Value::String(String::from_utf8_lossy(bytes).into_owned()),
        redis_rs::Value::SimpleString(s) => Value::String(s.clone()),
        redis_rs::Value::Okay => Value::String("OK".to_string()),
        redis_rs::Value::Double(d) => json!(d),
        redis_rs::Value::Boolean(b) => Value::Bool(*b),
        redis_rs::Value::Array(items) | redis_rs::Value::Set(items) => {
            Value::Array(items.iter().map(redis_value_to_json).collect())
        }
        redis_rs::Value::Map(pairs) => Value::Array(
            pairs
                .iter()
                .map(|(k, v)| json!([redis_value_to_json(k), redis_value_to_json(v)]))
                .collect(),
        ),
        redis_rs::Value::VerbatimString { text, .. } => Value::String(text.clone()),
        redis_rs::Value::BigNumber(bn) => Value::String(String::from_utf8_lossy(bn).into_owned()),
        other => Value::String(format!("{other:?}")),
    }
}

#[async_trait]
impl DatabaseAdapter for RedisAdapter {
    fn driver(&self) -> DbDriver {
        self.config.driver
    }

    fn config(&self) -> &ConnectionConfig {
        &self.config
    }

    async fn test_connection(&self) -> AdapterResult<ConnectionTestInfo> {
        let start = Instant::now();
        let mut conn = self.get_conn().await?;
        let _: String = redis_rs::cmd("PING")
            .query_async(&mut conn)
            .await
            .map_err(|e| AdapterError::Connection(format!("PING 失败: {e}")))?;
        let rtt_ms = start.elapsed().as_millis() as u64;
        let info: String = redis_rs::cmd("INFO")
            .arg("server")
            .query_async(&mut conn)
            .await
            .unwrap_or_default();
        let ver = info
            .lines()
            .find_map(|l| {
                l.strip_prefix("valkey_version:")
                    .or_else(|| l.strip_prefix("redis_version:"))
            })
            .map(|v| format!("{} {}", self.config.driver.display_name(), v.trim()))
            .unwrap_or_else(|| self.config.driver.display_name().to_string());
        Ok(ConnectionTestInfo {
            server_version: ver,
            rtt_ms,
        })
    }

    async fn list_databases(&self) -> AdapterResult<Vec<String>> {
        let mut dbs: Vec<String> = (0..16).map(|i| i.to_string()).collect();
        if !self.config.database.is_empty() {
            if let Some(pos) = dbs.iter().position(|d| d == &self.config.database) {
                let active = dbs.remove(pos);
                dbs.insert(0, active);
            } else {
                dbs.insert(0, self.config.database.clone());
            }
        }
        Ok(dbs)
    }

    async fn list_schemas(&self) -> AdapterResult<Vec<String>> {
        Ok(vec![self.config.database.clone()])
    }

    async fn list_schema_objects(&self, _schema: &str) -> AdapterResult<SchemaObjects> {
        let mut conn = self.get_conn().await?;
        let count: i64 = redis_rs::cmd("DBSIZE")
            .query_async(&mut conn)
            .await
            .unwrap_or(0);
        Ok(single_group_objects(
            &self.config.database,
            "键空间",
            vec![("keys".to_string(), format!("{count} 键"))],
        ))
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
        let docs = self
            .scan_keys(
                &query.table,
                &where_map,
                query.sort_col.as_deref(),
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
        let val: Value = serde_json::from_str(sql)
            .map_err(|e| AdapterError::Query(format!("JSON 解析失败：{e}")))?;
        if let Some(cmd) = val.get("command").and_then(Value::as_array) {
            return self.run_readonly_command(cmd, start).await;
        }
        let spec = parse_doc_query_spec(sql)?;
        let docs = self
            .scan_keys(
                &spec.collection,
                &spec.filter,
                spec.sort_col.as_deref(),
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
        Err(AdapterError::Query("Redis / Valkey 不支持 EXPLAIN".into()))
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
