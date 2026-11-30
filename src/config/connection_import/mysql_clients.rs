use super::{
    plist_fields::{enabled, scalar, text},
    server_config, ConnectionConfig, DbDriver, Entry, SslMode,
};
use anyhow::{anyhow, bail, ensure, Context, Result};
use plist::{Dictionary, Value};
use roxmltree::{Document, Node};
use std::path::Path;

fn field<'a>(parent: Node<'a, '_>, key: &str) -> &'a str {
    parent
        .children()
        .find(|n| n.attribute("key") == Some(key))
        .and_then(|n| n.text())
        .unwrap_or_default()
}

pub(super) fn workbench(xml: &str) -> Result<Vec<Entry>> {
    let doc = Document::parse(xml).context("无法读取 MySQL Workbench 连接列表")?;
    let list = doc
        .root_element()
        .children()
        .find(|n| n.attribute("content-struct-name") == Some("db.mgmt.Connection"))
        .context("未找到 Workbench 的连接列表")?;
    Ok(list
        .children()
        .filter(|n| n.is_element())
        .map(|node| Entry::new(field(node, "name"), workbench_connection(node)))
        .collect())
}

fn workbench_connection(node: Node<'_, '_>) -> Result<ConnectionConfig> {
    ensure!(
        field(node, "driver") == "com.mysql.rdbms.mysql.driver.native",
        "仅支持标准 MySQL TCP/IP 连接，其他连接方式请手动配置"
    );
    let values = node
        .children()
        .find(|n| n.attribute("key") == Some("parameterValues"))
        .context("缺少 Workbench 连接参数")?;
    let get = |key: &str| field(values, key);
    let mut cfg = server_config(
        DbDriver::Mysql,
        if get("hostName").is_empty() {
            get("host")
        } else {
            get("hostName")
        },
        get("port"),
        get("schema"),
        if get("userName").is_empty() {
            get("username")
        } else {
            get("userName")
        },
    )?;
    cfg.ssl_mode = match get("useSSL") {
        "" | "0" => SslMode::Disable,
        "1" => SslMode::Prefer,
        "2" => SslMode::Require,
        "4" => SslMode::VerifyFull,
        _ => bail!("请手动配置此 SSL 校验模式"),
    };
    if cfg.ssl_mode != SslMode::Disable {
        ensure!(
            ["sslKey", "sslCert", "sslCA", "sslCAPath", "sslCipher"]
                .iter()
                .all(|key| get(key).is_empty()),
            "请手动配置此连接的 TLS 证书或密码套件"
        );
    }
    ensure!(
        [
            "SQL_MODE",
            "useAnsiQuotes",
            "others",
            "$others",
            "OPT_DEFAULT_AUTH",
            "OPT_PLUGIN_DIR",
            "OPT_ENABLE_CLEARTEXT_PLUGIN"
        ]
        .iter()
        .all(|key| matches!(get(key), "" | "0")),
        "含有需要手动配置的驱动参数"
    );
    Ok(cfg)
}

pub(super) fn sequel(path: &Path, default_tls: SslMode) -> Result<Vec<Entry>> {
    let plist = Value::from_file(path).context("无法读取本地收藏列表")?;
    let favorites = plist
        .as_dictionary()
        .and_then(|d| d.get("Favorites Root"))
        .and_then(Value::as_dictionary)
        .and_then(|d| d.get("Children"))
        .and_then(Value::as_array)
        .context("收藏列表格式无效")?;
    let mut pending: Vec<_> = favorites.iter().collect();
    let mut entries = Vec::new();
    while let Some(node) = pending.pop() {
        let Some(d) = node.as_dictionary() else {
            entries.push(Entry::new("", Err(anyhow!("收藏记录格式无效"))));
            continue;
        };
        if let Some(group) = d.get("Children") {
            match group.as_array() {
                Some(children) => pending.extend(children),
                None => entries.push(Entry::new(text(d, "Name"), Err(anyhow!("收藏夹格式无效")))),
            }
        } else {
            entries.push(Entry::new(
                text(d, "name"),
                sequel_connection(d, default_tls),
            ));
        }
    }
    Ok(entries)
}

fn sequel_connection(d: &Dictionary, default_tls: SslMode) -> Result<ConnectionConfig> {
    match scalar(d, "type")?.as_str() {
        "0" => {}
        "1" => bail!("使用 Unix 套接字，请手动配置"),
        "2" => bail!("通过 SSH 隧道连接，请手动配置"),
        _ => bail!("请手动配置此连接方式"),
    }
    ensure!(
        !enabled(d, "useAWSIAMAuth") && !enabled(d, "enableClearTextPlugin"),
        "请手动配置此连接的认证方式"
    );
    let mut cfg = server_config(
        DbDriver::Mysql,
        text(d, "host"),
        &scalar(d, "port")?,
        text(d, "database"),
        text(d, "user"),
    )?;
    cfg.ssl_mode = if enabled(d, "useSSL") {
        ensure!(
            [
                "sslKeyFileLocationEnabled",
                "sslCertificateFileLocationEnabled",
                "sslCACertFileLocationEnabled"
            ]
            .iter()
            .all(|key| !enabled(d, key)),
            "请手动配置此连接的 TLS 证书"
        );
        SslMode::Require
    } else {
        default_tls
    };
    Ok(cfg)
}
