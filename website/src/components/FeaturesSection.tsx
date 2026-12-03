import Image from "next/image";
import {
  GitCompareArrows,
  ShieldAlert,
  Code2,
  DatabaseZap,
  LockKeyhole,
  Network,
  ArrowRightLeft,
} from "lucide-react";
import { IMPORT_APPS } from "@/data/velodb";

const FEATURE_CARDS = [
  {
    icon: ShieldAlert,
    accent:
      "text-emerald-700 bg-emerald-50 border-emerald-200/70 dark:text-emerald-300 dark:bg-emerald-500/15 dark:border-emerald-400/25",
    title: "暂存区事务提交与高危 SQL 保护",
    description:
      "在数据网格中直接编辑、新增或删除行，所有变更先进入暂存区，支持预览完整事务 SQL 后再统一提交或丢弃。安全模式下自动拦截无 WHERE 的 DELETE / UPDATE、DROP、TRUNCATE 及 Redis FLUSHDB/FLUSHALL。",
    tags: ["Staged Changes", "Preview SQL", "Safe Mode 二次确认"],
  },
  {
    icon: Network,
    accent:
      "text-sky-700 bg-sky-50 border-sky-200/70 dark:text-sky-300 dark:bg-sky-500/15 dark:border-sky-400/25",
    title: "交互式 ER 关系图（20%–250% 自由缩放）",
    description:
      "并发加载表结构与外键关系并按层级自动排版。支持光标锚定滚轮/捏合缩放、平滑 Bézier 外键箭头、点击高亮上下游关联表、双击卡片直达数据表，以及一键复制 Mermaid erDiagram 代码。",
    tags: ["Schema Visualizer", "Mermaid 导出", "关联导航"],
  },
  {
    icon: GitCompareArrows,
    accent:
      "text-violet-700 bg-violet-50 border-violet-200/70 dark:text-violet-300 dark:bg-violet-500/15 dark:border-violet-400/25",
    title: "跨库 / 跨连接 Schema Diff",
    description:
      "基准侧与目标侧均支持独立选择「连接 → 数据库 → 数据表」，自动匹配同名表并对比列与索引差异，按目标数据库方言生成可审查的 ALTER TABLE / CREATE INDEX 迁移 SQL。",
    tags: ["跨库对比", "方言迁移 SQL", "一键交换两侧"],
  },
  {
    icon: Code2,
    accent:
      "text-amber-700 bg-amber-50 border-amber-200/70 dark:text-amber-300 dark:bg-amber-500/15 dark:border-amber-400/25",
    title: "智能 SQL 工作台与执行计划",
    description:
      "编辑器支持表别名解析（如 FROM users u 后补全 u.）、JOIN ON 外键推荐与草稿自动恢复（sql_drafts.json）。支持 EXPLAIN 算子耗时占比树形图、200 条历史搜索及多表流式 .sql 备份导出/导入。",
    tags: ["⌘↩ 执行", "EXPLAIN 可视化", "流式 SQL Dump"],
  },
  {
    icon: DatabaseZap,
    accent:
      "text-rose-700 bg-rose-50 border-rose-200/70 dark:text-rose-300 dark:bg-rose-500/15 dark:border-rose-400/25",
    title: "Redis / Valkey 与 MongoDB 专属工作区",
    description:
      "Redis 与 Valkey 提供按冒号分层的命名空间键树、类型筛选及 MULTI/EXEC 原子保存；MongoDB 自动采样推断字段生成多列表格，支持文档卡片双视图与基于 find_one 的无损 replaceOne 编辑。",
    tags: ["命名空间键树", "MULTI/EXEC", "MongoDB 双视图"],
  },
  {
    icon: LockKeyhole,
    accent:
      "text-indigo-700 bg-indigo-50 border-indigo-200/70 dark:text-indigo-300 dark:bg-indigo-500/15 dark:border-indigo-400/25",
    title: "多窗口并行、SSH 隧道与加密保险库",
    description:
      "⌘N 开启多窗口并行对照不同环境，用颜色区分开发、测试与生产库。内置纯 Rust russh 跳板机隧道、S3 / WebDAV 跨 Mac 配置同步，以及 Keychain 主密钥 + AES-256-GCM 本地 secrets.vault 加密存储。",
    tags: ["⌘N 多窗口", "纯 Rust SSH", "AES-256-GCM Vault"],
  },
];

export function FeaturesSection() {
  return (
    <section
      id="features"
      className="border-b border-slate-900/[0.06] bg-white py-20 dark:border-white/[0.06] dark:bg-[#0b0f17] sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6 lg:px-8">
        <div className="max-w-2xl">
          <span className="font-mono text-xs font-semibold uppercase tracking-wider text-[#177b5c] dark:text-emerald-400">
            Core Capabilities
          </span>
          <h2 className="mt-2 text-3xl font-semibold tracking-tight text-slate-950 dark:text-white sm:text-4xl">
            把顺手、严谨与安全感做到细节里
          </h2>
          <p className="mt-3 text-base text-slate-600 dark:text-slate-300">
            从日常查数、JSON 树形检视、宽表行表单、全局跨表 6 并发搜索，到生产环境操作保护与结构迁移，每一项功能都围绕真实工程工作流打磨。
          </p>
        </div>

        <div className="mt-12 grid gap-5 md:grid-cols-2 lg:grid-cols-3">
          {FEATURE_CARDS.map((feature) => {
            const Icon = feature.icon;
            return (
              <div
                key={feature.title}
                className="shadow-card flex flex-col justify-between rounded-2xl border border-slate-900/[0.08] bg-white p-6 dark:border-white/[0.08] dark:bg-[#131a29]"
              >
                <div>
                  <div
                    className={`inline-flex h-10 w-10 items-center justify-center rounded-xl border ${feature.accent}`}
                  >
                    <Icon className="h-5 w-5" />
                  </div>
                  <h3 className="mt-4 text-base font-semibold text-slate-950 dark:text-white">
                    {feature.title}
                  </h3>
                  <p className="mt-2 text-sm leading-relaxed text-slate-600 dark:text-slate-300">
                    {feature.description}
                  </p>
                </div>

                <div className="mt-5 flex flex-wrap gap-1.5">
                  {feature.tags.map((tag) => (
                    <span
                      key={tag}
                      className="rounded-md border border-slate-900/[0.07] bg-slate-50 px-2 py-0.5 font-mono text-[11px] text-slate-600 dark:border-white/[0.08] dark:bg-white/[0.05] dark:text-slate-300"
                    >
                      {tag}
                    </span>
                  ))}
                </div>
              </div>
            );
          })}
        </div>

        {/* One-Click Migration from 8 Tools */}
        <div className="mt-14 rounded-3xl border border-slate-900/[0.08] bg-[#f8fafc] p-6 dark:border-white/[0.08] dark:bg-[#0f1522] sm:p-8">
          <div className="flex flex-col justify-between gap-4 md:flex-row md:items-center">
            <div className="max-w-2xl">
              <div className="inline-flex items-center gap-1.5 rounded-full bg-white px-3 py-1 text-xs font-medium text-slate-700 shadow-xs dark:border dark:border-white/10 dark:bg-white/[0.06] dark:text-slate-200">
                <ArrowRightLeft className="h-3.5 w-3.5 text-[#177b5c] dark:text-emerald-400" />
                <span>无痛迁移</span>
              </div>
              <h3 className="mt-3 text-xl font-semibold text-slate-950 dark:text-white sm:text-2xl">
                从 8 款主流数据库工具一键导入连接配置
              </h3>
              <p className="mt-1.5 text-sm text-slate-600 dark:text-slate-300">
                在启动页或「数据库连接管理」点击导入连接，自动扫描本机已有工具的工作区与收藏列表，预览勾选后即可迁移 PostgreSQL、MySQL、MariaDB、SQLite、SQL Server、ClickHouse、MongoDB、Redis 与 Valkey 连接。
              </p>
            </div>
            <div className="shrink-0 font-mono text-xs text-slate-500 dark:text-slate-400">
              ⌘K 命令面板 · 随时跳转任意表与监控页
            </div>
          </div>

          <div className="mt-6 grid grid-cols-2 gap-3 sm:grid-cols-4 lg:grid-cols-8">
            {IMPORT_APPS.map((app) => (
              <div
                key={app.name}
                className="flex flex-col items-center rounded-xl border border-slate-900/[0.07] bg-white px-3 py-4 text-center shadow-2xs dark:border-white/[0.08] dark:bg-[#151c2c]"
              >
                <div className="flex h-10 w-10 items-center justify-center rounded-xl dark:bg-white/95 dark:p-1">
                  <Image
                    src={app.icon}
                    alt={app.name}
                    width={36}
                    height={36}
                    style={{ width: "auto", height: "auto" }}
                    className="max-h-9 max-w-9 rounded-lg object-contain"
                  />
                </div>
                <div className="mt-2.5 text-xs font-semibold text-slate-900 dark:text-white">
                  {app.name}
                </div>
                <div className="mt-0.5 text-[11px] leading-tight text-slate-500 dark:text-slate-400">
                  {app.sourceNote}
                </div>
              </div>
            ))}
          </div>
        </div>
      </div>
    </section>
  );
}
