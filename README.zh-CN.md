<p align="center">
  <img src="assets/app_icon_256.png" width="96" height="96" alt="VeloDB 应用图标">
</p>

<h1 align="center">VeloDB</h1>
<p align="center"><strong>基于 Rust 与 GPUI 打造的跨平台原生数据库工作台 — 内置 15 种纯 Rust 驱动与 MCP 2.0 服务</strong></p>
<p align="center">
  <a href="README.md">English</a> · <strong>简体中文</strong>
</p>
<p align="center">
  <a href="https://velodb.fastvibe.dev">官网</a> ·
  <a href="https://github.com/tyuan511/VeloDB/releases/latest">下载最新版本（macOS / Windows / Linux）</a> ·
  <a href="#支持的数据库15-种原生驱动">15 种数据库</a> ·
  <a href="#工作区核心功能">核心功能</a> ·
  <a href="#接入-mcp">接入 MCP</a> ·
  <a href="#从源码运行">从源码运行</a>
</p>

**VeloDB** 是一款面向 **macOS、Windows 和 Linux** 的原生、轻量、GPU 加速桌面数据库客户端与 SQL 工作台，采用 **Rust** 与 **GPUI** 构建——无 Electron、无 JVM，安装包约 14 MB（Apple Silicon Release 二进制约 25 MiB），空闲时应用堆内存约 22 MB。

你可以像电子表格一样进行矩形选区、冻结宽表列与外键即时预览（**FK Peek**），在暂存区核对变更 Diff 与事务 SQL 后再提交，执行单表或整库 **Data Diff** 与 **Schema Diff**，管理**用户与权限**，查看交互式 **ER 关系图**，或通过内置 **MCP 2.0** 服务（stdio 与 Streamable HTTP）让 AI 编程助手安全复用你已保存的数据库连接。

![VeloDB 数据浏览器，左侧为 PostgreSQL 数据库对象，中间为 orders 订单表，右侧为选中单元格的 JSONB 内容](docs/screenshots/data-browser.png)

*图中为 VeloDB 原生窗口，连接本地测试 PostgreSQL（`velodb_demo`）的 `orders` 订单表，展示外键跳转链接、状态标签与右侧 JSONB 检视器。*

## 为什么选择 VeloDB

- **15 种数据库，开箱即用零驱动下载** — PostgreSQL、MySQL、MariaDB、SQL Server、CockroachDB、Supabase、SQLite、ClickHouse、MongoDB、Redis（含 Cluster 集群与 Sentinel 哨兵）、Valkey、Elasticsearch、OpenSearch、Neo4j、Apache Cassandra 全部以纯 Rust 原生编译进单一程序，并内置 **SSH / SOCKS5 / HTTP CONNECT** 代理隧道。
- **原生 GPU 渲染与 Liquid Glass 体验** — 采用 GPUI 原生渲染，macOS 下支持 Liquid Glass 毛玻璃、交通灯无缝融合的全高浮动侧边栏与独立原生设置窗口。DMG 安装包约 14 MB（Apple Silicon 上 `velodb` 约 25 MiB、`velodb-mcp` 约 13 MiB），空闲应用堆内存约 22 MB、空闲 CPU 0.0%（Retina Mac 上总物理内存占用约 85–105 MB，其中约一半为窗口 GPU 像素缓冲，可通过 `scripts/bench/memory.sh` 复现）。
- **完整的比对、建模与备份工具链** — 支持单表与整库 **Data Diff** 原子事务同步、整库 **Schema Diff**、交互式 **ER 关系图**、**用户与权限管理**、高级表结构设计器、**GB18030** 自动识别导入以及带 SHA-256 校验的 **`.vbak`** 压缩备份归档。
- **内置面向 AI Agent 的 MCP 2.0 服务** — 支持 **stdio** 与 **Streamable HTTP**（`--mcp-http`）接入 **Claude Desktop、Cursor、Codex、Claude Code、Windsurf、Zed**，提供 12 个工具、`db://` 资源协议、分层写策略与桌面端审批弹窗、自定义脱敏列、实时审计日志以及一键 **Copy for AI**，同时保持界面纯粹，不内置 AI 聊天窗。
- **一键平滑迁移** — 支持直接从 **TablePlus、DBeaver、DataGrip / JetBrains IDE、Navicat、MySQL Workbench、pgAdmin 4、Sequel Ace、Sequel Pro** 导入已有连接。

## 快速上手

1. 在 [Releases 页面](https://github.com/tyuan511/VeloDB/releases/latest)下载对应系统的安装包：
   - **macOS（Apple Silicon）**：`*-macos-arm64.dmg` — 打开后将 VeloDB 拖入「应用程序」
   - **macOS（Intel）**：`*-macos-x86_64.dmg`
   - **Windows（x64）**：`*-windows-x86_64.zip` — 解压后运行 `velodb.exe`
   - **Linux（x64）**：`*-linux-x86_64.tar.gz` — 解压后运行 `velodb`
2. 打开 **新建数据库连接**，按类别浏览或输入名称、别名（如 `mssql`、`atlas`）快速搜索，填写连接信息（可选配置 **SSH / SOCKS5 / HTTP** 代理隧道），点击 **测试连接** 或 **保存并连接**。SQLite 可直接选择本地 `.db` / `.sqlite` 文件。
3. 从侧栏打开表、集合、索引或键空间。按 **⌘T**（`Ctrl+T`）新建查询，按 **⌘↩**（`Ctrl+Enter`）执行：
   - SQL 数据库：`SELECT 1`
   - MongoDB：`{"collection":"orders","filter":{"status":"paid"},"limit":20}`
   - Redis / Valkey：`{"command":["GET","sample"]}`（也支持纯文本 Redis CLI 命令）

VeloDB 默认在启动时检查更新。macOS 上点击标题栏的 **发现新版**，或进入 **偏好设置 → 软件更新** 即可应用内下载并重启安装；Windows 和 Linux 发现新版后会打开 Releases 页面供手动下载。

### 从其他应用导入连接

在启动页或「数据库连接管理」点击 **导入连接**，选择来源应用，勾选需要迁移的条目后一键导入。

| 来源 | VeloDB 读取的位置 |
| --- | --- |
| DBeaver | 工作区各项目的连接配置。支持默认工作区及通过 `DBEAVER_WORKSPACE` 或 `DBEAVER_DATA` 指定的位置。[DBeaver 工作区说明](https://dbeaver.com/docs/dbeaver/Workspace-Location/) |
| DataGrip / JetBrains IDE | IDE 全局数据源、DataGrip 项目目录，以及 IDE 最近打开的项目。[JetBrains 数据源说明](https://www.jetbrains.com/help/datagrip/managing-data-sources.html) |
| Navicat | macOS 本地连接资料库 `conn.plist` 和旧版应用的连接偏好设置。[Navicat 存储说明](https://help.navicat.com/hc/en-us/articles/219566088-How-secure-is-Navicat) |
| TablePlus | macOS 独立版和 Setapp 版的本地 `Connections.plist`。数据库和 SSH 密码保存在系统钥匙串中。[TablePlus 连接说明](https://tableplus.com/docs/gui-tools/manage-connections) |
| MySQL Workbench | `~/Library/Application Support/MySQL/Workbench/connections.xml` 中的标准 TCP/IP 连接。[Workbench 配置文件说明](https://dev.mysql.com/doc/workbench/en/wb-configuring-files.html) |
| pgAdmin 4 | 桌面版默认配置库 `~/.pgadmin/pgadmin4.db` 中为默认桌面用户注册的服务器。[pgAdmin 配置说明](https://www.pgadmin.org/docs/pgadmin4/latest/config_py.html) |
| Sequel Ace | macOS 沙盒内的 `Sequel Ace/Data/Favorites.plist`，包含子文件夹里的收藏。[Sequel Ace 收藏位置](https://sequel-ace.com/get-started/migrating-from-sequel-pro.html) |
| Sequel Pro | `~/Library/Application Support/Sequel Pro/Data/Favorites.plist`，包含子文件夹里的收藏。[Sequel Pro 收藏位置](https://sequel-ace.com/get-started/migrating-from-sequel-pro.html) |

可迁移 PostgreSQL、CockroachDB、MySQL、MariaDB、SQLite、SQL Server、ClickHouse、MongoDB、Redis 和 Valkey 的基本连接设置。如果密码保存在外部钥匙串中，请在首次连接前于「编辑连接」中补全凭据。

## 支持的数据库（15 种原生驱动）

<table>
  <thead>
    <tr>
      <th>Logo</th>
      <th>数据库 / 服务</th>
      <th>类别</th>
      <th>核心能力</th>
    </tr>
  </thead>
  <tbody>
    <tr>
      <td align="center"><img src="assets/databases/postgresql.svg" width="24" height="24" alt="PostgreSQL"></td>
      <td><strong>PostgreSQL</strong></td>
      <td>关系型</td>
      <td>网格暂存编辑、独立 SQL 会话与手动事务、高级表结构设计器、Schema 与 Data Diff、ER 图、EXPLAIN、用户与权限管理、会话监控、SSH/SOCKS5/HTTP 隧道</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/mysql.svg" width="24" height="24" alt="MySQL"></td>
      <td><strong>MySQL</strong></td>
      <td>关系型</td>
      <td>网格暂存编辑、独立 SQL 会话与手动事务、高级表结构设计器、Schema 与 Data Diff、EXPLAIN、用户与权限管理、导入导出与 <code>.vbak</code>、代理隧道</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/mariadb.png" width="24" height="24" alt="MariaDB"></td>
      <td><strong>MariaDB</strong></td>
      <td>关系型</td>
      <td>网格暂存编辑、独立 SQL 会话与手动事务、高级表结构设计器、Schema 与 Data Diff、EXPLAIN、用户与权限管理、导入导出与 <code>.vbak</code>、代理隧道</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/sqlserver.svg" width="24" height="24" alt="Microsoft SQL Server"></td>
      <td><strong>Microsoft SQL Server</strong></td>
      <td>关系型</td>
      <td>事务化网格暂存编辑、<code>SHOWPLAN_XML</code> 可视化执行计划、实时服务器监控与 <code>KILL</code> 会话控制、用户与权限管理、Schema 与 Data Diff、T-SQL 与 DDL 执行</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/cockroachdb.png" width="24" height="24" alt="CockroachDB"></td>
      <td><strong>CockroachDB</strong></td>
      <td>关系型</td>
      <td>网格暂存编辑、表结构设计器、Schema 与 Data Diff、EXPLAIN、跨表搜索</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/supabase.svg" width="24" height="24" alt="Supabase"></td>
      <td><strong>Supabase（Postgres）</strong></td>
      <td>关系型</td>
      <td>网格暂存编辑、独立会话与手动事务、Schema 与 Data Diff、EXPLAIN、会话监控</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/sqlite.gif" width="24" height="24" alt="SQLite"></td>
      <td><strong>SQLite</strong></td>
      <td>嵌入式</td>
      <td>本地文件直连、网格暂存编辑、表结构设计器、Data Diff、EXPLAIN、导入导出与 <code>.vbak</code></td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/clickhouse.svg" width="24" height="24" alt="ClickHouse"></td>
      <td><strong>ClickHouse</strong></td>
      <td>分析与数仓</td>
      <td>对象浏览、表与列注释 DDL、写入 SQL 执行、服务监控、跨表搜索</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/mongodb.png" width="24" height="24" alt="MongoDB"></td>
      <td><strong>MongoDB（含 Atlas）</strong></td>
      <td>文档</td>
      <td>字段自动推断多列表格、文档卡片视图、聚合管道、文档无损增删改、索引查看</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/redis.png" width="24" height="24" alt="Redis"></td>
      <td><strong>Redis</strong></td>
      <td>键值</td>
      <td>单机、<strong>Cluster 集群</strong>（<code>redis+cluster://</code>）与 <strong>Sentinel 哨兵</strong>（<code>redis+sentinel://</code>）拓扑、命名空间键树、纯文本 CLI、类型与 SCAN 筛选、TTL/键值内联编辑、原子事务保存、监控</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/valkey.png" width="24" height="24" alt="Valkey"></td>
      <td><strong>Valkey</strong></td>
      <td>键值</td>
      <td>单机、<strong>Cluster 集群</strong>与 <strong>Sentinel 哨兵</strong>拓扑、命名空间键树、纯文本 CLI、类型筛选、TTL/键值内联编辑、原子事务保存、监控</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/elasticsearch.svg" width="24" height="24" alt="Elasticsearch"></td>
      <td><strong>Elasticsearch</strong></td>
      <td>搜索</td>
      <td>索引浏览、Query DSL 只读查询、JSON 文档检视（默认 HTTPS）</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/opensearch.webp" width="24" height="24" alt="OpenSearch"></td>
      <td><strong>OpenSearch</strong></td>
      <td>搜索</td>
      <td>索引浏览、Query DSL 只读查询、JSON 文档检视（默认 HTTPS）</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/neo4j.png" width="24" height="24" alt="Neo4j"></td>
      <td><strong>Neo4j</strong></td>
      <td>图数据库</td>
      <td>原生 Cypher 直通多列结果、节点/标签浏览、只读护栏</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/cassandra.png" width="24" height="24" alt="Apache Cassandra"></td>
      <td><strong>Apache Cassandra</strong></td>
      <td>宽列</td>
      <td>原生 CQL 直通、Keyspace/表浏览、分区键与聚簇键检视</td>
    </tr>
  </tbody>
</table>

所有 15 种数据库驱动均以纯 Rust 原生内置，开箱即用，无需外部运行时或联网下载驱动。Elasticsearch 和 OpenSearch 默认使用 HTTPS，本地 HTTP 服务可用 `elasticsearch+http://localhost:9200` 或 `opensearch+http://localhost:9200`。

## 工作区核心功能

| 场景 | 在 VeloDB 中的能力 |
| --- | --- |
| 连接管理与代理隧道 | 用颜色和标签区分开发、测试与生产库（生产库顶部显示 3px 红色警示条）；内置 **SSH、SOCKS5 与 HTTP CONNECT** 代理隧道与本地加密密钥库；支持通过 S3 兼容存储或 WebDAV 跨设备同步配置。 |
| 电子表格级数据网格 | 支持 `Shift+方向键` / `Shift+点击` 矩形选区、`⌘C` 复制 TSV、`⌘Z` / `⌘⇧Z` 暂存修改撤销重做、`Backspace`/`Delete` 快速置 `NULL`、宽表**左侧固定冻结列**与一键跳列，以及状态栏实时统计（`Count / Non-null / Sum / Avg / Min / Max`）。 |
| 外键预览与复杂字段检视 | 对外键单元格 `⌥点击` 即可打开 **FK Peek** 浮层即时预览关联行，无需跳离当前表；右侧检视器支持 JSON/JSONB 格式化、校验与树形展开，宽表支持切换纵向「行表单」。 |
| 暂存编辑与生产防误操作 | 行内编辑、新增、删除统一汇总在暂存栏，提交前提供「**变更 Diff 列表 + 事务 SQL**」双视图并锁定提交中状态；危险 SQL 确认弹窗异步估算目标表行数，生产库需输入目标名确认。 |
| 单表与整库 Data Diff | 支持跨连接或跨 Schema 按主键对齐比对数据——既可单表精细对比，也可整库多表并发比对；支持字段级差异查看与单事务原子同步 SQL 生成，并在超过 100,000 行采样窗口时自动禁用 `DELETE` 防误删。 |
| 表结构设计器、ER 图与 Schema Diff | 在同一张表中查看和编辑列、表/列注释、索引、`CHECK` 约束、触发器与分区 DDL；支持交互式 **ER 关系图** 与整库 **Schema Diff**。 |
| 用户与权限管理 | 支持 PostgreSQL、MySQL、MariaDB、SQL Server 查看账号与对象授权，提供带 SQL 实时预览的 `CREATE USER`、`DROP USER`、`GRANT`、`REVOKE` 管理。 |
| 数据导入导出与 `.vbak` 备份 | 导入 CSV/TSV/Excel 时自动识别 UTF-8 / UTF-16 / **GB18030** 中文编码并支持跳过前 `0 / 1 / 2` 行标题行；支持导出 Markdown/TSV/JSONL/CSV/SQL，以及创建与恢复带按表 Gzip 分块、SHA-256 校验和按表局部恢复的 **`.vbak`** 压缩备份容器。 |
| 实时服务监控 | 查看活跃会话（PID/SPID、状态、耗时、SQL）、安全取消或 `KILL` 查询，并跟踪连接数、缓存命中率与表存储排行。 |
| 原生桌面体验 | macOS **Liquid Glass** 毛玻璃效果与实时不透明度滑块（`50%–100%`）、交通灯融入的全高浮动侧边栏、按库自动恢复打开的数据表标签页，以及独立原生设置窗口（`⌘,`）。 |

> [!TIP]
> 按 **⌘K**（`Ctrl+K`）打开命令面板，可快速跳转数据表、切换连接或数据库，或直接呼出 Data Diff、Schema Diff、用户与权限管理与实时监控。

## 典型数据库视图（PostgreSQL · MongoDB · Redis）

VeloDB 会根据引擎特性提供贴合的浏览与编辑视图：关系型数据库支持外键预览与跳转、实时性能监控与可视化执行计划；MongoDB 支持自动推断多列表格与文档卡片视图；Redis 与 Valkey 支持单机/集群/哨兵、按冒号分层的命名空间键树以及结构化键值、TTL 编辑器。

| PostgreSQL 实时监控 | MongoDB 文档卡片视图 |
| --- | --- |
| [![PostgreSQL 实时监控显示活跃连接、缓存命中率、会话与表存储排行](docs/screenshots/pg-monitor.png)](docs/screenshots/pg-monitor.png) | [![MongoDB 文档卡片视图展示 orders 集合的嵌套数组与对象字段](docs/screenshots/mongodb-documents.png)](docs/screenshots/mongodb-documents.png) |
| 实时采样 `pg_stat_activity` 与 `pg_stat_database`，查看连接数、缓存命中率与存储占用排行。 | 切换到「文档」视图直接阅读 `items` 数组与 `shipping` 嵌套对象，支持单文档编辑与复制 JSON。 |

| MongoDB 自动推断表格视图 | Redis 命名空间键树与 Hash 编辑 |
| --- | --- |
| [![MongoDB 表格视图展示 users 集合的多列类型推断与数组字段](docs/screenshots/mongodb-table.png)](docs/screenshots/mongodb-table.png) | [![Redis 键空间浏览器展示按冒号分层的命名空间树与 Hash 字段表格](docs/screenshots/redis-browser.png)](docs/screenshots/redis-browser.png) |
| 自动推断集合字段类型（Number / String / Array），支持 `FILTER` 条件筛选与状态标签着色。 | 左侧按冒号自动折叠键空间（`product` / `session` / `user:profile`），右侧可直接编辑 Hash 字段与 TTL。 |

## SQL 工作台与执行计划

SQL 工作台将基于词法分析的轻量编辑器与完整会话、结果分析能力合二为一：

- **独立 SQL 会话与手动事务**（PostgreSQL、MySQL、MariaDB）— 每个查询标签页绑定独立会话，完整保留 `USE`、`SET @var` 与临时表状态；支持切换 **自动提交 / 手动事务** 并提供显式 `COMMIT` / `ROLLBACK` 按钮，关闭标签页或断连时保护未提交事务。
- **多语句心流与行内诊断** — 工具栏实时指示当前语句序号（`当前语句 (2/5)` / `全部语句 (5)`），保留批次中每条语句的独立结果页签；报错横幅支持点击 `L{line}:C{col} ↗` 精准跳行、编辑器行内诊断高亮，以及一键 **Copy for AI**。
- **结果快照固定与快速图表** — 每个标签页最多固定 5 份只读结果快照（带行数变化 Delta 标记），并可在 **图表（Chart）** 页签一键绘制 **柱状图 / 折线图**，自动识别 X/Y 数值列并统计 `SUM / AVG / MIN / MAX`。
- **灵活分栏与可视化执行计划** — 支持 **上下分栏 / 左右分栏** 与编辑器/结果区一键最大化、按子句感知的智能补全（表名、列名、别名与 `JOIN ON` 外键提示）、执行历史与代码片段，以及可视化 **EXPLAIN**（含 SQL Server `SHOWPLAN_XML`）。

| 查询结果 | 执行计划 |
| --- | --- |
| [![SQL 编辑器和按商品分类汇总的六行查询结果](docs/screenshots/sql-workbench.png)](docs/screenshots/sql-workbench.png) | [![PostgreSQL 执行计划显示 Sort、Aggregate、Gather Merge、Hash Join 与 Seq Scan 算子](docs/screenshots/query-plan.png)](docs/screenshots/query-plan.png) |
| 关联 `order_items` 与 `products` 表，按商品分类统计订单明细数、销售件数与销售额（6 行结果）。 | 同一条查询展示并行执行树、各算子耗时占比、缓存命中与全表扫描提示。 |

## 接入 MCP

VeloDB 内置原生 **MCP 2.0** 服务，同时支持 **stdio**（`--mcp-stdio`）与 **Streamable HTTP**（`--mcp-http [addr]`，默认 `127.0.0.1:7432`，强制 Bearer Token 鉴权与本机 `Host`/`Origin` 防护）。退出 VeloDB 桌面端后，AI 客户端（**Claude Desktop、Cursor、Codex、Claude Code、Windsurf、Zed**）仍可直接调用。

打开 **偏好设置 → MCP 服务 → 客户端接入**，选择目标客户端后复制生成的配置即可。

**Codex**（`~/.codex/config.toml`）示例：

```toml
[mcp_servers.velodb]
command = "/Applications/VeloDB.app/Contents/MacOS/velodb"
args = ["--mcp-stdio", "--read-only"]
```

**Claude Desktop / Cursor / Windsurf** 示例：

```json
{
  "mcpServers": {
    "velodb": {
      "command": "/Applications/VeloDB.app/Contents/MacOS/velodb",
      "args": ["--mcp-stdio", "--read-only"]
    }
  }
}
```

**Claude Code** 示例：

```sh
claude mcp add velodb -- /Applications/VeloDB.app/Contents/MacOS/velodb --mcp-stdio --read-only
```

**Streamable HTTP** 启动示例（本机回环 + Bearer Token）：

```sh
/Applications/VeloDB.app/Contents/MacOS/velodb --mcp-http 127.0.0.1:7432 --token "<your-secret-token>" --read-only
```

Windows 下将 `command` 指向 `velodb.exe`，Linux 下指向解压目录中的 `velodb`。独立的 `velodb-mcp` 二进制同样支持上述所有参数与多连接模式。

### 安全护栏、Resources 与审计日志

- **默认只读与分层写策略** — 默认开启只读守卫（基于 SQL 词法扫描拦截一切写操作与多语句夹带）。在 **偏好设置 → MCP 服务 → 访问与工具** 中显式开启写权限后，可配置「**生产环境强制只读护栏**」「**开发环境安全写自动放行**」，其余写操作会触发桌面端 **MCP 写操作审批弹窗**，人工确认后才会执行。
- **`db://` Resources 与 Copy for AI** — 将表结构暴露为标准 MCP 资源（`db://{connection_id}/{schema}/{table}`）。在侧栏表右键或 SQL 报错横幅点击 **Copy for AI**，即可把结构化 DDL / 报错上下文与 `db://` 资源 URI 一键复制给 AI。
- **自定义脱敏与实时审计日志** — 支持为 `sample_table_rows` 配置自定义敏感脱敏列预设，并在设置页的 **Agent 活动与审计日志** 面板中实时追踪每次调用。

### 可用 MCP 工具（12 个）

- `list_connections` — 列出已授权给 AI Agent 访问的数据库连接
- `list_databases` — 发现指定连接上的可用数据库
- `connect_database` — 将当前 MCP 会话绑定到指定 `connection_id` 与 `database`
- `list_schemas` / `search_objects` — 浏览 Schema 并按名称搜索表、视图、函数或集合
- `describe_table` — 查看列定义、类型、主外键、索引与建表 DDL
- `table_stats` — 获取表的估算行数、列数、主外键与索引摘要，辅助规划高效查询
- `sample_table_rows` — 安全抽样表数据，内置长字段截断与内置/自定义敏感列脱敏（`password`、`token`、`email`、`phone` 等）
- `run_read_query` — 在词法级只读护栏下执行 SQL 或 NoSQL JSON 只读查询
- `run_write_query` — 执行按需开启的写/DDL 查询，受分层策略与桌面端审批保护
- `explain_query` — 分析查询执行计划，辅助排查慢查询
- `get_server_health` — 查看活跃/慢查询、连接统计、缓存命中率与大表排行

## 从源码运行

需要 **Rust stable**，各平台前置依赖如下：

- **macOS**：Xcode 与 Metal 工具链用于预编译 shader（若 `xcrun metal --version` 失败，可运行 `xcodebuild -downloadComponent metalToolchain`）。若仅安装了 Command Line Tools，构建会自动回退为运行时编译 Metal shader（也可手动传入 `--features runtime-shaders`）。
- **Windows**：MSVC 工具链（Visual Studio Build Tools）
- **Linux**（Debian / Ubuntu）：

```sh
sudo apt install libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  wayland-protocols libfontconfig1-dev libfreetype6-dev libssl-dev pkg-config
```

克隆仓库并运行：

```sh
git clone https://github.com/tyuan511/VeloDB.git
cd VeloDB
cargo run --locked --bin velodb
```

## 开源协议

VeloDB 基于 [MIT License](LICENSE) 开源。
