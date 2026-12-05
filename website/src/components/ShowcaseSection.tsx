"use client";

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import Image from "next/image";
import { AnimatePresence, motion, useInView, useReducedMotion } from "motion/react";
import { getShowcaseTabs, type ShowcaseHotspot } from "@/data/velodb";
import { EASE, SectionHeading } from "@/components/motion/primitives";
import { useLocale } from "@/i18n/LocaleContext";
import { getMessages } from "@/i18n/messages";

function Hotspot({ spot, index }: { spot: ShowcaseHotspot; index: number }) {
  const below = spot.y < 18;
  const anchor = spot.x < 22 ? "left-0" : spot.x > 78 ? "right-0" : "left-1/2 -translate-x-1/2";
  return (
    <motion.button
      type="button"
      initial={{ opacity: 0, scale: 0.6 }}
      animate={{ opacity: 1, scale: 1 }}
      transition={{ delay: 0.25 + index * 0.06, type: "spring", stiffness: 320, damping: 22 }}
      style={{ left: `${spot.x}%`, top: `${spot.y}%` }}
      className="group/spot absolute -translate-x-1/2 -translate-y-1/2 outline-none"
      aria-label={spot.label}
    >
      <span className="relative block h-4 w-4">
        <motion.span
          className="absolute inset-0 rounded-full bg-emerald-500/45"
          animate={{ scale: [1, 2.3], opacity: [0.85, 0] }}
          transition={{ duration: 2, repeat: Infinity, ease: "easeOut", delay: index * 0.2 }}
        />
        <span className="absolute inset-0 rounded-full border-2 border-white bg-emerald-500 shadow-[0_0_0_3px_rgba(16,185,129,0.2)] dark:border-[#07090e]" />
      </span>
      <span
        className={`pointer-events-none absolute w-56 rounded-lg border border-zinc-900/10 bg-zinc-950/92 px-2.5 py-1.5 text-left text-[11px] font-medium leading-snug text-white shadow-lg backdrop-blur opacity-0 transition-opacity duration-200 group-hover/spot:opacity-100 group-focus/spot:opacity-100 dark:border-white/15 dark:bg-zinc-900/95 ${below ? "top-5" : "bottom-5"} ${anchor}`}
      >
        {spot.label}
      </span>
    </motion.button>
  );
}

export function ShowcaseSection() {
  const { locale } = useLocale();
  const msg = getMessages(locale);
  const tabs = useMemo(() => getShowcaseTabs(locale), [locale]);
  const [active, setActive] = useState(0);
  const [visited, setVisited] = useState<Set<number>>(() => new Set([0]));
  const [hovering, setHovering] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const inView = useInView(rootRef, { amount: 0.35 });
  const reduce = useReducedMotion();
  const tab = tabs[active] ?? tabs[0];

  const goTo = useCallback((index: number) => {
    setActive(index);
    setVisited((prev) => {
      if (prev.has(index)) return prev;
      const next = new Set(prev);
      next.add(index);
      return next;
    });
  }, []);

  useEffect(() => {
    if (reduce || hovering || !inView) return;
    const id = window.setInterval(() => {
      if (document.hidden) return;
      setActive((i) => {
        const next = (i + 1) % tabs.length;
        setVisited((prev) => (prev.has(next) ? prev : new Set(prev).add(next)));
        return next;
      });
    }, 6500);
    return () => clearInterval(id);
  }, [reduce, hovering, inView, tabs.length]);

  const progressKey = useMemo(() => `${active}-${hovering ? "pause" : "run"}`, [active, hovering]);

  return (
    <section
      id="showcase"
      ref={rootRef}
      className="relative overflow-hidden border-b border-zinc-900/[0.06] bg-white py-20 dark:border-white/[0.06] dark:bg-[#090c13] sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6 lg:px-8">
        <div className="flex flex-col justify-between gap-6 lg:flex-row lg:items-end">
          <SectionHeading
            kicker={msg.showcase.kicker}
            title={
              <>
                {msg.showcase.titleMain}
                <span className="text-zinc-400 dark:text-zinc-500">{msg.showcase.titleMuted}</span>
              </>
            }
            desc={msg.showcase.desc}
          />

          {/* Compact single-line pill switcher */}
          <div
            className="no-scrollbar flex shrink-0 items-center gap-1 overflow-x-auto rounded-xl border border-zinc-900/[0.08] bg-zinc-50 p-1 dark:border-white/[0.08] dark:bg-white/[0.03]"
            role="tablist"
            aria-label={msg.showcase.tablistLabel}
            onMouseEnter={() => setHovering(true)}
            onMouseLeave={() => setHovering(false)}
          >
            {tabs.map((item, i) => {
              const isActive = i === active;
              return (
                <button
                  key={item.id}
                  type="button"
                  role="tab"
                  aria-selected={isActive}
                  onClick={() => goTo(i)}
                  className={`relative whitespace-nowrap rounded-lg px-2.5 py-1.5 text-xs font-medium transition-colors ${
                    isActive
                      ? "text-zinc-950 dark:text-white"
                      : "text-zinc-500 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-zinc-200"
                  }`}
                >
                  {isActive ? (
                    <motion.span
                      layoutId="showcase-tab"
                      className="absolute inset-0 rounded-lg bg-white shadow-2xs ring-1 ring-zinc-900/[0.07] dark:bg-white/[0.09] dark:ring-white/[0.09]"
                      transition={{ type: "spring", stiffness: 420, damping: 34 }}
                    />
                  ) : null}
                  <span className="relative">{msg.showcase.shortLabels[item.id] ?? item.label}</span>
                </button>
              );
            })}
          </div>
        </div>

        {/* Full-focus gallery stage */}
        <div
          className="mt-8"
          onMouseEnter={() => setHovering(true)}
          onMouseLeave={() => setHovering(false)}
        >
          <div className="shadow-mac-window relative aspect-[16/9] overflow-hidden rounded-2xl border border-zinc-900/10 bg-zinc-100 dark:border-white/12 dark:bg-[#07090e]">
            <AnimatePresence initial={false}>
              {tabs.map((item, i) => {
                const isActive = i === active;
                if (!visited.has(i)) return null;
                return (
                  <motion.div
                    key={item.id}
                    className="absolute inset-0"
                    initial={false}
                    animate={{ opacity: isActive ? 1 : 0, scale: isActive ? 1 : 1.015 }}
                    transition={{ duration: 0.5, ease: EASE }}
                    style={{ pointerEvents: isActive ? "auto" : "none" }}
                    aria-hidden={!isActive}
                  >
                    <Image
                      src={item.image}
                      alt={isActive ? item.alt : ""}
                      fill
                      sizes="(min-width: 1280px) 1152px, 100vw"
                      priority={i === 0}
                      className="object-cover object-left-top"
                    />
                    {isActive
                      ? item.hotspots.map((spot, k) => <Hotspot key={spot.label} spot={spot} index={k} />)
                      : null}
                  </motion.div>
                );
              })}
            </AnimatePresence>

            {/* Hairline auto-advance indicator at bottom edge */}
            <motion.div
              key={progressKey}
              className="pointer-events-none absolute inset-x-0 bottom-0 h-[2px] origin-left bg-emerald-500/80"
              initial={{ scaleX: 0 }}
              animate={{ scaleX: hovering || reduce ? 0 : 1 }}
              transition={{ duration: 6.5, ease: "linear" }}
            />
          </div>

          <div className="mt-4 flex flex-col items-start justify-between gap-2 text-xs text-zinc-500 dark:text-zinc-400 sm:flex-row sm:items-center">
            <AnimatePresence mode="wait" initial={false}>
              <motion.p
                key={tab.id}
                initial={{ opacity: 0, y: 4 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -4 }}
                transition={{ duration: 0.25 }}
                className="leading-relaxed"
              >
                <span className="mr-2 font-medium text-zinc-800 dark:text-zinc-200">{tab.label}</span>
                {tab.caption}
              </motion.p>
            </AnimatePresence>
            <span className="shrink-0 font-mono text-[11px] text-zinc-400 dark:text-zinc-500">
              {String(active + 1).padStart(2, "0")} / {String(tabs.length).padStart(2, "0")}
            </span>
          </div>
        </div>
      </div>
    </section>
  );
}
