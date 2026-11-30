use super::plist_fields::{enabled, scalar, text};
use super::{driver, file_config, server_config, ssl_mode, ConnectionConfig, Entry, SslMode};
use anyhow::{ensure, Context, Result};
use plist::{Dictionary, Value};
use std::path::Path;

pub(super) fn read(path: &Path) -> Result<Vec<Entry>> {
    let root = Value::from_file(path).context("无法读取 TablePlus 本地连接资料库")?;
    let list = root.as_array().context("TablePlus 连接列表格式无效")?;
    Ok(list
        .iter()
        .map(|value| {
            let Some(fields) = value.as_dictionary() else {
                return Entry::new("", Err(anyhow::anyhow!("连接记录格式无效")));
            };
            Entry::new(text(fields, "ConnectionName"), connection(fields))
        })
        .collect())
}

fn connection(fields: &Dictionary) -> Result<ConnectionConfig> {
    let kind = driver(text(fields, "Driver"))?;
    ensure!(
        !enabled(fields, "isOverSSH"),
        "通过 SSH 隧道连接，请手动配置"
    );
    ensure!(
        !["isUseSocket", "isSocket"]
            .iter()
            .any(|key| enabled(fields, key)),
        "使用 Unix 套接字，请手动配置"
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
        .context("缺少本地数据库文件的绝对路径")?;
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
            "请手动配置此连接的 TLS 证书"
        );
        let tls_key = if fields.contains_key("TLSMode") {
            "TLSMode"
        } else {
            "tLSMode"
        };
        config.ssl_mode = match scalar(fields, tls_key)?.as_str() {
            "" | "0" => SslMode::Prefer,
            value => ssl_mode(value).context("请手动配置此连接的 TablePlus TLS 模式")?,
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
