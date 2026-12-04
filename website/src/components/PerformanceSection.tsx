"use client";

import { useRef } from "react";
import { motion, useInView } from "motion/react";
import { Cpu, HardDrive, MemoryStick } from "lucide-react";
import { PERF_STATS, getHeadlineSizeMiB, type LatestReleaseData } from "@/data/velodb";
import { SectionHeading, Stagger, fadeUp, useCountUp } from "@/components/motion/primitives";
import { SizeRace } from "@/components/performance/SizeRace";

function MetricTile({
  icon,
  label,
  value,
  decimals = 0,
  unit,
  badge,
  detail,
}: {
  icon: React.ReactNode;
  label: string;
  value: number;
  decimals?: number;
  unit: string;
  badge: string;
  detail: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const inView = useInView(ref, { once: true, amount: 0.3 });
  const animated = useCountUp(value, inView, { duration: 1.3, decimals });

  return (
    <div
      ref={ref}
      className="flex flex-col justify-between rounded-2xl border border-white/[0.08] bg-white/[0.025] p-5"
    >
      <div className="flex items-center justify-between text-xs">
        <span className="inline-flex items-center gap-2 font-medium text-zinc-300">
          {icon}
          {label}
        </span>
        <span className="rounded-md bg-emerald-400/12 px-2 py-0.5 font-mono text-[10.5px] font-medium text-emerald-300">
          {badge}
        </span>
      </div>
      <div className="mt-4 flex items-baseline gap-1 font-mono text-3xl font-semibold tracking-tight tabular-nums text-white sm:text-[34px]">
        <span>{decimals > 0 ? animated.toFixed(decimals) : animated}</span>
        <span className="text-sm font-medium text-zinc-400">{unit}</span>
      </div>
      <p className="mt-2.5 text-xs leading-relaxed text-zinc-400">{detail}</p>
    </div>
  );
}

export function PerformanceSection({ release }: { release: LatestReleaseData }) {
  const sizeMiB = getHeadlineSizeMiB(release);

  return (
    <section
      id="performance"
      className="relative border-b border-zinc-900/[0.06] bg-[#fafafa] py-20 dark:border-white/[0.06] dark:bg-[#07090e] sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6 lg:px-8">
        {/* Sculpted obsidian hardware-spec showcase — crisp in both light & dark themes */}
        <div className="relative overflow-hidden rounded-[28px] border border-zinc-900/12 bg-[#0b0f17] p-6 text-zinc-100 shadow-mac-window dark:border-white/[0.09] dark:bg-[#0b0f17] sm:p-10">
          <div
            aria-hidden
            className="pointer-events-none absolute -top-36 right-[12%] h-[340px] w-[480px] rounded-full bg-[radial-gradient(closest-side,rgba(52,211,153,0.14),transparent_72%)] blur-2xl"
          />

          <div className="relative flex flex-col justify-between gap-4 md:flex-row md:items-end">
            <SectionHeading
              dark
              kicker="Small & Fast"
              title={
                <>
                  小到可以忽略，<span className="text-zinc-400">快到感觉不到</span>
                </>
              }
              desc="纯 Rust 静态编译 + GPUI GPU 渲染，正面对比主流 Electron 与 JVM 数据库客户端的体量与资源占用。"
            />
            <div className="flex flex-wrap gap-1.5 font-mono text-[11px] text-zinc-400">
              {["Rust + GPUI", "零 Electron / JVM", "RowStore Arena"].map((tag) => (
                <span
                  key={tag}
                  className="rounded-md border border-white/[0.09] bg-white/[0.03] px-2.5 py-1"
                >
                  {tag}
                </span>
              ))}
            </div>
          </div>

          <Stagger stagger={0.08} amount={0.05} className="relative mt-8 space-y-5">
            <motion.div variants={fadeUp}>
              <SizeRace release={release} />
            </motion.div>

            <motion.div variants={fadeUp} className="grid gap-4 md:grid-cols-3">
              <MetricTile
                icon={<MemoryStick className="h-4 w-4 text-emerald-400" />}
                label="常驻内存"
                value={PERF_STATS.memoryAfterMb}
                unit="MB"
                badge="竞品约 300–800 MB"
                detail="主流 Electron / JVM 数据库客户端常驻动辄数百 MB，VeloDB 仅占其零头，多窗口并行依然轻盈。"
              />
              <MetricTile
                icon={<HardDrive className="h-4 w-4 text-emerald-400" />}
                label="安装包体积"
                value={sizeMiB}
                decimals={1}
                unit="MiB"
                badge="竞品约 120–600 MB"
                detail="无需捆绑 Chromium 或 JRE，单二进制内置 15 种数据库驱动与 MCP Server，体积小一个数量级。"
              />
              <MetricTile
                icon={<Cpu className="h-4 w-4 text-emerald-400" />}
                label="空闲 CPU / 堆分配"
                value={0.0}
                decimals={1}
                unit="%"
                badge="3 次堆分配"
                detail="后台挂起 0.0% CPU 耗电；万行结果集经扁平 UTF-8 Arena 仅需 3 次堆分配，大表滚动零卡顿。"
              />
            </motion.div>
          </Stagger>
        </div>
      </div>
    </section>
  );
}
