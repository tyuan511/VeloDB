# VeloDB Benchmark Suite

可复现的端到端性能测试集，覆盖真实桌面进程指标与核心引擎微/宏基准测试。

## 覆盖指标

| 维度 | 采集方式 | 核心指标 |
| --- | --- | --- |
| **启动性能** | `scripts/bench/startup.sh` (`VELODB_BENCH_MODE=startup`) | Tokio/GPUI 初始化、窗口创建、首帧渲染时间 (`first_frame_ms`)、进程总耗时 (`process_wall_ms`) |
| **内存与 CPU 占用** | `scripts/bench/memory.sh` + `grid.sh` | 空闲/高负载 RSS、macOS `phys_footprint`、空闲/滚动 CPU %、线程数、`RowStore` 堆字节数与压缩比 |
| **数据加载与导出** | `benches/velodb_bench.rs` | `RowStore` 构建/线性扫描/Serde、SQLite 首页/深分页/万行批量读取、CSV/XLSX 导入解析、CSV/JSON/INSERT 导出 |
| **SQL 执行与工作台** | `benches/velodb_bench.rs` | SQLite 主键点查、索引范围查、10 万行聚合、JOIN 排序、事务批量写入、`EXPLAIN`、并发查询、SQL 分句/高亮/参数替换/LSP 补全 |
| **大数据表格加载与滚动** | `scripts/bench/grid.sh` + `benches/velodb_bench.rs` | 真实 GPUI 窗口加载 5 万行表格耗时、`uniform_list` 120 帧纵横向滚动帧耗时 (p50/p95/p99/max/FPS/掉帧率)、500 列视口裁剪、160 万单元格检索与排序 |
| **工程制品开销** | `scripts/bench/run.sh` | `velodb` 与 `velodb-mcp` release 二进制体积 |

## 快速运行

```bash
# 运行完整测试集（GUI + Core），输出到 target/bench/report.md 与 docs/benchmarks/latest.md
./scripts/bench/run.sh

# 快速烟测（减少迭代次数与样本量）
./scripts/bench/run.sh --quick

# 无桌面会话 / CI 环境下仅运行核心引擎基准
./scripts/bench/run.sh --skip-gui

# 仅运行 Rust 核心基准或筛选单项
cargo bench --locked --bench velodb_bench -- --filter sqlite

# 在相同的 SQLite 数据上分开测量扫描行和读取字段（不构建 RowStore）
cargo bench --locked --bench velodb_bench -- --filter sqlite_scan

# 单测启动：丢弃 1 次预热，记录首帧与分段里程碑
BENCH_STARTUP_RUNS=15 ./scripts/bench/startup.sh

# 用指定的桌面二进制跑 5 万行加载和滚动，便于交替复测两个版本
BENCH_VELODB_BIN="$PWD/target/release/velodb" ./scripts/bench/grid.sh target/bench/grid.json

# 保存与对比基线（识别性能 / 内存退化）
./scripts/bench/run.sh --save-baseline docs/benchmarks/baseline.json
./scripts/bench/run.sh --compare docs/benchmarks/baseline.json
```

启动报告的 `first_frame_ms` 沿用历史基线口径：从 Rust `main` 到 GPUI 初始化真实工作台后交付的首帧回调。它不是 GPU 上屏时间；`process_wall_ms` 还包含启动进程和测量后退出的开销。`startup_stages_ms` 是相对 `main` 的累计耗时，可用于定位窗口、字体和工作台初始化开销。

SQLite 的 `sqlite_scan_step_only_*` 测量推进游标，`sqlite_scan_value_refs_*` 额外读取每个字段的借用值；与 `sqlite_page_bulk_*` 对照可区分扫描和结果构建。后者还包含适配器调度、分页及总行数判定，因此耗时之差不是纯 `RowStore` 构建时间。GUI 基准的 `table_load_ms` 测到 UI 状态收到数据，包含轮询等待，但不是首屏呈现时间。

## 隔离性说明

所有进程级基准均通过 `VELODB_CONFIG_DIR` 指向临时目录运行，关闭自动更新检查与 MCP 服务，不会修改用户本地 `~/.config/velodb` 配置、连接列表或查询历史。
