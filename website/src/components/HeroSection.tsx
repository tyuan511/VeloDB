"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion, useInView, useReducedMotion } from "motion/react";
import { ArrowRight, Download } from "lucide-react";
import { PLATFORM_COPY, getHeadlineSizeMiB, type LatestReleaseData } from "@/data/velodb";
import { useDetectedPlatform } from "@/components/useDetectedPlatform";
import { useDownloadRoute } from "@/components/DownloadRouteContext";
import { useCountUp, EASE } from "@/components/motion/primitives";
import { LiveWorkbench } from "@/components/live/LiveWorkbench";
import { useLocale } from "@/i18n/LocaleContext";
import { getMessages } from "@/i18n/messages";

function StatItem({
  value,
  decimals = 0,
  prefix,
  unit,
  label,
  href,
}: {
  value: number;
  decimals?: number;
  prefix?: string;
  unit: string;
  label: string;
  href: string;
}) {
  const ref = useRef<HTMLAnchorElement>(null);
  const inView = useInView(ref, { once: true, amount: 0.4 });
  const animated = useCountUp(value, inView, { duration: 1.3, decimals });

  return (
    <a
      ref={ref}
      href={href}
      className="group flex flex-col justify-between px-5 py-5 transition-colors hover:bg-zinc-900/[0.02] dark:hover:bg-white/[0.02]"
    >
      <div className="flex items-baseline gap-1 font-mono text-3xl font-semibold tracking-tight tabular-nums text-zinc-950 dark:text-white sm:text-[34px]">
        {prefix ? <span className="text-xl font-normal text-zinc-400">{prefix}</span> : null}
        <span>{decimals > 0 ? animated.toFixed(decimals) : animated}</span>
        <span className="ml-0.5 text-sm font-medium text-zinc-400 dark:text-zinc-500">{unit}</span>
      </div>
      <div className="mt-1.5 flex items-center justify-between text-xs text-zinc-500 dark:text-zinc-400">
        <span>{label}</span>
        <ArrowRight className="h-3.5 w-3.5 text-zinc-300 transition-transform group-hover:translate-x-0.5 group-hover:text-[#10785a] dark:text-zinc-600 dark:group-hover:text-emerald-400" />
      </div>
    </a>
  );
}

export function HeroSection({ release }: { release: LatestReleaseData }) {
  const { locale } = useLocale();
  const msg = getMessages(locale);
  const detectedPlatform = useDetectedPlatform();
  const { resolveUrl } = useDownloadRoute();
  const reduce = useReducedMotion();

  const sizeMiB = useMemo(() => getHeadlineSizeMiB(release), [release]);
  const sizeRounded = Math.round(sizeMiB);

  const phrases = useMemo(
    () => [
      { id: "drivers", text: msg.hero.phraseDrivers },
      { id: "size", text: `${msg.hero.phraseSizePrefix}${sizeRounded}${msg.hero.phraseSizeSuffix}` },
      { id: "speed", text: msg.hero.phraseSpeed },
    ],
    [sizeRounded, msg.hero.phraseDrivers, msg.hero.phraseSizePrefix, msg.hero.phraseSizeSuffix, msg.hero.phraseSpeed],
  );
  const [phraseIndex, setPhraseIndex] = useState(0);

  useEffect(() => {
    if (reduce) return;
    const id = window.setInterval(() => setPhraseIndex((i) => (i + 1) % phrases.length), 3600);
    return () => clearInterval(id);
  }, [reduce, phrases.length]);

  const phrase = phrases[phraseIndex];

  const preferredPkg =
    release.assets.find((p) => p.id === detectedPlatform) ?? release.assets[0];
  const preferredButtonLabel = PLATFORM_COPY[locale][preferredPkg.id].buttonLabel;
  const primaryHref = resolveUrl(preferredPkg.url);

  return (
    <section
      id="top"
      className="relative overflow-hidden border-b border-zinc-900/[0.06] bg-[#fafafa] dark:border-white/[0.06] dark:bg-[#07090e]"
    >
      {/* Subtle precision grid & single overhead spotlight */}
      <div className="grid-lines pointer-events-none absolute inset-0" />
      <div
        aria-hidden
        className="pointer-events-none absolute -top-52 left-1/2 h-[440px] w-[780px] -translate-x-1/2 rounded-full bg-[radial-gradient(closest-side,rgba(16,120,90,0.12),transparent_72%)] blur-2xl dark:bg-[radial-gradient(closest-side,rgba(52,211,153,0.13),transparent_72%)]"
      />

      <div className="relative mx-auto max-w-6xl px-4 pt-14 pb-16 sm:px-6 sm:pt-20 sm:pb-20 lg:px-8">
        <div className="mx-auto max-w-3xl text-center">
          <motion.div
            initial={{ opacity: 0, y: 10 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: 0.65, ease: EASE }}
          >
            <a
              href={release.releaseUrl}
              target="_blank"
              rel="noopener noreferrer"
              className="group inline-flex items-center gap-2 rounded-full border border-zinc-900/[0.09] bg-white/90 px-3.5 py-1 text-xs font-medium text-zinc-600 shadow-2xs backdrop-blur transition hover:border-zinc-900/20 hover:text-zinc-950 dark:border-white/[0.1] dark:bg-white/[0.04] dark:text-zinc-300 dark:hover:border-white/20 dark:hover:text-white"
            >
              <span className="h-1.5 w-1.5 rounded-full bg-emerald-500" />
              <span>{release.tag} · {msg.hero.badgeSuffix}</span>
              <ArrowRight className="h-3 w-3 text-zinc-400 transition-transform group-hover:translate-x-0.5" />
            </a>
          </motion.div>

          <h1 className="mt-7 text-4xl font-semibold leading-[1.12] tracking-[-0.035em] text-zinc-950 dark:text-white sm:text-5xl lg:text-[56px]">
            <motion.span
              className="block text-balance"
              initial={{ opacity: 0, y: 18 }}
              animate={{ opacity: 1, y: 0 }}
              transition={{ duration: 0.75, ease: EASE, delay: 0.06 }}
            >
              {msg.hero.titlePrefix}
            </motion.span>
            <span className="relative mt-1 block h-[1.18em] overflow-hidden">
              <AnimatePresence mode="popLayout" initial={false}>
                <motion.span
                  key={phrase.id}
                  className="text-gradient-brand block text-balance"
                  initial={reduce ? false : { opacity: 0, y: "65%", filter: "blur(6px)" }}
                  animate={{ opacity: 1, y: "0%", filter: "blur(0px)" }}
                  exit={reduce ? undefined : { opacity: 0, y: "-50%", filter: "blur(6px)" }}
                  transition={{ duration: 0.5, ease: EASE }}
                >
                  {phrase.text}
                </motion.span>
              </AnimatePresence>
            </span>
          </h1>

          <motion.p
            className="mx-auto mt-5 max-w-xl text-[15px] leading-relaxed text-zinc-600 dark:text-zinc-400 sm:text-base"
            initial={{ opacity: 0, y: 14 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: 0.75, ease: EASE, delay: 0.16 }}
          >
            {msg.hero.subtitle}
          </motion.p>

          <motion.div
            className="mt-7 flex flex-col items-center justify-center gap-3 sm:flex-row"
            initial={{ opacity: 0, y: 14 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: 0.75, ease: EASE, delay: 0.24 }}
          >
            <motion.a
              href={primaryHref}
              whileTap={{ scale: 0.98 }}
              className="inline-flex w-full shrink-0 items-center justify-center gap-2 whitespace-nowrap rounded-xl bg-[#10785a] px-5 py-2.5 text-sm font-medium text-white shadow-sm transition hover:bg-[#0d634a] dark:bg-emerald-500 dark:text-zinc-950 dark:hover:bg-emerald-400 sm:w-auto"
            >
              <Download className="h-4 w-4 shrink-0" />
              <span>{preferredButtonLabel}</span>
              {preferredPkg.sizeLabel ? (
                <span className="rounded-md bg-white/15 px-1.5 py-0.5 font-mono text-[11px] dark:bg-zinc-950/15">
                  {preferredPkg.sizeLabel}
                </span>
              ) : null}
            </motion.a>

            <a
              href="#download"
              className="inline-flex w-full shrink-0 items-center justify-center gap-2 whitespace-nowrap rounded-xl border border-zinc-900/12 bg-white px-5 py-2.5 text-sm font-medium text-zinc-700 transition hover:border-zinc-900/25 hover:text-zinc-950 dark:border-white/12 dark:bg-white/[0.04] dark:text-zinc-200 dark:hover:border-white/25 dark:hover:bg-white/[0.07] dark:hover:text-white sm:w-auto"
            >
              {msg.hero.allPlatforms}
            </a>
          </motion.div>
        </div>

        {/* Unobstructed interactive workbench */}
        <div className="mt-11 sm:mt-12">
          <LiveWorkbench />
        </div>

        {/* Clean 4-metric architectural bar — replaces floating HUD clutter & duplicate PillarsStrip */}
        <motion.div
          initial={{ opacity: 0, y: 16 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.75, ease: EASE, delay: 0.35 }}
          className="surface-card mt-8 grid divide-y divide-zinc-900/[0.07] overflow-hidden rounded-2xl dark:divide-white/[0.07] sm:grid-cols-2 sm:divide-y-0 lg:grid-cols-4 lg:divide-x"
        >
          <StatItem value={15} unit={msg.hero.stats.driversUnit} label={msg.hero.stats.driversLabel} href="#drivers" />
          <StatItem value={sizeMiB} decimals={1} prefix={msg.hero.stats.sizePrefix} unit="MB" label={msg.hero.stats.sizeLabel} href="#performance" />
          <StatItem value={21} unit="MB" label={msg.hero.stats.memLabel} href="#performance" />
          <StatItem value={0.0} decimals={1} unit="%" label={msg.hero.stats.cpuLabel} href="#performance" />
        </motion.div>
      </div>
    </section>
  );
}
