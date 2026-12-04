"use client";

import type { ReactNode } from "react";
import Image from "next/image";
import { motion } from "motion/react";
import {
  GitCompareArrows,
  Network,
  ShieldAlert,
  Table2,
  type LucideIcon,
} from "lucide-react";
import { IMPORT_APPS } from "@/data/velodb";
import { SectionHeading, Stagger, fadeUp, spotlightHover } from "@/components/motion/primitives";
import { SafeModeDemo } from "@/components/features/SafeModeDemo";
import { ErMiniDemo } from "@/components/features/ErMiniDemo";
import { GridStagingDemo } from "@/components/features/GridStagingDemo";
import { SchemaDiffDemo } from "@/components/features/SchemaDiffDemo";

interface FeatureCard {
  id: string;
  icon: LucideIcon;
  title: string;
  description: string;
  demo: ReactNode;
}

const CARDS: FeatureCard[] = [
  {
    id: "feat-safe-mode",
    icon: ShieldAlert,
    title: "暂存区事务与高危 SQL 保护",
    description:
      "修改先进入暂存区，预览完整事务再提交；自动拦截无 WHERE 写操作、DROP 与 Redis FLUSHALL。",
    demo: <SafeModeDemo />,
  },
  {
    id: "feat-er",
    icon: Network,
    title: "交互式 ER 关系图",
    description:
      "并发加载外键关系并按层级排版，支持推断同名逻辑外键、节点拖拽持久化与 Mermaid / SVG 导出。",
    demo: <ErMiniDemo />,
  },
  {
    id: "feat-grid",
    icon: Table2,
    title: "数据网格行内编辑",
    description:
      "双击或 Enter 编辑、空格切布尔值、方向键导航，批量变更统一暂存并生成事务 SQL 提交。",
    demo: <GridStagingDemo />,
  },
  {
    id: "feat-diff",
    icon: GitCompareArrows,
    title: "跨库 / 整库 Schema Diff",
    description:
      "比对列类型与索引差异，支持单表与整库多表勾选，一键生成带事务包装的方言迁移脚本。",
    demo: <SchemaDiffDemo />,
  },
];

export function FeaturesSection() {
  return (
    <section
      id="features"
      className="relative border-b border-zinc-900/[0.06] bg-white py-20 dark:border-white/[0.06] dark:bg-[#090c13] sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6 lg:px-8">
        <div className="flex flex-col justify-between gap-6 md:flex-row md:items-end">
          <SectionHeading
            kicker="Core Capabilities"
            title={
              <>
                把顺手与安全感，<span className="text-zinc-400 dark:text-zinc-500">做到细节里</span>
              </>
            }
            desc="围绕日常查数、改库与结构迁移打磨的核心工作流。下方每张卡片都可以直接上手操作。"
          />
          <p className="font-mono text-xs text-zinc-400 dark:text-zinc-500">
            同时内置 SSH 隧道、AES-256 加密保险库与多窗口并行
          </p>
        </div>

        {/* Balanced 2×2 spacious interactive grid */}
        <Stagger stagger={0.08} amount={0.08} className="mt-10 grid gap-5 lg:grid-cols-2">
          {CARDS.map((card) => {
            const Icon = card.icon;
            return (
              <motion.article
                key={card.id}
                id={card.id}
                variants={fadeUp}
                onPointerMove={spotlightHover}
                className="spotlight-card surface-card group relative flex scroll-mt-24 flex-col overflow-hidden rounded-2xl transition-colors hover:border-zinc-900/18 dark:hover:border-white/18"
              >
                <div className="flex items-start gap-3.5 p-5 pb-4">
                  <span className="inline-flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-zinc-900/[0.08] bg-zinc-50 text-zinc-700 transition-colors group-hover:border-emerald-600/25 group-hover:text-[#10785a] dark:border-white/[0.09] dark:bg-white/[0.04] dark:text-zinc-300 dark:group-hover:border-emerald-400/30 dark:group-hover:text-emerald-400">
                    <Icon className="h-4 w-4" />
                  </span>
                  <div className="min-w-0">
                    <h3 className="text-[15.5px] font-semibold tracking-tight text-zinc-950 dark:text-white">
                      {card.title}
                    </h3>
                    <p className="mt-1 text-[13px] leading-relaxed text-zinc-500 dark:text-zinc-400">
                      {card.description}
                    </p>
                  </div>
                </div>
                <div className="min-h-0 flex-1 px-5 pb-5">{card.demo}</div>
              </motion.article>
            );
          })}
        </Stagger>

        {/* Compact single-row import compatibility strip */}
        <div className="mt-8 flex flex-col items-start justify-between gap-3 rounded-2xl border border-zinc-900/[0.07] bg-zinc-50/70 px-5 py-4 dark:border-white/[0.07] dark:bg-white/[0.02] xl:flex-row xl:items-center">
          <div className="shrink-0">
            <span className="text-xs font-semibold text-zinc-900 dark:text-zinc-100">一键导入已有连接</span>
            <span className="ml-2 text-xs text-zinc-500 dark:text-zinc-400">支持 8 款主流工具</span>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            {IMPORT_APPS.map((app) => (
              <div
                key={app.name}
                title={`${app.name} · ${app.sourceNote}`}
                className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-900/[0.07] bg-white px-2 py-1 text-[11.5px] font-medium text-zinc-700 transition hover:border-zinc-900/18 dark:border-white/[0.08] dark:bg-white/[0.04] dark:text-zinc-300 dark:hover:border-white/18"
              >
                <span className="flex h-3.5 w-3.5 items-center justify-center rounded dark:bg-white/95 dark:p-px">
                  <Image
                    src={app.icon}
                    alt=""
                    width={14}
                    height={14}
                    style={{ width: "auto", height: "auto" }}
                    className="max-h-3.5 max-w-3.5 object-contain"
                  />
                </span>
                <span>{app.name.split(" / ")[0]}</span>
              </div>
            ))}
          </div>
        </div>
      </div>
    </section>
  );
}
