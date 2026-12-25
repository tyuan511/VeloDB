use crate::doc_common::{
    parse_doc_query_spec, parse_where_json, require_driver_uri, single_group_objects,
};
use crate::*;
use velodb_core::i18n::tr;
use velodb_core::tf;
use ::redis as redis_rs;
use ::redis::aio::MultiplexedConnection;
use serde_json::{json, Map, Value};
use std::time::Instant;
use tokio::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedisTopology {
    Standalone {
        url: String,
        scheme: String,
        auth_prefix: String,
        fragment: String,
    },
    Sentinel {
        seeds: Vec<String>,
        unauth_seeds: Vec<String>,
        master_name: String,
        scheme: String,
        auth_prefix: String,
        db_index: String,
        fragment: String,
    },
    Cluster {
        seeds: Vec<String>,
        scheme: String,
        auth_prefix: String,
        fragment: String,
    },
}

fn format_host_port(host: &str, port: &str) -> String {
    let trimmed = host.trim();
    if trimmed.contains(':') && !trimmed.starts_with('[') {
        format!("[{trimmed}]:{port}")
    } else {
        format!("{trimmed}:{port}")
    }
}

/// Parses a Redis/Valkey URI into Standalone, Sentinel, or Cluster topology.
/// - Sentinel: `redis+sentinel://[user:pass@]host1:26379,host2:26379/mymaster` or `?sentinel_master=mymaster`
/// - Cluster: `redis+cluster://[user:pass@]host1:6379,host2:6379` or comma-separated seed hosts
pub fn parse_redis_topology(raw_uri: &str, db_override: &str) -> AdapterResult<RedisTopology> {
    let (raw_scheme, rest_with_frag) = raw_uri.split_once("://").ok_or_else(|| {
        AdapterError::InvalidConfig(tr("Redis URI 缺少 ://", "Redis URI is missing ://").into())
    })?;
    let (rest, fragment) = match rest_with_frag.split_once('#') {
        Some((before, frag)) => (before, format!("#{frag}")),
        None => (rest_with_frag, String::new()),
    };
    let scheme_lower = raw_scheme.to_ascii_lowercase();
    let is_tls = scheme_lower.contains("rediss") || scheme_lower.contains("valkeys");
    let conn_scheme = if is_tls { "rediss" } else { "redis" }.to_string();
    let is_sentinel_scheme = scheme_lower.contains("sentinel");
    let is_cluster_scheme = scheme_lower.contains("cluster");

    let (authority_and_path, query_part) = rest.split_once('?').unwrap_or((rest, ""));
    let (authority, path_part) = authority_and_path
        .split_once('/')
        .unwrap_or((authority_and_path, ""));
    let (auth_prefix, hosts_part) = match authority.rsplit_once('@') {
        Some((creds, hosts)) => (format!("{creds}@"), hosts),
        None => (String::new(), authority),
    };

    let mut sentinel_master: Option<String> = None;
    let mut sentinel_password: Option<String> = None;
    let mut mode_cluster = is_cluster_scheme;
    for pair in query_part.split('&').filter(|s| !s.is_empty()) {
        if let Some((k, v)) = pair.split_once('=') {
            match k.to_ascii_lowercase().as_str() {
                "sentinel_master" | "master" | "service" if !v.trim().is_empty() => {
                    sentinel_master = Some(v.trim().to_string());
                }
                "sentinel_password" if !v.trim().is_empty() => {
                    sentinel_password = Some(v.trim().to_string());
                }
                "mode" if v.eq_ignore_ascii_case("cluster") => {
                    mode_cluster = true;
                }
                _ => {}
            }
        }
    }

    let seed_hosts: Vec<String> = hosts_part
        .split(',')
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .map(str::to_string)
        .collect();
    if seed_hosts.is_empty() {
        return Err(AdapterError::InvalidConfig(
            tr("Redis URI 缺少主机地址", "Redis URI is missing a host").into(),
        ));
    }

    if is_sentinel_scheme || sentinel_master.is_some() {
        let master_name = sentinel_master
            .or_else(|| {
                let p = path_part.trim().trim_matches('/');
                (!p.is_empty()).then(|| p.to_string())
            })
            .unwrap_or_else(|| "mymaster".to_string());
        let sentinel_auth = match sentinel_password {
            Some(sp) => format!(":{sp}@"),
            None => auth_prefix.clone(),
        };
        let seeds: Vec<String> = seed_hosts
            .iter()
            .map(|h| format!("{conn_scheme}://{sentinel_auth}{h}{fragment}"))
            .collect();
        let unauth_seeds: Vec<String> = seed_hosts
            .iter()
            .map(|h| format!("{conn_scheme}://{h}{fragment}"))
            .collect();
        return Ok(RedisTopology::Sentinel {
            seeds,
            unauth_seeds,
            master_name,
            scheme: conn_scheme,
            auth_prefix,
            db_index: db_override.to_string(),
            fragment,
        });
    }

    if mode_cluster || seed_hosts.len() > 1 {
        let seeds: Vec<String> = seed_hosts
            .iter()
            .map(|h| format!("{conn_scheme}://{auth_prefix}{h}{fragment}"))
            .collect();
        return Ok(RedisTopology::Cluster {
            seeds,
            scheme: conn_scheme,
            auth_prefix,
            fragment,
        });
    }

    let mut redis_url = format!("{conn_scheme}://{rest}{fragment}");
    if let Ok(mut u) = url::Url::parse(&redis_url) {
        if !db_override.is_empty() {
            u.set_path(&format!("/{db_override}"));
        }
        redis_url = u.to_string();
    } else {
        return Err(AdapterError::InvalidConfig(
            tr("无效 Redis URI", "Invalid Redis URI").into(),
        ));
    }
    Ok(RedisTopology::Standalone {
        url: redis_url,
        scheme: conn_scheme,
        auth_prefix,
        fragment,
    })
}

/// Extracts `(is_ask, host:port)` from a Redis Cluster `MOVED <slot> <host:port>` or `ASK <slot> <host:port>` error.
/// Validates the slot (`0..=16383`) and endpoint syntax to prevent URL injection / SSRF.
pub fn parse_redis_redirect(err_msg: &str) -> Option<(bool, String)> {
    let trimmed = err_msg.trim();
    for marker in ["MOVED ", "ASK "] {
        if let Some(pos) = trimmed.find(marker) {
            let is_ask = marker.starts_with("ASK");
            let after = &trimmed[pos + marker.len()..];
            let mut parts = after.split_whitespace();
            let slot: u16 = parts.next()?.parse().ok()?;
            if slot > 16383 {
                return None;
            }
            let raw_endpoint = parts.next()?.trim_end_matches([')', ',', ';']);
            if raw_endpoint.bytes().any(|b| {
                b <= 0x20 || matches!(b, b'@' | b'/' | b'?' | b'#' | b'\\')
            }) {
                return None;
            }
            let (host, port_str) = raw_endpoint.rsplit_once(':')?;
            let _port: u16 = port_str.parse().ok()?;
            if host.is_empty() {
                return None;
            }
            let clean = format_host_port(host.trim_matches(|c| c == '[' || c == ']'), port_str);
            return Some((is_ask, clean));
        }
    }
    None
}

/// Native async adapter for Redis and Valkey (Standalone, Sentinel, and Cluster).
pub struct RedisAdapter {
    config: ConnectionConfig,
    topology: RedisTopology,
    conn: Mutex<Option<MultiplexedConnection>>,
    client_id_map: std::sync::Mutex<std::collections::HashMap<i32, u64>>,
}

impl RedisAdapter {
    pub fn new(config: ConnectionConfig) -> AdapterResult<Self> {
        let raw_uri = require_driver_uri(&config)?;
        let topology = parse_redis_topology(raw_uri, &config.database)?;
        Ok(Self {
            config,
            topology,
            conn: Mutex::new(None),
            client_id_map: std::sync::Mutex::new(std::collections::HashMap::new()),
        })
    }

    async fn connect_url(url: &str) -> AdapterResult<MultiplexedConnection> {
        let client = redis_rs::Client::open(url).map_err(|e| {
            AdapterError::Connection(tf!(
                "Redis 客户端配置错误: {e}",
                "Invalid Redis client configuration: {e}"
            ))
        })?;
        client
            .get_multiplexed_async_connection()
            .await
            .map_err(|e| {
                AdapterError::Connection(tf!(
                    "连接 Redis 失败: {e}",
                    "Failed to connect to Redis: {e}"
                ))
            })
    }

    async fn get_conn(&self) -> AdapterResult<MultiplexedConnection> {
        let mut guard = self.conn.lock().await;
        if let Some(c) = guard.as_ref() {
            return Ok(c.clone());
        }
        let conn = match &self.topology {
            RedisTopology::Standalone { url, .. } => Self::connect_url(url).await?,
            RedisTopology::Sentinel {
                seeds,
                unauth_seeds,
                master_name,
                scheme,
                auth_prefix,
                db_index,
                fragment,
            } => {
                let mut resolved_master: Option<(String, String)> = None;
                let mut last_err = None;
                for (seed, unauth_seed) in seeds.iter().zip(unauth_seeds.iter()) {
                    let conn_attempt = match Self::connect_url(seed).await {
                        Ok(c) => Ok(c),
                        Err(e)
                            if seed != unauth_seed
                                && e.to_string()
                                    .to_ascii_lowercase()
                                    .contains("no password is set") =>
                        {
                            Self::connect_url(unauth_seed).await
                        }
                        Err(e) => Err(e),
                    };
                    match conn_attempt {
                        Ok(mut sconn) => {
                            let res: redis_rs::RedisResult<Vec<String>> = redis_rs::cmd("SENTINEL")
                                .arg("get-master-addr-by-name")
                                .arg(master_name)
                                .query_async(&mut sconn)
                                .await;
                            match res {
                                Ok(pair) if pair.len() >= 2 => {
                                    resolved_master = Some((pair[0].clone(), pair[1].clone()));
                                    break;
                                }
                                Ok(_) => {
                                    last_err = Some(AdapterError::Connection(tf!(
                                        "Sentinel 未找到主节点 {master_name}",
                                        "Sentinel did not return master for {master_name}"
                                    )));
                                }
                                Err(e) => {
                                    last_err = Some(AdapterError::Connection(e.to_string()));
                                }
                            }
                        }
                        Err(e) => last_err = Some(e),
                    }
                }
                let (m_host, m_port) = resolved_master.ok_or_else(|| {
                    last_err.unwrap_or_else(|| {
                        AdapterError::Connection("Sentinel master discovery failed".into())
                    })
                })?;
                let db_suffix = if db_index.is_empty() {
                    String::new()
                } else {
                    format!("/{db_index}")
                };
                let master_hp = format_host_port(&m_host, &m_port);
                let master_url =
                    format!("{scheme}://{auth_prefix}{master_hp}{db_suffix}{fragment}");
                Self::connect_url(&master_url).await?
            }
            RedisTopology::Cluster { seeds, .. } => {
                let mut connected = None;
                let mut last_err = None;
                for seed in seeds {
                    match Self::connect_url(seed).await {
                        Ok(c) => {
                            connected = Some(c);
                            break;
                        }
                        Err(e) => last_err = Some(e),
                    }
                }
                connected.ok_or_else(|| {
                    last_err.unwrap_or_else(|| {
                        AdapterError::Connection("Failed to connect to Redis Cluster seed".into())
                    })
                })?
            }
        };
        *guard = Some(conn.clone());
        Ok(conn)
    }

    fn redirect_url_parts(&self) -> (&str, &str, &str) {
        match &self.topology {
            RedisTopology::Cluster {
                scheme,
                auth_prefix,
                fragment,
                ..
            }
            | RedisTopology::Standalone {
                scheme,
                auth_prefix,
                fragment,
                ..
            }
            | RedisTopology::Sentinel {
                scheme,
                auth_prefix,
                fragment,
                ..
            } => (scheme.as_str(), auth_prefix.as_str(), fragment.as_str()),
        }
    }

    async fn query_with_cluster_redirect(
        &self,
        name: &str,
        args: &[String],
    ) -> AdapterResult<redis_rs::Value> {
        let mut conn = self.get_conn().await?;
        let mut ask_next = false;
        for _hop in 0..5 {
            if std::mem::take(&mut ask_next) {
                let _: redis_rs::RedisResult<redis_rs::Value> =
                    redis_rs::cmd("ASKING").query_async(&mut conn).await;
            }
            let mut cmd = redis_rs::cmd(name);
            for arg in args {
                cmd.arg(arg);
            }
            match cmd.query_async(&mut conn).await {
                Ok(val) => return Ok(val),
                Err(e) => {
                    let code = e.code();
                    let err_str = e.to_string();
                    if matches!(code, Some("MOVED" | "ASK")) {
                        if let Some((is_ask, endpoint)) = parse_redis_redirect(&err_str) {
                            let (scheme, auth_prefix, fragment) = self.redirect_url_parts();
                            let target_url =
                                format!("{scheme}://{auth_prefix}{endpoint}{fragment}");
                            conn = Self::connect_url(&target_url).await?;
                            ask_next = is_ask;
                            continue;
                        }
                    }
                    // On Sentinel failover (`READONLY` / dropped connection), clear cached master
                    // so the next command re-discovers the new master from Sentinel.
                    if matches!(self.topology, RedisTopology::Sentinel { .. })
                        && (code == Some("READONLY")
                            || e.is_connection_dropped()
                            || e.is_io_error())
                    {
                        *self.conn.lock().await = None;
                    }
                    return Err(AdapterError::Query(tf!(
                        "命令执行失败: {err_str}",
                        "Command execution failed: {err_str}"
                    )));
                }
            }
        }
        Err(AdapterError::Query(
            tr(
                "Redis 集群重定向次数过多（>5 次）",
                "Too many Redis Cluster redirects (>5 hops)",
            )
            .into(),
        ))
    }

    async fn scan_key_entries(
        &self,
        table: &str,
        where_map: &Map<String, Value>,
        sort: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> AdapterResult<Vec<(String, String, String, i64)>> {
        if table != "keys" || sort.is_some() {
            return Err(AdapterError::Query(
                tr(
                    r#"键浏览支持 {"match":"prefix:*","type":"string"}"#,
                    r#"Key browsing supports {"match":"prefix:*","type":"string"}"#,
                )
                .into(),
            ));
        }
        for key in where_map.keys() {
            if key != "match" && key != "type" {
                return Err(AdapterError::Query(
                    tr(
                        r#"键浏览支持 {"match":"prefix:*","type":"string"}"#,
                        r#"Key browsing supports {"match":"prefix:*","type":"string"}"#,
                    )
                    .into(),
                ));
            }
        }
        let pattern = where_map.get("match").and_then(Value::as_str);
        let key_type = where_map.get("type").and_then(Value::as_str);

        let mut conn = self.get_conn().await?;
        let target = offset.saturating_add(limit);
        let mut cursor: u64 = 0;
        let mut matched: Vec<Vec<u8>> = Vec::new();
        let mut seen: std::collections::HashSet<Vec<u8>> = std::collections::HashSet::new();
        const MAX_SCAN_ITERS: usize = 200;
        let mut iters = 0usize;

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
                .map_err(|e| AdapterError::Query(tf!("SCAN 失败: {e}", "SCAN failed: {e}")))?;
            for k in batch {
                if seen.insert(k.clone()) {
                    matched.push(k);
                }
            }
            cursor = next_cursor;
            iters += 1;
            if cursor == 0 || matched.len() >= target || iters >= MAX_SCAN_ITERS {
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
        let attrs: Vec<redis_rs::Value> = pipe.query_async(&mut conn).await.map_err(|e| {
            AdapterError::Query(tf!(
                "读取键属性失败: {e}",
                "Failed to read key metadata: {e}"
            ))
        })?;

        let mut types_and_ttls: Vec<(String, String, i64)> = Vec::with_capacity(slice.len());
        for (idx, key) in slice.iter().enumerate() {
            let key_str = String::from_utf8_lossy(key).into_owned();
            let ktype = attrs
                .get(idx * 2)
                .map(redis_value_to_json)
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_else(|| "unknown".into());
            let ttl = attrs
                .get(idx * 2 + 1)
                .and_then(|v| match v {
                    redis_rs::Value::Int(i) => Some(*i),
                    _ => None,
                })
                .unwrap_or(-1);
            types_and_ttls.push((key_str, ktype, ttl));
        }

        // Second lightweight pipeline to fetch live value / cardinality preview
        let mut preview_pipe = redis_rs::pipe();
        for (idx, (_, ktype, _)) in types_and_ttls.iter().enumerate() {
            let raw_key = &slice[idx];
            match ktype.as_str() {
                // Only fetch the first 480 bytes (~120 UTF-8 chars) instead of downloading
                // multi-MB string values just to render a 120-character sidebar preview.
                "string" => preview_pipe.cmd("GETRANGE").arg(raw_key).arg(0).arg(480),
                "hash" => preview_pipe.cmd("HLEN").arg(raw_key),
                "list" => preview_pipe.cmd("LLEN").arg(raw_key),
                "set" => preview_pipe.cmd("SCARD").arg(raw_key),
                "zset" => preview_pipe.cmd("ZCARD").arg(raw_key),
                "stream" => preview_pipe.cmd("XLEN").arg(raw_key),
                _ => preview_pipe.cmd("STRLEN").arg(raw_key),
            };
        }
        let previews: Vec<redis_rs::Value> = preview_pipe
            .query_async(&mut conn)
            .await
            .unwrap_or_default();

        let mut entries = Vec::with_capacity(types_and_ttls.len());
        for (idx, (key_str, ktype, ttl)) in types_and_ttls.into_iter().enumerate() {
            let preview = match previews.get(idx) {
                Some(redis_rs::Value::BulkString(bytes)) if ktype == "string" => {
                    let s = String::from_utf8_lossy(bytes);
                    let mut chars = s.chars();
                    let trimmed: String = chars.by_ref().take(120).collect();
                    if chars.next().is_some() || bytes.len() > 480 {
                        format!("{trimmed}…")
                    } else {
                        trimmed
                    }
                }
                Some(redis_rs::Value::Int(n)) => match ktype.as_str() {
                    "hash" => format!("{n} fields"),
                    "list" => format!("{n} items"),
                    "set" => format!("{n} members"),
                    "zset" => format!("{n} entries"),
                    "stream" => format!("{n} messages"),
                    _ => format!("{n}"),
                },
                Some(v) => redis_value_to_json(v).to_string(),
                None => String::new(),
            };
            entries.push((key_str, ktype, preview, ttl));
        }
        Ok(entries)
    }

    fn validate_and_parse_command(
        &self,
        argv: &[Value],
        read_only_override: bool,
    ) -> AdapterResult<(String, Vec<String>)> {
        if argv.is_empty() {
            return Err(AdapterError::Query(
                tr(
                    r#"示例：{"command":["GET","key"]}"#,
                    r#"Example: {"command":["GET","key"]}"#,
                )
                .into(),
            ));
        }
        let mut args = Vec::with_capacity(argv.len());
        for v in argv {
            match v {
                Value::String(s) => args.push(s.clone()),
                Value::Number(n) => args.push(n.to_string()),
                Value::Bool(b) => args.push(b.to_string()),
                _ => {
                    return Err(AdapterError::Query(
                        tr(
                            r#"示例：{"command":["GET","key"]}"#,
                            r#"Example: {"command":["GET","key"]}"#,
                        )
                        .into(),
                    ))
                }
            }
        }
        let name = args[0].to_ascii_uppercase();
        let enforce_ro = self.config.read_only || read_only_override;
        if enforce_ro && !is_read_only_redis_cmd(&name) {
            return Err(AdapterError::ReadOnlyViolation);
        }
        if matches!(name.as_str(), "SHUTDOWN" | "DEBUG" | "SLAVEOF" | "REPLICAOF") {
            return Err(AdapterError::Query(tf!(
                "已阻止危险管理命令 {name}",
                "Blocked dangerous admin command: {name}"
            )));
        }
        if matches!(
            name.as_str(),
            "MULTI" | "EXEC" | "DISCARD" | "WATCH" | "UNWATCH"
        ) {
            return Err(AdapterError::Query(tf!(
                "共享连接不支持裸 {name}，请使用 JSON 事务格式 {{\"commands\":[...]}}",
                "Bare {name} is not supported on a shared connection; use JSON transaction format {{\"commands\":[...]}}"
            )));
        }
        Ok((name, args))
    }

    async fn run_command(
        &self,
        argv: &[Value],
        read_only_override: bool,
        start: Instant,
    ) -> AdapterResult<QueryResult> {
        let (name, args) = self.validate_and_parse_command(argv, read_only_override)?;
        let val = self.query_with_cluster_redirect(&name, &args[1..]).await?;
        let rendered = redis_value_to_json(&val).to_string();
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        let mut rows = RowStore::new();
        rows.push_row_iter([Some(rendered)]);
        Ok(QueryResult {
            columns: vec!["result".to_string()],
            column_types: vec!["JSON".to_string()],
            rows,
            affected_rows: 1,
            elapsed_ms,
            message: tf!(
                "✓ 命令 {name} 执行完成 ({elapsed_ms:.1} ms)",
                "✓ Command {name} completed ({elapsed_ms:.1} ms)"
            ),
        })
    }

    async fn run_transaction(
        &self,
        commands: &[Value],
        read_only_override: bool,
        start: Instant,
    ) -> AdapterResult<QueryResult> {
        if commands.is_empty() {
            return Err(AdapterError::Query(
                tr("命令列表不能为空", "Command list cannot be empty").into(),
            ));
        }
        let mut parsed = Vec::with_capacity(commands.len());
        for item in commands {
            let argv = item.as_array().ok_or_else(|| {
                AdapterError::Query(
                    tr(
                        "commands 数组中每项必须是命令数组",
                        "Each entry in 'commands' must be a command array",
                    )
                    .into(),
                )
            })?;
            parsed.push(self.validate_and_parse_command(argv, read_only_override)?);
        }
        let mut conn = self.get_conn().await?;
        let mut pipe = redis_rs::pipe();
        pipe.atomic();
        for (name, args) in &parsed {
            let mut cmd = redis_rs::cmd(name);
            for arg in &args[1..] {
                cmd.arg(arg);
            }
            pipe.add_command(cmd);
        }
        let results: Vec<redis_rs::Value> = pipe.query_async(&mut conn).await.map_err(|e| {
            AdapterError::Query(tf!(
                "事务执行失败: {e}",
                "Transaction execution failed: {e}"
            ))
        })?;
        let rendered = Value::Array(results.iter().map(redis_value_to_json).collect()).to_string();
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        let count = parsed.len() as u64;
        let mut rows = RowStore::new();
        rows.push_row_iter([Some(rendered)]);
        Ok(QueryResult {
            columns: vec!["result".to_string()],
            column_types: vec!["JSON".to_string()],
            rows,
            affected_rows: count,
            elapsed_ms,
            message: tf!(
                "✓ 事务 {count} 条命令执行完成 ({elapsed_ms:.1} ms)",
                "✓ Transaction completed ({count} commands, {elapsed_ms:.1} ms)"
            ),
        })
    }
}

pub(crate) fn is_redis_read_only_query(sql: &str) -> bool {
    let trimmed = sql.trim();
    if trimmed.is_empty() {
        return true;
    }
    let effective = strip_redis_leading_comments(trimmed);
    let check_argv = |argv: &[Value]| -> bool {
        let Some(first) = argv.first() else {
            return false;
        };
        let cmd_name = match first {
            Value::String(s) => s.to_ascii_uppercase(),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            _ => return false,
        };
        is_read_only_redis_cmd(&cmd_name)
    };
    if !effective.starts_with('{') {
        let Ok(cmds) = parse_redis_cli_commands(trimmed) else {
            return false;
        };
        return cmds.iter().all(|argv| check_argv(argv));
    }
    let Ok(val) = serde_json::from_str::<Value>(effective) else {
        return true;
    };
    if let Some(cmd) = val.get("command").and_then(Value::as_array) {
        return check_argv(cmd);
    }
    if let Some(cmds) = val.get("commands").and_then(Value::as_array) {
        return cmds
            .iter()
            .all(|item| item.as_array().is_some_and(|argv| check_argv(argv)));
    }
    true
}

fn is_read_only_redis_cmd(name: &str) -> bool {
    const READ_ONLY_CMDS: &[&str] = &[
        "GET", "MGET", "TYPE", "TTL", "PTTL", "EXISTS", "STRLEN", "HGET", "HMGET", "HGETALL",
        "HSCAN", "LLEN", "LRANGE", "SCARD", "SMEMBERS", "SSCAN", "ZCARD", "ZRANGE", "SCAN",
        "XLEN", "XRANGE", "DBSIZE", "PING", "INFO",
    ];
    READ_ONLY_CMDS.contains(&name)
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
            .map_err(|e| AdapterError::Connection(tf!("PING 失败: {e}", "PING failed: {e}")))?;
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
        let col = |name: &str, data_type: &str, is_pk: bool| ColumnDef {
            name: name.to_string(),
            data_type: data_type.to_string(),
            is_pk,
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable: false,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        };
        Ok(TableStructure {
            schema: self.config.database.clone(),
            table: table.to_string(),
            columns: vec![
                col("key", "REDIS_KEY", true),
                col("type", "REDIS_TYPE", false),
                col("value", "REDIS_VALUE", false),
                col("ttl", "REDIS_TTL", false),
            ]
            .into(),
            indexes: Vec::new(),
            constraints: Vec::new(),
            ddl: String::new(),
        })
    }

    async fn query_table_page(
        &self,
        query: &TableDataQuery,
        _: &[ColumnDef],
    ) -> AdapterResult<TablePage> {
        let start = Instant::now();
        let where_map = match query.where_clause.as_deref().map(str::trim) {
            None | Some("") => Map::new(),
            Some(raw) if raw.starts_with('{') => match parse_where_json(Some(raw)) {
                Ok(m) => m,
                // Fall back to treating `{hash_tag}:*` cluster patterns as SCAN MATCH.
                Err(_) => {
                    let mut m = Map::new();
                    m.insert("match".to_string(), Value::String(raw.to_string()));
                    m
                }
            },
            Some(pattern) => {
                let mut m = Map::new();
                m.insert("match".to_string(), Value::String(pattern.to_string()));
                m
            }
        };
        let mut entries = self
            .scan_key_entries(
                &query.table,
                &where_map,
                query.sort_col.as_deref(),
                query.offset,
                query.limit.saturating_add(1),
            )
            .await?;
        let has_more = entries.len() > query.limit;
        entries.truncate(query.limit);
        let total_estimate = if has_more {
            0
        } else {
            (query.offset + entries.len()) as i64
        };
        let rows = entries
            .into_iter()
            .map(|(k, ty, preview, ttl)| vec![Some(k), Some(ty), Some(preview), Some(ttl.to_string())])
            .collect();
        Ok(TablePage {
            rows,
            has_more,
            total_estimate,
            elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
        })
    }

    async fn execute_sql(&self, sql: &str, read_only_override: bool) -> AdapterResult<QueryResult> {
        let start = Instant::now();
        let trimmed = sql.trim();
        if trimmed.is_empty() {
            return Err(AdapterError::Query(
                tr(
                    "请输入 Redis 命令（如 GET mykey）或 JSON（如 {\"command\":[\"GET\",\"mykey\"]}）",
                    "Please enter a Redis command (e.g. GET mykey) or JSON (e.g. {\"command\":[\"GET\",\"mykey\"]})",
                )
                .into(),
            ));
        }
        let effective_json = strip_redis_leading_comments(trimmed);
        if !effective_json.starts_with('{') {
            let cli_cmds = parse_redis_cli_commands(trimmed).map_err(|e| {
                AdapterError::Query(tf!(
                    "Redis 命令解析失败：{e}",
                    "Failed to parse Redis command: {e}"
                ))
            })?;
            // Pre-validate every command before executing any of them so a blocked or
            // read-only command on a later line never leaves partial mutations behind.
            let mut validated = Vec::with_capacity(cli_cmds.len());
            for argv in &cli_cmds {
                validated.push(self.validate_and_parse_command(argv, read_only_override)?);
            }
            if cli_cmds.len() == 1 {
                return self.run_command(&cli_cmds[0], read_only_override, start).await;
            }
            let mut rows = RowStore::with_capacity(validated.len(), 2, validated.len() * 64);
            let is_cluster = matches!(self.topology, RedisTopology::Cluster { .. });
            let all_read_only = validated
                .iter()
                .all(|(name, _)| is_read_only_redis_cmd(name));
            if all_read_only && !is_cluster {
                let mut conn = self.get_conn().await?;
                let mut pipe = redis_rs::pipe();
                for (name, args) in &validated {
                    let mut cmd = redis_rs::cmd(name);
                    for arg in &args[1..] {
                        cmd.arg(arg);
                    }
                    pipe.add_command(cmd);
                }
                let values: Vec<redis_rs::Value> =
                    pipe.query_async(&mut conn).await.map_err(|e| {
                        AdapterError::Query(tf!(
                            "Redis 批量命令执行失败: {e}",
                            "Redis batch execution failed: {e}"
                        ))
                    })?;
                for ((_, args), val) in validated.iter().zip(values.iter()) {
                    let cmd_str = args.join(" ");
                    let res_str = redis_value_to_json(val).to_string();
                    rows.push_row_iter([Some(cmd_str), Some(res_str)]);
                }
            } else {
                // Execute sequentially (and with cluster redirect handling) so writes stop on
                // first error and Cluster multi-slot commands follow MOVED/ASK redirects.
                for (name, args) in &validated {
                    let val = self
                        .query_with_cluster_redirect(name, &args[1..])
                        .await?;
                    let cmd_str = args.join(" ");
                    let res_str = redis_value_to_json(&val).to_string();
                    rows.push_row_iter([Some(cmd_str), Some(res_str)]);
                }
            }
            let count = rows.len() as u64;
            let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
            return Ok(QueryResult {
                columns: vec!["command".into(), "result".into()],
                column_types: vec!["TEXT".into(), "JSON".into()],
                rows,
                affected_rows: count,
                elapsed_ms,
                message: tf!(
                    "✓ 已依次执行 {count} 条 Redis 命令 ({elapsed_ms:.1} ms)",
                    "✓ Executed {count} Redis commands ({elapsed_ms:.1} ms)"
                ),
            });
        }
        let val: Value = serde_json::from_str(effective_json).map_err(|e| {
            AdapterError::Query(tf!("JSON 解析失败：{e}", "Failed to parse JSON: {e}"))
        })?;
        if let Some(cmd) = val.get("command").and_then(Value::as_array) {
            return self.run_command(cmd, read_only_override, start).await;
        }
        if let Some(cmds) = val.get("commands").and_then(Value::as_array) {
            return self.run_transaction(cmds, read_only_override, start).await;
        }
        let spec = parse_doc_query_spec(trimmed)?;
        let entries = self
            .scan_key_entries(
                &spec.collection,
                &spec.filter,
                spec.sort_col.as_deref(),
                spec.offset,
                spec.limit,
            )
            .await?;
        let count = entries.len() as u64;
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        let rows = entries
            .into_iter()
            .map(|(k, ty, preview, ttl)| vec![Some(k), Some(ty), Some(preview), Some(ttl.to_string())])
            .collect();
        Ok(QueryResult {
            columns: vec![
                "key".to_string(),
                "type".to_string(),
                "value".to_string(),
                "ttl".to_string(),
            ],
            column_types: vec![
                "REDIS_KEY".to_string(),
                "REDIS_TYPE".to_string(),
                "REDIS_VALUE".to_string(),
                "REDIS_TTL".to_string(),
            ],
            rows,
            affected_rows: count,
            elapsed_ms,
            message: tf!(
                "✓ 返回 {count} 条记录 ({elapsed_ms:.1} ms)",
                "✓ Returned {count} records ({elapsed_ms:.1} ms)"
            ),
        })
    }

    async fn explain_sql(&self, _: &str) -> AdapterResult<ExplainPlan> {
        Err(AdapterError::Query(
            tr(
                "Redis / Valkey 不支持 EXPLAIN",
                "Redis / Valkey does not support EXPLAIN",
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
        let start = Instant::now();
        let mut conn = self.get_conn().await?;
        let mut pipe = redis_rs::pipe();
        pipe.ignore_errors().cmd("INFO").cmd("CLIENT").arg("LIST");
        let (info_res, clients_res): (redis_rs::RedisResult<String>, redis_rs::RedisResult<String>) =
            pipe.query_async(&mut conn).await.map_err(|e| {
                AdapterError::Query(tf!(
                    "获取 Redis INFO 失败: {e}",
                    "Failed to fetch Redis INFO: {e}"
                ))
            })?;
        let info_text = info_res.map_err(|e| {
            AdapterError::Query(tf!(
                "获取 Redis INFO 失败: {e}",
                "Failed to fetch Redis INFO: {e}"
            ))
        })?;
        let clients_text = clients_res.unwrap_or_default();
        let rtt_ms = start.elapsed().as_secs_f64() * 1000.0;
        let (metrics, id_map) = parse_redis_metrics(&info_text, &clients_text, rtt_ms);
        if let Ok(mut guard) = self.client_id_map.lock() {
            *guard = id_map;
        }
        Ok(metrics)
    }

    async fn cancel_session(&self, pid: i32, terminate: bool) -> AdapterResult<bool> {
        if self.config.read_only {
            return Err(AdapterError::ReadOnlyViolation);
        }
        if !terminate {
            return Err(AdapterError::Query(
                tr(
                    "Redis / Valkey 仅支持断开客户端连接，请使用“断开”操作",
                    "Redis / Valkey only supports disconnecting clients; use the Disconnect action",
                )
                .into(),
            ));
        }
        let real_id: u64 = self
            .client_id_map
            .lock()
            .ok()
            .and_then(|m| m.get(&pid).copied())
            .unwrap_or(pid.max(0) as u64);
        let mut conn = self.get_conn().await?;
        let killed: i64 = redis_rs::cmd("CLIENT")
            .arg("KILL")
            .arg("ID")
            .arg(real_id)
            .query_async(&mut conn)
            .await
            .map_err(|e| {
                AdapterError::Query(tf!(
                    "终止客户端连接失败: {e}",
                    "Failed to disconnect client: {e}"
                ))
            })?;
        Ok(killed > 0)
    }

    async fn switch_database(&self, database: &str) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
        crate::switch_database_via_factory(self, database)
    }
}


pub use velodb_core::sql_dialect::{parse_redis_cli_commands, strip_redis_leading_comments};

mod metrics;
use metrics::parse_redis_metrics;

#[cfg(test)]
mod tests;
