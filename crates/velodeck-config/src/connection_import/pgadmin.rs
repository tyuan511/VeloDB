use super::{server_config, ssl_mode, ConnectionConfig, DbDriver, Entry};
use velodeck_core::i18n::tr;
use velodeck_core::tf;
use anyhow::{bail, ensure, Context, Result};
use rusqlite::{Connection, OpenFlags, Row};
use serde_json::Value;
use std::{collections::HashSet, path::Path};

pub(super) fn read(path: &Path) -> Result<Vec<Entry>> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).context(tr(
        "无法打开 pgAdmin 4 本地配置库",
        "Failed to open pgAdmin 4 local configuration database",
    ))?;
    let mut schema = db.prepare("SELECT name FROM pragma_table_info('server')")?;
    let columns = schema
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    ensure!(
        [
            "name",
            "host",
            "port",
            "username",
            "maintenance_db",
            "user_id"
        ]
        .iter()
        .all(|key| columns.contains(*key)),
        tr(
            "无法识别 pgAdmin 4 的服务器列表格式",
            "Unrecognized pgAdmin 4 server list schema",
        )
    );

    // Older pgAdmin versions stored libpq options as individual columns.
    // Generate the query from fixed column names so it works with either schema.
    let optional = |col: &str, default: &str| {
        if columns.contains(col) {
            format!("COALESCE(s.{col}, {default})")
        } else {
            default.to_owned()
        }
    };
    let mut guards = Vec::new();
    for (keys, reason) in [
        (
            &["use_ssh_tunnel"][..],
            tr(
                "通过 SSH 隧道连接，请手动配置",
                "Connects via SSH tunnel; please configure manually",
            ),
        ),
        (
            &["kerberos_conn", "passexec_cmd", "service", "passfile"][..],
            tr(
                "请手动配置此连接的认证方式或 PostgreSQL 服务",
                "Please manually configure authentication or PostgreSQL service for this connection",
            ),
        ),
        (
            &["role", "hostaddr", "post_connection_sql"][..],
            tr(
                "含有需要手动配置的角色、主机地址或连接初始化设置",
                "Contains role, hostaddr, or post-connection settings that require manual setup",
            ),
        ),
        (
            &["sslcert", "sslkey", "sslrootcert", "sslcrl"][..],
            tr(
                "请手动配置此连接的 TLS 证书",
                "Please manually configure TLS certificates for this connection",
            ),
        ),
    ] {
        for &key in keys {
            if columns.contains(key) {
                let inactive = if matches!(key, "use_ssh_tunnel" | "kerberos_conn") {
                    "0"
                } else {
                    "''"
                };
                guards.push(format!("WHEN s.{key} <> {inactive} THEN '{reason}'"));
            }
        }
    }
    if columns.contains("passexec_name") {
        let auth_reason = tr(
            "请手动配置此连接的认证方式",
            "Please manually configure authentication for this connection",
        );
        guards.push(format!(
            "WHEN s.passexec_name NOT IN ('', '__none__') THEN '{auth_reason}'"
        ));
    }
    let guard = if guards.is_empty() {
        "''".to_owned()
    } else {
        format!("CASE {} ELSE '' END", guards.join(" "))
    };
    let sql = format!(
        "SELECT s.name, s.host, s.port, s.maintenance_db, s.username,
                {} AS ssl_mode, {} AS params, {guard} AS reason
           FROM server s JOIN user u ON s.user_id = u.id
          WHERE u.email = ?1 AND {} = 0",
        optional("ssl_mode", "'prefer'"),
        optional("connection_params", "'{}'"),
        optional("is_adhoc", "0"),
    );
    let mut stmt = db.prepare(&sql).context(tr(
        "无法读取 pgAdmin 4 桌面用户的连接",
        "Failed to read pgAdmin 4 desktop user connections",
    ))?;
    let mut rows = stmt.query(["pgadmin4@pgadmin.org"])?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next()? {
        let name = row.get::<_, String>("name").unwrap_or_default();
        entries.push(Entry::new(&name, connection(row)));
    }
    Ok(entries)
}

fn connection(row: &Row<'_>) -> Result<ConnectionConfig> {
    let reason = row.get::<_, String>("reason")?;
    ensure!(reason.is_empty(), "{reason}");
    let host = row.get::<_, Option<String>>("host")?.unwrap_or_default();
    let port = row.get::<_, i64>("port")?.to_string();
    let database = row
        .get::<_, Option<String>>("maintenance_db")?
        .unwrap_or_default();
    let user = row
        .get::<_, Option<String>>("username")?
        .unwrap_or_default();
    let mut cfg = server_config(DbDriver::Postgres, &host, &port, &database, &user)?;
    cfg.ssl_mode = ssl_mode(&row.get::<_, String>("ssl_mode")?)?;
    let params: Value = serde_json::from_str(&row.get::<_, String>("params")?).context(tr(
        "pgAdmin 连接参数格式无效",
        "Invalid pgAdmin connection parameters format",
    ))?;
    if !params.is_null() {
        for (key, value) in params.as_object().context(tr(
            "pgAdmin 连接参数格式无效",
            "Invalid pgAdmin connection parameters format",
        ))? {
            if value.is_null() || value.as_str() == Some("") {
                continue;
            }
            match key.as_str() {
                "sslmode" => {
                    cfg.ssl_mode = ssl_mode(
                        value
                            .as_str()
                            .context(tr("SSL 模式格式无效", "Invalid SSL mode format"))?,
                    )?
                }
                "connect_timeout" | "application_name" => {}
                "sslcompression"
                    if matches!(value.as_str(), Some("0"))
                        || value.as_i64() == Some(0)
                        || value.as_bool() == Some(false) => {}
                _ => bail!(tf!(
                    "含有需要手动配置的 PostgreSQL 参数：{key}",
                    "Contains PostgreSQL parameter requiring manual setup: {key}"
                )),
            }
        }
    }
    Ok(cfg)
}
