<p align="center">
  <img src="assets/app_icon_256.png" width="96" height="96" alt="VeloDB 应用图标">
</p>

<h1 align="center">VeloDB</h1>
<p align="center"><strong>为 macOS 打造的原生 PostgreSQL 与 MySQL 工作台</strong></p>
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
2. 打开 VeloDB，选择 **新建数据库连接**，填写连接信息后点 **保存并连接**。已有 `postgresql://` 或 `mysql://` 连接串时，也可以粘贴到启动页，点击 **直连**。
3. 从左侧打开一张表浏览数据，或按 **⌘T** 新建查询。输入 `SELECT version();` 并按 **⌘↩**，即可在结果区看到当前数据库的版本。

VeloDB 默认在启动时检查更新。点击标题栏的 **发现新版**，或进入 **偏好设置 → 软件更新**，即可下载新版。保存当前工作后，点击 **重启并安装** 完成升级。也可以在这里关闭启动检查，或手动检查更新。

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

客户端先用 `list_connections` 获取连接 ID，再用 `list_databases` 查看该连接上的数据库。例如，调用 `connect_database` 并传入 `{"connection_id":"<连接 ID>","database":"analytics"}` 后，本次会话的 `list_schemas`、`describe_table`、`run_read_query` 和 `explain_query` 都使用 `analytics`。省略 `database` 会使用连接中保存的默认库。

原有的独立命令 `velodb-mcp` 也支持这套流程。旧配置中的 `--connection` 会继续将访问范围限定到原来的数据库，移除该参数并重启 MCP 客户端即可启用多连接模式。

## 从源码运行

在 macOS 上准备 Rust stable、Xcode 和 Metal 工具链，然后运行以下命令。

```sh
git clone https://github.com/tyuan511/VeloDB.git
cd VeloDB
cargo run --locked --bin velodb
```
