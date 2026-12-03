"use client";

import { useState } from "react";
import Image from "next/image";
import { CheckCircle2 } from "lucide-react";
import {
  DATABASE_DRIVERS,
  type DatabaseCategory,
} from "@/data/velodb";

const CATEGORIES: DatabaseCategory[] = [
  "全部",
  "关系型",
  "嵌入式与分析",
  "文档与键值",
  "搜索与图宽列",
];

export function DriversSection() {
  const [selectedCategory, setSelectedCategory] =
    useState<DatabaseCategory>("全部");

  const filteredDrivers =
    selectedCategory === "全部"
      ? DATABASE_DRIVERS
      : DATABASE_DRIVERS.filter((d) => d.category === selectedCategory);

  return (
    <section
      id="drivers"
      className="border-b border-slate-900/[0.06] bg-[#f8fafc] py-20 dark:border-white/[0.06] dark:bg-[#0f1522] sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6 lg:px-8">
        <div className="flex flex-col justify-between gap-6 md:flex-row md:items-end">
          <div className="max-w-2xl">
            <span className="font-mono text-xs font-semibold uppercase tracking-wider text-[#177b5c] dark:text-emerald-400">
              Built-in Rust Drivers
            </span>
            <h2 className="mt-2 text-3xl font-semibold tracking-tight text-slate-950 dark:text-white sm:text-4xl">
              15 种纯 Rust 原生驱动，开箱即连
            </h2>
            <p className="mt-3 text-base text-slate-600 dark:text-slate-300">
              所有数据库驱动均以纯 Rust 编译内置，无需安装 JVM、外部 CLI 或联网下载插件。关系型、文档、键值、分析数仓、搜索与图数据库在一个工作台统一管理。
            </p>
          </div>

          <div className="flex flex-wrap gap-1 rounded-xl border border-slate-900/10 bg-white p-1 shadow-xs dark:border-white/10 dark:bg-white/[0.04] md:shrink-0 md:flex-nowrap">
            {CATEGORIES.map((category) => {
              const active = category === selectedCategory;
              return (
                <button
                  key={category}
                  type="button"
                  onClick={() => setSelectedCategory(category)}
                  className={`whitespace-nowrap rounded-lg px-2.5 py-1.5 text-xs font-medium transition ${
                    active
                      ? "bg-[#177b5c] text-white shadow-xs dark:bg-emerald-600"
                      : "text-slate-600 hover:bg-slate-100 hover:text-slate-900 dark:text-slate-300 dark:hover:bg-white/[0.08] dark:hover:text-white"
                  }`}
                >
                  {category}
                  {category === "全部" ? ` (${DATABASE_DRIVERS.length})` : ""}
                </button>
              );
            })}
          </div>
        </div>

        <div className="mt-10 grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
          {filteredDrivers.map((driver) => (
            <div
              key={driver.name}
              className="shadow-card group flex flex-col justify-between rounded-2xl border border-slate-900/[0.08] bg-white p-5 transition duration-200 hover:-translate-y-0.5 hover:border-emerald-600/30 dark:border-white/[0.08] dark:bg-[#151c2c] dark:hover:border-emerald-400/35"
            >
              <div>
                <div className="flex items-start justify-between gap-3">
                  <div className="flex items-center gap-3">
                    <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl border border-slate-900/[0.07] bg-slate-50 p-1.5 dark:border-white/10 dark:bg-white/95">
                      <Image
                        src={driver.icon}
                        alt={driver.name}
                        width={28}
                        height={28}
                        style={{ width: "auto", height: "auto" }}
                        className="max-h-7 max-w-7 object-contain"
                      />
                    </div>
                    <div>
                      <h3 className="text-sm font-semibold text-slate-950 dark:text-white">
                        {driver.name}
                      </h3>
                      <span className="mt-0.5 inline-block rounded-md bg-slate-100 px-2 py-0.5 text-[11px] font-medium text-slate-600 dark:bg-white/[0.08] dark:text-slate-300">
                        {driver.badge}
                      </span>
                    </div>
                  </div>
                </div>
                <p className="mt-3.5 text-xs leading-relaxed text-slate-600 dark:text-slate-300">
                  {driver.capabilities}
                </p>
              </div>
            </div>
          ))}
        </div>

        <div className="mt-8 flex flex-col items-start justify-between gap-3 rounded-2xl border border-emerald-700/15 bg-emerald-50/70 px-5 py-4 text-xs text-emerald-950 dark:border-emerald-400/20 dark:bg-emerald-500/10 dark:text-emerald-200 sm:flex-row sm:items-center sm:text-sm">
          <div className="flex items-center gap-2.5">
            <CheckCircle2 className="h-4 w-4 shrink-0 text-[#177b5c] dark:text-emerald-400" />
            <span>
              Elasticsearch 与 OpenSearch 默认启用 HTTPS；连接本地 HTTP 实例可使用{" "}
              <code className="rounded bg-white/80 px-1.5 py-0.5 font-mono text-xs text-emerald-900 dark:bg-black/35 dark:text-emerald-200">
                elasticsearch+http://localhost:9200
              </code>{" "}
              或{" "}
              <code className="rounded bg-white/80 px-1.5 py-0.5 font-mono text-xs text-emerald-900 dark:bg-black/35 dark:text-emerald-200">
                opensearch+http://localhost:9200
              </code>
              。
            </span>
          </div>
        </div>
      </div>
    </section>
  );
}
