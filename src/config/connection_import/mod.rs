use crate::adapter::{ConnectionConfig, DbDriver, SslMode};
use crate::i18n::tr;
use anyhow::{anyhow, bail, ensure, Context, Result};
use roxmltree::Node;
use std::path::{Path, PathBuf};
use url::Url;

mod discovery;
mod mysql_clients;
mod navicat;
mod pgadmin;
mod plist_fields;
mod sources;
mod tableplus;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    DBeaver,
    DataGrip,
    Navicat,
    TablePlus,
    MySqlWorkbench,
    PgAdmin,
    SequelAce,
    SequelPro,
}

impl Source {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::DBeaver => "DBeaver",
            Self::DataGrip => "DataGrip / JetBrains",
            Self::Navicat => "Navicat",
            Self::TablePlus => "TablePlus",
            Self::MySqlWorkbench => "MySQL Workbench",
            Self::PgAdmin => "pgAdmin 4",
            Self::SequelAce => "Sequel Ace",
            Self::SequelPro => "Sequel Pro",
        }
    }

    fn read(self, path: &Path) -> Result<Vec<Entry>> {
        let parent = path.parent();
        match self {
            Self::Navicat => navicat::read(path),
            Self::TablePlus => tableplus::read(path),
            Self::MySqlWorkbench => mysql_clients::workbench(&read_text(path)?),
            Self::SequelAce => mysql_clients::sequel(path, SslMode::Prefer),
            Self::SequelPro => mysql_clients::sequel(path, SslMode::Disable),
            Self::PgAdmin => pgadmin::read(path),
            Self::DBeaver => sources::dbeaver(&read_text(path)?, project_dir(parent, ".dbeaver")),
            Self::DataGrip => {
                let data = read_text(path)?;
                let mut local = None;
                if path.file_name().is_some_and(|s| s == "dataSources.xml") {
                    let sibling = path.with_file_name("dataSources.local.xml");
                    match read_text(&sibling) {
                        Ok(text) => local = Some(text),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                        Err(e) => {
                            return Err(e).context(tr(
                                "无法读取 DataGrip 的本地连接设置",
                                "Failed to read DataGrip local connection settings",
                            ))
                        }
                    }
                }
                sources::datagrip(&data, local.as_deref(), project_dir(parent, ".idea"))
            }
        }
    }
}

fn project_dir<'a>(parent: Option<&'a Path>, folder: &str) -> Option<&'a Path> {
    parent
        .filter(|p| p.ends_with(folder))
        .and_then(Path::parent)
}

fn read_text(path: &Path) -> std::io::Result<String> {
    use std::io::{Error, ErrorKind};
    let data = std::fs::read(path)?;
    if data.starts_with(&[0xff, 0xfe]) || data.starts_with(&[0xfe, 0xff]) {
        let little = data[0] == 0xff;
        let words = data[2..].chunks_exact(2);
        if !words.remainder().is_empty() {
            return Err(Error::new(
                ErrorKind::InvalidData,
                tr("UTF-16 文件不完整", "Incomplete UTF-16 file"),
            ));
        }
        let words = words.map(|p| {
            if little {
                u16::from_le_bytes([p[0], p[1]])
            } else {
                u16::from_be_bytes([p[0], p[1]])
            }
        });
        return String::from_utf16(&words.collect::<Vec<_>>())
            .map_err(|e| Error::new(ErrorKind::InvalidData, e));
    }
    String::from_utf8(data).map_err(|e| Error::new(ErrorKind::InvalidData, e))
}

pub(crate) struct Entry {
    pub name: String,
    pub config: Result<ConnectionConfig, String>,
}

impl Entry {
    fn new(name: &str, result: Result<ConnectionConfig>) -> Self {
        let name = if name.trim().is_empty() {
            tr("未命名连接", "Untitled Connection")
        } else {
            name
        }
        .to_owned();
        let config = result
            .map(|mut c| {
                c.name = name.clone();
                c
            })
            .map_err(|e| e.to_string());
        Self { name, config }
    }
}

pub(crate) struct ImportChoice {
    pub config: ConnectionConfig,
    pub selected: bool,
}

pub(crate) fn import_choices(
    entries: Vec<Entry>,
    existing: &[ConnectionConfig],
) -> Vec<ImportChoice> {
    let mut choices: Vec<ImportChoice> = Vec::new();
    for config in entries.into_iter().filter_map(|entry| entry.config.ok()) {
        if existing
            .iter()
            .chain(choices.iter().map(|choice| &choice.config))
            .any(|other| same_connection(other, &config))
        {
            continue;
        }
        choices.push(ImportChoice {
            config,
            selected: false,
        });
    }
    choices
}

pub(crate) fn selected_connections(
    entries: &[ImportChoice],
    existing: &[ConnectionConfig],
) -> Vec<ConnectionConfig> {
    entries
        .iter()
        .filter(|e| e.selected)
        .map(|e| &e.config)
        .filter(|cfg| !existing.iter().any(|other| same_connection(other, cfg)))
        .cloned()
        .collect()
}

/// Refresh the saved list before merging so changes made while the preview was open survive.
pub(crate) fn save_selected(
    dir: &Path,
    entries: &[ImportChoice],
) -> Result<(Vec<ConnectionConfig>, usize)> {
    let mut saved: Vec<ConnectionConfig> = match std::fs::File::open(dir.join("connections.json")) {
        Ok(file) => serde_json::from_reader(std::io::BufReader::new(file))
            .context(tr("现有连接文件格式无效", "Invalid existing connections file format"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    let additions = selected_connections(entries, &saved);
    let count = additions.len();
    if count > 0 {
        saved.extend(additions);
        super::try_save_connections(dir, &saved)?;
    }
    Ok((saved, count))
}

fn same_connection(a: &ConnectionConfig, b: &ConnectionConfig) -> bool {
    a.name == b.name
        && a.driver == b.driver
        && a.host.eq_ignore_ascii_case(&b.host)
        && a.port == b.port
        && a.username == b.username
        && a.database == b.database
        && a.file_path == b.file_path
        && a.read_only == b.read_only
        && a.ssl_mode == b.ssl_mode
        && a.ssh == b.ssh
        && a.driver_uri == b.driver_uri
}

fn driver(id: &str) -> Result<DbDriver> {
    match id.to_ascii_lowercase().as_str() {
        "postgres" | "postgresql" | "postgres-jdbc" | "pgsql" => Ok(DbDriver::Postgres),
        "cockroach" | "cockroachdb" => Ok(DbDriver::Cockroachdb),
        "mysql" | "mysql8" | "mysql5" => Ok(DbDriver::Mysql),
        "mariadb" => Ok(DbDriver::Mariadb),
        "sqlite" | "sqlite3" | "sqlite_jdbc" => Ok(DbDriver::Sqlite),
        "mssql" | "sqlserver" | "microsoft" => Ok(DbDriver::Sqlserver),
        "clickhouse" => Ok(DbDriver::Clickhouse),
        "mongo" | "mongodb" => Ok(DbDriver::Mongodb),
        "redis" => Ok(DbDriver::Redis),
        "valkey" => Ok(DbDriver::Valkey),
        _ => bail!(tr("暂不支持此数据库类型", "Unsupported database type")),
    }
}

fn file_config(kind: DbDriver, path: &str, project: Option<&Path>) -> Result<ConnectionConfig> {
    let mut file = PathBuf::from(path);
    for prefix in ["$PROJECT_DIR$/", "$ProjectFileDir$/", "${project.path}/"] {
        if let Some(relative) = path.strip_prefix(prefix) {
            file = project
                .context(tr(
                    "缺少原项目目录，无法解析数据库路径",
                    "Missing source project directory; cannot resolve database path",
                ))?
                .join(relative);
            break;
        }
    }
    let url = Url::from_file_path(&file).map_err(|_| {
        anyhow!(tr(
            "需要本地数据库文件的绝对路径",
            "Absolute path to local database file is required",
        ))
    })?;
    ConnectionConfig::from_file_uri(kind, &url).map_err(Into::into)
}

fn server_config(
    kind: DbDriver,
    host: &str,
    port: &str,
    database: &str,
    user: &str,
) -> Result<ConnectionConfig> {
    ensure!(
        !host.is_empty()
            && !host.contains(char::is_whitespace)
            && !host.contains(['$', '{', '}', ',', '/', '@', '?', '#']),
        tr("缺少有效的单主机地址", "Missing valid single-host address")
    );
    let host = host.trim_matches(['[', ']']);
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    let port = if port.is_empty() {
        kind.default_port()
    } else {
        port.parse()
            .ok()
            .filter(|p: &u16| *p > 0)
            .context(tr("端口无效", "Invalid port"))?
    };
    let scheme = kind.uri_placeholder().split(':').next().unwrap();
    let mut config = ConnectionConfig::from_uri(&format!("{scheme}://{host}:{port}"))?;
    config.host = config.host.trim_matches(['[', ']']).into();
    config.database = database.to_owned();
    config.username = user.to_owned();
    Ok(config)
}

fn jdbc(raw: &str, user: &str, project: Option<&Path>) -> Result<ConnectionConfig> {
    let uri = raw
        .strip_prefix("jdbc:")
        .context(tr("需要 JDBC 连接地址", "JDBC connection URL required"))?;
    let (scheme, rest) = uri
        .split_once(':')
        .context(tr("JDBC 地址格式无效", "Invalid JDBC URL format"))?;
    let kind = driver(scheme)?;
    if kind.is_file_based() {
        if rest.starts_with("file:") {
            let file = Url::parse(rest)
                .context(tr("数据库文件 URI 无效", "Invalid database file URI"))?;
            return ConnectionConfig::from_file_uri(kind, &file).map_err(|_| {
                anyhow!(tr(
                    "需要本地文件 URI，仅支持 mode=ro 或 mode=rw",
                    "Local file URI required; only mode=ro or mode=rw is supported",
                ))
            });
        }
        ensure!(
            !rest.contains('?'),
            tr(
                "请手动配置此数据库文件 URI 的选项",
                "Please manually configure options for this database file URI",
            )
        );
        return file_config(kind, rest, project);
    }
    let url = Url::parse(uri).map_err(|_| anyhow!(tr("JDBC 地址无效", "Invalid JDBC URL")))?;
    ensure!(
        url.host_str().is_some() && url.fragment().is_none() && !uri.contains(['{', '}', ';']),
        tr("需要标准单主机 JDBC 地址", "Standard single-host JDBC URL required")
    );
    let mut cfg = ConnectionConfig::from_uri(uri)?;
    ensure!(
        !cfg.host.contains([',', '$']) && cfg.port > 0,
        tr("需要有效的单主机 JDBC 地址", "Valid single-host JDBC URL required")
    );
    cfg.host = cfg.host.trim_matches(['[', ']']).into();
    cfg.password.clear();
    if url.username().is_empty() || !user.is_empty() {
        cfg.username = user.to_owned();
    }
    for (key, value) in url.query_pairs() {
        apply_property(&mut cfg, &key, &value)?;
    }
    Ok(cfg)
}

fn ssl_mode(value: &str) -> Result<SslMode> {
    match value.to_ascii_lowercase().as_str() {
        "disable" | "disabled" => Ok(SslMode::Disable),
        "prefer" | "preferred" => Ok(SslMode::Prefer),
        "require" | "required" => Ok(SslMode::Require),
        "verify-full" | "verify_identity" => Ok(SslMode::VerifyFull),
        _ => bail!(tr(
            "请手动配置此 SSL 校验模式",
            "Please manually configure this SSL verification mode",
        )),
    }
}

fn apply_property(cfg: &mut ConnectionConfig, key: &str, value: &str) -> Result<()> {
    match key.to_ascii_lowercase().as_str() {
        "user" | "username" => cfg.username = value.into(),
        "password" => {}
        "sslmode" | "ssl-mode" => cfg.ssl_mode = ssl_mode(value)?,
        "usessl" | "ssl" if value.eq_ignore_ascii_case("false") => cfg.ssl_mode = SslMode::Disable,
        "ssl"
            if cfg.driver.is_postgres()
                && (value.is_empty() || value.eq_ignore_ascii_case("true")) =>
        {
            cfg.ssl_mode = SslMode::VerifyFull
        }
        "readonly" if value.eq_ignore_ascii_case("true") => cfg.read_only = true,
        "readonly" if value.eq_ignore_ascii_case("false") => {}
        // These tune JDBC client behavior and don't change the target or authentication.
        "connecttimeout" | "logintimeout" | "sockettimeout" | "applicationname" | "useunicode"
        | "characterencoding" => {}
        _ => bail!(tr(
            "含有需要手动配置的驱动参数",
            "Contains driver parameters that require manual configuration",
        )),
    }
    Ok(())
}

fn child_text<'a>(node: Node<'a, '_>, tag: &str) -> &'a str {
    node.children()
        .find(|n| n.has_tag_name(tag))
        .and_then(|n| n.text())
        .unwrap_or_default()
        .trim()
}

#[cfg(test)]
mod tests;
