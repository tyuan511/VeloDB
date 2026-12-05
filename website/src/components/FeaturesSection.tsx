"use client";

import { useMemo, type ReactNode } from "react";
import Image from "next/image";
import { motion } from "motion/react";
import {
  GitCompareArrows,
  Network,
  ShieldAlert,
  Table2,
  type LucideIcon,
} from "lucide-react";
import { getImportApps } from "@/data/velodb";
import { SectionHeading, Stagger, fadeUp, spotlightHover } from "@/components/motion/primitives";
import { SafeModeDemo } from "@/components/features/SafeModeDemo";
import { ErMiniDemo } from "@/components/features/ErMiniDemo";
import { GridStagingDemo } from "@/components/features/GridStagingDemo";
import { SchemaDiffDemo } from "@/components/features/SchemaDiffDemo";
import { useLocale } from "@/i18n/LocaleContext";
import { getMessages } from "@/i18n/messages";

interface FeatureCard {
  id: string;
  icon: LucideIcon;
  title: string;
  description: string;
  demo: ReactNode;
}

export function FeaturesSection() {
  const { locale } = useLocale();
  const msg = getMessages(locale);
  const importApps = useMemo(() => getImportApps(locale), [locale]);

  const cards: FeatureCard[] = useMemo(
    () => [
      {
        id: "feat-safe-mode",
        icon: ShieldAlert,
        title: msg.features.cards.safeMode.title,
        description: msg.features.cards.safeMode.description,
        demo: <SafeModeDemo />,
      },
      {
        id: "feat-er",
        icon: Network,
        title: msg.features.cards.er.title,
        description: msg.features.cards.er.description,
        demo: <ErMiniDemo />,
      },
      {
        id: "feat-grid",
        icon: Table2,
        title: msg.features.cards.grid.title,
        description: msg.features.cards.grid.description,
        demo: <GridStagingDemo />,
      },
      {
        id: "feat-diff",
        icon: GitCompareArrows,
        title: msg.features.cards.diff.title,
        description: msg.features.cards.diff.description,
        demo: <SchemaDiffDemo />,
      },
    ],
    [msg.features.cards],
  );

  return (
    <section
      id="features"
      className="relative border-b border-zinc-900/[0.06] bg-white py-20 dark:border-white/[0.06] dark:bg-[#090c13] sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6 lg:px-8">
        <div className="flex flex-col justify-between gap-6 md:flex-row md:items-end">
          <SectionHeading
            kicker={msg.features.kicker}
            title={
              <>
                {msg.features.titleMain}
                <span className="text-zinc-400 dark:text-zinc-500">{msg.features.titleMuted}</span>
              </>
            }
            desc={msg.features.desc}
          />
          <p className="font-mono text-xs text-zinc-400 dark:text-zinc-500">
            {msg.features.subNote}
          </p>
        </div>

        {/* Balanced 2×2 spacious interactive grid */}
        <Stagger stagger={0.08} amount={0.08} className="mt-10 grid gap-5 lg:grid-cols-2">
          {cards.map((card) => {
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
            <span className="text-xs font-semibold text-zinc-900 dark:text-zinc-100">{msg.features.importTitle}</span>
            <span className="ml-2 text-xs text-zinc-500 dark:text-zinc-400">{msg.features.importCount}</span>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            {importApps.map((app) => (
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
