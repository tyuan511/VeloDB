"use client";

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import Image from "next/image";
import { AnimatePresence, motion, useInView, useReducedMotion } from "motion/react";
import { Check, ChevronLeft, ChevronRight } from "lucide-react";
import {
  DATABASE_CATEGORY_KEYS,
  getDatabaseDrivers,
  type DatabaseCategoryKey,
  type DatabaseDriver,
} from "@/data/velodb";
import { SELECT_DRIVER_EVENT } from "@/components/CommandPalette";
import { EASE, SectionHeading } from "@/components/motion/primitives";
import { useLocale } from "@/i18n/LocaleContext";
import { getMessages } from "@/i18n/messages";

const SIZE = 540;
const C = SIZE / 2;
const RADIUS = 208;
const CORE_R = 68;
const NODE_R = 29;

function polar(angleDeg: number, r: number) {
  const a = (angleDeg * Math.PI) / 180;
  return { x: C + r * Math.cos(a), y: C + r * Math.sin(a) };
}

function matchesCategory(driver: DatabaseDriver, category: DatabaseCategoryKey) {
  return category === "all" || driver.categoryKey === category;
}

export function DriversSection() {
  const { locale } = useLocale();
  const msg = getMessages(locale);
  const drivers = useMemo(() => getDatabaseDrivers(locale), [locale]);
  const [category, setCategory] = useState<DatabaseCategoryKey>("all");
  const [selected, setSelected] = useState<string>("PostgreSQL");
  const [hovered, setHovered] = useState<string | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const hubRef = useRef<SVGSVGElement>(null);
  const hubInView = useInView(hubRef, { amount: 0.3 });
  const reduce = useReducedMotion();

  const filtered = useMemo(
    () => drivers.filter((d) => matchesCategory(d, category)),
    [drivers, category],
  );

  const activeKey = hovered ?? selected;
  const active = drivers.find((d) => d.short === activeKey || d.name === activeKey) ?? drivers[0];
  const activeIndex = drivers.findIndex((d) => d.short === active.short);

  const select = useCallback((short: string) => setSelected(short), []);

  const changeCategory = (next: DatabaseCategoryKey) => {
    setCategory(next);
    const stillVisible = drivers.some((d) => d.short === selected && matchesCategory(d, next));
    if (!stillVisible) {
      const first = drivers.find((d) => matchesCategory(d, next));
      if (first) setSelected(first.short);
    }
  };

  useEffect(() => {
    function onSelect(e: Event) {
      const detail = (e as CustomEvent<{ name?: string }>).detail;
      if (!detail?.name) return;
      const driver = drivers.find((d) => d.short === detail.name || d.name === detail.name);
      if (!driver) return;
      setCategory("all");
      setSelected(driver.short);
    }
    window.addEventListener(SELECT_DRIVER_EVENT, onSelect);
    return () => window.removeEventListener(SELECT_DRIVER_EVENT, onSelect);
  }, [drivers]);

  useEffect(() => {
    if (!hubInView || hovered) return;
    const id = window.setInterval(() => {
      if (document.hidden) return;
      setSelected((prev) => {
        const idx = filtered.findIndex((d) => d.short === prev);
        const next = filtered[(idx + 1) % filtered.length];
        return next ? next.short : prev;
      });
    }, 3000);
    return () => clearInterval(id);
  }, [hubInView, hovered, filtered]);

  const step = (dir: 1 | -1) => {
    const idx = filtered.findIndex((d) => d.short === active.short);
    const next = filtered[(idx + dir + filtered.length) % filtered.length];
    if (next) setSelected(next.short);
  };

  const n = drivers.length;
  const capabilities = active.capabilities;

  return (
    <section
      id="drivers"
      ref={rootRef}
      className="relative overflow-hidden border-b border-zinc-900/[0.06] bg-[#fafafa] py-20 dark:border-white/[0.06] dark:bg-[#07090e] sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6 lg:px-8">
        <div className="flex flex-col justify-between gap-6 lg:flex-row lg:items-end">
          <SectionHeading
            kicker={msg.drivers.kicker}
            title={
              <>
                {msg.drivers.titleMain}
                <span className="text-zinc-400 dark:text-zinc-500">{msg.drivers.titleMuted}</span>
              </>
            }
            desc={msg.drivers.desc}
          />
          <div className="flex flex-wrap gap-1 rounded-xl border border-zinc-900/[0.08] bg-white p-1 dark:border-white/[0.08] dark:bg-white/[0.03] lg:shrink-0">
            {(["all", ...DATABASE_CATEGORY_KEYS] as DatabaseCategoryKey[]).map((c) => {
              const isActive = c === category;
              const count = c === "all" ? drivers.length : drivers.filter((d) => d.categoryKey === c).length;
              return (
                <button
                  key={c}
                  type="button"
                  onClick={() => changeCategory(c)}
                  aria-pressed={isActive}
                  className={`relative whitespace-nowrap rounded-lg px-2.5 py-1.5 text-xs font-medium transition-colors ${
                    isActive
                      ? "text-white dark:text-zinc-950"
                      : "text-zinc-500 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-white"
                  }`}
                >
                  {isActive ? (
                    <motion.span
                      layoutId="driver-category"
                      className="absolute inset-0 rounded-lg bg-[#10785a] dark:bg-emerald-500"
                      transition={{ type: "spring", stiffness: 420, damping: 34 }}
                    />
                  ) : null}
                  <span className="relative">
                    {msg.drivers.categoryLabels[c]}
                    <span className={`ml-1 font-mono text-[10px] ${isActive ? "opacity-75" : "text-zinc-400 dark:text-zinc-500"}`}>
                      {count}
                    </span>
                  </span>
                </button>
              );
            })}
          </div>
        </div>

        {/* Desktop Hub Constellation */}
        <div className="mt-10 hidden gap-8 lg:grid lg:grid-cols-12 lg:items-center">
          <div className="relative lg:col-span-7">
            <svg
              ref={hubRef}
              viewBox={`0 0 ${SIZE} ${SIZE}`}
              className="mx-auto w-full max-w-[540px]"
              role="group"
              aria-label={msg.drivers.hubAria}
              onMouseLeave={() => setHovered(null)}
            >
              <defs>
                <radialGradient id="hub-core" cx="35%" cy="28%" r="80%">
                  <stop offset="0%" stopColor="#ffffff" />
                  <stop offset="100%" stopColor="#ecfdf5" />
                </radialGradient>
                <radialGradient id="hub-core-dark" cx="35%" cy="28%" r="80%">
                  <stop offset="0%" stopColor="#141c2b" />
                  <stop offset="100%" stopColor="#0a2920" />
                </radialGradient>
                <filter id="hub-glow" x="-50%" y="-50%" width="200%" height="200%">
                  <feGaussianBlur stdDeviation="16" />
                </filter>
              </defs>

              {/* Subtle orbital reference rings */}
              <circle cx={C} cy={C} r={RADIUS} fill="none" className="stroke-zinc-900/[0.05] dark:stroke-white/[0.05]" strokeWidth={1} />
              <circle cx={C} cy={C} r={138} fill="none" className="stroke-zinc-900/[0.04] dark:stroke-white/[0.04]" strokeWidth={1} strokeDasharray="2 6" />
              <circle cx={C} cy={C} r={CORE_R + 26} className="fill-emerald-500/12 dark:fill-emerald-400/12" filter="url(#hub-glow)" />

              {/* Spokes */}
              {drivers.map((driver, i) => {
                const angle = -90 + (i * 360) / n;
                const s = polar(angle, CORE_R + 12);
                const e = polar(angle, RADIUS - NODE_R - 6);
                const isActive = driver.short === active.short;
                const dim = !matchesCategory(driver, category);
                return (
                  <g key={driver.short}>
                    <motion.line
                      x1={s.x}
                      y1={s.y}
                      x2={e.x}
                      y2={e.y}
                      className={isActive ? "stroke-emerald-500/80 dark:stroke-emerald-400/80" : "stroke-zinc-900/12 dark:stroke-white/12"}
                      strokeWidth={isActive ? 1.5 : 1}
                      strokeDasharray={isActive ? "3 6" : undefined}
                      strokeLinecap="round"
                      initial={false}
                      animate={{ strokeDashoffset: isActive && !reduce ? [0, -36] : 0, opacity: dim ? 0.18 : 1 }}
                      transition={{ strokeDashoffset: { duration: 1.5, repeat: Infinity, ease: "linear" }, opacity: { duration: 0.35 } }}
                    />
                    {isActive && !reduce ? (
                      <motion.circle
                        r={2.8}
                        className="fill-emerald-500 dark:fill-emerald-400"
                        animate={{ cx: [s.x, e.x], cy: [s.y, e.y], opacity: [0, 1, 1, 0] }}
                        transition={{ duration: 1.5, repeat: Infinity, ease: "easeInOut" }}
                      />
                    ) : null}
                  </g>
                );
              })}

              {/* Core */}
              <g>
                <circle cx={C} cy={C} r={CORE_R} fill="url(#hub-core)" className="stroke-emerald-600/25 dark:hidden" strokeWidth={1.2} />
                <circle cx={C} cy={C} r={CORE_R} fill="url(#hub-core-dark)" className="hidden stroke-emerald-400/35 dark:block" strokeWidth={1.2} />
                <motion.circle
                  cx={C}
                  cy={C}
                  r={CORE_R + 9}
                  fill="none"
                  strokeDasharray="2 9"
                  className="stroke-emerald-600/35 dark:stroke-emerald-400/35"
                  animate={{ rotate: reduce ? 0 : 360 }}
                  transition={{ duration: 54, repeat: Infinity, ease: "linear" }}
                  style={{ transformOrigin: `${C}px ${C}px` }}
                />
                <image href="/images/app-icon.png" x={C - 20} y={C - 38} width={40} height={40} />
                <AnimatePresence mode="popLayout" initial={false}>
                  <motion.text
                    key={active.short + "-name"}
                    x={C}
                    y={C + 22}
                    textAnchor="middle"
                    fontSize={13.5}
                    fontWeight={600}
                    className="fill-zinc-950 dark:fill-white"
                    initial={reduce ? false : { opacity: 0, y: 5 }}
                    animate={{ opacity: 1, y: 0 }}
                    exit={{ opacity: 0, y: -5 }}
                    transition={{ duration: 0.22 }}
                  >
                    {active.short}
                  </motion.text>
                </AnimatePresence>
                <text x={C} y={C + 38} textAnchor="middle" fontSize={10} className="fill-zinc-500 dark:fill-zinc-400">
                  {active.languages.join(" / ")}
                </text>
              </g>

              {/* Nodes */}
              {drivers.map((driver, i) => {
                const angle = -90 + (i * 360) / n;
                const p = polar(angle, RADIUS);
                const isActive = driver.short === active.short;
                const dim = !matchesCategory(driver, category);
                return (
                  <g key={driver.short} transform={`translate(${p.x} ${p.y})`}>
                    <motion.g
                      role="button"
                      tabIndex={0}
                      aria-label={`${driver.name}, ${driver.badge}`}
                      aria-pressed={driver.short === selected}
                      className="cursor-pointer outline-none"
                      initial={{ scale: 0.7, opacity: 0 }}
                      animate={{ scale: 1, opacity: dim ? 0.2 : 1 }}
                      transition={{ type: "spring", stiffness: 260, damping: 20, delay: reduce ? 0 : i * 0.03, opacity: { duration: 0.3, delay: 0 } }}
                      whileHover={{ scale: 1.09 }}
                      onHoverStart={() => setHovered(driver.short)}
                      onFocus={() => setHovered(driver.short)}
                      onBlur={() => setHovered(null)}
                      onClick={() => select(driver.short)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          select(driver.short);
                        }
                      }}
                      style={{ transformBox: "fill-box", transformOrigin: "center" }}
                    >
                      {isActive ? (
                        <motion.circle
                          r={NODE_R + 7}
                          fill="none"
                          className="stroke-emerald-500 dark:stroke-emerald-400"
                          strokeWidth={1.2}
                          animate={{ opacity: [0.85, 0], scale: [0.94, 1.28] }}
                          transition={{ duration: 1.8, repeat: Infinity, ease: "easeOut" }}
                          style={{ transformBox: "fill-box", transformOrigin: "center" }}
                        />
                      ) : null}
                      <circle
                        r={NODE_R}
                        strokeWidth={isActive ? 1.8 : 1}
                        className={isActive ? "fill-white stroke-emerald-500 dark:stroke-emerald-400" : "fill-white stroke-zinc-900/12 dark:stroke-white/15"}
                      />
                      <image href={driver.icon} x={-16} y={-16} width={32} height={32} preserveAspectRatio="xMidYMid meet" />
                      <text
                        y={NODE_R + 16}
                        textAnchor="middle"
                        fontSize={11}
                        fontWeight={isActive ? 600 : 500}
                        className={isActive ? "fill-zinc-950 dark:fill-white" : "fill-zinc-500 dark:fill-zinc-400"}
                      >
                        {driver.short}
                      </text>
                    </motion.g>
                  </g>
                );
              })}
            </svg>
          </div>

          {/* Inspector Card */}
          <div className="lg:col-span-5">
            <div className="surface-card relative flex min-h-[340px] flex-col justify-between overflow-hidden rounded-2xl p-6">
              <AnimatePresence mode="wait" initial={false}>
                <motion.div
                  key={active.short}
                  initial={{ opacity: 0, x: 10 }}
                  animate={{ opacity: 1, x: 0 }}
                  exit={{ opacity: 0, x: -10 }}
                  transition={{ duration: 0.22, ease: EASE }}
                >
                  <div className="flex items-start gap-3.5">
                    <div className="flex h-12 w-12 shrink-0 items-center justify-center rounded-xl border border-zinc-900/[0.08] bg-zinc-50 p-2 dark:border-white/10 dark:bg-white/95">
                      <Image src={active.icon} alt="" width={34} height={34} style={{ width: "auto", height: "auto" }} className="max-h-8 max-w-8 object-contain" />
                    </div>
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <h3 className="text-lg font-semibold tracking-tight text-zinc-950 dark:text-white">{active.name}</h3>
                        <span className="rounded-md bg-zinc-100 px-2 py-0.5 text-[11px] font-medium text-zinc-600 dark:bg-white/[0.07] dark:text-zinc-300">
                          {active.badge}
                        </span>
                      </div>
                      <div className="mt-1.5 flex flex-wrap gap-1.5">
                        {active.languages.map((lang) => (
                          <span
                            key={lang}
                            className="rounded-md border border-emerald-600/20 bg-emerald-500/[0.08] px-2 py-0.5 font-mono text-[10.5px] font-medium text-[#10785a] dark:border-emerald-400/20 dark:text-emerald-300"
                          >
                            {lang}
                          </span>
                        ))}
                      </div>
                    </div>
                  </div>

                  <ul className="mt-6 space-y-2.5">
                    {capabilities.map((cap, i) => (
                      <motion.li
                        key={cap}
                        initial={{ opacity: 0, x: 6 }}
                        animate={{ opacity: 1, x: 0 }}
                        transition={{ delay: 0.05 + i * 0.04, duration: 0.25 }}
                        className="flex items-start gap-2.5 text-[13.5px] text-zinc-700 dark:text-zinc-300"
                      >
                        <Check className="mt-0.5 h-4 w-4 shrink-0 text-[#10785a] dark:text-emerald-400" />
                        <span>{cap}</span>
                      </motion.li>
                    ))}
                  </ul>
                </motion.div>
              </AnimatePresence>

              <div className="mt-6 flex items-center justify-between border-t border-zinc-900/[0.07] pt-4 dark:border-white/[0.07]">
                <span className="font-mono text-xs text-zinc-400 dark:text-zinc-500">
                  {String(activeIndex + 1).padStart(2, "0")} / {String(n).padStart(2, "0")}
                </span>
                <div className="flex gap-1.5">
                  <button
                    type="button"
                    onClick={() => step(-1)}
                    aria-label={msg.drivers.prevAria}
                    className="flex h-8 w-8 items-center justify-center rounded-lg border border-zinc-900/10 bg-white text-zinc-600 transition hover:bg-zinc-50 hover:text-zinc-950 dark:border-white/10 dark:bg-white/[0.04] dark:text-zinc-300 dark:hover:bg-white/10 dark:hover:text-white"
                  >
                    <ChevronLeft className="h-4 w-4" />
                  </button>
                  <button
                    type="button"
                    onClick={() => step(1)}
                    aria-label={msg.drivers.nextAria}
                    className="flex h-8 w-8 items-center justify-center rounded-lg border border-zinc-900/10 bg-white text-zinc-600 transition hover:bg-zinc-50 hover:text-zinc-950 dark:border-white/10 dark:bg-white/[0.04] dark:text-zinc-300 dark:hover:bg-white/10 dark:hover:text-white"
                  >
                    <ChevronRight className="h-4 w-4" />
                  </button>
                </div>
              </div>
            </div>

            <p className="mt-3 text-xs leading-relaxed text-zinc-500 dark:text-zinc-500">
              {msg.drivers.footnote}
            </p>
          </div>
        </div>

        {/* Mobile / Tablet compact grid */}
        <div className="mt-8 grid gap-3 sm:grid-cols-2 lg:hidden">
          {filtered.map((driver) => (
            <div key={driver.short} className="surface-card flex flex-col justify-between rounded-2xl p-4">
              <div className="flex items-center gap-3">
                <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-zinc-900/[0.07] bg-zinc-50 p-1.5 dark:border-white/10 dark:bg-white/95">
                  <Image src={driver.icon} alt={driver.name} width={24} height={24} style={{ width: "auto", height: "auto" }} className="max-h-6 max-w-6 object-contain" />
                </div>
                <div>
                  <h3 className="text-sm font-semibold text-zinc-950 dark:text-white">{driver.name}</h3>
                  <span className="text-[11px] text-zinc-500 dark:text-zinc-400">
                    {driver.badge} · {driver.languages.join(" / ")}
                  </span>
                </div>
              </div>
              <p className="mt-3 text-xs leading-relaxed text-zinc-600 dark:text-zinc-400">{driver.capabilitiesText}</p>
            </div>
          ))}
        </div>
      </div>
    </section>
  );
}
