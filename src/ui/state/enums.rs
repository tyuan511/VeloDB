use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabKind {
    Table,
    Sql,
    Monitor,
    ErDiagram,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableSubview {
    Data,
    Structure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructTab {
    Columns,
    Indexes,
    Constraints,
    Ddl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqlResultTab {
    Result,
    Chart,
    Explain,
    Messages,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SqlChartType {
    #[default]
    Bar,
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SqlPaneMaximize {
    #[default]
    None,
    Editor,
    Results,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawerTab {
    Cell,
    Row,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectorViewMode {
    Editor,
    Tree,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsCategory {
    General,
    Grid,
    Editor,
    Safety,
    Keys,
    Mcp,
    Sync,
    Updates,
    Advanced,
}

impl SettingsCategory {
    pub fn title(&self) -> &'static str {
        match self {
            Self::General => tr("常规与外观", "General & Appearance"),
            Self::Grid => tr("数据网格与格式", "Data Grid & Formatting"),
            Self::Editor => tr("SQL 编辑器", "SQL Editor"),
            Self::Safety => tr("安全与查询", "Safety & Queries"),
            Self::Keys => tr("快捷键", "Keybindings"),
            Self::Mcp => tr("MCP 服务", "MCP Server"),
            Self::Sync => tr("云端配置同步", "Cloud Sync"),
            Self::Updates => tr("软件更新", "Updates"),
            Self::Advanced => tr("高级与配置", "Advanced"),
        }
    }

    pub fn desc(&self) -> &'static str {
        match self {
            Self::General => tr(
                "语言、主题、字体、毛玻璃与界面密度（调整后实时生效）",
                "Language, theme, fonts, vibrancy, and density (applied live)",
            ),
            Self::Grid => tr(
                "表格默认分页、NULL 展示、时区与数值格式化",
                "Default page size, NULL display, timezone, and number formatting",
            ),
            Self::Editor => tr(
                "代码字号、行号、缩进与执行行为",
                "Editor font size, line numbers, indentation, and run behavior",
            ),
            Self::Safety => tr(
                "安全模式策略、生产库保护与超时控制",
                "Safe mode rules, production safeguards, and query timeouts",
            ),
            Self::Keys => tr(
                "工作台常用键盘快捷键一览",
                "Keyboard shortcuts for navigating and editing",
            ),
            Self::Mcp => tr(
                "通过本机 stdio MCP 协议安全访问已保存的数据库连接",
                "Access saved connections locally via stdio MCP",
            ),
            Self::Sync => tr(
                "基于 S3 兼容存储或 WebDAV 同步全部主机连接与偏好设置",
                "Sync saved connections and preferences via S3 or WebDAV",
            ),
            Self::Updates => tr(
                "检查 VeloDB 的最新稳定版本并安装更新",
                "Check for and install the latest stable VeloDB release",
            ),
            Self::Advanced => tr(
                "导出 settings.toml、重置偏好与清理本地缓存",
                "Export settings.toml, reset preferences, and clear local cache",
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableDangerAction {
    Truncate,
    Drop,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum LauncherGroupFilter {
    #[default]
    All,
    Pinned,
    RecentQuick,
    Ungrouped,
    Group(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LauncherViewMode {
    #[default]
    Grid,
    List,
}

impl LauncherViewMode {
    pub fn from_setting(value: &str) -> Self {
        if value.eq_ignore_ascii_case("list") {
            Self::List
        } else {
            Self::Grid
        }
    }

    pub fn as_setting(self) -> &'static str {
        match self {
            Self::Grid => "grid",
            Self::List => "list",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportTarget {
    Table,
    SqlResult,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportScope {
    CurrentRows,
    FullTable,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum ExecutionLogConnFilter {
    #[default]
    All,
    Connection {
        id: Option<String>,
        name: String,
    },
}

impl ExecutionLogConnFilter {
    pub fn matches(&self, entry: &ExecutionLogEntry) -> bool {
        match self {
            Self::All => true,
            Self::Connection { id, name } => {
                if let Some(target_id) = id {
                    entry.conn_id.as_deref() == Some(target_id.as_str())
                } else {
                    entry.conn_id.is_none() && entry.conn_name.as_deref() == Some(name.as_str())
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ExecutionLogSourceFilter {
    #[default]
    All,
    SqlWorkbench,
    GridCommit,
    DdlAndAdmin,
    ImportAndRestore,
    NoSql,
    Mcp,
}

impl ExecutionLogSourceFilter {
    pub fn matches(&self, source: crate::config::ExecutionLogSource) -> bool {
        use crate::config::ExecutionLogSource;
        match self {
            Self::All => true,
            Self::SqlWorkbench => source == ExecutionLogSource::SqlWorkbench,
            Self::GridCommit => source == ExecutionLogSource::GridCommit,
            Self::DdlAndAdmin => source.is_ddl_or_admin(),
            Self::ImportAndRestore => source.is_import_or_restore(),
            Self::NoSql => source.is_nosql(),
            Self::Mcp => source == ExecutionLogSource::Mcp,
        }
    }
}
