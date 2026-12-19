# AGENTS.md — 给在 VeloDB 仓库里工作的 agent 与贡献者

> **定位一句话**：原生、轻量、GPU 渲染的桌面数据库客户端与 SQL 工作台；15 个纯 Rust 驱动 + 内置 MCP，不内置 AI 聊天窗。
> **反指标（涨了不代表产品变好）**：引擎数量、star、代码行数。策略与优先级打分见 `docs/ROADMAP.md` §0/§2/§4。

## 1. 不可妥协的五条

1. **体积预算**。release 二进制上限（CI 用 `scripts/check-size.sh` 强制）：macOS arm64 ≤ 28 MiB、macOS x86_64 ≤ 33 MiB、Windows ≤ 35 MiB、Linux ≤ 50 MiB。引入任何新依赖前先量后合：`cargo bloat --release --crates -n 30`（或 link map），把前后数字写进 commit message。
   教训：一个 tree-sitter 语法表 = 12.7 MiB，曾占二进制的 34.5%（v0.8.0 删过、v0.9.6/0.9.9 又加回、再删见 ROADMAP §D2）。
2. **不加"一票否决"之外的功能**。`docs/ROADMAP.md` §2 的"明确不做"不再讨论；新功能先按 §4 的 R/F/D/C 打分再动手，S 级（一天内）优先。
3. **安全默认**。数据与结构变更一律走暂存区 → 预览 SQL → 提交；MCP 默认只读；只读守卫（`crates/velodb-core/src/sql_dialect/readonly.rs`）的任何改动都必须带对抗测试，宁可误拦不可漏放。
4. **数字必须可复现**。README / 官网引用的性能与体积数字，必须能用 `scripts/bench/*.sh` 复现，并在旁边写明口径（RSS / physical footprint / app heap）、机器与窗口尺寸。
5. **CI 必过**：`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --locked`、`Cargo.toml` / `Cargo.lock` / `macos/Info.plist` 三处版本号一致。`cargo fmt` 暂未纳入门禁（存量代码未格式化，避免全仓噪音 diff）；新文件请手动 `rustfmt`。

## 2. 仓库地图

| 路径 | 职责 |
| --- | --- |
| `crates/velodb-core` | `RowStore`（扁平 UTF-8 arena）、`lexer`（词法高亮 / `scan_significant` 结构 token）、SQL 方言与**只读校验**（纯词法扫描，无 parser）、`tr`/`tf!` i18n、崩溃上下文 |
| `crates/velodb-drivers` | `DatabaseAdapter` trait 与 15 个驱动；`postgres/`、`mysql/`、`sqlite/`、`mongo/`、`redis/` 为子目录模块，`ssh_tunnel.rs` 隧道 |
| `crates/velodb-sql` | SQL 解析/参数替换、Schema Diff、导入导出编解码、ER 布局（纯逻辑，无 UI） |
| `crates/velodb-config` | settings / connections / 云同步、第三方客户端连接导入 |
| `crates/velodb-mcp` | stdio MCP server 与写操作审批桥（独立二进制 `velodb-mcp`） |
| `src/ui` | GPUI 界面：`app/`（状态与事件）、`data_grid/`、`sql_workbench/`、`sql_lsp/`（词法子句检测 + 补全）、`settings_modal/`、各编辑器子目录；通用控件在 `src/ui/kit.rs` |
| `vendor/gpui-fast-apple` | 被 `[patch.crates-io]` 替换的 Apple 后端；本地改动必须登记在 `VELODB-PATCH.md` |
| `scripts/bench` | 启动 / 内存 / 网格滚动基准，`run.sh` 生成 `docs/benchmarks/latest.md` |

依赖方向只允许 `ui → drivers/core/sql/config`，核心 crate 不得引用 UI。

## 3. 驱动适配器契约

- 实现 `DatabaseAdapter`（`crates/velodb-drivers/src/lib.rs`）并在 `create_adapter` 注册。能力位（`supports_grid_edit`、`uses_uri_form` 等）必须如实返回，UI 据此隐藏入口，而不是运行时报错。
- 分页必须有稳定排序：统一走 `build_stable_order_terms`（主键 → 唯一键 → `ctid`/`rowid` → 可排序列）。
- 只读模式：每个驱动的 `execute_sql` 都要过 `is_sql_read_only_for_dialect`，按方言选 `SqlReadDialect`。
- 查系统表要考虑版本差异（例：`pg_proc.prokind` 仅 PG 11+，按 `server_version_num` 分支）。
- 结果列头显示标准 SQL 类型名，不暴露驱动内部枚举名。

## 4. UI 约定

- 面向用户的字符串一律 `tr("中文", "English")`，带变量用 `tf!`；驱动层的 `SchemaObject.meta` 同样经 `schema_object_meta_label` 翻译。
- GPUI 布局坑：`.absolute()` 不能与 `.overflow_*_scrollbar()` 链在同一个 `div` 上，要外层 `.absolute()` 包内层可滚动 `div`（v0.8.0 修过一次窗口塌陷）。
- 长任务必须给忙碌反馈并冻结相关入口（例：暂存提交期间的 `staged_commit_in_flight`），禁止双击重放同一批写操作。
- 新增设置项要同时进 `velodb-config` 的 JSON / TOML 两个序列化路径与默认值。

## 5. 测试

- 离线单测优先：纯逻辑直接构造数据或 `tempfile` + SQLite；每新增一条驱动能力或校验规则至少一条单测。
- 真库集成测试用 `#[ignore]` + `VELODB_TEST_<DRIVER>_URI`；本地用 `scripts/local-demo/docker-compose.yml` 起 PG / MySQL / Mongo / Redis，例如 `cargo test -p velodb-drivers --lib postgres:: -- --ignored`。
- 不要为了过测试放宽只读守卫：新增一个误拦用例，就加一条"必须放行"断言；新增一种写法绕过，就加一条"必须拦截"断言。

## 6. 发版

- 用 `.agents/skills/release`：生成双语 `docs/release-note/vX.Y.Z.md` / `.zh-CN.md`，同步三处版本号，tag 触发 GitHub Actions。
- Release note 只写用户可感知的变化与可复现数字，不写"重构了若干文件"。
