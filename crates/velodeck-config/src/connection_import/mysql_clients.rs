use super::{
    plist_fields::{enabled, scalar, text},
    server_config, ConnectionConfig, DbDriver, Entry, SslMode,
};
use velodeck_core::i18n::tr;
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
    let doc = Document::parse(xml).context(tr(
        "无法读取 MySQL Workbench 连接列表",
        "Failed to parse MySQL Workbench connection list",
    ))?;
    let list = doc
        .root_element()
        .children()
        .find(|n| n.attribute("content-struct-name") == Some("db.mgmt.Connection"))
        .context(tr(
            "未找到 Workbench 的连接列表",
            "MySQL Workbench connection list not found",
        ))?;
    Ok(list
        .children()
        .filter(|n| n.is_element())
        .map(|node| Entry::new(field(node, "name"), workbench_connection(node)))
        .collect())
}

fn workbench_connection(node: Node<'_, '_>) -> Result<ConnectionConfig> {
    ensure!(
        field(node, "driver") == "com.mysql.rdbms.mysql.driver.native",
        tr(
            "仅支持标准 MySQL TCP/IP 连接，其他连接方式请手动配置",
            "Only standard MySQL TCP/IP connections are supported; please configure others manually",
        )
    );
    let values = node
        .children()
        .find(|n| n.attribute("key") == Some("parameterValues"))
        .context(tr(
            "缺少 Workbench 连接参数",
            "Missing MySQL Workbench connection parameters",
        ))?;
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
        _ => bail!(tr(
            "请手动配置此 SSL 校验模式",
            "Please manually configure this SSL verification mode",
        )),
    };
    if cfg.ssl_mode != SslMode::Disable {
        ensure!(
            ["sslKey", "sslCert", "sslCA", "sslCAPath", "sslCipher"]
                .iter()
                .all(|key| get(key).is_empty()),
            tr(
                "请手动配置此连接的 TLS 证书或密码套件",
                "Please manually configure TLS certificates or cipher suites for this connection",
            )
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
        tr(
            "含有需要手动配置的驱动参数",
            "Contains driver parameters that require manual configuration",
        )
    );
    Ok(cfg)
}

pub(super) fn sequel(path: &Path, default_tls: SslMode) -> Result<Vec<Entry>> {
    let plist = Value::from_file(path)
        .context(tr("无法读取本地收藏列表", "Failed to read local favorites list"))?;
    let favorites = plist
        .as_dictionary()
        .and_then(|d| d.get("Favorites Root"))
        .and_then(Value::as_dictionary)
        .and_then(|d| d.get("Children"))
        .and_then(Value::as_array)
        .context(tr("收藏列表格式无效", "Invalid favorites list format"))?;
    let mut pending: Vec<_> = favorites.iter().collect();
    let mut entries = Vec::new();
    while let Some(node) = pending.pop() {
        let Some(d) = node.as_dictionary() else {
            entries.push(Entry::new(
                "",
                Err(anyhow!(tr("收藏记录格式无效", "Invalid favorite entry format"))),
            ));
            continue;
        };
        if let Some(group) = d.get("Children") {
            match group.as_array() {
                Some(children) => pending.extend(children),
                None => entries.push(Entry::new(
                    text(d, "Name"),
                    Err(anyhow!(tr("收藏夹格式无效", "Invalid favorites folder format"))),
                )),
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
        "1" => bail!(tr("使用 Unix 套接字，请手动配置", "Uses Unix socket; please configure manually")),
        "2" => bail!(tr("通过 SSH 隧道连接，请手动配置", "Connects via SSH tunnel; please configure manually")),
        _ => bail!(tr("请手动配置此连接方式", "Please manually configure this connection type")),
    }
    ensure!(
        !enabled(d, "useAWSIAMAuth") && !enabled(d, "enableClearTextPlugin"),
        tr(
            "请手动配置此连接的认证方式",
            "Please manually configure authentication for this connection",
        )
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
            tr(
                "请手动配置此连接的 TLS 证书",
                "Please manually configure TLS certificates for this connection",
            )
        );
        SslMode::Require
    } else {
        default_tls
    };
    Ok(cfg)
}
