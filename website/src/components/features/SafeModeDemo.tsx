"use client";

import { useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { Check, Play, ShieldAlert, ShieldCheck, TriangleAlert, X } from "lucide-react";
import { highlight } from "@/components/live/tokenizer";
import { EASE } from "@/components/motion/primitives";
import { useLocale } from "@/i18n/LocaleContext";
import { getMessages, type SiteMessages } from "@/i18n/messages";

type VerdictKind = "blocked" | "confirm" | "staged" | "readonly";

interface LogEntry {
  id: number;
  kind: VerdictKind | "cancel" | "commit";
  sql: string;
  title: string;
  detail: string;
  tx?: string[];
}

function judge(sql: string, verdicts: SiteMessages["safeModeDemo"]["verdicts"]): Omit<LogEntry, "id" | "sql"> | null {
  const s = sql.trim().replace(/;+\s*$/, "");
  if (!s) return null;
  if (/^(select|with|explain|show|describe|desc)\b/i.test(s)) {
    return { kind: "readonly", title: verdicts.readonlyTitle, detail: verdicts.readonlyDetail };
  }
  if (/\b(flushdb|flushall|swapdb)\b/i.test(s)) {
    return {
      kind: "blocked",
      title: verdicts.blockedFlushTitle,
      detail: verdicts.blockedFlushDetail,
    };
  }
  if (/\b(drop|truncate)\b/i.test(s)) {
    return {
      kind: "confirm",
      title: verdicts.confirmDropTitle,
      detail: verdicts.confirmDropDetail,
    };
  }
  if (/\b(update|delete)\b/i.test(s) && !/\bwhere\b/i.test(s)) {
    return {
      kind: "blocked",
      title: verdicts.blockedWhereTitle,
      detail: verdicts.blockedWhereDetail,
    };
  }
  return {
    kind: "staged",
    title: verdicts.stagedTitle,
    detail: verdicts.stagedDetail,
    tx: ["BEGIN;", `${s};`, "COMMIT;"],
  };
}

const KIND_STYLE: Record<LogEntry["kind"], { icon: typeof Check; tone: string; bar: string }> = {
  blocked: { icon: ShieldAlert, tone: "text-rose-700 dark:text-rose-300", bar: "bg-rose-500" },
  confirm: { icon: TriangleAlert, tone: "text-amber-700 dark:text-amber-300", bar: "bg-amber-500" },
  staged: { icon: ShieldCheck, tone: "text-[#10785a] dark:text-emerald-300", bar: "bg-emerald-500" },
  readonly: { icon: Check, tone: "text-sky-700 dark:text-sky-300", bar: "bg-sky-500" },
  cancel: { icon: X, tone: "text-zinc-500 dark:text-zinc-400", bar: "bg-zinc-400" },
  commit: { icon: Check, tone: "text-[#10785a] dark:text-emerald-300", bar: "bg-emerald-500" },
};

export function SafeModeDemo() {
  const { locale } = useLocale();
  const sm = getMessages(locale).safeModeDemo;
  const [input, setInput] = useState(sm.presets[0].sql);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [pending, setPending] = useState<LogEntry | null>(null);
  const [tx, setTx] = useState<string[] | null>(null);
  const [shakeKey, setShakeKey] = useState(0);
  const idRef = useRef(1);
  const reduce = useReducedMotion();

  function push(entry: Omit<LogEntry, "id">, shake = false) {
    const full: LogEntry = { ...entry, id: idRef.current++ };
    setLogs((prev) => [full, ...prev].slice(0, 3));
    if (shake) setShakeKey((k) => k + 1);
  }

  function run(sql = input) {
    const verdict = judge(sql, sm.verdicts);
    if (!verdict) return;
    if (verdict.kind === "confirm") {
      setPending({ id: 0, sql: sql.trim(), ...verdict });
      return;
    }
    setTx(verdict.kind === "staged" ? verdict.tx ?? null : null);
    push({ ...verdict, sql: sql.trim() }, verdict.kind === "blocked");
  }

  function onSubmit(e: FormEvent) {
    e.preventDefault();
    run();
  }

  function onKey(e: KeyboardEvent<HTMLInputElement>) {
    if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
      e.preventDefault();
      run();
    }
  }

  function commit() {
    push({ kind: "commit", sql: tx?.[1] ?? "", title: sm.verdicts.commitTitle, detail: sm.verdicts.commitDetail });
    setTx(null);
  }

  function discard() {
    push({ kind: "cancel", sql: "", title: sm.verdicts.discardTitle, detail: sm.verdicts.discardDetail });
    setTx(null);
  }

  return (
    <div className="relative flex h-full flex-col gap-2.5">
      <form
        onSubmit={onSubmit}
        className="flex items-center gap-2 rounded-xl border border-zinc-900/10 bg-zinc-50/60 px-3 py-2 font-mono text-xs focus-within:border-emerald-600/40 focus-within:bg-white focus-within:ring-2 focus-within:ring-emerald-600/10 dark:border-white/10 dark:bg-[#07090e] dark:focus-within:border-emerald-400/40"
      >
        <span className="select-none text-[#10785a] dark:text-emerald-400">›</span>
        <input
          value={input}
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={onKey}
          spellCheck={false}
          aria-label={sm.inputAria}
          className="min-w-0 flex-1 bg-transparent text-zinc-800 outline-none placeholder:text-zinc-400 dark:text-zinc-100"
        />
        <button
          type="submit"
          className="inline-flex shrink-0 items-center gap-1 rounded-md bg-[#10785a] px-2.5 py-1 font-sans text-[11px] font-medium text-white transition hover:bg-[#0d634a] dark:bg-emerald-500 dark:text-zinc-950 dark:hover:bg-emerald-400"
        >
          <Play className="h-3 w-3 fill-current" />
          {sm.run}
        </button>
      </form>

      <div className="flex flex-wrap gap-1.5">
        {sm.presets.map((preset) => (
          <button
            key={preset.label}
            type="button"
            onClick={() => {
              setInput(preset.sql);
              run(preset.sql);
            }}
            className="rounded-md border border-zinc-900/[0.09] bg-white px-2.5 py-1 text-[11px] font-medium text-zinc-600 transition hover:border-emerald-600/30 hover:text-[#10785a] dark:border-white/[0.09] dark:bg-white/[0.03] dark:text-zinc-300 dark:hover:border-emerald-400/35 dark:hover:text-emerald-300"
          >
            {preset.label}
          </button>
        ))}
      </div>

      {/* Output area with comfortable height for confirm modal & tx preview */}
      <div className="relative min-h-[246px] flex-1 overflow-hidden rounded-xl border border-zinc-900/[0.08] bg-zinc-50/70 p-3 dark:border-white/[0.08] dark:bg-[#07090e]">
        <AnimatePresence initial={false}>
          {logs.length === 0 ? (
            <motion.p key="empty" exit={{ opacity: 0 }} className="px-2 py-16 text-center text-xs text-zinc-400 dark:text-zinc-500">
              {sm.emptyPrompt}
            </motion.p>
          ) : null}
        </AnimatePresence>

        <ul className="space-y-2" aria-live="polite">
          <AnimatePresence initial={false}>
            {logs.map((log, i) => {
              const style = KIND_STYLE[log.kind];
              const Icon = style.icon;
              return (
                <motion.li
                  key={log.id}
                  layout
                  initial={{ opacity: 0, y: -8, scale: 0.99 }}
                  animate={{ opacity: 1, y: 0, scale: 1 }}
                  exit={{ opacity: 0 }}
                  transition={{ duration: 0.22, ease: EASE }}
                  className="relative overflow-hidden rounded-lg border border-zinc-900/[0.07] bg-white py-2 pl-3 pr-2.5 dark:border-white/[0.07] dark:bg-[#0e131d]"
                >
                  <span className={`absolute inset-y-0 left-0 w-1 ${style.bar}`} />
                  {i === 0 && log.kind === "blocked" && !reduce ? (
                    <motion.div
                      key={shakeKey}
                      className="flex items-start gap-2"
                      animate={{ x: [0, -4, 4, -3, 3, 0] }}
                      transition={{ duration: 0.4 }}
                    >
                      <Icon className={`mt-0.5 h-3.5 w-3.5 shrink-0 ${style.tone}`} />
                      <div className="min-w-0">
                        <div className={`text-xs font-semibold ${style.tone}`}>{log.title}</div>
                        <div className="mt-0.5 text-[11px] leading-snug text-zinc-500 dark:text-zinc-400">{log.detail}</div>
                      </div>
                    </motion.div>
                  ) : (
                    <div className="flex items-start gap-2">
                      <Icon className={`mt-0.5 h-3.5 w-3.5 shrink-0 ${style.tone}`} />
                      <div className="min-w-0">
                        <div className={`text-xs font-semibold ${style.tone}`}>{log.title}</div>
                        <div className="mt-0.5 text-[11px] leading-snug text-zinc-500 dark:text-zinc-400">{log.detail}</div>
                      </div>
                    </div>
                  )}
                </motion.li>
              );
            })}
          </AnimatePresence>
        </ul>

        {/* Staged transaction preview */}
        <AnimatePresence>
          {tx ? (
            <motion.div
              key="tx"
              initial={{ opacity: 0, y: 10 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, y: 10 }}
              transition={{ duration: 0.25, ease: EASE }}
              className="absolute inset-x-3 bottom-3 overflow-hidden rounded-lg border border-emerald-600/30 bg-white shadow-lg dark:border-emerald-400/35 dark:bg-[#0e131d]"
            >
              <div className="flex items-center justify-between border-b border-zinc-900/[0.07] px-3 py-1.5 dark:border-white/[0.07]">
                <span className="text-[11px] font-semibold text-[#10785a] dark:text-emerald-300">{sm.txPreviewTitle}</span>
                <div className="flex gap-1.5">
                  <button type="button" onClick={discard} className="rounded px-2 py-0.5 text-[11px] font-medium text-zinc-500 transition hover:bg-zinc-100 hover:text-zinc-900 dark:hover:bg-white/10 dark:hover:text-white">
                    {sm.discard}
                  </button>
                  <button type="button" onClick={commit} className="rounded bg-[#10785a] px-2 py-0.5 text-[11px] font-medium text-white transition hover:bg-[#0d634a] dark:bg-emerald-500 dark:text-zinc-950">
                    {sm.commit}
                  </button>
                </div>
              </div>
              <pre className="px-3 py-2 font-mono text-[11px] leading-5">
                {tx.map((line, i) => (
                  <div key={i}>{highlight(line, "sql")}</div>
                ))}
              </pre>
            </motion.div>
          ) : null}
        </AnimatePresence>

        {/* Confirm dialog */}
        <AnimatePresence>
          {pending ? (
            <motion.div
              key="confirm"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              className="absolute inset-0 flex items-center justify-center bg-zinc-950/20 p-4 backdrop-blur-[2px] dark:bg-black/50"
              role="alertdialog"
              aria-modal="true"
              aria-label={sm.confirmAria}
            >
              <motion.div
                initial={{ scale: 0.95, y: 6 }}
                animate={{ scale: 1, y: 0 }}
                exit={{ scale: 0.97 }}
                transition={{ type: "spring", stiffness: 380, damping: 28 }}
                className="w-full max-w-sm rounded-xl border border-amber-500/35 bg-white p-4 shadow-xl dark:border-amber-400/35 dark:bg-[#0e131d]"
              >
                <div className="flex items-start gap-2.5">
                  <TriangleAlert className="mt-0.5 h-4 w-4 shrink-0 text-amber-500" />
                  <div className="min-w-0">
                    <div className="text-xs font-semibold text-zinc-950 dark:text-white">{pending.title}</div>
                    <p className="mt-1 text-[11.5px] leading-relaxed text-zinc-500 dark:text-zinc-400">{pending.detail}</p>
                    <pre className="mt-2 rounded-md bg-zinc-100 px-2.5 py-1.5 font-mono text-[11px] text-zinc-800 dark:bg-black/40 dark:text-zinc-200">{highlight(pending.sql, "sql")}</pre>
                  </div>
                </div>
                <div className="mt-3 flex justify-end gap-2">
                  <button
                    type="button"
                    onClick={() => {
                      push({ kind: "cancel", sql: pending.sql, title: sm.verdicts.cancelTitle, detail: sm.verdicts.cancelDetail });
                      setPending(null);
                    }}
                    className="rounded-lg border border-zinc-900/10 bg-white px-2.5 py-1 text-xs font-medium text-zinc-700 transition hover:bg-zinc-50 dark:border-white/12 dark:bg-white/[0.05] dark:text-zinc-200"
                  >
                    {sm.cancel}
                  </button>
                  <button
                    type="button"
                    autoFocus
                    onClick={() => {
                      push({ kind: "confirm", sql: pending.sql, title: sm.verdicts.confirmedTitle, detail: sm.verdicts.confirmedDetail }, true);
                      setPending(null);
                    }}
                    className="rounded-lg bg-amber-500 px-2.5 py-1 text-xs font-medium text-white transition hover:bg-amber-600"
                  >
                    {sm.continueRun}
                  </button>
                </div>
              </motion.div>
            </motion.div>
          ) : null}
        </AnimatePresence>
      </div>
    </div>
  );
}
