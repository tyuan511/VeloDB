export const GITHUB_REPO = "tyuan511/VeloDB";
export const GITHUB_REPO_URL = `https://github.com/${GITHUB_REPO}`;
export const GITHUB_RELEASES_LATEST_URL = `${GITHUB_REPO_URL}/releases/latest`;
export const GITHUB_RELEASES_URL = `${GITHUB_REPO_URL}/releases`;

export const FALLBACK_VERSION = "0.5.1";
export const FALLBACK_TAG = `v${FALLBACK_VERSION}`;
export const VELODB_VERSION = FALLBACK_TAG;
export const VELODB_RELEASE_DATE = "2026-12-03";
export const GITHUB_RELEASE_TAG_URL = `${GITHUB_REPO_URL}/releases/tag/${FALLBACK_TAG}`;

export type PlatformId =
  | "macos-arm64"
  | "macos-x86_64"
  | "windows-x86_64"
  | "linux-x86_64";

export interface ReleaseAsset {
  id: PlatformId;
  osLabel: string;
  archLabel: string;
  badge: string;
  filename: string;
  sizeLabel: string;
  url: string;
  sha256: string | null;
  buttonLabel: string;
  installNote: string;
  updateNote: string;
}

export interface LatestReleaseData {
  version: string;
  tag: string;
  releaseUrl: string;
  publishedAt: string | null;
  assets: ReleaseAsset[];
  source: "github" | "fallback";
}

export const FALLBACK_RELEASE: LatestReleaseData = {
  version: FALLBACK_VERSION,
  tag: FALLBACK_TAG,
  releaseUrl: `${GITHUB_REPO_URL}/releases/tag/${FALLBACK_TAG}`,
  publishedAt: "2026-12-03T07:06:57Z",
  source: "fallback",
  assets: [
    {
      id: "macos-arm64",
      osLabel: "macOS",
      archLabel: "Apple Silicon (M1 – M4)",
      badge: "ARM64 · .dmg",
      filename: `VeloDB-${FALLBACK_TAG}-macos-arm64.dmg`,
      sizeLabel: "14.03 MiB",
      url: `${GITHUB_REPO_URL}/releases/download/${FALLBACK_TAG}/VeloDB-${FALLBACK_TAG}-macos-arm64.dmg`,
      sha256: "ac7f662631601efdc60de6aca8a65807c6b22613eb4f4406d5f2eac546154d83",
      buttonLabel: "下载 macOS (Apple Silicon)",
      installNote: "打开磁盘映像后，将 VeloDB 拖入「应用程序」文件夹即可使用。",
      updateNote: "支持应用内自动检测并重启更新",
    },
    {
      id: "macos-x86_64",
      osLabel: "macOS",
      archLabel: "Intel 处理器",
      badge: "x86_64 · .dmg",
      filename: `VeloDB-${FALLBACK_TAG}-macos-x86_64.dmg`,
      sizeLabel: "15.20 MiB",
      url: `${GITHUB_REPO_URL}/releases/download/${FALLBACK_TAG}/VeloDB-${FALLBACK_TAG}-macos-x86_64.dmg`,
      sha256: "35e4962919d12f5a9de25abf987c4a90c559065361a268cb1ae98b8f141dd345",
      buttonLabel: "下载 macOS (Intel)",
      installNote: "打开磁盘映像后，将 VeloDB 拖入「应用程序」文件夹即可使用。",
      updateNote: "支持应用内自动检测并重启更新",
    },
    {
      id: "windows-x86_64",
      osLabel: "Windows",
      archLabel: "Windows 10 / 11 (64 位)",
      badge: "x86_64 · .zip",
      filename: `VeloDB-${FALLBACK_TAG}-windows-x86_64.zip`,
      sizeLabel: "18.70 MiB",
      url: `${GITHUB_REPO_URL}/releases/download/${FALLBACK_TAG}/VeloDB-${FALLBACK_TAG}-windows-x86_64.zip`,
      sha256: "ab575dbd7fd61d03f4a13136850697efb2d457d284f2fb70d734a5b93c42256d",
      buttonLabel: "下载 Windows (x64)",
      installNote: "解压压缩包后直接运行 velodb.exe，内含独立 velodb-mcp.exe。",
      updateNote: "发现新版时自动引导前往发布页下载",
    },
    {
      id: "linux-x86_64",
      osLabel: "Linux",
      archLabel: "Wayland / X11 (64 位)",
      badge: "x86_64 · .tar.gz",
      filename: `VeloDB-${FALLBACK_TAG}-linux-x86_64.tar.gz`,
      sizeLabel: "20.80 MiB",
      url: `${GITHUB_REPO_URL}/releases/download/${FALLBACK_TAG}/VeloDB-${FALLBACK_TAG}-linux-x86_64.tar.gz`,
      sha256: "f98639f8bffb5d5baa11071029c9a866bf172e118f44253d148b066484c63e08",
      buttonLabel: "下载 Linux (x64)",
      installNote: "解压归档文件后直接执行其中的 velodb 二进制文件。",
      updateNote: "发现新版时自动引导前往发布页下载",
    },
  ],
};

export interface ShowcaseTab {
  id: string;
  label: string;
  shortDesc: string;
  image: string;
  alt: string;
  caption: string;
}

export const SHOWCASE_TABS: ShowcaseTab[] = [
  {
    id: "browser",
    label: "数据浏览与 JSONB 检视",
    shortDesc: "外键跳转 + 右侧 JSON 编辑器",
    image: "/images/screenshots/data-browser.png",
    alt: "VeloDB 数据浏览器，左侧为 PostgreSQL 数据库对象，中间为 orders 订单表，右侧为选中单元格的 JSONB 内容",
    caption: "浏览 PostgreSQL orders 订单表，沿外键 user_id 一键跳转关联用户，并在右侧面板格式化、校验 JSONB 内容后应用到暂存区。",
  },
  {
    id: "workbench",
    label: "SQL 工作台",
    shortDesc: "上下文智能补全 + 毫秒级结果网格",
    image: "/images/screenshots/sql-workbench.png",
    alt: "VeloDB SQL 编辑器和按商品分类汇总的六行查询结果",
    caption: "根据当前连接与表结构实时补全列名，关联 order_items 与 products 按分类汇总销售额，并在下方呈现列统计、耗时与导出入口。",
  },
  {
    id: "explain",
    label: "EXPLAIN 执行计划",
    shortDesc: "并行算子耗时 + 扫描优化提示",
    image: "/images/screenshots/query-plan.png",
    alt: "PostgreSQL 执行计划显示 Sort、Aggregate、Gather Merge、Hash Join 与 Seq Scan 算子",
    caption: "直观拆解 Sort / Aggregate / Gather Merge / Hash Join 等执行算子的实际行数、耗时占比与缓存命中，并自动标记全表扫描。",
  },
  {
    id: "monitor",
    label: "PostgreSQL 实时监控",
    shortDesc: "活跃会话 + 缓存命中 + 存储排行",
    image: "/images/screenshots/pg-monitor.png",
    alt: "PostgreSQL 实时监控显示活跃连接数、缓存命中率、活跃会话与表存储占用排行",
    caption: "实时采样 pg_stat_activity 与 pg_stat_database，集中查看连接数、共享缓冲区命中率、活跃会话与各表数据/索引体积排行。",
  },
  {
    id: "mongodb",
    label: "MongoDB 文档视图",
    shortDesc: "文档卡片 + 表格双视图切换",
    image: "/images/screenshots/mongodb-documents.png",
    alt: "MongoDB 文档卡片视图展示 orders 集合的嵌套数组与对象字段",
    caption: "在「表格 / 文档」视图间一键切换，卡片视图清晰呈现嵌套 items 数组与 shipping 对象，支持 FILTER 筛选与单文档编辑。",
  },
  {
    id: "redis",
    label: "Redis 键空间与 Hash",
    shortDesc: "冒号命名空间树 + TTL 结构化编辑",
    image: "/images/screenshots/redis-browser.png",
    alt: "Redis 键空间浏览器展示按冒号分层的命名空间树与 Hash 字段表格",
    caption: "左侧按冒号自动折叠键空间（product / session / user:profile），右侧直观查看与修改 Hash 字段、JSON 值和键 TTL。",
  },
];

export type DatabaseCategory =
  | "全部"
  | "关系型"
  | "嵌入式与分析"
  | "文档与键值"
  | "搜索与图宽列";

export interface DatabaseDriver {
  name: string;
  category: Exclude<DatabaseCategory, "全部">;
  badge: string;
  icon: string;
  capabilities: string;
}

export const DATABASE_DRIVERS: DatabaseDriver[] = [
  {
    name: "PostgreSQL",
    category: "关系型",
    badge: "关系型",
    icon: "/images/databases/postgresql.svg",
    capabilities: "网格暂存编辑、DDL/改结构、Schema Diff、EXPLAIN、会话监控、SSH 隧道",
  },
  {
    name: "MySQL",
    category: "关系型",
    badge: "关系型",
    icon: "/images/databases/mysql.svg",
    capabilities: "网格暂存编辑、DDL/改结构、Schema Diff、EXPLAIN、导入导出、SSH 隧道",
  },
  {
    name: "MariaDB",
    category: "关系型",
    badge: "关系型",
    icon: "/images/databases/mariadb.png",
    capabilities: "网格暂存编辑、DDL/改结构、Schema Diff、EXPLAIN、导入导出、SSH 隧道",
  },
  {
    name: "Microsoft SQL Server",
    category: "关系型",
    badge: "关系型",
    icon: "/images/databases/sqlserver.svg",
    capabilities: "对象浏览、分页筛选、DDL 与 SQL 查询执行、Schema Diff、跨表搜索",
  },
  {
    name: "CockroachDB",
    category: "关系型",
    badge: "关系型",
    icon: "/images/databases/cockroachdb.png",
    capabilities: "网格暂存编辑、DDL、Schema Diff、EXPLAIN、跨表搜索",
  },
  {
    name: "Supabase (Postgres)",
    category: "关系型",
    badge: "关系型",
    icon: "/images/databases/supabase.svg",
    capabilities: "网格暂存编辑、DDL、Schema Diff、EXPLAIN、会话监控",
  },
  {
    name: "SQLite",
    category: "嵌入式与分析",
    badge: "嵌入式",
    icon: "/images/databases/sqlite.gif",
    capabilities: "本地文件直连、网格暂存编辑、DDL、EXPLAIN、导入导出",
  },
  {
    name: "ClickHouse",
    category: "嵌入式与分析",
    badge: "分析与数仓",
    icon: "/images/databases/clickhouse.svg",
    capabilities: "对象浏览、DDL 与写入 SQL 执行、服务监控、跨表搜索",
  },
  {
    name: "MongoDB (含 Atlas)",
    category: "文档与键值",
    badge: "文档",
    icon: "/images/databases/mongodb.png",
    capabilities: "字段自动推断多列表格、文档卡片视图、文档无损增删改、索引查看",
  },
  {
    name: "Redis",
    category: "文档与键值",
    badge: "键值",
    icon: "/images/databases/redis.png",
    capabilities: "左侧命名空间键树、类型下拉筛选、TTL/键值内联编辑、原子事务保存、监控",
  },
  {
    name: "Valkey",
    category: "文档与键值",
    badge: "键值",
    icon: "/images/databases/valkey.png",
    capabilities: "左侧命名空间键树、类型下拉筛选、TTL/键值内联编辑、原子事务保存、监控",
  },
  {
    name: "Elasticsearch",
    category: "搜索与图宽列",
    badge: "搜索",
    icon: "/images/databases/elasticsearch.svg",
    capabilities: "索引浏览、Query DSL 只读查询、JSON 文档检视（默认 HTTPS）",
  },
  {
    name: "OpenSearch",
    category: "搜索与图宽列",
    badge: "搜索",
    icon: "/images/databases/opensearch.webp",
    capabilities: "索引浏览、Query DSL 只读查询、JSON 文档检视（默认 HTTPS）",
  },
  {
    name: "Neo4j",
    category: "搜索与图宽列",
    badge: "图数据库",
    icon: "/images/databases/neo4j.png",
    capabilities: "节点/标签浏览、筛选与 Cypher/JSON 只读查询",
  },
  {
    name: "Apache Cassandra",
    category: "搜索与图宽列",
    badge: "宽列",
    icon: "/images/databases/cassandra.png",
    capabilities: "Keyspace/表浏览、字段等值筛选与 JSON 只读查询",
  },
];

export interface ImportApp {
  name: string;
  icon: string;
  sourceNote: string;
}

export const IMPORT_APPS: ImportApp[] = [
  { name: "DBeaver", icon: "/images/import-apps/dbeaver.png", sourceNote: "工作区项目连接配置" },
  { name: "DataGrip / JetBrains", icon: "/images/import-apps/datagrip.png", sourceNote: "全局数据源与项目配置" },
  { name: "Navicat", icon: "/images/import-apps/navicat.png", sourceNote: "conn.plist 与连接偏好" },
  { name: "TablePlus", icon: "/images/import-apps/tableplus.png", sourceNote: "独立版与 Setapp 版配置" },
  { name: "MySQL Workbench", icon: "/images/import-apps/mysql-workbench.png", sourceNote: "connections.xml 标准连接" },
  { name: "pgAdmin 4", icon: "/images/import-apps/pgadmin.png", sourceNote: "pgadmin4.db 注册服务器" },
  { name: "Sequel Ace", icon: "/images/import-apps/sequel-ace.png", sourceNote: "Favorites.plist 收藏" },
  { name: "Sequel Pro", icon: "/images/import-apps/sequel-pro.png", sourceNote: "Favorites.plist 收藏" },
];

export const MCP_TOOLS = [
  { name: "list_connections", desc: "获取已授权开放给 Agent 的连接 ID 列表" },
  { name: "list_databases", desc: "列出指定连接下可访问的数据库" },
  { name: "connect_database", desc: "按连接 ID 与库名切换当前会话上下文" },
  { name: "list_schemas", desc: "浏览当前数据库中的 Schema 与命名空间" },
  { name: "search_objects", desc: "按关键词检索表、视图、集合或对象" },
  { name: "describe_table", desc: "读取字段类型、主键、外键与索引定义" },
  { name: "run_read_query", desc: "在只读约束下安全执行只读检索查询" },
  { name: "explain_query", desc: "分析查询执行计划，定位慢查询瓶颈" },
];

export const RELEASE_HIGHLIGHTS = [
  {
    version: "v0.5.1",
    date: "2026-12-03",
    title: "ER 关系图交互全面升级",
    items: [
      "支持 20%–250% 光标锚定自由缩放、触控板双指捏合与无限画布拖拽",
      "右下角悬浮缩放栏与「适应画布」，双击空白或按 0 适配整图",
      "自适应密度点阵网格、外键锚点箭头与 42% 以下鸟瞰精简卡片",
    ],
  },
  {
    version: "v0.5.0",
    date: "2026-12-03",
    title: "多窗口并行、跨库 Schema Diff 与 ER 图",
    items: [
      "⌘N 多窗口并行操作不同连接与数据库，标题栏实时展示环境",
      "Schema Diff 升级支持跨库、跨连接对比并按目标方言生成迁移 SQL",
      "多表 / 整库流式 .sql 备份导出与脚本导入、可视化多条件筛选器",
      "安全模式拦截无 WHERE 的 DELETE/UPDATE、DROP、TRUNCATE 等高危语句",
    ],
  },
  {
    version: "v0.4.1",
    date: "2026-12-02",
    title: "AES-256-GCM 凭据保险库与毫秒级保存",
    items: [
      "Keychain 仅保留 256-bit 主密钥，敏感凭据加密存于本地 secrets.vault",
      "保存、重命名、分组与置顶连接耗时降至毫秒级，不阻塞界面",
    ],
  },
  {
    version: "v0.4.0",
    date: "2026-12-02",
    title: "Redis / Valkey 工作区、MongoDB 文档编辑与 SQL 智能补全",
    items: [
      "Redis / Valkey 命名空间键树、类型筛选与 MULTI/EXEC 原子保存",
      "MongoDB 自动推断多列表格、文档卡片双视图与无损原文档编辑",
      "SQL 表别名解析、JOIN 外键条件推荐与 6 并发全局跨表数据搜索",
    ],
  },
];
