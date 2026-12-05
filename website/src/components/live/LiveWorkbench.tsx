"use client";

import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import Image from "next/image";
import { AnimatePresence, motion, useInView, useReducedMotion } from "motion/react";
import {
  ArrowUpRight,
  ChevronDown,
  Database,
  Pause,
  Play,
  RotateCcw,
  Search,
  Sparkles,
  Table2,
} from "lucide-react";
import { getLiveDemos, type LiveDemo } from "./liveDemos";
import { tokenize, TOKEN_CLASS } from "./tokenizer";
import { Kbd } from "@/components/motion/primitives";
import { useLocale } from "@/i18n/LocaleContext";
import { getMessages } from "@/i18n/messages";

type Phase = "typing" | "running" | "streaming" | "done";

const EASE_OUT = (p: number) => 1 - Math.pow(1 - p, 3);

function TokenLine({ line, lang, caret }: { line: string; lang: LiveDemo["lang"]; caret?: boolean }) {
  const tokens = useMemo(() => tokenize(line, lang), [line, lang]);
  return (
    <span className={`block whitespace-pre ${caret ? "vd-caret" : ""}`}>
      {tokens.map((tok, i) => (
        <span key={i} className={TOKEN_CLASS[tok.kind]}>
          {tok.text}
        </span>
      ))}
      {line.length === 0 ? " " : null}
    </span>
  );
}

function StatusDot({ className }: { className: string }) {
  return (
    <span className="relative inline-flex h-2 w-2">
      <motion.span
        className={`absolute inline-flex h-full w-full rounded-full ${className}`}
        animate={{ scale: [1, 1.85, 1], opacity: [0.65, 0, 0.65] }}
        transition={{ duration: 2, repeat: Infinity, ease: "easeInOut" }}
      />
      <span className={`relative inline-flex h-2 w-2 rounded-full ${className}`} />
    </span>
  );
}

export function LiveWorkbench() {
  const { locale } = useLocale();
  const msg = getMessages(locale);
  const lw = msg.liveWorkbench;
  const demos = useMemo(() => getLiveDemos(locale), [locale]);
  const rootRef = useRef<HTMLDivElement>(null);
  const inView = useInView(rootRef, { amount: 0.3 });
  const reduce = useReducedMotion();

  const [demoIndex, setDemoIndex] = useState(0);
  const [runId, setRunId] = useState(0);
  const [phase, setPhase] = useState<Phase>("typing");
  const [typed, setTyped] = useState(0);
  const [visibleRows, setVisibleRows] = useState(0);
  const [elapsed, setElapsed] = useState(0);
  const [autoPlay, setAutoPlay] = useState(true);
  const [interactions, setInteractions] = useState(0);

  const demo = demos[demoIndex] ?? demos[0];

  useEffect(() => {
    let cancelled = false;
    const timers: number[] = [];
    let raf = 0;
    const schedule = (fn: () => void, ms: number) => {
      const id = window.setTimeout(() => {
        if (!cancelled) fn();
      }, ms);
      timers.push(id);
    };

    const code = demo.code;
    const typingDuration = reduce ? 0 : Math.min(2.1, Math.max(0.85, code.length / 190));
    const startTs = performance.now() + 280;

    const typeTick = () => {
      if (cancelled) return;
      const now = performance.now();
      if (now < startTs) {
        raf = requestAnimationFrame(typeTick);
        return;
      }
      const p = typingDuration === 0 ? 1 : Math.min(1, (now - startTs) / (typingDuration * 1000));
      setTyped(Math.round(code.length * EASE_OUT(p)));
      if (p < 1) raf = requestAnimationFrame(typeTick);
      else schedule(startRun, 260);
    };

    const startRun = () => {
      setPhase("running");
      const t0 = performance.now();
      const duration = reduce ? 50 : 560;
      const target = demo.ms;
      const tick = () => {
        if (cancelled) return;
        const p = Math.min(1, (performance.now() - t0) / duration);
        const eased = p < 0.75 ? (p / 0.75) * 0.4 : 0.4 + ((p - 0.75) / 0.25) * 0.6;
        setElapsed(target * eased);
        if (p < 1) {
          raf = requestAnimationFrame(tick);
        } else {
          setElapsed(target);
          setPhase("streaming");
          streamRows();
        }
      };
      raf = requestAnimationFrame(tick);
    };

    const streamRows = () => {
      let n = 0;
      const step = () => {
        if (cancelled) return;
        n += 1;
        setVisibleRows(n);
        if (n < demo.rows.length) schedule(step, reduce ? 0 : demo.rowDelay);
        else setPhase("done");
      };
      step();
    };

    raf = requestAnimationFrame(typeTick);
    return () => {
      cancelled = true;
      timers.forEach((id) => clearTimeout(id));
      cancelAnimationFrame(raf);
    };
  }, [demo, runId, reduce]);

  useEffect(() => {
    if (!autoPlay || !inView) return;
    let skipped = false;
    const id = window.setInterval(() => {
      if (document.hidden) return;
      if (!skipped) {
        skipped = true;
        return;
      }
      setDemoIndex((i) => (i + 1) % demos.length);
    }, 7200);
    return () => clearInterval(id);
  }, [autoPlay, inView, interactions, demos.length]);

  const reset = () => {
    setPhase("typing");
    setTyped(0);
    setVisibleRows(0);
    setElapsed(0);
  };

  const selectDemo = (index: number) => {
    setInteractions((n) => n + 1);
    reset();
    if (index === demoIndex) {
      setRunId((n) => n + 1);
      return;
    }
    setDemoIndex(index);
  };

  const replay = () => {
    setInteractions((n) => n + 1);
    reset();
    setRunId((n) => n + 1);
  };

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
      e.preventDefault();
      replay();
    }
  };

  const typedCode = useMemo(() => demo.code.slice(0, typed), [demo, typed]);
  const codeLines = typedCode.split("\n");
  const totalLines = demo.code.split("\n").length;
  const shownRows = demo.rows.slice(0, visibleRows);
  const isBusy = phase === "running";
  const rowUnit = demo.lang === "redis" ? lw.rowUnitRedis : lw.rowUnitDefault;

  return (
    <div ref={rootRef} className="relative">
      {/* Subtle ambient glow behind the workbench */}
      <div
        aria-hidden
        className="pointer-events-none absolute -inset-x-10 -top-10 bottom-10 -z-10 rounded-[40px] bg-gradient-to-b from-emerald-500/[0.08] via-transparent to-transparent blur-3xl dark:from-emerald-400/[0.1]"
      />

      {/* Engine switcher + compact controls */}
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2.5">
        <div
          className="inline-flex flex-wrap items-center gap-1 rounded-xl border border-zinc-900/[0.08] bg-white/80 p-1 backdrop-blur dark:border-white/[0.08] dark:bg-white/[0.03]"
          role="tablist"
          aria-label={lw.engineTablistAria}
        >
          {demos.map((item, i) => {
            const active = i === demoIndex;
            return (
              <button
                key={item.id}
                type="button"
                role="tab"
                aria-selected={active}
                onClick={() => selectDemo(i)}
                className={`relative inline-flex items-center gap-2 rounded-lg px-3 py-1.5 text-xs font-medium transition-colors ${
                  active
                    ? "text-zinc-950 dark:text-white"
                    : "text-zinc-500 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-zinc-200"
                }`}
              >
                {active ? (
                  <motion.span
                    layoutId="live-engine-pill"
                    className="absolute inset-0 rounded-lg bg-zinc-900/[0.06] ring-1 ring-inset ring-zinc-900/[0.08] dark:bg-white/[0.09] dark:ring-white/[0.1]"
                    transition={{ type: "spring", stiffness: 420, damping: 34 }}
                  />
                ) : null}
                <Image src={item.icon} alt="" width={15} height={15} className="relative h-3.5 w-3.5 object-contain" />
                <span className="relative">{item.engine}</span>
                <span className="relative font-mono text-[10px] text-zinc-400 dark:text-zinc-500">{item.langLabel}</span>
              </button>
            );
          })}
        </div>

        <div className="flex items-center gap-1.5 text-xs text-zinc-500 dark:text-zinc-400">
          <button
            type="button"
            onClick={() => {
              setInteractions((n) => n + 1);
              setAutoPlay((v) => !v);
            }}
            className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-zinc-900/[0.08] bg-white/80 px-2.5 text-xs font-medium text-zinc-600 transition hover:border-zinc-900/20 hover:text-zinc-950 dark:border-white/[0.08] dark:bg-white/[0.03] dark:text-zinc-300 dark:hover:border-white/20 dark:hover:text-white"
          >
            {autoPlay ? <Pause className="h-3 w-3" /> : <Play className="h-3 w-3" />}
            <span>{autoPlay ? lw.pauseAuto : lw.resumeAuto}</span>
          </button>
          <button
            type="button"
            onClick={replay}
            className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-zinc-900/[0.08] bg-white/80 px-2.5 text-xs font-medium text-zinc-600 transition hover:border-zinc-900/20 hover:text-zinc-950 dark:border-white/[0.08] dark:bg-white/[0.03] dark:text-zinc-300 dark:hover:border-white/20 dark:hover:text-white"
          >
            <RotateCcw className="h-3 w-3" />
            <span>{lw.replay}</span>
            <span className="hidden items-center gap-0.5 sm:inline-flex">
              <Kbd>⌘</Kbd>
              <Kbd>↩</Kbd>
            </span>
          </button>
        </div>
      </div>

      {/* macOS-grade App Window — naturally sized so editor & results NEVER clip or scroll */}
      <motion.div
        initial={{ opacity: 0, y: 24, scale: 0.99 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        transition={{ duration: 0.85, ease: [0.16, 1, 0.3, 1], delay: 0.1 }}
        onKeyDown={onKeyDown}
        tabIndex={0}
        aria-label={lw.windowAria}
        className="shadow-mac-window relative flex flex-col overflow-hidden rounded-2xl border border-zinc-900/10 bg-white text-[12px] text-zinc-800 outline-none ring-emerald-500/30 focus-visible:ring-2 dark:border-white/[0.11] dark:bg-[#0c1018] dark:text-zinc-200"
      >
        {/* Title bar */}
        <div className="flex h-10 shrink-0 items-center gap-3 border-b border-zinc-900/[0.07] bg-zinc-50/90 px-3.5 dark:border-white/[0.07] dark:bg-[#090c13]">
          <div className="flex items-center gap-1.5" aria-hidden>
            <span className="h-2.5 w-2.5 rounded-full bg-[#ff5f57]" />
            <span className="h-2.5 w-2.5 rounded-full bg-[#febc2e]" />
            <span className="h-2.5 w-2.5 rounded-full bg-[#28c840]" />
          </div>
          <div className="hidden items-center gap-2 rounded-md border border-zinc-900/[0.08] bg-white px-2.5 py-0.5 dark:border-white/[0.08] dark:bg-white/[0.04] sm:flex">
            <StatusDot className={demo.dotClass} />
            <span className="font-medium text-zinc-800 dark:text-zinc-100">{demo.connection}</span>
            <ChevronDown className="h-3 w-3 text-zinc-400" />
          </div>
          <button
            type="button"
            onClick={() => window.dispatchEvent(new CustomEvent("velodb:open-palette"))}
            className="mx-auto flex h-7 w-full max-w-[380px] items-center gap-2 rounded-md border border-zinc-900/[0.08] bg-white px-2.5 text-zinc-400 transition hover:border-zinc-900/15 hover:text-zinc-600 dark:border-white/[0.08] dark:bg-white/[0.03] dark:text-zinc-500 dark:hover:border-white/15 dark:hover:text-zinc-300"
          >
            <Search className="h-3 w-3" />
            <span className="truncate text-[11px]">{lw.searchPlaceholder}</span>
            <span className="ml-auto rounded border border-zinc-900/10 px-1 font-sans text-[9.5px] dark:border-white/12">⌘K</span>
          </button>
          <span className="hidden font-mono text-[10.5px] text-zinc-400 dark:text-zinc-500 sm:inline">{demo.server}</span>
        </div>

        <div className="flex min-h-0 flex-1">
          {/* Sidebar */}
          <aside className="hidden w-[212px] shrink-0 flex-col gap-2 border-r border-zinc-900/[0.07] bg-zinc-50/70 p-2.5 dark:border-white/[0.07] dark:bg-[#090c13] md:flex">
            <div className="flex h-7 items-center gap-2 rounded-md border border-zinc-900/[0.08] bg-white px-2 dark:border-white/[0.08] dark:bg-white/[0.04]">
              <Database className="h-3 w-3 text-zinc-400" />
              <span className="truncate text-[11.5px] font-medium">{demo.dbLabel}</span>
              <ChevronDown className="ml-auto h-3 w-3 text-zinc-400" />
            </div>
            {demo.schemaLabel || demo.lang === "redis" ? (
              <div className="flex h-7 items-center gap-2 rounded-md border border-zinc-900/[0.08] bg-white px-2 dark:border-white/[0.08] dark:bg-white/[0.04]">
                <Sparkles className="h-3 w-3 text-zinc-400" />
                <span className="truncate text-[11.5px] text-zinc-600 dark:text-zinc-300">{demo.schemaLabel ?? lw.allTypesLabel}</span>
              </div>
            ) : null}
            <div className="min-h-0 flex-1 pt-0.5">
              {demo.tree.map((group) => (
                <div key={group.group} className="mb-1.5">
                  <div className="flex items-center justify-between px-1.5 py-1 text-[10.5px] font-medium text-zinc-400 dark:text-zinc-500">
                    <span>{group.group}</span>
                    <span className="font-mono">{group.count}</span>
                  </div>
                  {group.items.map((item) => {
                    const active = item === group.active;
                    return (
                      <div
                        key={item}
                        className={`flex items-center gap-2 rounded-md px-2 py-[4px] ${
                          active
                            ? "bg-emerald-500/10 text-emerald-900 dark:bg-emerald-400/12 dark:text-emerald-200"
                            : "text-zinc-600 dark:text-zinc-400"
                        }`}
                      >
                        <Table2 className="h-3 w-3 shrink-0 opacity-60" />
                        <span className="truncate font-mono text-[11px]">{item}</span>
                      </div>
                    );
                  })}
                </div>
              ))}
            </div>
          </aside>

          {/* Main Workspace */}
          <div className="flex min-w-0 flex-1 flex-col">
            {/* Tab + Run toolbar merged cleanly */}
            <div className="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-zinc-900/[0.07] bg-zinc-50/50 px-3 dark:border-white/[0.07] dark:bg-white/[0.015]">
              <div className="flex items-center gap-1">
                {demo.tabs.map((tab, i) => {
                  const active = i === demo.activeTab;
                  return (
                    <span
                      key={tab}
                      className={`inline-flex h-7 items-center gap-1.5 rounded-md px-2.5 font-mono text-[11px] ${
                        active
                          ? "bg-white font-medium text-zinc-900 shadow-2xs ring-1 ring-zinc-900/[0.08] dark:bg-white/[0.08] dark:text-white dark:ring-white/[0.08]"
                          : "text-zinc-500 dark:text-zinc-400"
                      }`}
                    >
                      <Table2 className="h-3 w-3 opacity-60" />
                      {tab}
                    </span>
                  );
                })}
              </div>
              <div className="flex items-center gap-2">
                <span className="hidden font-mono text-[10.5px] text-zinc-400 dark:text-zinc-500 sm:inline">
                  {Math.min(codeLines.length, totalLines)}/{totalLines} {lw.linesUnit}
                </span>
                <button
                  type="button"
                  onClick={replay}
                  className="inline-flex h-7 items-center gap-1.5 rounded-md bg-[#10785a] px-2.5 text-[11.5px] font-medium text-white transition hover:bg-[#0d634a] dark:bg-emerald-500 dark:text-zinc-950 dark:hover:bg-emerald-400"
                >
                  <Play className="h-3 w-3 fill-current" />
                  {lw.runButton}
                </button>
              </div>
            </div>

            {/* Editor — exact height to fit up to 10 lines cleanly without vertical scrollbar */}
            <div className="relative h-[236px] shrink-0 overflow-hidden border-b border-zinc-900/[0.07] bg-white dark:border-white/[0.07] dark:bg-[#0c1018]">
              <AnimatePresence mode="wait" initial={false}>
                <motion.pre
                  key={demo.id + ":" + runId}
                  initial={{ opacity: 0 }}
                  animate={{ opacity: 1 }}
                  exit={{ opacity: 0 }}
                  transition={{ duration: 0.16 }}
                  className="vd-scroll h-full overflow-x-auto py-3 pr-4 font-mono text-[12px] leading-[21px]"
                  aria-label={demo.code}
                >
                  {codeLines.map((line, i) => (
                    <div key={i} className="flex">
                      <span className="w-10 shrink-0 select-none pr-3 text-right text-zinc-300 dark:text-zinc-600">{i + 1}</span>
                      <TokenLine line={line} lang={demo.lang} caret={phase === "typing" && i === codeLines.length - 1} />
                    </div>
                  ))}
                  {phase === "typing" && typed === 0 && codeLines.length === 1 ? (
                    <div className="flex">
                      <span className="w-10 shrink-0 pr-3 text-right text-zinc-300 dark:text-zinc-600">1</span>
                      <span className="vd-caret block">&nbsp;</span>
                    </div>
                  ) : null}
                </motion.pre>
              </AnimatePresence>
            </div>

            {/* Results — natural height for 6 rows so NO vertical scrollbar appears */}
            <div className="flex min-h-[252px] flex-col bg-white dark:bg-[#0c1018]">
              <div className="flex h-9 shrink-0 items-center justify-between gap-2 border-b border-zinc-900/[0.07] px-3 dark:border-white/[0.07]">
                <div className="flex items-center gap-3 text-[11.5px]">
                  {demo.resultTabs.map((tab, i) => (
                    <span
                      key={tab}
                      className={
                        i === 0
                          ? "font-medium text-zinc-900 dark:text-white"
                          : "hidden text-zinc-400 sm:inline dark:text-zinc-500"
                      }
                    >
                      {tab}
                      {i === 0 ? ` (${visibleRows})` : ""}
                    </span>
                  ))}
                </div>
                <div className="flex items-center gap-2.5">
                  <AnimatePresence>
                    {phase === "done" ? (
                      <motion.span
                        initial={{ opacity: 0 }}
                        animate={{ opacity: 1 }}
                        exit={{ opacity: 0 }}
                        className="hidden font-mono text-[11px] text-zinc-400 md:inline dark:text-zinc-500"
                      >
                        {demo.stats}
                      </motion.span>
                    ) : null}
                  </AnimatePresence>
                  <span className="inline-flex min-w-[96px] items-center justify-end font-mono text-[11px] font-medium text-[#10785a] dark:text-emerald-400" aria-live="polite">
                    {phase === "typing" ? (
                      lw.statusReady
                    ) : isBusy ? (
                      <motion.span key="busy" className="inline-flex items-center gap-1.5" initial={{ opacity: 0 }} animate={{ opacity: 1 }}>
                        <motion.span
                          className="h-2.5 w-2.5 rounded-full border-2 border-emerald-500 border-t-transparent"
                          animate={{ rotate: 360 }}
                          transition={{ duration: 0.8, repeat: Infinity, ease: "linear" }}
                        />
                        {lw.statusRunning}
                      </motion.span>
                    ) : (
                      <motion.span key="done" initial={{ opacity: 0 }} animate={{ opacity: 1 }}>
                        {elapsed.toFixed(1)} ms · {visibleRows} {rowUnit}
                      </motion.span>
                    )}
                  </span>
                </div>
              </div>

              <div className="flex-1 overflow-x-auto">
                <table className="w-full border-collapse font-mono text-[11.5px]">
                  <thead>
                    <tr className="bg-zinc-50/80 text-left dark:bg-white/[0.025]">
                      <th className="w-10 border-b border-r border-zinc-900/[0.06] px-2 py-1.5 text-center font-normal text-zinc-400 dark:border-white/[0.06] dark:text-zinc-500">#</th>
                      {demo.columns.map((col) => (
                        <th
                          key={col.name}
                          className={`whitespace-nowrap border-b border-r border-zinc-900/[0.06] px-3 py-1.5 font-medium text-zinc-700 last:border-r-0 dark:border-white/[0.06] dark:text-zinc-200 ${col.align === "right" ? "text-right" : ""}`}
                        >
                          <span className="inline-flex items-center gap-1.5">
                            {col.fk ? <ArrowUpRight className="h-3 w-3 text-sky-500" /> : null}
                            {col.name}
                            {col.type ? (
                              <span className="rounded bg-zinc-200/70 px-1 py-px text-[9.5px] font-normal text-zinc-500 dark:bg-white/[0.08] dark:text-zinc-400">{col.type}</span>
                            ) : null}
                          </span>
                        </th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    <AnimatePresence initial={false}>
                      {shownRows.map((row, r) => (
                        <motion.tr
                          key={`${demo.id}-${r}`}
                          initial={{ opacity: 0, y: 4 }}
                          animate={{ opacity: 1, y: 0 }}
                          exit={{ opacity: 0 }}
                          transition={{ duration: 0.2, ease: "easeOut" }}
                          className={r % 2 === 1 ? "bg-zinc-50/50 dark:bg-white/[0.015]" : ""}
                        >
                          <td className="border-b border-r border-zinc-900/[0.05] px-2 py-1.5 text-center text-zinc-400 dark:border-white/[0.05] dark:text-zinc-500">
                            {r + 1}
                          </td>
                          {row.map((cell, c) => {
                            const col = demo.columns[c];
                            const numeric = col?.align === "right" || /^[\d.,]+$/.test(cell);
                            return (
                              <td
                                key={c}
                                className={`border-b border-r border-zinc-900/[0.05] px-3 py-1.5 text-zinc-800 last:border-r-0 dark:border-white/[0.05] dark:text-zinc-200 ${numeric ? "text-right tabular-nums" : ""}`}
                              >
                                {cell}
                              </td>
                            );
                          })}
                        </motion.tr>
                      ))}
                    </AnimatePresence>
                    {phase === "typing" ? (
                      <tr>
                        <td colSpan={demo.columns.length + 1} className="px-3 py-12 text-center text-xs text-zinc-400 dark:text-zinc-500">
                          {reduce ? "" : lw.typingHint}
                        </td>
                      </tr>
                    ) : null}
                  </tbody>
                </table>
              </div>
            </div>
          </div>
        </div>

        {/* Status bar */}
        <div className="flex h-7 shrink-0 items-center justify-between gap-3 border-t border-zinc-900/[0.07] bg-zinc-50/90 px-3.5 font-mono text-[10.5px] text-zinc-500 dark:border-white/[0.07] dark:bg-[#090c13] dark:text-zinc-500">
          <span className="truncate">{demo.statusLeft}</span>
          <span className="flex shrink-0 items-center gap-3">
            <span className="inline-flex items-center gap-1 text-[#10785a] dark:text-emerald-400">Safe Mode</span>
            <span className="hidden sm:inline">MCP · stdio</span>
          </span>
        </div>
      </motion.div>
    </div>
  );
}
