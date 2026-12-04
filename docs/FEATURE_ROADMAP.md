> [!NOTE]
> **本文已被 [`docs/ROADMAP.md`](ROADMAP.md) 取代**（2026-12-04）。这里的排期与能力矩阵基线是 `v0.6.0`，
> 其中 Neo4j/Cassandra 的原生 Cypher/CQL、MSSQL 网格编辑等条目在 `v0.8.0` 已部分实现。
> 保留本文作为当时的能力审计快照；新的功能清单、优先级打分与验收标准以 `ROADMAP.md` 为准。

# VeloDB 产品功能演进与体验优化调研报告（v0.7+ 规划）

> **基线版本**：`v0.6.0`（含 `3447048` `WHERE/FILTER` 栏列名自动补全）
> **更新日期**：2026-12-04
> **调研范围**：全量代码审计（`src/adapter/*`、`src/ui/*`、`src/mcp/*`、`src/config/*`）及对标产品（TablePlus、DataGrip、Postico 2、DBeaver、RedisInsight、Compass）体验差距分析。

---

## 1. 现状评估与 15 驱动能力矩阵

经过 `v0.5.x` 至 `v0.6.0` 的快速迭代，VeloDB 已完成多窗口工作区、数据网格行内暂存编辑、富格式复制、表内搜索与列统计、参数化 SQL、智能 `EXPLAIN`、单表跨连接 Schema Diff、交互式 ER 图、整库 SQL Dump 导入导出、Redis 纯文本 CLI 与 MongoDB 聚合管道等关键能力。

但从**高频深度使用**与**多引擎一致性**视角审视，当前版本仍存在两条核心断层：
1. **单引擎深度交互断点**：如刚连接未打开表时 SQL 缺少列名补全、宽表无冻结列、已有 `enum_values` / `fk_table` 元数据未用于编辑辅助、检视器缺少时间戳时区换算与行表单直改。
2. **多驱动能力漏斗落差**：15 个内置驱动虽均可连接浏览，但在原生查询语法、网格编辑、外键/索引结构提取、监控与执行计划上覆盖不均。

### 1.1 内置 15 驱动实测能力矩阵（基于 `src/adapter/`）

| 驱动 | 连接形式 | 跨库切换 | 查询工作台语法 | 网格编辑 | 结构详情（索引/FK） | EXPLAIN | 实时监控 | 主要短板 |
| :--- | :--- | :---: | :--- | :---: | :---: | :---: | :---: | :--- |
| **PostgreSQL** | 表单 + URI | ✅ | 原生 SQL | ✅ 暂存 | ✅ 完整 | ✅ JSON | ✅ | 缺少手动事务会话锁、结果集直改 |
| **Supabase** | 表单 + URI | ✅ | 原生 SQL | ✅ 暂存 | ✅ 完整 | ✅ JSON | ✅ | 同 PostgreSQL |
| **CockroachDB** | 表单 + URI | ✅ | 原生 SQL | ✅ 暂存 | ✅ 完整 | ✅ | ❌ | 未接入会话监控指标 |
| **MySQL** | 表单 + URI | ✅ | 原生 SQL | ✅ 暂存 | ✅ 完整 | ✅ JSON | ✅ | 缺少分区/触发器与存储过程浏览 |
| **MariaDB** | 表单 + URI | ✅ | 原生 SQL | ✅ 暂存 | ✅ 完整 | ✅ JSON | ✅ | 同 MySQL |
| **SQLite** | 文件选择 + URI | — | 原生 SQL | ✅ 暂存 | ✅ 完整 | ✅ EQP | ❌ | 不支持直接打开远程 LibSQL |
| **SQL Server** | 仅 URI | ✅ | 原生 T-SQL | ❌ 只读 | ⚠️ 仅列与 PK | ❌ | ❌ | 无连接池、无 FK/索引解析、网格只读 |
| **ClickHouse** | 仅 URI | ✅ | 原生 SQL | ❌ 只读 | ⚠️ 基础列 | ✅ | ✅ | 无连接表单模式、缺少分区管理视图 |
| **MongoDB** | 仅 URI | ✅ | JSON 规范（含聚合） | ✅ 文档窗 | ✅ 索引 | ❌ | ❌ | 不支持 `db.col.find(...)` Shell 语法与监控 |
| **Redis** | 仅 URI | ✅ (`0..15`) | 原生 CLI + JSON | ✅ 键值窗 | — | — | ✅ | 缺少 Stream / PubSub 实时调试面板 |
| **Valkey** | 仅 URI | ✅ (`0..15`) | 原生 CLI + JSON | ✅ 键值窗 | — | — | ✅ | 同 Redis |
| **Elasticsearch** | 仅 URI | ❌ | 仅私有 JSON Spec | ❌ 只读 | ❌ 虚拟单列 | ❌ | ❌ | 不支持 `GET /idx/_search` DevTools 语法与 Mapping 树 |
| **OpenSearch** | 仅 URI | ❌ | 仅私有 JSON Spec | ❌ 只读 | ❌ 虚拟单列 | ❌ | ❌ | 同 Elasticsearch |
| **Neo4j** | 仅 URI | ❌ | 仅私有 JSON Spec | ❌ 只读 | ❌ 虚拟单列 | ❌ | ❌ | **不支持直接输入原生 Cypher 语句** |
| **Cassandra** | 仅 URI | ✅ | 仅私有 JSON Spec | ❌ 只读 | ❌ 虚拟单列 | ❌ | ❌ | **不支持直接输入原生 CQL 语句**、未提取分区键/聚簇键 |

---

## 2. 交互与体验优化清单（UX Polish）

### 2.1 SQL 编辑器：「冷表」字段异步懒加载补全
- **现状痛点**：`src/ui/sql_lsp.rs` 中的 `SqlLspCatalog::columns_by_table` 仅在用户点击打开过某张数据表标签页后才会写入。导致用户新建连接后直接按 `⌘T` 写 `SELECT u. FROM users u JOIN orders o ON ...` 时，`u.` 字段补全和 `ON` 外键推荐均为空。
- **优化方案**：
  - 在 `SqlLspProvider::completions` 与 `hover` 中识别 `extract_sql_aliases` 提取出的 `referenced_tables`。
  - 若发现某张表存在于当前 `schema_objects` 但不在 `columns_by_table` 缓存中，后台单飞（`HashSet<String>` 防重入）调用 `adapter.get_table_structure(schema, table)` 拉取列定义写入 `SqlLspCatalog`，完成后触发编辑器补全刷新。
- **涉及模块**：`src/ui/sql_lsp.rs`、`src/ui/sql_workbench.rs`。

### 2.2 数据网格：宽表冻结列（Pin Columns）、拖拽排布与批量编辑
- **现状痛点**：`TableTabState` 目前支持 `hidden_cols` 与 `col_widths`，但在浏览 25 列以上的业务宽表横向滚动时，`id`、`name`、`order_no` 等定位列会滚出左侧视口；且编辑操作仅限单格修改。
- **优化方案**：
  - **列冻结**：在 `TableTabState` 新增 `pinned_cols: Vec<String>`，表头右键菜单增加「冻结此列 / 固定主键列到左侧 / 取消全部冻结」，渲染层将冻结列固定在左侧独立容器并绘制阴影分割线。
  - **列顺序拖拽**：支持按住表头横向拖拽调整当前会话列显示顺序。
  - **多行同列批量赋值与 TSV 粘贴**：当 `checked_rows` 勾选多行时，支持右键「批量修改此列值 / 批量设为 NULL」；在网格聚焦时按 `⌘V` 若识别到多行制表符分隔文本（来自 Excel / Google Sheets / 另一张表），自动按当前列顺序批量生成 `StagedChangeKind::Insert` 暂存行。
- **涉及模块**：`src/ui/data_grid.rs`、`src/ui/state.rs`。

### 2.3 元数据驱动的智能单元格编辑控件
- **现状痛点**：`ColumnDef` 已解析出 `enum_values: Vec<String>`、`fk_table`、`fk_column` 与 `data_type`，但行内编辑与检视器仍全部退化为纯文本输入，手填枚举值或外键 ID 极易输错。
- **优化方案**：
  - **Enum 列**：双击行内编辑或点击检视器时直接弹出 `enum_values` 可搜索候选下拉菜单。
  - **Boolean 列**：支持空格键或点击复选胶囊一键切换 `true` / `false` / `NULL`。
  - **外键列（FK Picker）**：编辑带 `fk_table` 的单元格时提供「搜索关联记录」浮层，输入关键词检索目标表前 20 条记录（展示目标 PK + 首个文本展示列，如 `42 · alice@example.com`），点选自动回填主键值。
- **涉及模块**：`src/ui/data_grid.rs`、`src/ui/inspector.rs`。

### 2.4 右侧检视器（Inspector）：多模态解析与「行表单」就地编辑
- **现状痛点**：
  1. `docs/DESIGN_SPEC.md` 规划过的「`Timestamptz` 自动展示 UTC + 本地时区换算」在 `src/ui/inspector.rs` 中尚未落地，Unix 秒/毫秒整数时间戳（如 `1764825600`）也需心算转换。
  2. 「行表单（Row Inspector）」页签目前仅作只读卡片展示，点击任意字段会强制跳回「单元格检视」页签才能修改，且在 40+ 列宽表下缺少字段名搜索框。
  3. 二进制列（`bytea` / `BLOB`）或图片 URL / Base64 字符串缺乏直观预览。
- **优化方案**：
  - **时间智能副栏**：当列类型为日期时间，或文本/数值匹配 ISO-8601 / 10 位秒 / 13 位毫秒时间戳时，在检视器底部状态栏实时并排展示 `UTC`、`Local`、相对时间（如 `3 小时前`）及一键填入 `NOW()` 按钮。
  - **行表单搜索与直改**：在「行表单」顶部增加字段名/值过滤输入框（支持「仅看已修改字段 / 隐藏 NULL 字段」），点击字段直接在当前行表单内展开内联输入框，`Enter` 或失焦即写入暂存区，无需来回切换页签。
  - **二进制与编码预览**：支持 Hex 十六进制视图、Base64 解码文本预览、JWT Payload 解码只读预览及 PNG/JPEG/WebP/SVG 缩略图渲染。
- **涉及模块**：`src/ui/inspector.rs`、`src/ui/state.rs`。

### 2.5 反向外键导航（Incoming References / Referenced By）
- **现状痛点**：当前支持子表跳父表（如 `orders.user_id → users.id`），但在 `users` 表查看某位用户时，无法得知哪些表外键指向了 `users`，也无法一键查看该用户名下的 `orders`、`payments`。
- **优化方案**：基于已加载或按需扫描的 schema 外键反向索引，在父表行右键菜单及「行表单」底部提供「查看关联子表记录 ▸」（列出 `orders.user_id`、`addresses.user_id` 等），点击即在新标签页打开对应子表并自动带上 `WHERE user_id = <pk>`。
- **涉及模块**：`src/ui/data_grid.rs`、`src/ui/inspector.rs`、`src/ui/app.rs`。

### 2.6 连接管理与 SSH 隧道打磨
- **SSH Agent 与 `~/.ssh/config` 支持**：当前 `src/adapter/ssh_tunnel.rs` 仅支持显式填写单个私钥路径或密码。企业研发大量使用 1Password SSH Agent、YubiKey 或系统 `ssh-agent`（通过 `SSH_AUTH_SOCK` 暴露），补充 Agent 认证模式与 `~/.ssh/config` Host 下拉导入可大幅降低配置门槛。
- **全驱动「标准表单 ↔ URI」双模式切换**：目前 `DbDriver::uses_uri_form()` 将 SQL Server、ClickHouse、MongoDB、Redis 等固定为纯 URI 输入框，对不熟悉特殊字符 URL 编码（如密码含 `@`、`#`、`/`）的用户容易踩坑。统一提供「表单填写 / URI 粘贴」双向实时同步切换更友好。
- **连接卡片一键克隆**：方便从已有 Staging 连接快速复制修改库名创建 Prod 或只读连接。
- **涉及模块**：`src/adapter/ssh_tunnel.rs`、`src/adapter/catalog.rs`、`src/ui/modals.rs`、`src/ui/launcher.rs`。

---

## 3. 多引擎能力对齐与新驱动拓展

### 3.1 Neo4j / Cassandra / Elasticsearch 原生查询语法直通
- **问题定位**：`src/adapter/neo4j.rs` 与 `src/adapter/cassandra.rs` 的 `execute_sql` 目前直接调用 `parse_doc_query_spec(sql)`，强制要求输入 `{"collection":"User","filter":{...}}` 格式。任何熟悉图数据库或宽列库的用户在工作台输入 `MATCH (n:User) RETURN n LIMIT 20` 或 `SELECT * FROM system.local` 都会收到 JSON 解析报错。
- **实现方案**：
  - **Neo4j**：若去除注释与空白后首字符不为 `{`，直接作为原生 Cypher 通过 `neo4rs::query(raw)` 执行，动态遍历 `BoltRow` 字段提取多列表格结果；在 `read_only` 或 `safe_mode` 下对 `CREATE`、`MERGE`、`DELETE`、`DETACH DELETE`、`SET`、`REMOVE`、`DROP`、`CALL dbms.` 做只读拦截或二次确认。
  - **Cassandra / ScyllaDB**：首字符不为 `{` 时直通执行原生 CQL，利用 `scylla` 返回的 `ColumnSpec` 元数据渲染真实多列类型表格（同时在 `get_table_structure` 中查询 `system_schema.columns` 展示 Partition Key 与 Clustering Key，替代现在的虚拟单列 `document`）。
  - **Elasticsearch / OpenSearch**：支持识别 `GET /orders/_search\n{...}` 或 `POST /orders/_count` Kibana DevTools 风格请求，并解析 `_mapping` 展示真实字段树。
- **涉及模块**：`src/adapter/neo4j.rs`、`src/adapter/cassandra.rs`、`src/adapter/search.rs`。

### 3.2 SQL Server 适配器深度补齐
- **连接池化**：引入轻量异步连接复用（如 `bb8` 或内部空闲连接池），消除每次分页、排序、补全都重新走 TCP + TLS + TDS 登录握手的开销。
- **完整表结构提取**：在 `src/adapter/sqlserver.rs` 的 `get_table_structure` 中补充查询 `sys.indexes`、`sys.foreign_keys`、`sys.columns.is_identity` 与 `sys.extended_properties`（字段注释），打通 SQL Server 的外键跳转、克隆行跳过自增列与 ER 图连线。
- **网格暂存写、监控与执行计划**：开启 `supports_grid_edit`（生成带 `[schema].[table]` 引号的事务 DML）、基于 `sys.dm_exec_requests` / `sys.dm_exec_sessions` 接入服务器监控与 `KILL <spid>`，并支持 `SET SHOWPLAN_ALL ON` / `SHOWPLAN_XML` 执行计划解析。

### 3.3 高价值新纯 Rust 驱动评估
1. **DuckDB（强烈推荐 P1/P2）**：
   - **定位契合度**：数据分析师与后端工程师高频需要直接查询本地 `.parquet`、`.csv`、`.jsonl` 或 `.duckdb` 文件。接入 `duckdb` crate 后，VeloDB 可支持「拖入任意 Parquet/CSV 文件直接当成数据库表浏览、筛选、聚合与导出」，成为 macOS 上最轻快的本地分析工作台。
2. **LibSQL / Turso**：
   - 基于 HTTP/WebSocket 协议直连远程 Turso / `sqld` 实例，复用全部 SQLite 方言 UI 与语法特性。

---

## 4. 核心差异化新功能设计

### 4.1 整库级 Schema Diff（Database-wide Schema Diff）
- **现状局限**：`src/ui/schema_diff.rs` 目前仅支持单表对单表比较，且只比对了列和普通索引，未比对外键约束（`constraints`）、视图（`views`）和列注释（`comment`）。
- **升级方案**：
  - 支持在表选择器中选择 **「全部数据表（整库对比）」** 模式。
  - 并发拉取两侧表清单与结构，左侧展示差异树：`[+ 新增表 (3)]`、`[- 缺失表 (1)]`、`[~ 结构变更表 (5)]`、`[= 一致表 (42，默认折叠)]`。
  - 点击任一变更表在右侧展示字段、索引、外键、注释细粒度差异，支持按表勾选并汇总生成带事务包装（如 PostgreSQL `BEGIN; ... COMMIT;`）的整库迁移 SQL 脚本。
- **涉及模块**：`src/ui/schema_diff.rs`。

### 4.2 SQL 工作台进阶闭环
1. **单表查询结果直接编辑（Editable Result Set）**：
   - 解析当前执行的 `SELECT` 语句，当判定为无聚合/`GROUP BY`/`DISTINCT`/`UNION` 的单表查询，且返回列中包含该表全部主键列时，解锁结果集行内双击编辑与检视器写回，复用现有 `StagedChange` 管道预览 SQL 并提交。
2. **手动事务控制模式（Interactive Transaction Session）**：
   - 在工作台顶部增加「自动提交 / 手动事务」切换。开启手动事务后，为当前 SQL 标签页绑定独占数据库连接并执行 `BEGIN`，状态栏高亮显示 **「事务未提交（已执行 N 条语句）」** 及快捷 `COMMIT` / `ROLLBACK` 按钮，连接断开或关闭标签页前强提示未决事务。
3. **结果集一键轻量图表（Quick Chart）与固定结果对比（Pin Result）**：
   - 在 `SqlResultTab` 增加 `图表 (Chart)` 子页签，基于 GPUI Canvas 提供零外部依赖的柱状图、折线图与水平排行条形图，自动选取首个时间/文本列为 X 轴、数值列为 Y 轴（支持下拉切换列），满足日常按天订单量/营收趋势速览。
   - 支持点击「固定此结果」保留当前结果快照，修改 SQL 再次运行后可并排或切换对比前后差异。
4. **查询历史上下文升级**：
   - 扩展 `src/config/mod.rs` 中的 `QueryHistoryEntry`（通过 `#[serde(default)]` 向前兼容旧 `history.json`），新增 `conn_id`、`conn_name`、`database`、`row_count`、`is_error` 字段，在历史面板支持按「当前连接 / 当前库 / 仅看报错」筛选。

### 4.3 智能数据导入建表向导与 `.xlsx` / Parquet 流转
- **从文件直接新建表（Import to New Table）**：在侧边栏数据库/表分组右键新增「从文件导入为新表…」，拖入 CSV / TSV / JSON / NDJSON 文件后，扫描前 500 行自动推断最窄安全类型（`bigint` → `double precision` → `boolean` → `timestamptz` → `jsonb` → `text`），允许用户在弹窗内微调表名、列名、类型与主键，一键执行 `CREATE TABLE` + 批量分块导入。
- **Excel (`.xlsx`) 导入与导出**：引入纯 Rust 生态成熟的 `calamine`（读取 `.xlsx`/`.xls` 多 Sheet）与 `rust_xlsxwriter`（流式写出带表头冻结与列宽自适应的 `.xlsx`），解决运营与财务协作中最常见的 CSV 中文乱码（Excel 打开无 BOM UTF-8 乱码）与长数字科学计数法截断痛点（顺带可在 CSV 导出中提供「附带 UTF-8 BOM 兼容 Excel」选项）。

### 4.4 ER 关系图进阶：布局记忆、高清导图与逻辑外键推断
- **布局持久化**：将用户拖拽调整后的 `ErNode (x, y)` 坐标按 `conn_id + database + schema` 缓存在本地 `~/.config/velodb/er_layouts.json`，重新打开或刷新表结构时保留已有节点位置，仅对新增表做增量排布。
- **图像导出**：除现有「复制 Mermaid」外，支持一键导出当前画布为矢量 **SVG**（纯代码拼接卡片与三次贝塞尔曲线，体积极小且无限缩放清晰）或高清 PNG。
- **逻辑外键智能推断开关**：针对大量互联网业务库出于性能规范不建物理 `FOREIGN KEY` 的现状，在工具栏增加「推断同名逻辑外键」开关——自动将 `xxx_id`（如 `user_id`、`order_id`）用虚线关联到 `xxx` / `xxxs` 表的 `id` 主键，让无物理外键的存量库也能秒出架构关系图。

### 4.5 MCP 2.0：打造 AI Agent 最安全的数据库底座
VeloDB「不内置臃肿聊天窗，通过本地 MCP 赋能外部 Agent」的定位极具辨识度，建议从以下四点拉开代差：
1. **修正设置页一致性并扩充一键接入生态**：
   - 在 `src/ui/mcp_settings.rs` 的「可用工具」列表中补上已在 `src/mcp/mod.rs` 实现但漏展示的 `search_objects`。
   - 扩充客户端配置生成器，新增 **Claude Desktop**、**Windsurf**、**Zed**、**Cline / Roo Code** 与 **Gemini CLI** 模板。
   - 兑现 `SettingsCategory::Mcp` 描述中的本机 HTTP 接入能力（可选开启 `127.0.0.1:<port>` Streamable HTTP + Bearer Token 鉴权），方便容器内或浏览器端 Agent 连接。
2. **上下文友好的脱敏采样工具 `sample_table_rows`**：
   - Agent 直接调 `run_read_query("SELECT * FROM ...")` 常因超长文本、嵌套大 JSON 或 Base64 字段撑爆 Token 窗口，且存在隐私泄露风险。
   - 新增 `sample_table_rows(table, schema?, limit=10, max_cell_chars=200, mask_sensitive=true)`：自动裁剪大字段并标注字节长度，同时默认对匹配 `password`、`passwd`、`secret`、`token`、`api_key`、`id_card`、`phone` 规则的列值做掩码脱敏（如 `138****5678` / `[REDACTED]`）。
3. **线上排障诊断工具 `get_server_health`**：
   - 将 `DatabaseAdapter::get_server_metrics()` 能力暴露给 MCP，让 Agent 一键获取当前活跃慢查询、阻塞会话、缓存命中率与最大表体积排行，辅助研发秒级定位线上数据库抖动。
4. **「Agent 拟稿 → VeloDB 窗口确认」安全写入交接（`open_sql_in_velodb`）**：
   - 保持 MCP 默认 `--read-only` 绝对安全的前提下，提供 `open_sql_in_velodb(connection_id, database?, title?, sql)` 工具（通过本机 Unix Domain Socket / Named Pipe 通知正在运行的 VeloDB 主进程）。
   - Agent 分析完表结构与数据后，可将拟好的 `UPDATE` / `ALTER TABLE` 修复脚本直接推送到 VeloDB 前台新建 SQL 标签页中，由开发者利用 VeloDB 原生语法高亮、参数弹窗与高危二次确认框完成最终审核与执行，形成完整的 **Human-in-the-Loop** 闭环。

---

## 5. v0.7.0 分优先级实施路线图

> 所有核心体验优化、连接基建、MCP 2.0 诊断/脱敏能力与主力生产力特性统一收口至 **`v0.7.0`**，按以下优先级分批落地；涉及底层抽象重构的高危项（宽表双区冻结列、手动事务会话锁、结果集直改、DuckDB/SQL Server 深度化）留待 `v0.8.0+` 独立演进。

### P0-1：高频查询与检视体验闭环
- [x] **SQL LSP 冷表字段异步懒加载**：识别 `FROM` / `JOIN` 未缓存表后台单飞拉取结构并支持 `schema.table` 消歧（`src/ui/sql_lsp.rs`、`src/ui/sql_workbench.rs`）。
- [x] **查询历史上下文升级**：记录 `conn_id`、`conn_name`、`database`、`row_count`、`is_error`，支持按当前连接/库与报错过滤（`src/config/mod.rs`、`src/ui/sql_workbench.rs`）。
- [x] **检视器时间戳自动换算与行表单搜索/直改**：识别日期时间及 Unix 秒/毫秒时间戳实时展示 UTC / Local / 相对时间与一键 `NOW()`；行表单支持字段搜索、筛选与内联直改写回暂存区（`src/ui/inspector.rs`、`src/ui/state.rs`）。
- [x] **CSV 导出支持 UTF-8 BOM**：兼容 Excel 直接打开中文不乱码（`src/ui/export_import.rs`）。

### P0-2：连接基建与断线自愈
- [x] **SSH Agent（`SSH_AUTH_SOCK`）与 `~/.ssh/config` 导入**：支持 1Password / 系统 SSH Agent 认证，连接弹窗支持从 `~/.ssh/config` 一键导入跳板机配置（`src/adapter/ssh_tunnel.rs`、`src/ui/modals.rs`）。
- [x] **连接卡片一键克隆**：快速复制现有连接配置用于创建 Staging/Prod/只读变体（`src/ui/launcher.rs`）。
- [x] **休眠唤醒与断线自动重连**：检测 SSH 隧道与数据库连接失效后支持自动重建隧道与刷新会话（`src/adapter/ssh_tunnel.rs`、`src/ui/app.rs`）。

### P0-3：MCP 2.0 差异化能力强化
- [x] **MCP 设置页补齐**：补充 `search_objects` 工具展示，新增 Claude Desktop、Windsurf、Zed、Cline/Roo Code、Gemini CLI 配置模板（`src/ui/mcp_settings.rs`）。
- [x] **上下文友好脱敏采样工具 `sample_table_rows`**：支持大字段截断并标注长度，自动对敏感字段名进行掩码脱敏（`src/mcp/mod.rs`）。
- [x] **线上排障诊断工具 `get_server_health`**：通过 MCP 暴露活跃慢查询、连接健康与表体积排行（`src/mcp/mod.rs`）。

### P0-4：多引擎原生查询直通
- [x] **Neo4j & Cassandra 原生查询直通**：支持直接运行原生 Cypher 与 CQL，补齐只读/安全模式写操作拦截，并为 Cassandra 提取真实 `system_schema.columns` 字段与分区键/聚簇键结构（`src/adapter/neo4j.rs`、`src/adapter/cassandra.rs`）。

### P1-1：数据网格智能编辑与反向外键
- [x] **元数据驱动编辑控件**：Enum 下拉候选、Boolean 快捷切换（`src/ui/data_grid.rs`、`src/ui/inspector.rs`）。
- [x] **多行批量赋值与 TSV 粘贴暂存**：勾选多行批量修改列值/设为 NULL；网格聚焦 `⌘V` 识别多行 TSV 自动生成暂存插入行（`src/ui/data_grid.rs`）。
- [x] **反向外键导航（Referenced By）**：在父表行右键菜单及行表单展示指向当前表的子表外键，一键跳转并附带 `WHERE` 过滤（`src/ui/data_grid.rs`、`src/ui/inspector.rs`、`src/ui/app.rs`）。

### P1-2：ER 关系图进阶与整库级 Schema Diff
- [x] **ER 图布局记忆、导出 SVG 与逻辑外键推断**：节点坐标按连接/库/Schema 持久化；一键导出高清矢量 SVG；支持「推断同名逻辑外键」虚线关联（`src/ui/er_diagram.rs`）。
- [x] **整库级 Schema Diff**：支持跨连接全表对比（新增/缺失/变更/一致分组）、外键约束与列注释对比，以及事务包装的整库迁移脚本生成（`src/ui/schema_diff.rs`）。

### P1-3：`.xlsx` 导入导出与文件自动推断建表
- [x] **Excel (`.xlsx`) 导入导出**：引入 `calamine` 与 `rust_xlsxwriter` 支持多 Sheet 读取与带样式/自适应列宽写出（`src/ui/export_import.rs`）。
- [x] **从文件自动推断建表（Import to New Table）**：扫描 CSV/TSV/JSON/NDJSON/XLSX 样本行推断字段类型、允许调整表名/列类型/主键并一键建表入库（`src/ui/export_import.rs`、`src/ui/sidebar.rs`）。

### v0.8.0+ 远期演进（独立攻关）
- [ ] **宽表冻结列（Pin Columns）与列拖拽排序**（独立攻关 GPUI 双区滚动同步）。
- [ ] **MCP `open_sql_in_velodb`**（跨进程 Human-in-the-Loop 审核投递）。
- [ ] **SQL 工作台高阶闭环**：引入正式 SQL AST 解析器后落地单表结果集直改、手动事务会话锁、轻量图表与固定结果对比。
- [ ] **FK Picker、URI 驱动双模式表单、SQL Server 全面工程化、DuckDB（动态库方案评估）**。
