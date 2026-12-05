"use client";

import { useRef } from "react";
import { motion, useInView } from "motion/react";
import { Cpu, HardDrive, MemoryStick } from "lucide-react";
import { PERF_STATS, getHeadlineSizeMiB, type LatestReleaseData } from "@/data/velodb";
import { SectionHeading, Stagger, fadeUp, useCountUp } from "@/components/motion/primitives";
import { SizeRace } from "@/components/performance/SizeRace";
import { useLocale } from "@/i18n/LocaleContext";
import { getMessages } from "@/i18n/messages";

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
  const { locale } = useLocale();
  const msg = getMessages(locale);
  const perf = msg.performance;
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
              kicker={perf.kicker}
              title={
                <>
                  {perf.titleMain}
                  <span className="text-zinc-400">{perf.titleMuted}</span>
                </>
              }
              desc={perf.desc}
            />
            <div className="flex flex-wrap gap-1.5 font-mono text-[11px] text-zinc-400">
              {perf.tags.map((tag) => (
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
                label={perf.tiles.memory.label}
                value={PERF_STATS.memoryAfterMb}
                unit={perf.tiles.memory.unit}
                badge={perf.tiles.memory.badge}
                detail={perf.tiles.memory.detail}
              />
              <MetricTile
                icon={<HardDrive className="h-4 w-4 text-emerald-400" />}
                label={perf.tiles.size.label}
                value={sizeMiB}
                decimals={1}
                unit={perf.tiles.size.unit}
                badge={perf.tiles.size.badge}
                detail={perf.tiles.size.detail}
              />
              <MetricTile
                icon={<Cpu className="h-4 w-4 text-emerald-400" />}
                label={perf.tiles.cpu.label}
                value={0.0}
                decimals={1}
                unit={perf.tiles.cpu.unit}
                badge={perf.tiles.cpu.badge}
                detail={perf.tiles.cpu.detail}
              />
            </motion.div>
          </Stagger>
        </div>
      </div>
    </section>
  );
}
