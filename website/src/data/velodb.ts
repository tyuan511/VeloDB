import type { Locale } from "@/i18n/LocaleContext";

export const GITHUB_REPO = "tyuan511/VeloDB";
export const GITHUB_REPO_URL = `https://github.com/${GITHUB_REPO}`;
export const GITHUB_RELEASES_LATEST_URL = `${GITHUB_REPO_URL}/releases/latest`;
export const GITHUB_RELEASES_URL = `${GITHUB_REPO_URL}/releases`;

export const FALLBACK_VERSION = "0.7.0";
export const FALLBACK_TAG = `v${FALLBACK_VERSION}`;
export const VELODB_VERSION = FALLBACK_TAG;
export const VELODB_RELEASE_DATE = "2026-12-04";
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
  sizeBytes: number | null;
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

export interface LocalizedPlatformCopy {
  osLabel: string;
  archLabel: string;
  buttonLabel: string;
  installNote: string;
  updateNote: string;
}

export const PLATFORM_COPY: Record<Locale, Record<PlatformId, LocalizedPlatformCopy>> = {
  zh: {
    "macos-arm64": {
      osLabel: "macOS",
      archLabel: "Apple Silicon (M1 – M4)",
      buttonLabel: "下载 macOS (Apple Silicon)",
      installNote: "打开磁盘映像后，将 VeloDB 拖入「应用程序」文件夹即可使用。",
      updateNote: "支持应用内自动检测并重启更新",
    },
    "macos-x86_64": {
      osLabel: "macOS",
      archLabel: "Intel 处理器",
      buttonLabel: "下载 macOS (Intel)",
      installNote: "打开磁盘映像后，将 VeloDB 拖入「应用程序」文件夹即可使用。",
      updateNote: "支持应用内自动检测并重启更新",
    },
    "windows-x86_64": {
      osLabel: "Windows",
      archLabel: "Windows 10 / 11 (64 位)",
      buttonLabel: "下载 Windows (x64)",
      installNote: "解压压缩包后直接运行 velodb.exe，内含独立 velodb-mcp.exe。",
      updateNote: "发现新版时自动引导前往发布页下载",
    },
    "linux-x86_64": {
      osLabel: "Linux",
      archLabel: "Wayland / X11 (64 位)",
      buttonLabel: "下载 Linux (x64)",
      installNote: "解压归档文件后直接执行其中的 velodb 二进制文件。",
      updateNote: "发现新版时自动引导前往发布页下载",
    },
  },
  en: {
    "macos-arm64": {
      osLabel: "macOS",
      archLabel: "Apple Silicon (M1 – M4)",
      buttonLabel: "Download macOS (Apple Silicon)",
      installNote: "Open the disk image and drag VeloDB into your Applications folder.",
      updateNote: "Built-in in-app update checks and restart",
    },
    "macos-x86_64": {
      osLabel: "macOS",
      archLabel: "Intel x86_64",
      buttonLabel: "Download macOS (Intel)",
      installNote: "Open the disk image and drag VeloDB into your Applications folder.",
      updateNote: "Built-in in-app update checks and restart",
    },
    "windows-x86_64": {
      osLabel: "Windows",
      archLabel: "Windows 10 / 11 (64-bit)",
      buttonLabel: "Download Windows (x64)",
      installNote: "Extract the archive and run velodb.exe — includes standalone velodb-mcp.exe.",
      updateNote: "Notifies and opens GitHub Releases on updates",
    },
    "linux-x86_64": {
      osLabel: "Linux",
      archLabel: "Wayland / X11 (64-bit)",
      buttonLabel: "Download Linux (x64)",
      installNote: "Extract the tarball and launch the included velodb binary directly.",
      updateNote: "Notifies and opens GitHub Releases on updates",
    },
  },
};

export const FALLBACK_RELEASE: LatestReleaseData = {
  version: FALLBACK_VERSION,
  tag: FALLBACK_TAG,
  releaseUrl: `${GITHUB_REPO_URL}/releases/tag/${FALLBACK_TAG}`,
  publishedAt: "2026-12-04T07:15:07Z",
  source: "fallback",
  assets: [
    {
      id: "macos-arm64",
      osLabel: PLATFORM_COPY.zh["macos-arm64"].osLabel,
      archLabel: PLATFORM_COPY.zh["macos-arm64"].archLabel,
      badge: "ARM64 · .dmg",
      filename: `VeloDB-${FALLBACK_TAG}-macos-arm64.dmg`,
      sizeLabel: "14.70 MiB",
      sizeBytes: 15414108,
      url: `${GITHUB_REPO_URL}/releases/download/${FALLBACK_TAG}/VeloDB-${FALLBACK_TAG}-macos-arm64.dmg`,
      sha256: "4c0fab8a918efd4003b16c825e63e5255ea202a29f238e4ea1f2d5d6b0b50ad2",
      buttonLabel: PLATFORM_COPY.zh["macos-arm64"].buttonLabel,
      installNote: PLATFORM_COPY.zh["macos-arm64"].installNote,
      updateNote: PLATFORM_COPY.zh["macos-arm64"].updateNote,
    },
    {
      id: "macos-x86_64",
      osLabel: PLATFORM_COPY.zh["macos-x86_64"].osLabel,
      archLabel: PLATFORM_COPY.zh["macos-x86_64"].archLabel,
      badge: "x86_64 · .dmg",
      filename: `VeloDB-${FALLBACK_TAG}-macos-x86_64.dmg`,
      sizeLabel: "16.17 MiB",
      sizeBytes: 16958438,
      url: `${GITHUB_REPO_URL}/releases/download/${FALLBACK_TAG}/VeloDB-${FALLBACK_TAG}-macos-x86_64.dmg`,
      sha256: "b8e8d477eda6f6ca68e990587736d36926318272edc2b5c4fd34bb7582b43429",
      buttonLabel: PLATFORM_COPY.zh["macos-x86_64"].buttonLabel,
      installNote: PLATFORM_COPY.zh["macos-x86_64"].installNote,
      updateNote: PLATFORM_COPY.zh["macos-x86_64"].updateNote,
    },
    {
      id: "windows-x86_64",
      osLabel: PLATFORM_COPY.zh["windows-x86_64"].osLabel,
      archLabel: PLATFORM_COPY.zh["windows-x86_64"].archLabel,
      badge: "x86_64 · .zip",
      filename: `VeloDB-${FALLBACK_TAG}-windows-x86_64.zip`,
      sizeLabel: "19.70 MiB",
      sizeBytes: 20659100,
      url: `${GITHUB_REPO_URL}/releases/download/${FALLBACK_TAG}/VeloDB-${FALLBACK_TAG}-windows-x86_64.zip`,
      sha256: "f4afb8e9d582566396cc2aef5f067a34ef627d4d28389132f850484e1767be1a",
      buttonLabel: PLATFORM_COPY.zh["windows-x86_64"].buttonLabel,
      installNote: PLATFORM_COPY.zh["windows-x86_64"].installNote,
      updateNote: PLATFORM_COPY.zh["windows-x86_64"].updateNote,
    },
    {
      id: "linux-x86_64",
      osLabel: PLATFORM_COPY.zh["linux-x86_64"].osLabel,
      archLabel: PLATFORM_COPY.zh["linux-x86_64"].archLabel,
      badge: "x86_64 · .tar.gz",
      filename: `VeloDB-${FALLBACK_TAG}-linux-x86_64.tar.gz`,
      sizeLabel: "21.84 MiB",
      sizeBytes: 22905582,
      url: `${GITHUB_REPO_URL}/releases/download/${FALLBACK_TAG}/VeloDB-${FALLBACK_TAG}-linux-x86_64.tar.gz`,
      sha256: "743b4be1cb0d0b4cdebc981d4af4ab193f3e3f059e598698ec98f7a97c0a59b4",
      buttonLabel: PLATFORM_COPY.zh["linux-x86_64"].buttonLabel,
      installNote: PLATFORM_COPY.zh["linux-x86_64"].installNote,
      updateNote: PLATFORM_COPY.zh["linux-x86_64"].updateNote,
    },
  ],
};

/** Bytes of the smallest macOS build, used for the headline "≈ 15 MB" figure. */
export function getHeadlineSizeMiB(release: LatestReleaseData): number {
  const arm = release.assets.find((a) => a.id === "macos-arm64");
  const bytes = arm?.sizeBytes;
  if (bytes && bytes > 0) return bytes / (1024 * 1024);
  const parsed = Number.parseFloat((arm?.sizeLabel ?? "").replace(/[^\d.]/g, ""));
  return Number.isFinite(parsed) && parsed > 0 ? parsed : 15;
}

export interface ShowcaseHotspot {
  /** Position in percent of the screenshot width / height. */
  x: number;
  y: number;
  label: string;
}

export interface ShowcaseTab {
  id: string;
  label: string;
  shortDesc: string;
  image: string;
  alt: string;
  caption: string;
  hotspots: ShowcaseHotspot[];
}

export const SHOWCASE_TABS: ShowcaseTab[] = [
  {
    id: "browser",
    label: "数据浏览与 JSONB 检视",
    shortDesc: "外键跳转 + 右侧 JSON 编辑器",
    image: "/images/screenshots/data-browser.png",
    alt: "VeloDB 数据浏览器，左侧为 PostgreSQL 数据库对象，中间为 orders 订单表，右侧为选中单元格的 JSONB 内容",
    caption: "浏览 PostgreSQL orders 订单表，沿外键 user_id 一键跳转关联用户，并在右侧面板格式化、校验 JSONB 内容后应用到暂存区。",
    hotspots: [
      { x: 50, y: 2.4, label: "⌘K 命令面板 · 跳表 / 切库 / 切连接" },
      { x: 34, y: 16.8, label: "外键列一键跳转关联记录" },
      { x: 45, y: 12, label: "WHERE 自动补全列名 + 可视化条件构建器" },
      { x: 87, y: 40, label: "单元格检视器 · JSON 树 / 换行 / 时间戳解读" },
      { x: 27, y: 95.3, label: "精确或估算行数 · 查询耗时" },
    ],
  },
  {
    id: "workbench",
    label: "SQL 工作台",
    shortDesc: "LSP 懒加载补全 + 毫秒级结果网格",
    image: "/images/screenshots/sql-workbench.png",
    alt: "VeloDB SQL 编辑器和按商品分类汇总的六行查询结果",
    caption: "冷表字段异步懒加载补全，关联 order_items 与 products 按分类汇总销售额，并在下方呈现列统计、耗时与导出入口。",
    hotspots: [
      { x: 50, y: 2.4, label: "⌘K 命令面板" },
      { x: 25, y: 12, label: "⌘↩ 运行 · ⌘⇧E 智能 EXPLAIN · 格式化" },
      { x: 40, y: 26, label: "SQL LSP：别名 / JOIN ON 外键推荐 / Hover 结构" },
      { x: 32, y: 60.8, label: "查询结果 / 执行计划 / 消息日志 / 可搜索查询历史" },
      { x: 75, y: 60.8, label: "列统计：非空 / 去重 / Sum / Avg / Min / Max" },
      { x: 92, y: 60.8, label: "44.8 ms · 6 行 · Markdown / TSV / JSONL 导出" },
    ],
  },
  {
    id: "explain",
    label: "EXPLAIN 执行计划",
    shortDesc: "算子耗时占比 + 全表扫描提示",
    image: "/images/screenshots/query-plan.png",
    alt: "PostgreSQL 执行计划显示 Sort、Aggregate、Gather Merge、Hash Join 与 Seq Scan 算子",
    caption: "直观拆解 Sort / Aggregate / Gather Merge / Hash Join 等执行算子的实际行数、耗时占比与缓存命中，并自动标记全表扫描与索引建议。",
    hotspots: [
      { x: 31, y: 52.7, label: "总耗时 / 规划耗时 / 缓存命中一览" },
      { x: 39, y: 90.5, label: "全表扫描高亮 + 索引建议 (Suggest index)" },
      { x: 94, y: 76, label: "每个算子的实际行数与耗时占比条" },
      { x: 95, y: 52.7, label: "复制执行计划 JSON" },
    ],
  },
  {
    id: "monitor",
    label: "PostgreSQL 实时监控",
    shortDesc: "自动刷新 + 会话管理 + 存储排行",
    image: "/images/screenshots/pg-monitor.png",
    alt: "PostgreSQL 实时监控显示活跃连接数、缓存命中率、活跃会话与表存储占用排行",
    caption: "按 2s / 5s / 10s / 30s 自动采样 pg_stat_activity 与 pg_stat_database，查看连接数、缓存命中率、活跃会话并取消查询或断开会话。",
    hotspots: [
      { x: 31, y: 26.5, label: "活跃连接 / 缓存命中率 / 数据库体积 / 累计事务" },
      { x: 94, y: 14.3, label: "2s · 5s · 10s · 30s 自动刷新" },
      { x: 94, y: 46, label: "取消查询 / 二次确认断开会话" },
      { x: 60, y: 80, label: "各表数据与索引体积排行" },
    ],
  },
  {
    id: "mongodb",
    label: "MongoDB 文档视图",
    shortDesc: "聚合管道 + 文档卡片双视图",
    image: "/images/screenshots/mongodb-documents.png",
    alt: "MongoDB 文档卡片视图展示 orders 集合的嵌套数组与对象字段",
    caption: "支持 aggregate 管道与 count 统计，正确解码 Extended JSON v2；在「表格 / 文档」视图间一键切换，FILTER 筛选与单文档编辑。",
    hotspots: [
      { x: 48, y: 12, label: "表格 / 文档双视图 + FILTER JSON 筛选" },
      { x: 70, y: 9, label: "列显示 / 新增文档 / 导出" },
      { x: 90, y: 19, label: "编辑 / 删除 / 复制 JSON / 克隆文档" },
      { x: 50, y: 40, label: "嵌套数组与对象字段自动推断类型着色" },
    ],
  },
  {
    id: "redis",
    label: "Redis 键空间与 Hash",
    shortDesc: "纯文本 CLI + 命名空间键树",
    image: "/images/screenshots/redis-browser.png",
    alt: "Redis 键空间浏览器展示按冒号分层的命名空间树与 Hash 字段表格",
    caption: "左侧按冒号自动折叠键空间（product / session / user:profile），SCAN MATCH 过滤、安全重命名、逐项删除，右侧直接编辑 Hash 字段与 TTL。",
    hotspots: [
      { x: 12, y: 23, label: "冒号命名空间键树 · 类型与数量" },
      { x: 10, y: 17.5, label: "全部类型筛选 + SCAN MATCH 过滤" },
      { x: 30, y: 16.5, label: "TTL 内联编辑 · 永久 / 过期时间" },
      { x: 95, y: 12, label: "复制 / 刷新 / 删除键 / 编辑 JSON" },
      { x: 20, y: 95.8, label: "500 / 500 键 · 8 ms" },
    ],
  },
];

const SHOWCASE_TABS_EN: ShowcaseTab[] = [
  {
    id: "browser",
    label: "Data Grid & JSONB Inspector",
    shortDesc: "Foreign key jump + right-hand JSON editor",
    image: "/images/screenshots/data-browser.png",
    alt: "VeloDB Data Browser showing PostgreSQL objects, the orders table, and formatted JSONB cell inspection",
    caption: "Browse PostgreSQL tables, follow foreign keys like user_id in one click, and format or validate JSONB cells in the inspector before staging edits.",
    hotspots: [
      { x: 50, y: 2.4, label: "⌘K Command Palette · jump tables, schemas & connections" },
      { x: 34, y: 16.8, label: "One-click foreign key navigation" },
      { x: 45, y: 12, label: "WHERE autocomplete + visual filter builder" },
      { x: 87, y: 40, label: "Cell Inspector · JSON tree, wrap & timestamp preview" },
      { x: 27, y: 95.3, label: "Exact or estimated row count · query timing" },
    ],
  },
  {
    id: "workbench",
    label: "SQL Workbench",
    shortDesc: "Lazy LSP completion + instant result grid",
    image: "/images/screenshots/sql-workbench.png",
    alt: "VeloDB SQL Editor and six-row aggregated sales query results by product category",
    caption: "Async LSP lazily loads cold table columns, suggests JOIN foreign keys across order_items and products, and renders live column stats.",
    hotspots: [
      { x: 50, y: 2.4, label: "⌘K Command Palette" },
      { x: 25, y: 12, label: "⌘↩ Run · ⌘⇧E Smart EXPLAIN · Format" },
      { x: 40, y: 26, label: "SQL LSP: aliases, JOIN ON hints & schema hover" },
      { x: 32, y: 60.8, label: "Results / Explain Plan / Messages / Searchable History" },
      { x: 75, y: 60.8, label: "Column Stats: Non-null / Distinct / Sum / Avg / Min / Max" },
      { x: 92, y: 60.8, label: "44.8 ms · 6 rows · Markdown / TSV / JSONL export" },
    ],
  },
  {
    id: "explain",
    label: "EXPLAIN Query Plan",
    shortDesc: "Operator timing bars + Seq Scan hints",
    image: "/images/screenshots/query-plan.png",
    alt: "PostgreSQL EXPLAIN tree displaying Sort, Aggregate, Gather Merge, Hash Join, and Seq Scan nodes",
    caption: "Inspect actual rows, execution share, and buffer hits across Sort, Aggregate, Gather Merge, and Hash Join operators with automated Seq Scan index hints.",
    hotspots: [
      { x: 31, y: 52.7, label: "Total time, planning latency & cache hits" },
      { x: 39, y: 90.5, label: "Sequential scan alert + index recommendation" },
      { x: 94, y: 76, label: "Per-operator actual rows & cost share bars" },
      { x: 95, y: 52.7, label: "Copy raw EXPLAIN JSON" },
    ],
  },
  {
    id: "monitor",
    label: "PostgreSQL Live Monitor",
    shortDesc: "Auto-refresh + session control + storage rank",
    image: "/images/screenshots/pg-monitor.png",
    alt: "PostgreSQL live monitor showing active connections, buffer cache hit ratio, active queries, and table sizes",
    caption: "Samples pg_stat_activity and pg_stat_database every 2s / 5s / 10s / 30s — track cache hit ratios, inspect slow sessions, and cancel queries safely.",
    hotspots: [
      { x: 31, y: 26.5, label: "Active connections, cache hit ratio, DB size & TPS" },
      { x: 94, y: 14.3, label: "2s · 5s · 10s · 30s auto refresh" },
      { x: 94, y: 46, label: "Cancel query or terminate session with confirm" },
      { x: 60, y: 80, label: "Table & index disk footprint ranking" },
    ],
  },
  {
    id: "mongodb",
    label: "MongoDB Document View",
    shortDesc: "Aggregate pipelines + document card mode",
    image: "/images/screenshots/mongodb-documents.png",
    alt: "MongoDB document cards displaying nested arrays and embedded objects in the orders collection",
    caption: "Execute aggregate pipelines and counts with full Extended JSON v2 decoding; toggle between Grid and Document Views with inline edits.",
    hotspots: [
      { x: 48, y: 12, label: "Table / Document dual view + FILTER JSON bar" },
      { x: 70, y: 9, label: "Column visibility, insert document & export" },
      { x: 90, y: 19, label: "Edit, delete, copy JSON or clone document" },
      { x: 50, y: 40, label: "Color-coded nested arrays and embedded objects" },
    ],
  },
  {
    id: "redis",
    label: "Redis Keyspace & Hash",
    shortDesc: "Plain-text CLI + colon namespace tree",
    image: "/images/screenshots/redis-browser.png",
    alt: "Redis keyspace browser showing colon-grouped namespaces alongside a Hash field editor",
    caption: "Auto-folds colon namespaces (product / session / user:profile) with SCAN MATCH filtering, safe renames, and inline Hash / TTL editing.",
    hotspots: [
      { x: 12, y: 23, label: "Colon-grouped namespace tree · types & counts" },
      { x: 10, y: 17.5, label: "Type filter dropdown + SCAN MATCH pattern" },
      { x: 30, y: 16.5, label: "Inline TTL editor · persistent or expiring keys" },
      { x: 95, y: 12, label: "Copy, refresh, delete key & JSON editor" },
      { x: 20, y: 95.8, label: "500 / 500 keys · 8 ms" },
    ],
  },
];

export function getShowcaseTabs(locale: Locale): ShowcaseTab[] {
  return locale === "en" ? SHOWCASE_TABS_EN : SHOWCASE_TABS;
}

export type DatabaseCategoryKey =
  | "all"
  | "relational"
  | "embedded"
  | "document-kv"
  | "search-graph";

export const DATABASE_CATEGORY_KEYS: Exclude<DatabaseCategoryKey, "all">[] = [
  "relational",
  "embedded",
  "document-kv",
  "search-graph",
];

export interface DatabaseDriver {
  name: string;
  /** Short label for the hub constellation. */
  short: string;
  categoryKey: Exclude<DatabaseCategoryKey, "all">;
  badge: string;
  icon: string;
  capabilities: string[];
  capabilitiesText: string;
  /** Query languages accepted by the workbench for this engine. */
  languages: string[];
}

interface RawDriver {
  name: string;
  short: string;
  categoryKey: Exclude<DatabaseCategoryKey, "all">;
  icon: string;
  languages: string[];
  zh: { badge: string; capabilities: string[] };
  en: { badge: string; capabilities: string[] };
}

const RAW_DRIVERS: RawDriver[] = [
  {
    name: "PostgreSQL",
    short: "PostgreSQL",
    categoryKey: "relational",
    icon: "/images/databases/postgresql.svg",
    languages: ["SQL", "EXPLAIN"],
    zh: {
      badge: "关系型",
      capabilities: ["网格暂存编辑", "DDL/改结构", "Schema Diff", "EXPLAIN", "会话监控", "SSH 隧道"],
    },
    en: {
      badge: "Relational",
      capabilities: ["Staged grid editing", "DDL / Alter", "Schema Diff", "EXPLAIN", "Session monitor", "SSH tunnel"],
    },
  },
  {
    name: "MySQL",
    short: "MySQL",
    categoryKey: "relational",
    icon: "/images/databases/mysql.svg",
    languages: ["SQL"],
    zh: {
      badge: "关系型",
      capabilities: ["网格暂存编辑", "DDL/改结构", "Schema Diff", "EXPLAIN", "导入导出", "SSH 隧道"],
    },
    en: {
      badge: "Relational",
      capabilities: ["Staged grid editing", "DDL / Alter", "Schema Diff", "EXPLAIN", "Import / Export", "SSH tunnel"],
    },
  },
  {
    name: "MariaDB",
    short: "MariaDB",
    categoryKey: "relational",
    icon: "/images/databases/mariadb.png",
    languages: ["SQL"],
    zh: {
      badge: "关系型",
      capabilities: ["网格暂存编辑", "DDL/改结构", "Schema Diff", "EXPLAIN", "导入导出", "SSH 隧道"],
    },
    en: {
      badge: "Relational",
      capabilities: ["Staged grid editing", "DDL / Alter", "Schema Diff", "EXPLAIN", "Import / Export", "SSH tunnel"],
    },
  },
  {
    name: "Microsoft SQL Server",
    short: "SQL Server",
    categoryKey: "relational",
    icon: "/images/databases/sqlserver.svg",
    languages: ["T-SQL"],
    zh: {
      badge: "关系型",
      capabilities: ["对象浏览", "分页筛选", "DDL 与 SQL 查询执行", "Schema Diff", "跨表搜索"],
    },
    en: {
      badge: "Relational",
      capabilities: ["Object browser", "Paginated filter", "DDL & T-SQL execution", "Schema Diff", "Cross-table search"],
    },
  },
  {
    name: "CockroachDB",
    short: "CockroachDB",
    categoryKey: "relational",
    icon: "/images/databases/cockroachdb.png",
    languages: ["SQL"],
    zh: {
      badge: "关系型",
      capabilities: ["网格暂存编辑", "DDL", "Schema Diff", "EXPLAIN", "跨表搜索"],
    },
    en: {
      badge: "Relational",
      capabilities: ["Staged grid editing", "DDL", "Schema Diff", "EXPLAIN", "Cross-table search"],
    },
  },
  {
    name: "Supabase (Postgres)",
    short: "Supabase",
    categoryKey: "relational",
    icon: "/images/databases/supabase.svg",
    languages: ["SQL"],
    zh: {
      badge: "关系型",
      capabilities: ["网格暂存编辑", "DDL", "Schema Diff", "EXPLAIN", "会话监控"],
    },
    en: {
      badge: "Relational",
      capabilities: ["Staged grid editing", "DDL", "Schema Diff", "EXPLAIN", "Session monitor"],
    },
  },
  {
    name: "SQLite",
    short: "SQLite",
    categoryKey: "embedded",
    icon: "/images/databases/sqlite.gif",
    languages: ["SQL"],
    zh: {
      badge: "嵌入式",
      capabilities: ["本地文件直连", "网格暂存编辑", "DDL", "EXPLAIN", "导入导出"],
    },
    en: {
      badge: "Embedded",
      capabilities: ["Direct local file", "Staged grid editing", "DDL", "EXPLAIN", "Import / Export"],
    },
  },
  {
    name: "ClickHouse",
    short: "ClickHouse",
    categoryKey: "embedded",
    icon: "/images/databases/clickhouse.svg",
    languages: ["SQL"],
    zh: {
      badge: "分析与数仓",
      capabilities: ["对象浏览", "DDL 与写入 SQL 执行", "服务监控", "跨表搜索"],
    },
    en: {
      badge: "OLAP",
      capabilities: ["Object browser", "DDL & SQL execution", "Server monitor", "Cross-table search"],
    },
  },
  {
    name: "MongoDB (含 Atlas)",
    short: "MongoDB",
    categoryKey: "document-kv",
    icon: "/images/databases/mongodb.png",
    languages: ["Pipeline", "JSON"],
    zh: {
      badge: "文档",
      capabilities: ["字段自动推断多列表格", "文档卡片视图", "聚合管道", "文档无损增删改", "索引查看"],
    },
    en: {
      badge: "Document",
      capabilities: ["Auto-inferred table columns", "Document cards", "Aggregation pipelines", "Lossless CRUD", "Index viewer"],
    },
  },
  {
    name: "Redis",
    short: "Redis",
    categoryKey: "document-kv",
    icon: "/images/databases/redis.png",
    languages: ["CLI"],
    zh: {
      badge: "键值",
      capabilities: ["命名空间键树", "纯文本 CLI", "SCAN MATCH", "TTL/键值内联编辑", "原子事务保存", "监控"],
    },
    en: {
      badge: "Key-Value",
      capabilities: ["Namespace key tree", "Plain-text CLI", "SCAN MATCH", "Inline TTL & value edit", "Atomic staging", "Monitor"],
    },
  },
  {
    name: "Valkey",
    short: "Valkey",
    categoryKey: "document-kv",
    icon: "/images/databases/valkey.png",
    languages: ["CLI"],
    zh: {
      badge: "键值",
      capabilities: ["命名空间键树", "纯文本 CLI", "类型下拉筛选", "TTL/键值内联编辑", "原子事务保存", "监控"],
    },
    en: {
      badge: "Key-Value",
      capabilities: ["Namespace key tree", "Plain-text CLI", "Type filter", "Inline TTL & value edit", "Atomic staging", "Monitor"],
    },
  },
  {
    name: "Elasticsearch",
    short: "Elasticsearch",
    categoryKey: "search-graph",
    icon: "/images/databases/elasticsearch.svg",
    languages: ["Query DSL"],
    zh: {
      badge: "搜索",
      capabilities: ["索引浏览", "Query DSL 只读查询", "JSON 文档检视（默认 HTTPS）"],
    },
    en: {
      badge: "Search",
      capabilities: ["Index browser", "Read-only Query DSL", "JSON inspector (HTTPS by default)"],
    },
  },
  {
    name: "OpenSearch",
    short: "OpenSearch",
    categoryKey: "search-graph",
    icon: "/images/databases/opensearch.webp",
    languages: ["Query DSL"],
    zh: {
      badge: "搜索",
      capabilities: ["索引浏览", "Query DSL 只读查询", "JSON 文档检视（默认 HTTPS）"],
    },
    en: {
      badge: "Search",
      capabilities: ["Index browser", "Read-only Query DSL", "JSON inspector (HTTPS by default)"],
    },
  },
  {
    name: "Neo4j",
    short: "Neo4j",
    categoryKey: "search-graph",
    icon: "/images/databases/neo4j.png",
    languages: ["Cypher"],
    zh: {
      badge: "图数据库",
      capabilities: ["原生 Cypher 直通多列结果", "节点/标签浏览", "只读守卫", "JSON 查询兼容"],
    },
    en: {
      badge: "Graph",
      capabilities: ["Native Cypher multi-column results", "Label & node browser", "Read-only guard", "JSON query fallback"],
    },
  },
  {
    name: "Apache Cassandra",
    short: "Cassandra",
    categoryKey: "search-graph",
    icon: "/images/databases/cassandra.png",
    languages: ["CQL"],
    zh: {
      badge: "宽列",
      capabilities: ["原生 CQL 直通", "system_schema 真实列类型与 Partition / Clustering Key 提取", "白名单只读"],
    },
    en: {
      badge: "Wide-Column",
      capabilities: ["Native CQL execution", "system_schema types & Partition / Clustering Keys", "Read-only allowlist"],
    },
  },
];

export function getDatabaseDrivers(locale: Locale): DatabaseDriver[] {
  return RAW_DRIVERS.map((d) => {
    const localized = locale === "en" ? d.en : d.zh;
    const sep = locale === "en" ? " · " : "、";
    const name = locale === "en" && d.name === "MongoDB (含 Atlas)" ? "MongoDB (incl. Atlas)" : d.name;
    return {
      name,
      short: d.short,
      categoryKey: d.categoryKey,
      badge: localized.badge,
      icon: d.icon,
      capabilities: localized.capabilities,
      capabilitiesText: localized.capabilities.join(sep),
      languages: d.languages,
    };
  });
}

export const DATABASE_DRIVERS: DatabaseDriver[] = getDatabaseDrivers("zh");

export interface ImportApp {
  name: string;
  icon: string;
  sourceNote: string;
}

const IMPORT_APPS_ZH: ImportApp[] = [
  { name: "DBeaver", icon: "/images/import-apps/dbeaver.png", sourceNote: "工作区项目连接配置" },
  { name: "DataGrip / JetBrains", icon: "/images/import-apps/datagrip.png", sourceNote: "全局数据源与项目配置" },
  { name: "Navicat", icon: "/images/import-apps/navicat.png", sourceNote: "conn.plist 与连接偏好" },
  { name: "TablePlus", icon: "/images/import-apps/tableplus.png", sourceNote: "独立版与 Setapp 版配置" },
  { name: "MySQL Workbench", icon: "/images/import-apps/mysql-workbench.png", sourceNote: "connections.xml 标准连接" },
  { name: "pgAdmin 4", icon: "/images/import-apps/pgadmin.png", sourceNote: "pgadmin4.db 注册服务器" },
  { name: "Sequel Ace", icon: "/images/import-apps/sequel-ace.png", sourceNote: "Favorites.plist 收藏" },
  { name: "Sequel Pro", icon: "/images/import-apps/sequel-pro.png", sourceNote: "Favorites.plist 收藏" },
];

const IMPORT_APPS_EN: ImportApp[] = [
  { name: "DBeaver", icon: "/images/import-apps/dbeaver.png", sourceNote: "Workspace project connections" },
  { name: "DataGrip / JetBrains", icon: "/images/import-apps/datagrip.png", sourceNote: "Global & project data sources" },
  { name: "Navicat", icon: "/images/import-apps/navicat.png", sourceNote: "conn.plist & preferences" },
  { name: "TablePlus", icon: "/images/import-apps/tableplus.png", sourceNote: "Standalone & Setapp editions" },
  { name: "MySQL Workbench", icon: "/images/import-apps/mysql-workbench.png", sourceNote: "connections.xml standard config" },
  { name: "pgAdmin 4", icon: "/images/import-apps/pgadmin.png", sourceNote: "pgadmin4.db registered servers" },
  { name: "Sequel Ace", icon: "/images/import-apps/sequel-ace.png", sourceNote: "Favorites.plist bookmarks" },
  { name: "Sequel Pro", icon: "/images/import-apps/sequel-pro.png", sourceNote: "Favorites.plist bookmarks" },
];

export function getImportApps(locale: Locale): ImportApp[] {
  return locale === "en" ? IMPORT_APPS_EN : IMPORT_APPS_ZH;
}

export const IMPORT_APPS: ImportApp[] = IMPORT_APPS_ZH;

export interface McpTool {
  name: string;
  desc: string;
  isNew?: boolean;
}

const MCP_TOOLS_ZH: McpTool[] = [
  { name: "list_connections", desc: "获取已授权开放给 Agent 的连接 ID 列表" },
  { name: "connect_database", desc: "按连接 ID 与库名切换当前会话上下文" },
  { name: "search_objects", desc: "按关键词检索表、视图、集合或对象" },
  { name: "describe_table", desc: "读取字段类型、主键、外键与索引定义" },
  { name: "run_read_query", desc: "在只读约束下安全执行只读检索查询" },
  { name: "explain_query", desc: "分析查询执行计划，定位慢查询瓶颈" },
  { name: "sample_table_rows", desc: "脱敏采样表数据，自动掩码 password / token / email / phone", isNew: true },
  { name: "get_server_health", desc: "活跃 / 慢查询、连接健康度与缓存命中率，辅助线上排障", isNew: true },
];

const MCP_TOOLS_EN: McpTool[] = [
  { name: "list_connections", desc: "List connection IDs authorized for AI Agent access" },
  { name: "connect_database", desc: "Switch active session context by connection ID and database" },
  { name: "search_objects", desc: "Search tables, views, collections, or graph labels by keyword" },
  { name: "describe_table", desc: "Read columns, primary keys, foreign keys, and index definitions" },
  { name: "run_read_query", desc: "Safely execute read-only queries under AST & permission guards" },
  { name: "explain_query", desc: "Inspect execution plans to locate slow query bottlenecks" },
  { name: "sample_table_rows", desc: "Sample table rows while auto-masking password, token, email & phone", isNew: true },
  { name: "get_server_health", desc: "Inspect active / slow queries, connection health & cache hit rates", isNew: true },
];

export function getMcpTools(locale: Locale): McpTool[] {
  return locale === "en" ? MCP_TOOLS_EN : MCP_TOOLS_ZH;
}

export const MCP_TOOLS: McpTool[] = MCP_TOOLS_ZH;

export type McpOs = "macos" | "windows" | "linux";

export type McpClientFormat = "json" | "toml" | "shell" | "zed";

export interface McpClient {
  id: string;
  label: string;
  format: McpClientFormat;
  path: Record<McpOs, string>;
}

export function getMcpClients(locale: Locale): McpClient[] {
  return [
    {
      id: "claude-desktop",
      label: "Claude Desktop",
      format: "json",
      path: {
        macos: "~/Library/Application Support/Claude/claude_desktop_config.json",
        windows: "%APPDATA%\\Claude\\claude_desktop_config.json",
        linux: "~/.config/Claude/claude_desktop_config.json",
      },
    },
    {
      id: "cursor",
      label: "Cursor",
      format: "json",
      path: { macos: "~/.cursor/mcp.json", windows: "%USERPROFILE%\\.cursor\\mcp.json", linux: "~/.cursor/mcp.json" },
    },
    {
      id: "codex",
      label: "Codex",
      format: "toml",
      path: { macos: "~/.codex/config.toml", windows: "%USERPROFILE%\\.codex\\config.toml", linux: "~/.codex/config.toml" },
    },
    {
      id: "claude-code",
      label: "Claude Code",
      format: "shell",
      path:
        locale === "en"
          ? { macos: "Run once in your terminal", windows: "Run once in PowerShell", linux: "Run once in your terminal" }
          : { macos: "终端执行一次即可", windows: "PowerShell 执行一次即可", linux: "终端执行一次即可" },
    },
    {
      id: "windsurf",
      label: "Windsurf",
      format: "json",
      path: {
        macos: "~/.codeium/windsurf/mcp_config.json",
        windows: "%USERPROFILE%\\.codeium\\windsurf\\mcp_config.json",
        linux: "~/.codeium/windsurf/mcp_config.json",
      },
    },
    {
      id: "zed",
      label: "Zed",
      format: "zed",
      path: {
        macos: "~/.config/zed/settings.json",
        windows: "%APPDATA%\\Zed\\settings.json",
        linux: "~/.config/zed/settings.json",
      },
    },
  ];
}

export const MCP_CLIENTS: McpClient[] = getMcpClients("zh");

export const MCP_BINARY_PATH: Record<McpOs, string> = {
  macos: "/Applications/VeloDB.app/Contents/MacOS/velodb",
  windows: "C:\\path\\to\\velodb.exe",
  linux: "/path/to/velodb",
};

export const MCP_ARGS = ["--mcp-stdio", "--read-only"];

export function buildMcpConfig(client: McpClient, os: McpOs): string {
  const bin = MCP_BINARY_PATH[os];
  const jsonBin = JSON.stringify(bin).slice(1, -1);
  const jsonArgs = MCP_ARGS.map((a) => JSON.stringify(a)).join(", ");
  switch (client.format) {
    case "json":
      return `{
  "mcpServers": {
    "velodb": {
      "command": "${jsonBin}",
      "args": [${jsonArgs}]
    }
  }
}`;
    case "zed":
      return `{
  "context_servers": {
    "velodb": {
      "command": "${jsonBin}",
      "args": [${jsonArgs}]
    }
  }
}`;
    case "toml":
      return `[mcp_servers.velodb]
command = "${jsonBin}"
args = [${MCP_ARGS.map((a) => `"${a}"`).join(", ")}]`;
    case "shell":
      return `claude mcp add velodb -- ${bin} ${MCP_ARGS.join(" ")}`;
    default:
      return "";
  }
}

export interface SizeComparison {
  label: string;
  note: string;
  /** Typical installer size range in MB (decimal), or null for VeloDB (dynamic). */
  rangeMb: [number, number] | null;
}

const SIZE_COMPARISONS_ZH: SizeComparison[] = [
  { label: "VeloDB", note: "纯 Rust 单二进制 · 内置 15 种驱动与 MCP", rangeMb: null },
  { label: "主流 Electron 系客户端", note: "捆绑 Chromium + Node 运行时", rangeMb: [120, 300] },
  { label: "主流 JVM / Java 系客户端", note: "DBeaver / DataGrip 类，捆绑 JRE 运行时", rangeMb: [200, 600] },
];

const SIZE_COMPARISONS_EN: SizeComparison[] = [
  { label: "VeloDB", note: "Pure Rust binary · 15 drivers & MCP included", rangeMb: null },
  { label: "Electron-based clients", note: "Bundles Chromium + Node runtime", rangeMb: [120, 300] },
  { label: "JVM / Java-based clients", note: "DBeaver / DataGrip class, bundles JRE", rangeMb: [200, 600] },
];

export function getSizeComparisons(locale: Locale): SizeComparison[] {
  return locale === "en" ? SIZE_COMPARISONS_EN : SIZE_COMPARISONS_ZH;
}

export const SIZE_COMPARISONS: SizeComparison[] = SIZE_COMPARISONS_ZH;

export const PERF_STATS = {
  memoryBeforeMb: 42.5,
  memoryAfterMb: 21,
  binaryBeforeMb: 42.8,
  binaryAfterMib: 18.1,
  dmgMb: 12,
  idleCpuPct: 0.0,
  rowStoreAllocations: 3,
  legacyAllocPer10k20: 210_000,
  heapCutMinPct: 65,
  heapCutMaxPct: 75,
};

export const BANDWIDTH_OPTIONS_MBPS = [10, 50, 100, 500];

/** Download time in seconds for a size given in MiB at a bandwidth in Mbit/s. */
export function estimateDownloadSeconds(mebibytes: number, mbps: number): number {
  if (mbps <= 0) return Number.POSITIVE_INFINITY;
  return (mebibytes * 1024 * 1024 * 8) / (mbps * 1_000_000);
}

export function formatDuration(seconds: number): string {
  if (!Number.isFinite(seconds)) return "—";
  if (seconds < 1) return "< 1 s";
  if (seconds < 10) return `${seconds.toFixed(1)} s`;
  if (seconds < 60) return `${Math.round(seconds)} s`;
  const m = Math.floor(seconds / 60);
  const s = Math.round(seconds % 60);
  return s === 0 ? `${m} min` : `${m} min ${s} s`;
}

export function formatMb(value: number, digits = 0): string {
  return `${value.toFixed(digits)} MB`;
}
