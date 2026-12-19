# VeloDB 功能路线图（v0.9 → v1.0）

> **状态**：决策文档 · 2026-12-04
> **基线**：`v0.8.0`（68 commits，8 天）
> **输入**：`docs/FEATURE_ROADMAP.md`（v0.6 时代的能力审计，部分条目已过期）、DBX 与 RustGrid 两轮对标（含本机实测）、`src/` 源码逐项核对
> **本文替代** `docs/FEATURE_ROADMAP.md` 作为排期依据；旧文档保留为历史快照。

---

## 0. 一句话策略

**不追引擎数量，先把「一票否决项」补齐；用 MCP 和原生性能守住差异化，用工程纪律把「快」变成可信。**

三个月的迭代顺序：

1. **别让人因为缺功能而不选我们** —— 账号权限、数据比对、MSSQL 可写
2. **把 DBA 的日常动作做到不丢人** —— 表设计器、备份还原、导入向导
3. **把「数据库 × AI Agent」这个位置占住** —— MCP 2.0 + 公开基准

---

## 1. 对标结论（决定优先级的事实）

| | DBX | RustGrid |
| --- | --- | --- |
| 性质 | 团队项目，广度 + 生态 + 分发 | 单人起家，同栈同定位 |
| 规模 | 32.4k star · ~450 贡献者 · 单版 98k 下载 | 672 star · 8 贡献者 · 单版 ~250 下载 |
| 强项 | 100+ 引擎、内置 AI、Docker/CLI/插件、Kafka/etcd 等中间件控制台 | 账号权限、数据同步、`.rgbak` 备份、按引擎分页的表设计器、Oracle + ODBC、三协议隧道 |
| 弱项 | 架构成本高（本机实测空闲 285 MB，Tauri + WebView） | 只有 9 个引擎；**无 MCP、无 AI、无 ER 图、无会话监控** |
| 对我们的威胁 | 广度上不可追，团队场景直接出局 | **同一条赛道上的正面竞争，且 DBA 场景比我们全** |

两条可直接引用的实测（macOS / M4 / 16 GB，双方官方发布包）：

- 空闲内存：**VeloDB 31 MB** · RustGrid 90 MB（其官网自报 88 MB）· DBX 285 MB
- 安装包：VeloDB 12.1 MB · RustGrid 12.8 MB · DBX 44.7 MB

**结论**：对 DBX 的优势是架构级的（可以写进官网）；对 RustGrid 的优势只是工程量（3 倍内存、引擎广度、MCP），必须靠持续投入维持。

---

## 2. 目标用户与边界

**我们要服务的人**

1. 单人开发者 / 3–5 人小团队：同时连 PG、MySQL、Mongo、Redis，最在意打开快、编辑安全。
2. 要把库接给 AI Agent 的人：Claude Code / Cursor 用户，需要一个零依赖的 MCP 入口。
3. 内网 / 离线 / 信创场景：不能装 JVM、不能连外网下驱动、要能连国产库。

**明确不做（写下来是为了不再讨论）**

- ❌ 不与 DBX 比引擎数量（100+），不做插件市场。
- ❌ 不做 Docker Web 版 / 团队协作服务端（会摧毁 GPUI 的单机优势）。
- ❌ 不做「DBA 全家桶」级别的运维平台（升级编排、审计合规、权限审批流）。
- ❌ 不做内置 AI 助手的模型托管（只做 MCP，让用户的 agent 自己来）。

---

## 3. 当前实况（v0.8.0，源码核对）

只列**会让人放弃我们**的项，避免自我感觉良好。

| 能力 | 实况 | 证据 |
| --- | --- | --- |
| 网格可写 | 仅 PG / MySQL / MariaDB / SQLite | `DbDriver::supports_grid_edit` |
| SQL Server | **网格只读**、无 EXPLAIN、无会话监控 | `sqlserver.rs` 返回「网格暂为只读」 |
| ClickHouse | 网格只读（与 RustGrid 持平），可执行 DDL | `supports_grid_edit` 未含 CH |
| 账号与权限管理 | **完全没有** | 无 `privilege` 相关模块 |
| 数据比对 / 行级同步 | **完全没有**（只有结构 Schema Diff） | 无 `data_diff` 相关代码 |
| 备份还原 | 只有 SQL dump / 导入，无自有容器 | `src/ui/db_dump.rs` |
| 表设计器 | 列 / 索引 / 约束 / DDL，缺检查、触发器、分区、注释 | `src/ui/alter_structure.rs` |
| Oracle / 通用 ODBC / SQLCipher | **完全没有** | `Cargo.toml` 无相关依赖 |
| 隧道 | 仅 SSH | `src/adapter/ssh_tunnel.rs` |
| Redis | 仅单机 `Client::open`，**无 Sentinel / Cluster** | `redis.rs:60` |
| 导入 | 有 XLSX/CSV 导入，缺列映射向导与自动建表 | `src/ui/export_import.rs` |
| 会话监控 | PG/MySQL/CH/Redis/Mongo/Neo4j/Cassandra 有实现，MSSQL 无 | 各 adapter `get_server_metrics` |
| MCP | 10 个工具，只读守卫 + PII 脱敏 | `src/mcp/mod.rs` |
| i18n / 自动更新 | 中英；仅 macOS 应用内自更新 | `src/i18n.rs`、`src/updater.rs` |

---

## 4. 优先级打分

四个维度各自 1–5 分，**得分 = (R×2 + F×1.5 + D×1.5) / C**：

- **R（流失风险）**：缺了会不会让人直接不用我们（5 = 一票否决）
- **F（频次）**：目标用户多久用一次
- **D（差异化）**：1 = 只是追平竞品，5 = 竞品都没有
- **C（成本）**：1 = 一天内，5 = 两周以上

| # | 功能 | R | F | D | C | 得分 | 目标版本 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 基准脚本 + README 实测数字 | 2 | 1 | 3 | 1 | **10.0** | v0.9 |
| 2 | 导入向导（列映射 + 自动建表） | 3 | 3 | 2 | 2 | **6.8** | v0.9 |
| 3 | ClickHouse 行导入 + 设计器补齐 | 3 | 2 | 2 | 2 | **6.0** | v0.9 |
| 4 | MCP 2.0（写操作分级 + 审计） | 2 | 3 | 5 | 3 | **5.3** | v1.0 |
| 5 | SOCKS5 / HTTP 隧道 | 3 | 2 | 1 | 2 | **5.3** | v0.10 |
| 6 | i18n 扩俄/西 | 1 | 1 | 1 | 1 | **5.0** | 随手 |
| 7 | MSSQL 网格可写 + 监控 + EXPLAIN | 5 | 2 | 1 | 3 | **4.8** | v0.9 |
| 8 | Redis Cluster / Sentinel | 4 | 2 | 2 | 3 | **4.7** | v0.10 |
| 9 | SQLCipher | 3 | 1 | 1 | 2 | **4.5** | v0.10 |
| 10 | 数据比对 + 行级同步 | 5 | 3 | 2 | 4 | **4.4** | v0.9 |
| 11 | Oracle 或通用 ODBC（二选一） | 5 | 2 | 3 | 4 | **4.4** | v0.10 |
| 12 | 账号与权限管理器 | 5 | 3 | 1 | 4 | **4.0** | v0.9 |
| 13 | 表设计器补齐（检查/触发/分区/注释） | 3 | 3 | 1 | 3 | **4.0** | v0.10 |
| 14 | 备份容器 `.vbak` + 还原 | 3 | 2 | 2 | 3 | **4.0** | v0.11 |
| 15 | DuckDB（原生驱动，独立构建变体） | 3 | 2 | 3 | 5 | **2.7** | v0.10 |
| 16 | 团队 / Web 版 | 2 | 2 | 4 | 5 | **2.6** | 不做 |
| 17 | ER 图跨库 + 导出 | 2 | 2 | 3 | 5 | **2.3** | 不做 |

**硬规则（压过得分）**：R ≥ 4 且 D ≤ 2 的项——别人有、我们没有、缺了会被一票否决——一律进当前版本。即 #7、#10、#12、#11。

---

## 5. 版本排期与验收标准

### v0.9.0 ·「不再被一票否决」（目标 2 周）

**0. 缺陷修复（先于新功能，来自 RustGrid 全部 73 个 issue 的对位核对，2026-12-04）**

| # | 缺陷 | 位置 | 验收 |
| --- | --- | --- | --- |
| B1 | **分页顺序不稳定**（无排序时不加 `ORDER BY`，翻页会重复/漏行） | `postgres.rs:1230`、`mysql.rs:865`、`sqlite.rs:419`、`clickhouse.rs:419` | 统一稳定排序 helper：主键 → 唯一索引 → `ctid`/`rowid` → 全列；回归测试：翻页三次无重复主键 |
| B2 | **崩溃无诊断信息**（`panic="abort"` + 无 hook） | `src/main.rs` | 写 `crash.log`（版本 / 驱动 / 最近 SQL / 栈）；下次启动提示上次异常退出 |
| B3 | **无运算符筛选退化成全列 `ILIKE`** | `postgres.rs:1206-1223` | 只扫文本类列；估算超阈值给出「全表扫描」提示；筛选查询加超时 |
| B4 | **提交/删除无忙碌反馈** | `src/ui/data_grid.rs` | 暂存栏 spinner + 提交期间禁用按钮 |
| B5 | **PostgreSQL ≤ 10 因 `prokind` 失败** | `postgres.rs:886` | 按 `server_version_num` 分支；顺手审计其他 11+/12+ 才有的列 |

B1、B2 为 P0（数据正确性 / 可诊断性），其余 P1。全部为 S 级工作量。

> **进度（2026-12-19，v0.9.13）**：B1、B2 已在 v0.9.0 完成；B4（提交期间冻结暂存 + 忙碌反馈，同时堵住双击重复提交）与 B5（按 `server_version_num` 选择 `prokind` / `proisagg` 谓词，PG 10.23 实测）已完成；B3 完成一半——裸词搜索跳过 `bytea`/几何列，"大表全表扫描提示"与"筛选超时"待做。

**1. MSSQL 网格可写 + 会话监控 + EXPLAIN**（M）

- 在 `sqlserver.rs` 实现 `commit_staged_changes`，按 `supports_grid_edit` 放开 MSSQL。
- 复用 `data_grid.rs` 已有的 `is_mssql` 生成分支（当前已能拼 `INSERT/UPDATE`）。
- 监控接 `sys.dm_exec_sessions` + `sys.dm_exec_requests`；EXPLAIN 用 `SET SHOWPLAN_XML ON` 或 `sys.dm_exec_query_plan`。
- **验收**：一条 UPDATE + 一条 INSERT + 一条 DELETE 进暂存栏 → 预览 SQL → 原子提交成功；人为造主键冲突后整批回滚 0 行；监控页能看到会话并可 kill。

**2. 数据比对 + 行级同步**（L）

- 新模块 `src/ui/data_diff.rs`：按主键分批取两侧行哈希，产出 `added / removed / changed` 三类差异。
- 差异表可下钻到字段级，右侧生成 `INSERT/UPDATE/DELETE` 脚本，支持「只同步选中表」「只应用选中行」。
- 复用 `schema_diff.rs` 的双连接 UI 骨架与执行入口。
- **验收**：两张各有 10 万行的表比对完成 < 5 s（本机 PG）；100 条差异可生成脚本并执行；失败整批回滚。

**3. 账号与权限管理器**（L）

- 先做 PG / MySQL / MariaDB / SQL Server：用户列表、角色、库级与对象级权限、`CREATE USER / GRANT` 生成与预览。
- 入口放在侧栏数据库节点右键 + 顶部工具条，按驱动能力显示。
- **验收**：新建用户 + 授 `SELECT` 到某表 → 预览 SQL → 执行后 flushes 列表能看到；删除用户有二次确认。

**4. 导入向导（列映射 + 自动建表）**（M）

- `export_import.rs` 已有 XLSX/CSV 读取，补三步流程：源文件 → 列映射与类型推断 → 目标表（新建或追加）+ 预览前 20 行。
- **验收**：GB18030 编码的 CSV、双行表头的 XLSX 都能正确识别；自动建表后行数与源文件一致。

**5. ClickHouse 行导入 + 设计器补齐**（S）

- 打开 CH 的「导入到已有表」与注释/默认值编辑，保持网格只读（与竞品持平，不硬做可写）。
- **验收**：导入 1 万行 CSV 成功；表注释改动生成的 `ALTER TABLE ... COMMENT` 可执行。

**6. 基准脚本 + README 实测数字**（S）

- 新增 `scripts/bench/`：`memory.sh`（RSS 采样）、`startup.sh`（到窗口出现）、`grid.sh`（首屏 / offset 10 万 / 100 万 / 点查 / 过滤排序）与 `report.md` 生成。
- README 增加「Benchmarks（可复现）」小节，链接脚本与机器配置。
- **验收**：任何人 `git clone && ./scripts/bench/run.sh` 能复现出 README 里那张表。

### v0.10.0 ·「DBA 日常不丢人」（+3 周）

- **Oracle 或通用 ODBC（二选一）**（L）：优先 ODBC —— 运行时 `libloading` 加载、可选 feature、不增链接期依赖，一次覆盖达梦 / DB2 / Kingbase；Oracle 用纯 Rust `oracledb` 瘦驱动（无需 Instant Client）作为备选。
- **表设计器补齐**（M）：检查约束、触发器、分区、列/表注释、索引前缀与排序方向，全部带 SQL 预览。
- **Redis Cluster / Sentinel**（M）：`redis::Client` 换成集群/哨兵客户端，键列表与 CLI 都要能用。
- **SQLCipher**（S）：SQLite 连接页加加密模式与密码（走 keyring）。
- **SOCKS5 / HTTP 隧道**（M）：与现有 SSH 隧道同一条通路抽象。
- **DuckDB 原生驱动（构建变体）**（M）：`duckdb` crate 的 `bundled` 特性编译进 DuckDB C++ 核心，用 Cargo feature `duckdb` 控制，**默认不打开**；主产物维持现状体积，另出一个 `VeloDB-full` 构建。实现按 SQLite 适配器的模板走（同一个嵌入式文件库形态，`information_schema` / `duckdb_*` 函数代替 `pragma_*`，`EXPLAIN ANALYZE` 输出接现有执行计划视图）。
  - **验收**：能打开 / 新建 `.duckdb` 文件，浏览 schema 与表结构、分页浏览与暂存编辑（DuckDB 支持事务 DML）、读 CSV/Parquet 建表（`read_csv_auto`）。
  - **体积门槛**：实测已确定代价是 **+25.4 MB**（见 §9 D1），因此不并入主二进制，否则会推翻「12 MB 安装包」这条定位。

### v0.11.0 / v1.0.0 ·「占住 Agent 时代的位置」（+4 周）

- **MCP 2.0**（L）：写操作三级策略（read_only / safe_write / high_risk_write）、每次调用的审计日志落盘、资源模板（`db://<conn>/<schema>/<table>`）、`explain_sql` / `table_stats` 工具。**这是竞品全都没有的一块，要写进首屏和文档首页。**
  - ⚠️ **时间窗口收窄**：RustGrid 的 MCP PR（#68，`crates/rustgrid-mcp`，HTTP `/mcp` + `/sse`）已于 2026-11-19 合并，只是当前 main 里被撤掉了。他们随时可以恢复——若把 MCP 2.0 挤进 v0.10，这个差异就从「只有我们有」变成「我们更完整」，差别很大。
- **备份容器 `.vbak` + 还原**（M）：可选表、zstd 分块、manifest、一键还原与「抽取 SQL」。
- **v1.0 定位稿**：官网与 README 重写为「Native database client for humans and agents」，首屏直接放三组可复现数字（内存 / 冷启动 / 安装包）。

---

## 6. 工程纪律（成本低、决定可信度）

1. **每版双语 release note**（已有约定，保持 `docs/release-note/`）。
2. **公开基准**（第 6 项）——RustGrid 672 star 的一半来自「有数字可查」。
3. **`AGENTS.md`**：写出驱动适配器契约、UI 模块边界、i18n 规则、测试约定，降低人和 AI 的贡献成本。
4. **测试从 143 条提到 200+**：每个新驱动能力至少一条可离线跑的单测（用 `tempfile` + SQLite/DuckDB 式内存库，或 `#[ignore]` + env 的真库测试，参考 `postgres.rs` 现有做法）。
5. **CI 必过**：`clippy -D warnings`、`cargo test --locked`、版本号一致性（`Cargo.toml` / `Cargo.lock` / `Info.plist`）、macOS arm64 二进制 ≤ 28 MiB（`scripts/check-size.sh`）——v0.9.13 起全部强制。`cargo fmt --check` 暂不纳入：存量 1200+ 处未格式化，一次性格式化会让 `git blame` 全部失效；新文件手动 `rustfmt`。

---

## 7. 指标

**北极星：周活跃连接数（WAC）** —— 一台机器上一个自然周内成功连过的不同连接数。比下载量诚实，比 star 可操作。

配套观察指标：

- 首发留存：首次安装 7 天内是否连上第二个库（目标 > 40%）
- 迁移转化：走完「导入连接」的比例（目前是我们最便宜的漏斗）
- 崩溃率：每次会话的崩溃次数（目标 < 0.5%）
- 内存回归：`scripts/bench/memory.sh` 相对上一版退化 > 20% 即视为阻塞

**反指标（写下来提醒自己）**：引擎数量、star 数、代码行数。这三个涨了不代表产品变好。

---

## 8. 待决问题

| 问题 | 现状 | 决策点 |
| --- | --- | --- |
| ODBC 依赖策略 | 竞品用运行时 `libloading` | 是否作为默认 feature；无 ODBC 环境必须能正常启动 |
| Oracle 优先级 | 政企刚需但成本高 | 若 ODBC 已覆盖达梦/DB2，Oracle 可延到 v0.11 |
| 许可证 | MIT | 保持 MIT（竞品 Apache-2.0，无差异） |
| 是否需要 Windows 代码签名 | 目前无签名，SmartScreen 会拦 | 影响 Windows 转化，建议 v1.0 前解决 |

---

## 9. 决策记录

> 记下「测出来的数字」和「因此选了哪条路」，避免同一个问题下次再讨论一遍。

### D1 · DuckDB：支持，但不进主二进制（2026-12-04）

**结论：支持，做成可选构建变体（Cargo feature `duckdb`，默认关闭），排进 v0.10。**

本机实测（Apple M4，`opt-level="z"` + fat LTO + `strip` + `panic=abort`，与主工程同 profile）：

| 对照 | 体积 | 冷编译耗时 |
| --- | --- | --- |
| 空 `fn main(){}` | 0.27 MB | < 1 s |
| 同上 + `duckdb`（bundled）+ 一次 `select version()` | **25.69 MB** | **14 min 25 s** |

也就是说 **DuckDB 一门引擎的代价 ≈ +25.4 MB**，比我们现在 15 个原生驱动加起来还大；而 `libduckdb-sys` 的 `bundled` 特性没有可关的扩展开关（ICU/jemalloc 等随核心一起编译），体积压不下去。

因此：

1. **不进默认产物**。主产物仍是 12 MB dmg / 19 MB .app —— 这是对 DBX（44.7 MB dmg / 285 MB 内存）最硬的一条优势，不能被一个引擎吃掉。
2. **另出 `VeloDB-full`**：`cargo build --features duckdb`，release 流水线多一个产物（`-full` 后缀），README 标明「含 DuckDB，体积约 38 MB」。
3. **不做运行时下载 `libduckdb`**：macOS 硬化运行时 + 公证会让 dlopen 第三方 dylib 变成长期的签名维护负担，也违背「零驱动下载」。
4. **CI 代价**：每条流水线 +14 min 冷编译（有缓存后约 +2 min），可接受；但要在 CI 里加体积回归检查（见 §6 第 4 条）。

**如果将来体积被压到 +8 MB 以内**（例如上游提供精简核心或可关的扩展集），再评估把它并回默认产物。

---

### D2 · 再度移除 tree-sitter：语法表 12.7 MiB，占二进制 34.5%（2026-12-19）

**结论：只读校验与子句补全改回词法实现，不再引入任何 parser 语法。**

对 v0.9.12 release 二进制做 link map 审计：`tree_sitter_sequel` 占 12.72 MiB，而整个 VeloDB UI crate 只有 2.3 MiB，`mongodb` 1.5 MiB。v0.8.0 为此删过 tree-sitter-sql（−55.6%），v0.9.6（子句补全）与 v0.9.9（只读校验）又把 sequel 语法加回来，体积从 18.1 MiB 悄悄回到 37.5 MiB——比 D1 否决 DuckDB 的理由还充分，却没有任何记录。

替代方案：`velodb_core::lexer::scan_significant` 把 SQL 折叠成结构 token（跳过注释/字符串/带引号标识符/参数），只读校验变成线性扫描（语句首位的写动词、可写 CTE 主体与主句动词、`SELECT … INTO`、`FOR UPDATE`），子句检测变成按嵌套层级的帧栈。两者都不再每键重新 parse。对抗测试从 1 组扩到 5 组（约 150 条语句），并修掉 `call`/`do` 等列名误拦、补上 SQL Server `[…]` 标识符。

实测（Apple M4，`--release --locked`）：`velodb` 37.53 → 24.54 MiB（−34.6%），`velodb-mcp` 25.73 → 12.65 MiB（−50.8%）；macOS DMG 15.22 → 14.08 MB（ULFO 对语法表压缩率极高，下载体积收益有限，**真实收益在安装体积与每键延迟**）。

护栏：CI 对四个平台的 release 二进制设预算（arm64 28 / macOS x86_64 33 / Windows 35 / Linux 50 MiB，均为实测 +15% 余量）；引入依赖前先量后合，数字写进 commit（见 `AGENTS.md`）。

遗留：Linux x86_64 二进制 43 MiB，比 macOS arm64 的 24 MiB 多出近一倍（对应 Linux tar.gz 24 MB vs DMG 14 MB）。需要在 Linux 上跑 `cargo bloat` 定位（候选：x11rb / wayland 生成代码、glibc 目标的 `std` backtrace、`ring` 汇编），排进下一轮。

### D3 · "常驻 21 MB"口径修正：85–105 MB 里一半是窗口像素缓冲（2026-12-19）

README/官网沿用 v0.8.0 的"~21 MB 常驻内存"。用项目自带的 `scripts/bench/memory.sh` 实测当前版本（M4，Retina，默认 1440×900 窗口）：**RSS 105 MB、physical footprint 85–105 MB、空闲 CPU 0.00%**。`footprint` 拆分：

| 类别 | 占用 | 说明 |
| --- | --- | --- |
| IOSurface（`CAMetalLayer Display Drawable` ×3，2880×1800） | 40–60 MB | 每个 drawable 就是一整屏像素缓冲，随窗口尺寸 × Retina 缩放 |
| Malloc Small + `__DATA*` | ≈ 22–25 MB | 真正的应用堆——旧文案的"21 MB"对应的就是这一块 |
| IOAccelerator（Metal 驱动/字形图集） | ≈ 8 MB | |
| 其余（栈、页表、CoreUI…） | ≈ 12 MB | |

尝试过 drawable 3 → 2：空闲 footprint **不变**（第三个 drawable 空闲时不脏），网格滚动 p50 帧时间 4.33 → 4.92 ms（+12%），已回退。结论：GPU 合成窗口的像素缓冲是固定成本，不随代码优化下降；文案改为"应用堆 ~22 MB（总 footprint 85–105 MB，约一半是窗口像素缓冲）"，`memory.sh` 现在直接输出这个拆分。

顺带记录：Liquid Glass 改版（v0.9.7）后 5 万行网格滚动 p50 帧时间从 2.31 ms（v0.9.0）升至 ≈ 4.3 ms，仍 0 帧超 8.33 ms 预算；作为下一轮候选（玻璃层缓存），不在本轮处理。

## 附：本轮不做的理由（避免反复讨论）

- **引擎数量竞赛**：DBX 靠 JDBC/Agent/插件把边际成本压到 0，我们每加一个都要重写 Rust 驱动，必输。
- **内置 AI 助手**：模型托管、密钥管理、成本与合规三条线都要人；MCP 让用户自己的 agent 干活，是更聪明的杠杆。
- **插件市场 / 团队 Web 版**：没有社区就没有插件，没有团队需求就没有 Web 版；先把单人体验做到不可替代。
- **中间件控制台（Kafka/etcd/…）**：换的是目标用户，不是加一个功能，现阶段会稀释定位。
