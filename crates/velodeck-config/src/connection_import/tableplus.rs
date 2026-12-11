use super::plist_fields::{enabled, scalar, text};
use super::{driver, file_config, server_config, ssl_mode, ConnectionConfig, Entry, SslMode};
use velodeck_core::i18n::tr;
use anyhow::{ensure, Context, Result};
use plist::{Dictionary, Value};
use std::path::Path;

pub(super) fn read(path: &Path) -> Result<Vec<Entry>> {
    let root = Value::from_file(path).context(tr(
        "无法读取 TablePlus 本地连接资料库",
        "Failed to read TablePlus local connection store",
    ))?;
    let list = root.as_array().context(tr(
        "TablePlus 连接列表格式无效",
        "Invalid TablePlus connection list format",
    ))?;
    Ok(list
        .iter()
        .map(|value| {
            let Some(fields) = value.as_dictionary() else {
                return Entry::new(
                    "",
                    Err(anyhow::anyhow!(tr(
                        "连接记录格式无效",
                        "Invalid connection record format",
                    ))),
                );
            };
            Entry::new(text(fields, "ConnectionName"), connection(fields))
        })
        .collect())
}

fn connection(fields: &Dictionary) -> Result<ConnectionConfig> {
    let kind = driver(text(fields, "Driver"))?;
    ensure!(
        !enabled(fields, "isOverSSH"),
        tr(
            "通过 SSH 隧道连接，请手动配置",
            "Connects via SSH tunnel; please configure manually",
        )
    );
    ensure!(
        !["isUseSocket", "isSocket"]
            .iter()
            .any(|key| enabled(fields, key)),
        tr(
            "使用 Unix 套接字，请手动配置",
            "Uses Unix socket; please configure manually",
        )
    );
    let mut cfg = if kind.is_file_based() {
        let path = [
            "DatabasePath",
            "DatabaseHost",
            "DatabaseName",
            "ServerAddress",
        ]
        .into_iter()
        .map(|k| text(fields, k))
        .find(|p| Path::new(p).is_absolute())
        .context(tr(
            "缺少本地数据库文件的绝对路径",
            "Missing absolute path to local database file",
        ))?;
        file_config(kind, path, None)?
    } else {
        let mut config = server_config(
            kind,
            text(fields, "DatabaseHost"),
            &scalar(fields, "DatabasePort")?,
            text(fields, "DatabaseName"),
            text(fields, "DatabaseUser"),
        )?;
        ensure!(
            ![
                "TLSKey",
                "TLSCert",
                "TLSCACert",
                "TLSKeyPath",
                "TLSCertPath",
                "TLSCAPath"
            ]
            .iter()
            .any(|k| !text(fields, k).is_empty()),
            tr(
                "请手动配置此连接的 TLS 证书",
                "Please manually configure TLS certificates for this connection",
            )
        );
        let tls_key = if fields.contains_key("TLSMode") {
            "TLSMode"
        } else {
            "tLSMode"
        };
        config.ssl_mode = match scalar(fields, tls_key)?.as_str() {
            "" | "0" => SslMode::Prefer,
            value => ssl_mode(value).context(tr(
                "请手动配置此连接的 TablePlus TLS 模式",
                "Please manually configure TablePlus TLS mode for this connection",
            ))?,
        };
        config
    };
    cfg.read_only = enabled(fields, "isReadOnly") || enabled(fields, "ReadOnly");
    let tag = ["Enviroment", "Environment"]
        .into_iter()
        .map(|k| text(fields, k))
        .find(|s| !s.is_empty());
    if let Some(tag) = tag {
        cfg.label = tag.to_owned();
        cfg.env = match tag.to_ascii_lowercase().as_str() {
            "production" | "prod" => "prod",
            "staging" => "staging",
            "local" => "local",
            _ => "custom",
        }
        .to_owned();
    }
    Ok(cfg)
}
