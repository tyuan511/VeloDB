"use client";

import { useState } from "react";
import Image from "next/image";
import {
  Download,
  Terminal,
  ShieldCheck,
  Zap,
  Sparkles,
  ArrowRight,
} from "lucide-react";
import {
  SHOWCASE_TABS,
  type LatestReleaseData,
} from "@/data/velodb";
import { useDetectedPlatform } from "@/components/useDetectedPlatform";
import { useDownloadRoute } from "@/components/DownloadRouteContext";

function formatPublishDate(publishedAt: string | null): string | null {
  if (!publishedAt) return null;
  const date = new Date(publishedAt);
  if (Number.isNaN(date.getTime())) return null;
  return date.toISOString().slice(0, 10);
}

export function HeroSection({ release }: { release: LatestReleaseData }) {
  const [activeTabId, setActiveTabId] = useState<string>(SHOWCASE_TABS[0].id);
  const detectedPlatform = useDetectedPlatform();
  const { resolveUrl } = useDownloadRoute();

  const preferredPkg =
    release.assets.find((p) => p.id === detectedPlatform) ?? release.assets[0];
  const primaryHref = resolveUrl(preferredPkg.url);
  const publishDate = formatPublishDate(release.publishedAt);

  const activeTab =
    SHOWCASE_TABS.find((t) => t.id === activeTabId) ?? SHOWCASE_TABS[0];

  return (
    <section className="relative overflow-hidden border-b border-slate-900/[0.06] bg-white dark:border-white/[0.06] dark:bg-[#0b0f17]">
      <div className="bg-dot-grid pointer-events-none absolute inset-0 [mask-image:radial-gradient(ellipse_at_top,black_30%,transparent_75%)]" />
      <div className="pointer-events-none absolute -top-40 left-1/2 h-[420px] w-[760px] -translate-x-1/2 rounded-full bg-gradient-to-tr from-sky-400/15 via-emerald-300/15 to-violet-400/15 blur-3xl dark:from-sky-500/15 dark:via-emerald-500/12 dark:to-violet-500/15" />

      <div className="relative mx-auto max-w-6xl px-4 pt-14 pb-20 sm:px-6 sm:pt-20 sm:pb-24 lg:px-8">
        <div className="mx-auto max-w-3xl text-center">
          <a
            href={release.releaseUrl}
            target="_blank"
            rel="noopener noreferrer"
            className="inline-flex items-center gap-2 rounded-full border border-slate-900/10 bg-white/90 px-3.5 py-1 text-xs font-medium text-slate-600 shadow-xs transition hover:border-emerald-600/30 hover:text-slate-900 dark:border-white/12 dark:bg-white/[0.05] dark:text-slate-300 dark:hover:border-emerald-400/40 dark:hover:text-white"
          >
            <span className="inline-flex h-2 w-2 rounded-full bg-emerald-500" />
            <span>
              {release.tag} 已发布{publishDate ? `（${publishDate}）` : ""} · ER 关系图自由缩放 &amp; 跨库 Schema Diff
            </span>
            <ArrowRight className="h-3 w-3 text-slate-400" />
          </a>

          <h1 className="mt-6 text-4xl font-semibold tracking-tight text-slate-950 dark:text-white sm:text-5xl lg:text-[54px] lg:leading-[1.12]">
            为多数据库工程打造的
            <span className="bg-gradient-to-r from-[#177b5c] via-sky-600 to-indigo-600 bg-clip-text text-transparent dark:from-emerald-400 dark:via-sky-400 dark:to-indigo-400">
              {" "}
              纯 Rust 原生工作台
            </span>
          </h1>

          <p className="mt-5 text-base leading-relaxed text-slate-600 dark:text-slate-300 sm:text-lg">
            基于 <strong className="font-semibold text-slate-800 dark:text-white">Rust + GPUI</strong> GPU 加速渲染，内置{" "}
            <strong className="font-semibold text-slate-800 dark:text-white">15 种纯 Rust 数据库驱动</strong>。
            沿外键追踪关联记录、在暂存区核对事务 SQL、通过内置本地{" "}
            <strong className="font-semibold text-slate-800 dark:text-white">MCP Server</strong> 让 AI 助手安全复用数据库连接。
          </p>

          <div className="mt-8 flex flex-col items-center justify-center gap-3 sm:flex-row sm:flex-wrap">
            <a
              href={primaryHref}
              className="inline-flex w-full shrink-0 items-center justify-center gap-2 whitespace-nowrap rounded-xl bg-[#177b5c] px-5 py-3 text-sm font-medium text-white shadow-md shadow-emerald-900/10 transition hover:bg-[#13684d] dark:bg-emerald-600 dark:shadow-emerald-950/40 dark:hover:bg-emerald-500 sm:w-auto"
            >
              <Download className="h-4 w-4 shrink-0" />
              <span>{preferredPkg.buttonLabel}</span>
              {preferredPkg.sizeLabel && (
                <span className="rounded-md bg-white/20 px-2 py-0.5 font-mono text-[11px] font-medium text-white">
                  {release.tag} · {preferredPkg.sizeLabel}
                </span>
              )}
            </a>

            <a
              href="#download"
              className="inline-flex w-full shrink-0 items-center justify-center gap-2 whitespace-nowrap rounded-xl border border-slate-900/12 bg-white px-5 py-3 text-sm font-medium text-slate-700 transition hover:border-slate-900/20 hover:bg-slate-50 hover:text-slate-950 dark:border-white/12 dark:bg-white/[0.04] dark:text-slate-200 dark:hover:border-white/25 dark:hover:bg-white/[0.08] dark:hover:text-white sm:w-auto"
            >
              <span>全部平台安装包</span>
            </a>

            <a
              href={release.releaseUrl}
              target="_blank"
              rel="noopener noreferrer"
              className="inline-flex shrink-0 items-center gap-1.5 whitespace-nowrap px-3 py-2 text-sm font-medium text-slate-500 transition hover:text-slate-900 dark:text-slate-400 dark:hover:text-white"
            >
              <span>Releases</span>
              <ArrowRight className="h-3.5 w-3.5" />
            </a>
          </div>

          <div className="mt-7 flex flex-wrap items-center justify-center gap-x-6 gap-y-2 text-xs text-slate-500 dark:text-slate-400">
            <span className="inline-flex items-center gap-1.5">
              <Zap className="h-3.5 w-3.5 text-amber-500" />
              GPUI 原生渲染 · 无需 Electron / Java
            </span>
            <span className="inline-flex items-center gap-1.5">
              <ShieldCheck className="h-3.5 w-3.5 text-emerald-600 dark:text-emerald-400" />
              Safe Mode 暂存事务与高危 SQL 拦截
            </span>
            <span className="inline-flex items-center gap-1.5">
              <Terminal className="h-3.5 w-3.5 text-sky-600 dark:text-sky-400" />
              原生 stdio MCP Server（默认只读）
            </span>
            <span className="inline-flex items-center gap-1.5">
              <Sparkles className="h-3.5 w-3.5 text-violet-600 dark:text-violet-400" />
              AES-256-GCM 本地凭据保险库
            </span>
          </div>
        </div>

        {/* Interactive Product Window Showcase */}
        <div className="mt-12 sm:mt-14">
          <div className="mx-auto mb-4 flex max-w-2xl flex-wrap items-center justify-center gap-2">
            {SHOWCASE_TABS.map((tab) => {
              const isActive = tab.id === activeTab.id;
              return (
                <button
                  key={tab.id}
                  type="button"
                  onClick={() => setActiveTabId(tab.id)}
                  className={`rounded-lg px-3.5 py-2 text-left transition ${
                    isActive
                      ? "border border-emerald-600/25 bg-emerald-50/90 text-emerald-900 shadow-xs dark:border-emerald-400/35 dark:bg-emerald-500/15 dark:text-emerald-200"
                      : "border border-slate-900/[0.07] bg-slate-50/80 text-slate-600 hover:bg-slate-100/80 hover:text-slate-900 dark:border-white/[0.08] dark:bg-white/[0.03] dark:text-slate-300 dark:hover:bg-white/[0.07] dark:hover:text-white"
                  }`}
                >
                  <div className="text-xs font-semibold">{tab.label}</div>
                  <div className="text-[11px] opacity-75">{tab.shortDesc}</div>
                </button>
              );
            })}
          </div>

          <div className="shadow-mac-window overflow-hidden rounded-2xl border border-slate-900/10 bg-white dark:border-white/15">
            <Image
              src={activeTab.image}
              alt={activeTab.alt}
              width={3072}
              height={1728}
              priority
              className="block h-auto w-full"
            />
          </div>

          <p className="mt-3.5 text-center text-xs text-slate-500 dark:text-slate-400 sm:text-sm">
            {activeTab.caption}
          </p>
        </div>
      </div>
    </section>
  );
}
