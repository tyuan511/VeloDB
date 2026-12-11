use super::*;
use roxmltree::Document;
use serde_json::Value;
use std::collections::HashMap;

pub(super) fn dbeaver(text: &str, project: Option<&Path>) -> Result<Vec<Entry>> {
    let data: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .context(tr("DBeaver JSON 格式无效", "Invalid DBeaver JSON format"))?;
    let connections = data["connections"].as_object().context(tr(
        "配置中缺少 DBeaver 连接列表",
        "Missing DBeaver connections list in configuration",
    ))?;
    Ok(connections
        .values()
        .map(|entry| {
            let name = entry["name"].as_str().unwrap_or_default();
            Entry::new(name, dbeaver_entry(entry, project))
        })
        .collect())
}

fn dbeaver_entry(entry: &Value, project: Option<&Path>) -> Result<ConnectionConfig> {
    let c = &entry["configuration"];
    ensure!(
        c.is_object(),
        tr("缺少连接配置", "Missing connection configuration")
    );
    let field = |key: &str| c[key].as_str().unwrap_or_default();
    let handlers = c["handlers"].as_object();
    ensure!(
        field("config-profile").is_empty()
            && !handlers.is_some_and(|h| h.values().any(|v| v["enabled"] != false)),
        tr(
            "请手动配置此连接的网络或隧道设置",
            "Please manually configure network or tunnel settings for this connection",
        )
    );
    ensure!(
        matches!(field("auth-model"), "" | "native"),
        tr(
            "请手动配置此身份验证方式",
            "Please manually configure this authentication method",
        )
    );
    let user = c["auth-properties"]["user"]
        .as_str()
        .or(c["user"].as_str())
        .or(entry["user"].as_str())
        .unwrap_or_default();
    let mut cfg = if !field("url").is_empty() {
        jdbc(field("url"), user, project)?
    } else {
        let id = entry["driver"].as_str().unwrap_or_default();
        let kind =
            driver(id).or_else(|_| driver(entry["provider"].as_str().unwrap_or_default()))?;
        if kind.is_file_based() {
            file_config(kind, field("database"), project)?
        } else {
            let port = match &c["port"] {
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                Value::Number(n) => n.to_string(),
                _ => bail!(tr("端口无效", "Invalid port")),
            };
            server_config(kind, field("host"), &port, field("database"), user)?
        }
    };
    if let Some(props) = c["properties"].as_object() {
        for (key, value) in props {
            let v = value
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| value.to_string());
            apply_property(&mut cfg, key, &v)?;
        }
    }
    cfg.read_only |= entry["read-only"] == true;
    if field("type") == "prod" {
        cfg.env = "prod".into();
        cfg.label = "生产".into();
        cfg.color = "#ef4444".into();
    }
    Ok(cfg)
}

pub(super) fn datagrip(
    text: &str,
    local: Option<&str>,
    project: Option<&Path>,
) -> Result<Vec<Entry>> {
    let doc = Document::parse(text.trim_start_matches('\u{feff}')).context(tr(
        "DataGrip 数据源 XML 格式无效",
        "Invalid DataGrip data sources XML format",
    ))?;
    let local_doc = local
        .map(|s| Document::parse(s.trim_start_matches('\u{feff}')))
        .transpose()
        .context(tr(
            "DataGrip 本地设置 XML 格式无效",
            "Invalid DataGrip local settings XML format",
        ))?;
    let local_sources: HashMap<_, _> = local_doc
        .iter()
        .flat_map(|doc| doc.descendants())
        .filter(|n| n.has_tag_name("data-source"))
        .filter_map(|n| Some((n.attribute("uuid")?, n)))
        .collect();
    let nodes: Vec<_> = doc
        .descendants()
        .filter(|n| n.has_tag_name("data-source"))
        .collect();
    ensure!(
        !nodes.is_empty()
            || doc.descendants().any(|n| n.has_tag_name("data-sources")
                || n.attribute("name") == Some("DataSourceManagerImpl")),
        tr(
            "配置中缺少 DataGrip 数据源列表",
            "Missing DataGrip data sources list in configuration",
        )
    );
    Ok(nodes
        .into_iter()
        .map(|node| {
            let local = node
                .attribute("uuid")
                .and_then(|id| local_sources.get(id))
                .copied();
            Entry::new(
                node.attribute("name").unwrap_or_default(),
                datagrip_entry(node, local, project),
            )
        })
        .collect())
}

fn datagrip_entry(
    node: Node<'_, '_>,
    local: Option<Node<'_, '_>>,
    project: Option<&Path>,
) -> Result<ConnectionConfig> {
    let user = local
        .map(|n| child_text(n, "user-name"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| child_text(node, "user-name"));
    let mut cfg = jdbc(child_text(node, "jdbc-url"), user, project)?;
    for n in std::iter::once(node).chain(local) {
        for setting in n.children().filter(Node::is_element) {
            let tag = setting.tag_name().name();
            if (tag.starts_with("ssh-") || tag.starts_with("ssl-") || tag.contains("tunnel"))
                && setting.attribute("enabled") != Some("false")
                && setting.text() != Some("false")
            {
                bail!(tr(
                    "请手动配置此连接的 SSH 或 SSL 设置",
                    "Please manually configure SSH or SSL settings for this connection",
                ));
            }
            if tag == "read-only" {
                cfg.read_only |= setting.text() != Some("false");
            }
            if tag == "jdbc-additional-properties" {
                for p in setting.children().filter(Node::is_element) {
                    apply_property(
                        &mut cfg,
                        p.attribute("name").unwrap_or_default(),
                        p.attribute("value").or(p.text()).unwrap_or_default(),
                    )?;
                }
            }
        }
        cfg.read_only |= n.attribute("read-only") == Some("true");
    }
    Ok(cfg)
}
