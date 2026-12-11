use super::{driver, file_config, server_config, ssl_mode, ConnectionConfig, Entry, SslMode};
use velodeck_core::i18n::tr;
use anyhow::{ensure, Context, Result};
use plist::{Dictionary, Value};
use std::path::Path;

pub(super) fn read(path: &Path) -> Result<Vec<Entry>> {
    let plist = Value::from_file(path).context(tr(
        "无法读取 Navicat 连接资料库",
        "Failed to read Navicat connection store",
    ))?;
    let edition = path
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.split_once("NavicatFor"))
        .map_or("", |(_, kind)| kind);
    let mut entries = Vec::new();
    collect(&plist, edition, "", &mut entries);
    Ok(entries)
}

const HOST: &[&str] = &[
    "host",
    "hostname",
    "serverhost",
    "server",
    "address",
    "serveraddress",
];
const FILE: &[&str] = &["databasefilename", "databasefile", "dbfilename", "filepath"];

fn get<'a>(dict: &'a Dictionary, names: &[&str]) -> Option<&'a Value> {
    names.iter().find_map(|name| {
        dict.iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, v)| v)
    })
}

fn text<'a>(dict: &'a Dictionary, names: &[&str]) -> &'a str {
    get(dict, names)
        .and_then(Value::as_string)
        .unwrap_or_default()
}

fn flag(v: &Value) -> bool {
    v.as_boolean().unwrap_or_else(|| {
        v.as_signed_integer().is_some_and(|n| n != 0)
            || v.as_string()
                .is_some_and(|s| s.eq_ignore_ascii_case("true") || s == "1")
    })
}

fn collect(value: &Value, parent_kind: &str, key: &str, out: &mut Vec<Entry>) {
    if let Some(values) = value.as_array() {
        for v in values {
            collect(v, parent_kind, key, out);
        }
        return;
    }
    let Some(dict) = value.as_dictionary() else {
        return;
    };
    let kind = text(
        dict,
        &["conntype", "databasetype", "dbtype", "driver", "type"],
    );
    if get(dict, HOST).is_some_and(|v| v.as_string().is_some())
        || get(dict, FILE).is_some()
        || (!kind.is_empty() && get(dict, &["connectionname"]).is_some())
    {
        let name = text(dict, &["connectionname", "name", "displayname", "title"]);
        let config = connection(dict, if kind.is_empty() { parent_kind } else { kind });
        out.push(Entry::new(if name.is_empty() { key } else { name }, config));
        return;
    }
    let kind = if driver(key).is_ok() {
        key
    } else {
        parent_kind
    };
    for (child, value) in dict {
        if !child.to_ascii_lowercase().ends_with("_param") {
            collect(value, kind, child, out);
        }
    }
}

fn connection(dict: &Dictionary, kind: &str) -> Result<ConnectionConfig> {
    let kind = driver(kind)?;
    for (options, toggles) in [
        ("ssh_param", &["ssh", "usessh", "usesshtunnel"][..]),
        ("http_param", &["http", "usehttp", "usehttptunnel"][..]),
        ("ssl_param", &["ssl", "usessl"][..]),
    ] {
        let nested = get(dict, &[options]).and_then(Value::as_dictionary);
        if let Some(nested) = nested {
            // Some versions keep unused parameter dictionaries in every profile.
            let enabled = get(dict, toggles)
                .or_else(|| get(nested, &["enabled", "use", "enable"]))
                .or_else(|| get(nested, toggles));
            let configured =
                !text(nested, &["host", "url", "clientcert", "cacert", "sslmode"]).is_empty();
            ensure!(
                !enabled.map_or(configured, flag),
                tr(
                    "请手动配置此连接的隧道或 TLS 参数",
                    "Please manually configure tunnel or TLS parameters for this connection",
                )
            );
        }
    }
    ensure!(
        ![
            "ssh",
            "usessh",
            "usesshtunnel",
            "http",
            "usehttp",
            "usehttptunnel",
            "namedpipe",
            "sqliteencrypt",
            "sqliteencryption"
        ]
        .iter()
        .any(|key| get(dict, &[key]).is_some_and(flag)),
        tr(
            "此连接使用隧道、套接字或加密数据库，请手动配置",
            "This connection uses a tunnel, socket, or encrypted database; please configure manually",
        )
    );
    let mut config = if kind.is_file_based() {
        file_config(kind, text(dict, FILE), None)?
    } else {
        let port = match get(dict, &["port"]) {
            None => String::new(),
            Some(Value::String(s)) => s.clone(),
            Some(Value::Integer(n)) => n.to_string(),
            Some(_) => anyhow::bail!(tr("端口无效", "Invalid port")),
        };
        server_config(
            kind,
            text(dict, HOST),
            &port,
            text(
                dict,
                &[
                    "defaultdatabase",
                    "database",
                    "databasename",
                    "initialdatabase",
                ],
            ),
            text(dict, &["username", "user", "uid"]),
        )?
    };
    if let Some(ssl) = get(dict, &["ssl", "usessl"]) {
        if flag(ssl) {
            ensure!(
                ["ssl_clientcert", "ssl_cacert", "ssl_clientkey"]
                    .iter()
                    .all(|key| text(dict, &[key]).is_empty()),
                tr(
                    "请手动配置此连接的 TLS 证书",
                    "Please manually configure TLS certificates for this connection",
                )
            );
            let mode = text(dict, &["ssl_pgsslmode", "sslmode"]);
            config.ssl_mode = if mode.is_empty() {
                SslMode::Require
            } else {
                ssl_mode(mode)?
            };
        } else {
            config.ssl_mode = SslMode::Disable;
        }
    }
    config.read_only = get(dict, &["readonly", "read-only"]).is_some_and(flag);
    Ok(config)
}
