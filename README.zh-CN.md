<p align="center">
  <img src="assets/app_icon_256.png" width="96" height="96" alt="VeloDB 应用图标">
</p>

<h1 align="center">VeloDB</h1>
<p align="center"><strong>为 macOS、Windows 和 Linux 打造的原生数据库工作台，内置 15 种纯 Rust 数据库驱动</strong></p>
<p align="center">
  <a href="README.md">English</a> · <strong>简体中文</strong>
</p>
<p align="center">
  <a href="https://velodb.fastvibe.dev">官网</a> ·
  <a href="https://github.com/tyuan511/VeloDB/releases/latest">下载最新版本（macOS / Windows / Linux）</a> ·
  <a href="#快速上手">快速上手</a> ·
  <a href="#接入-mcp">接入 MCP</a> ·
  <a href="#从源码运行">从源码运行</a>
</p>

VeloDB 用 Rust 和 GPUI 构建（无 Electron、无 JVM，安装包约 14 MB，空闲时应用堆内存约 22 MB）。你可以沿外键找到关联记录，在右侧逐层展开 JSON，或在修改数据后核对即将提交的事务 SQL。内置原生 MCP Server，支持 Claude Desktop、Cursor、Codex、Claude Code、Windsurf、Zed 等 AI 客户端直接复用已保存的数据库连接。

![VeloDB 数据浏览器，左侧为 PostgreSQL 数据库对象，中间为 orders 订单表，右侧为选中单元格的 JSONB 内容](docs/screenshots/data-browser.png)

*图中为 VeloDB 原生窗口，连接本地测试 PostgreSQL（`velodb_demo`）的 `orders` 订单表，展示外键跳转链接、状态标签与右侧 JSONB 检视器。*

## 快速上手

1. 在 [Releases 页面](https://github.com/tyuan511/VeloDB/releases/latest)下载对应系统的安装包：Apple 芯片 Mac 选以 `macos-arm64.dmg` 结尾的包，Intel 芯片 Mac 选 `macos-x86_64.dmg`，Windows 选 `windows-x86_64.zip`，Linux 选 `linux-x86_64.tar.gz`。macOS 打开后将 VeloDB 拖入「应用程序」；Windows 解压后直接运行 `velodb.exe`；Linux 解压后运行其中的 `velodb`。
2. 打开 **新建数据库连接**，按类别浏览，或输入名称、别名（如 `mssql`、`atlas`）或类别（如「文档」）。选择数据库后填写连接信息，点击 **测试连接** 或 **保存并连接**。SQLite 可以直接选择已有文件。
3. 从侧栏打开表、集合、索引或键空间。按 **⌘T** 新建查询，按 **⌘↩** 执行。SQL 数据库可运行 `SELECT 1`，MongoDB 可运行 `{"collection":"orders","filter":{"status":"paid"},"limit":20}`，Redis 和 Valkey 可运行 `{"command":["GET","sample"]}`。

VeloDB 默认在启动时检查更新。macOS 上点击标题栏的 **发现新版**，或进入 **偏好设置 → 软件更新**，即可下载新版；保存当前工作后，点击 **重启并安装** 完成升级。Windows 和 Linux 上发现新版后会打开发布页，请手动下载安装。也可以在这里关闭启动检查，或手动检查更新。

### 从其他应用导入连接

在启动页或「数据库连接管理」点 **导入连接**，从下拉菜单选择来源应用。找到连接后，在预览中勾选需要的条目，再点 **导入**。如果该应用没有已保存的连接，VeloDB 会在当前页面提示。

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

可迁移 PostgreSQL、CockroachDB、MySQL、MariaDB、SQLite、SQL Server、ClickHouse、MongoDB、Redis 和 Valkey 的基本连接设置。预览只列出可直接导入的新连接。首次连接前，在「编辑连接」中补全用户名和密码。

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
      <td>网格暂存编辑、DDL/改结构、Schema Diff、EXPLAIN、会话监控、SSH 隧道</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/mysql.svg" width="24" height="24" alt="MySQL"></td>
      <td><strong>MySQL</strong></td>
      <td>关系型</td>
      <td>网格暂存编辑、DDL/改结构、Schema Diff、EXPLAIN、导入导出、SSH 隧道</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/mariadb.png" width="24" height="24" alt="MariaDB"></td>
      <td><strong>MariaDB</strong></td>
      <td>关系型</td>
      <td>网格暂存编辑、DDL/改结构、Schema Diff、EXPLAIN、导入导出、SSH 隧道</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/sqlserver.svg" width="24" height="24" alt="Microsoft SQL Server"></td>
      <td><strong>Microsoft SQL Server</strong></td>
      <td>关系型</td>
      <td>对象浏览、分页筛选、DDL 与 SQL 查询执行、Schema Diff、跨表搜索</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/cockroachdb.png" width="24" height="24" alt="CockroachDB"></td>
      <td><strong>CockroachDB</strong></td>
      <td>关系型</td>
      <td>网格暂存编辑、DDL、Schema Diff、EXPLAIN、跨表搜索</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/supabase.svg" width="24" height="24" alt="Supabase"></td>
      <td><strong>Supabase（Postgres）</strong></td>
      <td>关系型</td>
      <td>网格暂存编辑、DDL、Schema Diff、EXPLAIN、会话监控</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/sqlite.gif" width="24" height="24" alt="SQLite"></td>
      <td><strong>SQLite</strong></td>
      <td>嵌入式</td>
      <td>本地文件直连、网格暂存编辑、DDL、EXPLAIN、导入导出</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/clickhouse.svg" width="24" height="24" alt="ClickHouse"></td>
      <td><strong>ClickHouse</strong></td>
      <td>分析与数仓</td>
      <td>对象浏览、DDL 与写入 SQL 执行、服务监控、跨表搜索</td>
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
      <td>左侧命名空间键树、纯文本 CLI、类型下拉筛选、TTL/键值内联编辑、原子事务保存、监控</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/valkey.png" width="24" height="24" alt="Valkey"></td>
      <td><strong>Valkey</strong></td>
      <td>键值</td>
      <td>左侧命名空间键树、纯文本 CLI、类型下拉筛选、TTL/键值内联编辑、原子事务保存、监控</td>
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
      <td>原生 Cypher 直通多列结果、节点/标签浏览、筛选与 JSON 查询兼容</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/cassandra.png" width="24" height="24" alt="Apache Cassandra"></td>
      <td><strong>Apache Cassandra</strong></td>
      <td>宽列</td>
      <td>原生 CQL 直通、Keyspace/表浏览、字段等值筛选与 JSON 只读查询</td>
    </tr>
  </tbody>
</table>

所有 15 种数据库驱动均以纯 Rust 原生内置，开箱即用，无需外部运行时或联网下载驱动。Elasticsearch 和 OpenSearch 默认使用 HTTPS，本地 HTTP 服务可用 `elasticsearch+http://localhost:9200` 或 `opensearch+http://localhost:9200`。

## 工作区功能

| 任务 | 在 VeloDB 中的操作 |
| --- | --- |
| 管理连接 | 用颜色和标签区分开发、测试和生产库。多台设备之间可以通过 S3 兼容存储或 WebDAV 同步连接和偏好设置。 |
| 查找记录 | 在侧栏搜索或收藏表，按列排序，用 `WHERE` 条件筛选行。点击外键值旁的箭头可打开关联记录。 |
| 检查复杂字段 | 在单元格检视器中格式化、校验 JSON，或切换到树形视图逐层展开。查看宽表时，可用行表单纵向阅读整条记录。 |
| 修改数据 | 在数据网格中编辑、新增或删除行。暂存区汇总这些改动，支持预览事务 SQL、丢弃或提交。 |
| 核对与对比表结构 | 在同一张表的「表结构」页签中查看字段、索引、约束和建表 DDL；支持交互式 ER 关系图与整库 Schema Diff。 |
| 排查 PostgreSQL 会话 | 在监控页查看活跃会话的 PID、状态、已运行时间和 SQL，以及数据库的连接数和缓存命中率。 |

> [!TIP]
> 按 **⌘K** 打开命令面板，输入表名即可跳转，也可以从这里新建查询或打开数据库监控。

## 典型数据库视图（PostgreSQL · MongoDB · Redis）

VeloDB 会根据引擎特性提供贴合的浏览与编辑视图：关系型数据库支持外键跳转、实时性能监控与执行计划分析；MongoDB 支持自动推断多列表格与文档卡片视图；Redis 提供按冒号分层的命名空间键树与结构化键值、TTL 编辑器。

| PostgreSQL 实时监控 | MongoDB 文档卡片视图 |
| --- | --- |
| [![PostgreSQL 实时监控显示活跃连接、缓存命中率、会话与表存储排行](docs/screenshots/pg-monitor.png)](docs/screenshots/pg-monitor.png) | [![MongoDB 文档卡片视图展示 orders 集合的嵌套数组与对象字段](docs/screenshots/mongodb-documents.png)](docs/screenshots/mongodb-documents.png) |
| 实时采样 `pg_stat_activity` 与 `pg_stat_database`，查看连接数、缓存命中率与存储占用排行。 | 切换到「文档」视图直接阅读 `items` 数组与 `shipping` 嵌套对象，支持单文档编辑与复制 JSON。 |

| MongoDB 自动推断表格视图 | Redis 命名空间键树与 Hash 编辑 |
| --- | --- |
| [![MongoDB 表格视图展示 users 集合的多列类型推断与数组字段](docs/screenshots/mongodb-table.png)](docs/screenshots/mongodb-table.png) | [![Redis 键空间浏览器展示按冒号分层的命名空间树与 Hash 字段表格](docs/screenshots/redis-browser.png)](docs/screenshots/redis-browser.png) |
| 自动推断集合字段类型（Number / String / Array），支持 `FILTER` 条件筛选与状态标签着色。 | 左侧按冒号自动折叠键空间（`product` / `session` / `user:profile`），右侧可直接编辑 Hash 字段与 TTL。 |

## SQL 工作台

编辑器会根据当前数据库补全对象名，打开过的表还可补全列名。查询执行后，结果、耗时和历史记录都在编辑器下方。常用 SQL 可以保存为片段。分析查询时，点击 **EXPLAIN** 查看数据库采用的执行计划。

| 查询结果 | 执行计划 |
| --- | --- |
| [![SQL 编辑器和按商品分类汇总的六行查询结果](docs/screenshots/sql-workbench.png)](docs/screenshots/sql-workbench.png) | [![PostgreSQL 执行计划显示 Sort、Aggregate、Gather Merge、Hash Join 与 Seq Scan 算子](docs/screenshots/query-plan.png)](docs/screenshots/query-plan.png) |
| 关联 `order_items` 与 `products` 表，按商品分类统计订单明细数、销售件数与销售额（6 行结果）。 | 同一条查询展示并行执行树、各算子耗时占比、缓存命中与全表扫描提示。 |

## 接入 MCP

打开 **偏好设置 → MCP 服务 → 客户端接入**，选择客户端（Claude Desktop、Cursor、Codex、Claude Code、Windsurf、Zed）后复制配置。MCP 服务通过 stdio 由客户端启动，VeloDB 本身不需要保持运行，退出应用后客户端仍然可以使用。

例如，Codex 可使用以下配置，`command` 为 VeloDB 可执行文件的路径。

```toml
[mcp_servers.velodb]
command = "/Applications/VeloDB.app/Contents/MacOS/velodb"
args = ["--mcp-stdio", "--read-only"]
```

在「访问与工具」中可以关闭接入或调整只读设置。更改只读模式后，需要重新复制配置并在客户端中重启 MCP 服务。macOS 之外，`command` 也可以填 Windows 解压目录中的 `velodb.exe`，或 Linux 解压目录中的 `velodb`。

客户端先用 `list_connections` 获取连接 ID，再用 `list_databases` 查看该连接上的数据库。例如，调用 `connect_database` 并传入 `{"connection_id":"<连接 ID>","database":"analytics"}` 后，本次会话的 `list_schemas`、`search_objects`、`describe_table`、`sample_table_rows`、`run_read_query`、`explain_query` 和 `get_server_health` 都使用 `analytics`。省略 `database` 会使用连接中保存的默认库。SQLite 连接固定使用所选文件，默认 schema 为 `main`。

原有的独立命令 `velodb-mcp` 也支持这套流程。旧配置中的 `--connection` 会继续将访问范围限定到原来的数据库，移除该参数并重启 MCP 客户端即可启用多连接模式。

## 从源码运行

准备 Rust stable。macOS 还需要 Xcode 和 Metal 工具链；若 `xcrun metal --version` 失败，可运行 `xcodebuild -downloadComponent metalToolchain`。编译器不可用时，构建可加 `--features runtime-shaders`，但会将 shader 编译移回启动阶段。Windows 需要 MSVC 工具链（Visual Studio Build Tools）；Linux 需要以下系统库：

```sh
sudo apt install libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  wayland-protocols libfontconfig1-dev libfreetype6-dev libssl-dev pkg-config
```

然后运行以下命令。

```sh
git clone https://github.com/tyuan511/VeloDB.git
cd VeloDB
cargo run --locked --bin velodb
```

## 开源协议

VeloDB 基于 [MIT License](LICENSE) 开源。
