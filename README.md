<p align="center">
  <img src="assets/app_icon_256.png" width="96" height="96" alt="VeloDB 应用图标">
</p>

<h1 align="center">VeloDB</h1>
<p align="center"><strong>为 macOS 打造的原生数据库工作台，支持 24 种数据库与云服务</strong></p>
<p align="center">
  <a href="https://github.com/tyuan511/VeloDB/releases/latest">下载 Mac 版（Apple Silicon）</a> ·
  <a href="#快速上手">快速上手</a> ·
  <a href="#接入-mcp">接入 MCP</a> ·
  <a href="#从源码运行">从源码运行</a>
</p>

VeloDB 用 Rust 和 GPUI 构建。你可以沿外键找到关联记录，在右侧逐层展开 JSON，或在修改数据后核对即将提交的事务 SQL。支持 MCP 的编辑器和 AI 助手也可以复用已保存的数据库连接。

![VeloDB 数据浏览器，左侧为数据库对象，中间为商品表，右侧为选中单元格的 JSON 内容](docs/screenshots/data-browser.png)

*图中为 VeloDB 原生窗口，使用虚构的「山岚文具」商品目录。*

## 快速上手

1. 在 Apple 芯片 Mac 上下载以 `macos-arm64.dmg` 结尾的安装包，打开后将 VeloDB 拖入「应用程序」。[获取最新版本](https://github.com/tyuan511/VeloDB/releases/latest)
2. 打开 **新建数据库连接**，按类别浏览，或输入名称、别名（如 `mssql`、`atlas`）或类别（如「文档」）。选择数据库后填写连接信息，点击 **测试连接** 或 **保存并连接**。SQLite 和 DuckDB 可以直接选择已有文件。
3. 从侧栏打开表、集合、索引或键空间。按 **⌘T** 新建查询，按 **⌘↩** 执行。SQL 数据库可运行 `SELECT 1`，MongoDB 可运行 `{"collection":"orders","filter":{"status":"paid"},"limit":20}`，Redis 和 Valkey 可运行 `{"command":["GET","sample"]}`。

VeloDB 默认在启动时检查更新。点击标题栏的 **发现新版**，或进入 **偏好设置 → 软件更新**，即可下载新版。保存当前工作后，点击 **重启并安装** 完成升级。也可以在这里关闭启动检查，或手动检查更新。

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

可迁移 PostgreSQL、MySQL、MariaDB、SQLite 和 DuckDB 的基本连接设置。预览只列出可直接导入的新连接。首次连接前，在「编辑连接」中补全用户名和密码。

## 数据库类型

| 类别 | 数据库与服务 |
| --- | --- |
| 关系型 | PostgreSQL、MySQL、MariaDB、Microsoft SQL Server、Oracle Database、CockroachDB、Supabase（Postgres） |
| 嵌入式 | SQLite、DuckDB |
| 分析与数仓 | ClickHouse、Google BigQuery、Snowflake、Databricks SQL、Amazon Redshift |
| 文档 | MongoDB（含 Atlas）、Cloud Firestore、Azure Cosmos DB for NoSQL |
| 键值 | Redis、Valkey、Amazon DynamoDB |
| 搜索 | Elasticsearch、OpenSearch |
| 图数据库 | Neo4j |
| 宽列 | Apache Cassandra |

PostgreSQL、Supabase、MySQL、MariaDB 和 SQLite 使用内置驱动，支持网格暂存编辑。其他连接支持对象浏览、分页和查询，网格为只读。扩展 SQL 驱动在可写连接上可以直接执行写入语句。文档、键值、搜索、图和宽列驱动使用只读 JSON 查询。MongoDB 的 `filter` 接受查询条件，Elasticsearch 和 OpenSearch 接受 Query DSL，Firestore、Cosmos DB、Neo4j 和 DynamoDB 可按字段等值筛选。Redis 和 Valkey 支持键模式筛选和常用读取命令。

扩展驱动首次使用时会联网下载 Python 和所选数据库的驱动包，安装包内附 uv，源码运行为这些驱动准备 [uv](https://docs.astral.sh/uv/getting-started/installation/) 即可。连接表单展示对应的 URI 示例，并保留驱动参数。BigQuery 和 Firestore 使用 Google 应用默认凭据，DynamoDB 使用 AWS SDK 凭据链，Cosmos DB 使用 Azure 默认凭据。Elasticsearch 和 OpenSearch 默认使用 HTTPS，本地 HTTP 服务可用 `elasticsearch+http://localhost:9200` 或 `opensearch+http://localhost:9200`。

## 工作区功能

| 任务 | 在 VeloDB 中的操作 |
| --- | --- |
| 管理连接 | 用颜色和标签区分开发、测试和生产库。多台 Mac 之间可以通过 S3 兼容存储或 WebDAV 同步连接和偏好设置。 |
| 查找记录 | 在侧栏搜索或收藏表，按列排序，用 `WHERE` 条件筛选行。点击外键值旁的箭头可打开关联记录。 |
| 检查复杂字段 | 在单元格检视器中格式化、校验 JSON，或切换到树形视图逐层展开。查看宽表时，可用行表单纵向阅读整条记录。 |
| 修改数据 | 在数据网格中编辑、新增或删除行。暂存区汇总这些改动，支持预览事务 SQL、丢弃或提交。 |
| 核对表结构 | 在同一张表的「表结构」页签中查看字段、索引、约束和建表 DDL。 |
| 排查 PostgreSQL 会话 | 在监控页查看活跃会话的 PID、状态、已运行时间和 SQL，以及数据库的连接数和缓存命中率。 |

> [!TIP]
> 按 **⌘K** 打开命令面板，输入表名即可跳转，也可以从这里新建查询或打开数据库监控。

## SQL 工作台

编辑器会根据当前数据库补全对象名，打开过的表还可补全列名。查询执行后，结果、耗时和历史记录都在编辑器下方。常用 SQL 可以保存为片段。分析查询时，点击 **EXPLAIN** 查看数据库采用的执行计划。

| 查询结果 | 执行计划 |
| --- | --- |
| [![SQL 编辑器和按系列汇总的六行查询结果](docs/screenshots/sql-workbench.png)](docs/screenshots/sql-workbench.png) | [![PostgreSQL 执行计划显示扫描、聚合和排序三个算子](docs/screenshots/query-plan.png)](docs/screenshots/query-plan.png) |
| 示例查询从商品表统计每个系列的库存件数和金额。 | 同一条查询先扫描 24 行商品，聚合成 6 个系列，再按金额排序。 |

## 接入 MCP

打开 **偏好设置 → MCP 服务 → 客户端接入**，开启 **HTTP 本地监听**。保持 VeloDB 运行，看到「正在监听」后即可复制地址或所选客户端的配置。默认地址为 `http://127.0.0.1:7332/mcp`，可以在同一页修改端口。下次启动 VeloDB 时会恢复监听。

例如，Codex 可使用以下配置。

```toml
[mcp_servers.velodb]
url = "http://127.0.0.1:7332/mcp"
```

每个 HTTP 会话单独选择数据库。在「访问与工具」中可以关闭接入或调整只读设置。更改端口或只读模式后，HTTP 客户端需要重新连接并选择数据库。

关闭「HTTP 本地监听」即可复制 stdio 启动配置。原有的 `--mcp-stdio` 和 `--read-only` 参数继续有效。

客户端先用 `list_connections` 获取连接 ID，再用 `list_databases` 查看该连接上的数据库。例如，调用 `connect_database` 并传入 `{"connection_id":"<连接 ID>","database":"analytics"}` 后，本次会话的 `list_schemas`、`describe_table`、`run_read_query` 和 `explain_query` 都使用 `analytics`。省略 `database` 会使用连接中保存的默认库。SQLite 连接固定使用所选文件，默认 schema 为 `main`。

原有的独立命令 `velodb-mcp` 也支持这套流程。旧配置中的 `--connection` 会继续将访问范围限定到原来的数据库，移除该参数并重启 MCP 客户端即可启用多连接模式。

## 从源码运行

在 macOS 上准备 Rust stable、Xcode 和 Metal 工具链，然后运行以下命令。

```sh
git clone https://github.com/tyuan511/VeloDB.git
cd VeloDB
cargo run --locked --bin velodb
```
