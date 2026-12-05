"use client";

import { useCallback, useRef, useState, type KeyboardEvent } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Undo2 } from "lucide-react";
import { highlight } from "@/components/live/tokenizer";
import { EASE } from "@/components/motion/primitives";
import { useLocale } from "@/i18n/LocaleContext";
import { getMessages } from "@/i18n/messages";

type Cell = string | boolean | number;

interface Column {
  key: string;
  type: string;
  kind: "text" | "bool" | "number";
}

const COLUMNS: Column[] = [
  { key: "id", type: "int8", kind: "number" },
  { key: "paid", type: "bool", kind: "bool" },
  { key: "status", type: "text", kind: "text" },
  { key: "amount", type: "int4", kind: "number" },
  { key: "note", type: "text", kind: "text" },
];

const INITIAL_ROWS: Cell[][] = [
  [1, true, "paid", 6899, "API 自动对账"],
  [2, false, "pending", 11898, "等待买家确认"],
  [3, true, "refunded", 16897, "退款至原卡"],
  [4, false, "failed", 21996, "风控拦截"],
  [5, true, "paid", 9400, "企业月结入账"],
];

const STATUS_TONE: Record<string, string> = {
  paid: "bg-emerald-500/10 text-[#10785a] dark:text-emerald-300",
  pending: "bg-amber-500/10 text-amber-700 dark:text-amber-300",
  refunded: "bg-rose-500/10 text-rose-700 dark:text-rose-300",
  failed: "bg-red-500/10 text-red-700 dark:text-red-300",
};

interface Staged {
  before: Cell;
  after: Cell;
}

function sameCell(a: Cell, b: Cell) {
  return String(a) === String(b);
}

export function GridStagingDemo() {
  const { locale } = useLocale();
  const gd = getMessages(locale).gridDemo;
  const [rows, setRows] = useState<Cell[][]>(INITIAL_ROWS.map((r) => [...r]));
  const [selected, setSelected] = useState<{ r: number; c: number }>({ r: 0, c: 4 });
  const [editing, setEditing] = useState<{ r: number; c: number } | null>(null);
  const [draft, setDraft] = useState("");
  const [staged, setStaged] = useState<Record<string, Staged>>({});
  const [toast, setToast] = useState<{ id: number; lines: string[]; title: string } | null>(null);
  const toastTimer = useRef<number | null>(null);
  const idRef = useRef(1);

  const displayValue = useCallback(
    (r: number, c: number, cell: Cell): Cell => {
      if (c === 4 && !staged[`${r}:4`]) {
        return gd.rowNotes[r] ?? cell;
      }
      return cell;
    },
    [gd.rowNotes, staged],
  );

  const stagedCount = Object.keys(staged).length;

  const stage = useCallback(
    (r: number, c: number, after: Cell) => {
      const key = `${r}:${c}`;
      const original = staged[key]?.before ?? (c === 4 ? (gd.rowNotes[r] ?? rows[r][c]) : rows[r][c]);
      if (sameCell(original, after)) {
        setStaged((s) => Object.fromEntries(Object.entries(s).filter(([k]) => k !== key)));
      } else {
        setStaged((s) => ({ ...s, [key]: { before: original, after } }));
      }
      setRows((prev) => prev.map((row, i) => (i === r ? row.map((cell, j) => (j === c ? after : cell)) : row)));
    },
    [rows, staged, gd.rowNotes],
  );

  const commit = useCallback(() => {
    const lines: string[] = [];
    const byRow = new Map<number, string[]>();
    Object.entries(staged).forEach(([key, value]) => {
      const [r, c] = key.split(":").map(Number);
      const col = COLUMNS[c];
      const literal =
        typeof value.after === "boolean"
          ? value.after
            ? "true"
            : "false"
          : typeof value.after === "number"
            ? String(value.after)
            : `'${String(value.after).replace(/'/g, "''")}'`;
      if (!byRow.has(r)) byRow.set(r, []);
      byRow.get(r)!.push(`${col.key} = ${literal}`);
    });
    byRow.forEach((sets, r) => lines.push(`UPDATE public.orders SET ${sets.join(", ")} WHERE id = ${INITIAL_ROWS[r][0]};`));
    const id = idRef.current++;
    setToast({ id, title: gd.toastTitle(byRow.size), lines: ["BEGIN;", ...lines, "COMMIT;"] });
    setStaged({});
    if (toastTimer.current) clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast((t) => (t && t.id === id ? null : t)), 4200);
  }, [staged, gd]);

  const discard = useCallback(() => {
    setRows((prev) => prev.map((row, r) => row.map((cell, c) => staged[`${r}:${c}`]?.before ?? cell)));
    setStaged({});
  }, [staged]);

  const startEdit = useCallback(
    (r: number, c: number) => {
      const col = COLUMNS[c];
      if (col.kind === "bool") {
        stage(r, c, !rows[r][c]);
        return;
      }
      setEditing({ r, c });
      setDraft(String(displayValue(r, c, rows[r][c])));
    },
    [rows, stage, displayValue],
  );

  const finishEdit = useCallback(() => {
    if (!editing) return;
    const col = COLUMNS[editing.c];
    const current = displayValue(editing.r, editing.c, rows[editing.r][editing.c]);
    let value: Cell = draft;
    if (col.kind === "number") {
      const n = Number(draft);
      value = draft.trim() === "" || Number.isNaN(n) ? current : n;
    }
    if (draft.trim().toLowerCase() === "null") value = "NULL";
    if (!sameCell(value, current)) stage(editing.r, editing.c, value);
    setEditing(null);
  }, [editing, draft, rows, stage, displayValue]);

  const onKeyDown = (e: KeyboardEvent<HTMLTableElement>) => {
    if (editing) {
      if (e.key === "Escape") setEditing(null);
      return;
    }
    const { r, c } = selected;
    const move = (nr: number, nc: number) => {
      setSelected({
        r: Math.min(INITIAL_ROWS.length - 1, Math.max(0, nr)),
        c: Math.min(COLUMNS.length - 1, Math.max(0, nc)),
      });
    };
    switch (e.key) {
      case "ArrowRight":
        e.preventDefault();
        move(r, c + 1);
        break;
      case "ArrowLeft":
        e.preventDefault();
        move(r, c - 1);
        break;
      case "ArrowDown":
        e.preventDefault();
        move(r + 1, c);
        break;
      case "ArrowUp":
        e.preventDefault();
        move(r - 1, c);
        break;
      case "Enter":
      case "F2":
        e.preventDefault();
        startEdit(r, c);
        break;
      case " ":
        e.preventDefault();
        if (COLUMNS[c].kind === "bool") stage(r, c, !rows[r][c]);
        break;
      default:
        break;
    }
  };

  return (
    <div className="relative flex h-full flex-col gap-2.5">
      <div className="flex items-center justify-between gap-2">
        <span className="truncate font-mono text-[11px] text-zinc-500 dark:text-zinc-400">{gd.headerSummary}</span>
        <div className="flex shrink-0 items-center gap-1.5">
          <AnimatePresence>
            {stagedCount > 0 ? (
              <motion.span
                key="pill"
                initial={{ scale: 0.85, opacity: 0 }}
                animate={{ scale: 1, opacity: 1 }}
                exit={{ scale: 0.85, opacity: 0 }}
                className="rounded-full bg-amber-500/12 px-2 py-0.5 text-[11px] font-medium text-amber-700 dark:text-amber-300"
              >
                {gd.stagedBadge(stagedCount)}
              </motion.span>
            ) : null}
          </AnimatePresence>
          <button
            type="button"
            onClick={discard}
            disabled={stagedCount === 0}
            className="inline-flex items-center gap-1 whitespace-nowrap rounded-md border border-zinc-900/10 bg-white px-2 py-1 text-[11px] font-medium text-zinc-600 transition hover:bg-zinc-50 disabled:cursor-not-allowed disabled:opacity-40 dark:border-white/10 dark:bg-white/[0.04] dark:text-zinc-300"
          >
            <Undo2 className="h-3 w-3" />
            {gd.discard}
          </button>
          <button
            type="button"
            onClick={commit}
            disabled={stagedCount === 0}
            className="whitespace-nowrap rounded-md bg-[#10785a] px-2.5 py-1 text-[11px] font-medium text-white transition hover:bg-[#0d634a] disabled:cursor-not-allowed disabled:opacity-40 dark:bg-emerald-500 dark:text-zinc-950"
          >
            {gd.commit(stagedCount)}
          </button>
        </div>
      </div>

      {/* Full-width table inside a 2-column card — zero horizontal scroll on desktop */}
      <div className="overflow-x-auto rounded-xl border border-zinc-900/[0.08] bg-white dark:border-white/[0.08] dark:bg-[#07090e]">
        <table className="w-full border-collapse font-mono text-[11.5px]" role="grid" aria-label={gd.tableAria} onKeyDown={onKeyDown} tabIndex={0}>
          <thead>
            <tr className="bg-zinc-50/90 text-left dark:bg-white/[0.03]">
              <th className="w-8 border-b border-r border-zinc-900/[0.06] px-2 py-2 text-center font-normal text-zinc-400 dark:border-white/[0.06] dark:text-zinc-500">#</th>
              {COLUMNS.map((col) => (
                <th
                  key={col.key}
                  className={`whitespace-nowrap border-b border-r border-zinc-900/[0.06] px-2.5 py-2 font-medium text-zinc-700 last:border-r-0 dark:border-white/[0.06] dark:text-zinc-200 ${col.kind === "number" ? "text-right" : ""}`}
                >
                  <span className="inline-flex items-center gap-1">
                    {col.key}
                    <span className="rounded bg-zinc-200/70 px-1 text-[9px] font-normal text-zinc-500 dark:bg-white/[0.08] dark:text-zinc-400">{col.type}</span>
                  </span>
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row, r) => (
              <tr key={r} className={r % 2 === 1 ? "bg-zinc-50/50 dark:bg-white/[0.015]" : ""}>
                <td className="border-b border-r border-zinc-900/[0.05] px-2 py-2 text-center text-zinc-400 dark:border-white/[0.05] dark:text-zinc-500">{r + 1}</td>
                {row.map((cell, c) => {
                  const col = COLUMNS[c];
                  const shownCell = displayValue(r, c, cell);
                  const key = `${r}:${c}`;
                  const isStaged = Boolean(staged[key]);
                  const isSelected = selected.r === r && selected.c === c;
                  const isEditing = editing?.r === r && editing?.c === c;
                  return (
                    <td
                      key={key}
                      role="gridcell"
                      aria-selected={isSelected}
                      onMouseDown={() => setSelected({ r, c })}
                      onDoubleClick={() => startEdit(r, c)}
                      className={`relative whitespace-nowrap border-b border-r border-zinc-900/[0.05] px-2.5 py-2 text-zinc-800 last:border-r-0 dark:border-white/[0.05] dark:text-zinc-200 ${col.kind === "number" ? "text-right tabular-nums" : ""} ${isStaged ? "bg-amber-500/[0.08]" : ""} ${isSelected ? "ring-1 ring-inset ring-emerald-500/70" : ""}`}
                    >
                      {isStaged ? <span className="absolute inset-y-0 left-0 w-0.5 bg-amber-500" /> : null}
                      {isEditing ? (
                        <input
                          autoFocus
                          value={draft}
                          onChange={(e) => setDraft(e.target.value)}
                          onBlur={finishEdit}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") {
                              e.preventDefault();
                              finishEdit();
                            }
                          }}
                          className="w-full min-w-[70px] bg-transparent px-0 text-inherit outline-none"
                          aria-label={gd.editInputAria}
                        />
                      ) : col.kind === "bool" ? (
                        <button
                          type="button"
                          onClick={() => stage(r, c, !shownCell)}
                          aria-pressed={Boolean(shownCell)}
                          className={`inline-flex h-4 items-center rounded-full px-1.5 font-sans text-[10px] font-medium transition ${
                            shownCell
                              ? "bg-[#10785a] text-white dark:bg-emerald-500 dark:text-zinc-950"
                              : "bg-zinc-200 text-zinc-600 dark:bg-white/12 dark:text-zinc-300"
                          }`}
                        >
                          {shownCell ? "true" : "false"}
                        </button>
                      ) : col.key === "status" ? (
                        <span className={`inline-flex rounded px-1.5 py-px font-sans text-[10.5px] font-medium ${STATUS_TONE[String(shownCell)] ?? "bg-zinc-100 text-zinc-600"}`}>
                          {String(shownCell)}
                        </span>
                      ) : (
                        String(shownCell)
                      )}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>

      <div className="flex items-center justify-between text-[11px] text-zinc-400 dark:text-zinc-500">
        <span>{gd.hintLeft}</span>
        <span className="hidden font-mono sm:inline">{gd.hintRight}</span>
      </div>

      <AnimatePresence>
        {toast ? (
          <motion.div
            key={toast.id}
            initial={{ opacity: 0, y: 10 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: 10 }}
            transition={{ duration: 0.22, ease: EASE }}
            className="absolute inset-x-3 bottom-3 overflow-hidden rounded-lg border border-emerald-600/30 bg-white shadow-lg dark:border-emerald-400/35 dark:bg-[#0e131d]"
            role="status"
          >
            <div className="flex items-center justify-between border-b border-zinc-900/[0.07] px-3 py-1.5 text-[11px] dark:border-white/[0.07]">
              <span className="font-semibold text-[#10785a] dark:text-emerald-300">{toast.title}</span>
              <button type="button" onClick={() => setToast(null)} className="text-zinc-400 transition hover:text-zinc-700 dark:hover:text-white">{gd.close}</button>
            </div>
            <pre className="px-3 py-2 font-mono text-[10.5px] leading-5">
              {toast.lines.map((line, i) => (
                <div key={i}>{highlight(line, "sql")}</div>
              ))}
            </pre>
          </motion.div>
        ) : null}
      </AnimatePresence>
    </div>
  );
}
