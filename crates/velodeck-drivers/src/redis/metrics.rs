use super::*;

pub(super) fn parse_redis_metrics(
    info_text: &str,
    clients_text: &str,
    rtt_ms: f64,
) -> (ServerMetrics, std::collections::HashMap<i32, u64>) {
    let mut kv = std::collections::HashMap::<&str, &str>::new();
    let mut top_tables = Vec::new();
    for line in info_text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            kv.insert(k, v);
            if k.starts_with("db")
                && !k[2..].is_empty()
                && k[2..].chars().all(|c| c.is_ascii_digit())
            {
                top_tables.push(TableStorageInfo {
                    schema: "keyspace".to_string(),
                    name: k.to_string(),
                    total_size: v.to_string(),
                    data_size: "-".to_string(),
                    index_size: "-".to_string(),
                });
            }
        }
    }

    let get_i64 = |key: &str| -> i64 {
        kv.get(key)
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0)
    };
    let connected_clients = get_i64("connected_clients");
    let raw_max = get_i64("maxclients");
    let maxclients = if raw_max > 0 { raw_max } else { 10_000 };
    let hits = get_i64("keyspace_hits");
    let misses = get_i64("keyspace_misses");
    let cache_hit_ratio = if hits + misses > 0 {
        (hits as f64 / (hits + misses) as f64) * 100.0
    } else {
        100.0
    };
    let ops_per_sec = get_i64("instantaneous_ops_per_sec");
    let used_memory = kv
        .get("used_memory_human")
        .copied()
        .unwrap_or("-")
        .to_string();

    let mut sessions = Vec::new();
    let mut id_map = std::collections::HashMap::new();
    let mut active_count = 0_i64;
    let mut idle_count = 0_i64;
    for (idx, line) in clients_text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut raw_id = 0_u64;
        let mut addr = String::new();
        let mut name = String::new();
        let mut age = "0".to_string();
        let mut idle = "0".to_string();
        let mut cmd = String::new();
        for part in line.split_whitespace() {
            if let Some((k, v)) = part.split_once('=') {
                match k {
                    "id" => raw_id = v.parse().unwrap_or(0),
                    "addr" => addr = v.to_string(),
                    "name" => name = v.to_string(),
                    "age" => age = v.to_string(),
                    "idle" => idle = v.to_string(),
                    "cmd" => cmd = v.to_string(),
                    _ => {}
                }
            }
        }
        let display_pid = i32::try_from(raw_id)
            .ok()
            .filter(|&p| p > 0 && !id_map.contains_key(&p))
            .unwrap_or_else(|| {
                let mut candidate = ((raw_id % (i32::MAX as u64 - 1)) as i32).max(1);
                while id_map.contains_key(&candidate) {
                    candidate = candidate.saturating_add(1).max((idx + 1) as i32);
                }
                candidate
            });
        id_map.insert(display_pid, raw_id);
        let is_idle = idle != "0" || cmd.eq_ignore_ascii_case("NULL");
        if is_idle {
            idle_count += 1;
        } else {
            active_count += 1;
        }
        sessions.push(SessionInfo {
            pid: display_pid,
            username: if name.is_empty() { addr } else { format!("{name} ({addr})") },
            state: if is_idle { "idle".into() } else { "active".into() },
            duration: format!("{age}s"),
            query: if cmd.is_empty() { "-".into() } else { cmd },
        });
    }

    (
        ServerMetrics {
            active_connections: connected_clients,
            max_connections: maxclients,
            active_count,
            idle_count,
            waiting_count: get_i64("blocked_clients"),
            cache_hit_ratio,
            db_size: used_memory,
            data_size: "-".into(),
            index_size: "-".into(),
            tps: ops_per_sec,
            avg_latency_ms: rtt_ms,
            sessions,
            top_tables,
        },
        id_map,
    )
}
