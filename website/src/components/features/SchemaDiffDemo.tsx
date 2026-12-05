"use client";

import { useRef, useState } from "react";
import { AnimatePresence, motion, useInView } from "motion/react";
import { Check, Copy, FileDiff, GitCompareArrows } from "lucide-react";
import { highlight } from "@/components/live/tokenizer";
import { EASE, useCountUp } from "@/components/motion/primitives";
import { useLocale } from "@/i18n/LocaleContext";
import { getMessages } from "@/i18n/messages";

type Status = "same" | "added" | "changed" | "missing";

interface DiffRow {
  name: string;
  base: string;
  target: string;
  status: Status;
  kind: "column" | "index";
}

const SINGLE_ROWS: DiffRow[] = [
  { name: "id", base: "bigint PK", target: "bigint PK", status: "same", kind: "column" },
  { name: "amount_cents", base: "integer", target: "bigint", status: "changed", kind: "column" },
  { name: "note", base: "—", target: "text", status: "added", kind: "column" },
  { name: "legacy_ref", base: "text", target: "—", status: "missing", kind: "column" },
  { name: "orders_status_idx", base: "(status)", target: "(status, created_at)", status: "changed", kind: "index" },
  { name: "orders_user_idx", base: "—", target: "(user_id)", status: "added", kind: "index" },
];

const TABLE_SUMMARY = [
  { name: "orders", status: "changed" as Status },
  { name: "audit_logs", status: "added" as Status },
  { name: "coupons", status: "added" as Status },
  { name: "legacy_events", status: "missing" as Status },
  { name: "products", status: "same" as Status },
];

const TOTALS: Record<Status, number> = { added: 3, changed: 5, missing: 1, same: 42 };

const STATUS_META: Record<Status, { sign: string; tone: string; dot: string }> = {
  added: { sign: "+", tone: "text-[#10785a] dark:text-emerald-300", dot: "bg-emerald-500" },
  changed: { sign: "~", tone: "text-amber-700 dark:text-amber-300", dot: "bg-amber-500" },
  missing: { sign: "−", tone: "text-rose-700 dark:text-rose-300", dot: "bg-rose-500" },
  same: { sign: "=", tone: "text-zinc-500 dark:text-zinc-400", dot: "bg-zinc-300 dark:bg-zinc-600" },
};

const MIGRATION_BODY = [
  "BEGIN;",
  "ALTER TABLE public.orders ALTER COLUMN amount_cents TYPE bigint;",
  "ALTER TABLE public.orders ADD COLUMN note text;",
  "ALTER TABLE public.orders DROP COLUMN legacy_ref;",
  "CREATE INDEX orders_user_idx ON public.orders (user_id);",
  "COMMIT;",
];

function Counter({ value, start }: { value: number; start: boolean }) {
  const n = useCountUp(value, start, { duration: 1.0 });
  return <>{n}</>;
}

export function SchemaDiffDemo() {
  const { locale } = useLocale();
  const sd = getMessages(locale).schemaDiffDemo;
  const migrationSql = [sd.migrationComment, ...MIGRATION_BODY];
  const [mode, setMode] = useState<"single" | "all">("single");
  const [showSql, setShowSql] = useState(false);
  const [copied, setCopied] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const inView = useInView(ref, { once: true, amount: 0.3 });

  async function copy() {
    try {
      await navigator.clipboard.writeText(migrationSql.join("\n"));
      setCopied(true);
      setTimeout(() => setCopied(false), 1600);
    } catch {
      // clipboard unavailable
    }
  }

  return (
    <div ref={ref} className="flex h-full flex-col gap-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="relative flex rounded-lg border border-zinc-900/10 bg-zinc-50 p-0.5 dark:border-white/10 dark:bg-white/[0.04]">
          {(["single", "all"] as const).map((m) => (
            <button
              key={m}
              type="button"
              onClick={() => {
                setMode(m);
                setShowSql(false);
              }}
              aria-pressed={mode === m}
              className={`relative rounded-md px-2.5 py-1 text-[11px] font-medium transition-colors ${
                mode === m
                  ? "text-white dark:text-zinc-950"
                  : "text-zinc-500 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-white"
              }`}
            >
              {mode === m ? (
                <motion.span
                  layoutId="diff-mode"
                  className="absolute inset-0 rounded-md bg-[#10785a] dark:bg-emerald-500"
                  transition={{ type: "spring", stiffness: 420, damping: 34 }}
                />
              ) : null}
              <span className="relative">{m === "single" ? sd.singleMode : sd.allMode}</span>
            </button>
          ))}
        </div>
        <button
          type="button"
          onClick={() => setShowSql((v) => !v)}
          className="inline-flex items-center gap-1 rounded-md border border-zinc-900/12 bg-zinc-950 px-2.5 py-1 text-[11px] font-medium text-white transition hover:bg-zinc-800 dark:border-white/15 dark:bg-white dark:text-zinc-950 dark:hover:bg-zinc-200"
        >
          <FileDiff className="h-3 w-3" />
          {showSql ? sd.backToDiff : sd.generateSql}
        </button>
      </div>

      {/* Naturally sized container — zero clipping, zero vertical scrollbar */}
      <div className="flex-1 overflow-hidden rounded-xl border border-zinc-900/[0.08] bg-white dark:border-white/[0.08] dark:bg-[#07090e]">
        <AnimatePresence mode="wait" initial={false}>
          {showSql ? (
            <motion.div
              key="sql"
              initial={{ opacity: 0, y: 6 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, y: -6 }}
              transition={{ duration: 0.2, ease: EASE }}
              className="flex flex-col"
            >
              <div className="flex items-center justify-between border-b border-zinc-900/[0.07] bg-zinc-50/80 px-3 py-2 dark:border-white/[0.07] dark:bg-white/[0.025]">
                <span className="inline-flex items-center gap-1.5 text-[11px] font-medium text-zinc-600 dark:text-zinc-300">
                  <GitCompareArrows className="h-3 w-3 text-[#10785a] dark:text-emerald-400" />
                  {sd.txHeader}
                </span>
                <button
                  type="button"
                  onClick={copy}
                  className="inline-flex items-center gap-1 rounded border border-zinc-900/10 px-2 py-0.5 text-[11px] text-zinc-600 transition hover:bg-zinc-100 dark:border-white/12 dark:text-zinc-300 dark:hover:bg-white/10"
                >
                  {copied ? <Check className="h-3 w-3 text-emerald-500" /> : <Copy className="h-3 w-3" />}
                  {copied ? sd.copied : sd.copy}
                </button>
              </div>
              <pre className="overflow-x-auto px-3 py-2.5 font-mono text-[11px] leading-[22px]">
                {migrationSql.map((line, i) => (
                  <div key={i}>{highlight(line, "sql")}</div>
                ))}
              </pre>
            </motion.div>
          ) : mode === "single" ? (
            <motion.div
              key="single"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.18 }}
            >
              <div className="grid grid-cols-[120px_1fr_1fr_64px] gap-x-2 border-b border-zinc-900/[0.06] bg-zinc-50/80 px-3 py-2 text-[10px] font-semibold uppercase tracking-wider text-zinc-400 dark:border-white/[0.06] dark:bg-white/[0.025] dark:text-zinc-500">
                <span>{sd.colIndex}</span>
                <span>{sd.baseDev}</span>
                <span>{sd.targetProd}</span>
                <span className="text-right">{sd.status}</span>
              </div>
              {SINGLE_ROWS.map((row) => {
                const meta = STATUS_META[row.status];
                return (
                  <div
                    key={row.name}
                    className={`grid grid-cols-[120px_1fr_1fr_64px] items-center gap-x-2 border-b border-zinc-900/[0.05] px-3 py-2 font-mono text-[11.5px] last:border-b-0 dark:border-white/[0.05] ${
                      row.status === "same" ? "" : "bg-zinc-50/60 dark:bg-white/[0.02]"
                    }`}
                  >
                    <span className={`truncate ${row.kind === "index" ? "italic text-zinc-500 dark:text-zinc-400" : "text-zinc-800 dark:text-zinc-100"}`}>
                      {row.name}
                    </span>
                    <span className={`truncate ${row.status === "missing" ? "text-zinc-400 line-through dark:text-zinc-500" : "text-zinc-600 dark:text-zinc-300"}`}>
                      {row.base}
                    </span>
                    <span
                      className={`truncate ${
                        row.status === "added"
                          ? "text-[#10785a] dark:text-emerald-300"
                          : row.status === "missing"
                            ? "text-zinc-400 dark:text-zinc-500"
                            : row.status === "changed"
                              ? "text-amber-700 dark:text-amber-300"
                              : "text-zinc-600 dark:text-zinc-300"
                      }`}
                    >
                      {row.target}
                    </span>
                    <span className={`flex items-center justify-end gap-1 font-sans text-[10.5px] font-medium ${meta.tone}`}>
                      <span className={`h-1.5 w-1.5 rounded-full ${meta.dot}`} />
                      {sd.statuses[row.status]}
                    </span>
                  </div>
                );
              })}
            </motion.div>
          ) : (
            <motion.div
              key="all"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.18 }}
              className="p-3"
            >
              <div className="grid grid-cols-4 gap-2">
                {(Object.keys(TOTALS) as Status[]).map((status) => {
                  const meta = STATUS_META[status];
                  return (
                    <div
                      key={status}
                      className="rounded-lg border border-zinc-900/[0.07] bg-zinc-50/80 px-2.5 py-2 dark:border-white/[0.07] dark:bg-white/[0.03]"
                    >
                      <div className={`font-mono text-base font-semibold tabular-nums ${meta.tone}`}>
                        <Counter value={TOTALS[status]} start={inView} />
                      </div>
                      <div className="text-[10px] text-zinc-500 dark:text-zinc-400">{sd.statuses[status]}</div>
                    </div>
                  );
                })}
              </div>
              <ul className="mt-2.5 divide-y divide-zinc-900/[0.05] dark:divide-white/[0.05]">
                {TABLE_SUMMARY.map((table) => {
                  const meta = STATUS_META[table.status];
                  return (
                    <li key={table.name} className="flex items-center justify-between px-1.5 py-1.5 font-mono text-[11.5px]">
                      <span className="inline-flex items-center gap-2 text-zinc-800 dark:text-zinc-200">
                        <input
                          type="checkbox"
                          defaultChecked={table.status !== "same"}
                          className="accent-emerald-600"
                          aria-label={sd.selectTableAria(table.name)}
                        />
                        {table.name}
                      </span>
                      <span className={`font-sans text-[10.5px] font-medium ${meta.tone}`}>
                        {meta.sign} {sd.statuses[table.status]}
                      </span>
                    </li>
                  );
                })}
              </ul>
            </motion.div>
          )}
        </AnimatePresence>
      </div>
    </div>
  );
}
