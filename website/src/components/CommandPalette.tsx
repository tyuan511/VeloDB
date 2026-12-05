"use client";

import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  ArrowDown,
  ArrowUp,
  CornerDownLeft,
  Database,
  Download,
  Gauge,
  GitCompareArrows,
  Globe,
  Image,
  LayoutGrid,
  Moon,
  Network,
  Package,
  Search,
  ShieldAlert,
  Sun,
  Table2,
  Terminal,
  Zap,
  type LucideIcon,
} from "lucide-react";
import {
  GITHUB_RELEASES_URL,
  GITHUB_REPO_URL,
  PLATFORM_COPY,
  getDatabaseDrivers,
  type LatestReleaseData,
} from "@/data/velodb";
import { useDownloadRoute } from "@/components/DownloadRouteContext";
import { EASE, Kbd } from "@/components/motion/primitives";
import { useLocale } from "@/i18n/LocaleContext";
import { getMessages } from "@/i18n/messages";

export const OPEN_PALETTE_EVENT = "velodb:open-palette";
export const SELECT_DRIVER_EVENT = "velodb:select-driver";

interface Command {
  id: string;
  group: string;
  label: string;
  hint?: string;
  keywords?: string;
  icon: LucideIcon;
  run: () => void;
}

function scrollToHash(hash: string) {
  const el = document.querySelector(hash);
  if (el) {
    el.scrollIntoView({ behavior: "smooth", block: "start" });
    window.history.replaceState(null, "", hash);
  }
}

function openUrl(url: string) {
  window.open(url, "_blank", "noopener,noreferrer");
}

function toggleTheme() {
  const next = !document.documentElement.classList.contains("dark");
  document.documentElement.classList.toggle("dark", next);
  try {
    localStorage.setItem("velodb-theme", next ? "dark" : "light");
  } catch {
    // localStorage unavailable
  }
  window.dispatchEvent(new Event("velodb-theme-change"));
}

function score(label: string, keywords: string, query: string): number {
  if (!query) return 1;
  const l = label.toLowerCase();
  const k = keywords.toLowerCase();
  if (l.startsWith(query)) return 6;
  if (l.includes(query)) return 5;
  if (k.includes(query)) return 4;
  let i = 0;
  for (const ch of l) {
    if (ch === query[i]) i += 1;
    if (i === query.length) return 2;
  }
  return 0;
}

export function CommandPalette({ release }: { release: LatestReleaseData }) {
  const { locale, toggleLocale } = useLocale();
  const msg = getMessages(locale);
  const cp = msg.commandPalette;
  const drivers = useMemo(() => getDatabaseDrivers(locale), [locale]);
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const lastFocus = useRef<HTMLElement | null>(null);
  const { resolveUrl } = useDownloadRoute();

  const close = useCallback(() => setOpen(false), []);
  const openRef = useRef(false);
  useEffect(() => {
    openRef.current = open;
  }, [open]);

  const openPalette = useCallback(() => {
    setQuery("");
    setIndex(0);
    setOpen(true);
  }, []);

  useEffect(() => {
    function onKey(e: KeyboardEvent) {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        if (openRef.current) setOpen(false);
        else openPalette();
        return;
      }
      if (e.key === "Escape") {
        setOpen(false);
      }
    }
    function onOpen() {
      openPalette();
    }
    window.addEventListener("keydown", onKey);
    window.addEventListener(OPEN_PALETTE_EVENT, onOpen);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener(OPEN_PALETTE_EVENT, onOpen);
    };
  }, [openPalette]);

  useEffect(() => {
    if (!open) return;
    lastFocus.current = document.activeElement as HTMLElement | null;
    const previous = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    const id = requestAnimationFrame(() => inputRef.current?.focus());
    return () => {
      document.body.style.overflow = previous;
      cancelAnimationFrame(id);
      lastFocus.current?.focus?.();
    };
  }, [open]);

  const commands = useMemo<Command[]>(() => {
    const jump = (id: string, label: string, icon: LucideIcon, keywords = ""): Command => ({
      id: `jump-${id}`,
      group: cp.groups.jump,
      label,
      icon,
      keywords,
      run: () => scrollToHash(`#${id}`),
    });
    const feature = (anchor: string, label: string, icon: LucideIcon, keywords: string): Command => ({
      id: `feat-${anchor}`,
      group: cp.groups.features,
      label,
      icon,
      keywords,
      run: () => scrollToHash(`#${anchor}`),
    });
    const platformCopy = PLATFORM_COPY[locale];
    return [
      jump("top", cp.jumps.top, LayoutGrid, "home top 首页 顶部"),
      jump("showcase", cp.jumps.showcase, Image, "screenshot screenshots tour 截图 实景"),
      jump("drivers", cp.jumps.drivers, Database, "postgres mysql mongo redis drivers 驱动"),
      jump("features", cp.jumps.features, LayoutGrid, "features bento 功能 特性"),
      jump("performance", cp.jumps.performance, Gauge, "memory size fast rowstore benchmark 内存 体积 大小 性能"),
      jump("mcp", cp.jumps.mcp, Terminal, "ai agent claude cursor codex mcp"),
      jump("download", cp.jumps.download, Download, "download install mac windows linux 下载 安装"),
      feature("feat-safe-mode", cp.features.safeMode, ShieldAlert, "safe mode where drop staged commit 拦截 暂存"),
      feature("feat-er", cp.features.er, Network, "er diagram foreign key mermaid 外键 关系图"),
      feature("feat-grid", cp.features.grid, Table2, "grid cell copy tsv staging 表格 单元格"),
      feature("feat-diff", cp.features.diff, GitCompareArrows, "diff migration alter ddl compare 对比 迁移"),
      ...drivers.map<Command>((driver) => ({
        id: `driver-${driver.short}`,
        group: cp.groups.drivers,
        label: driver.name,
        hint: driver.badge,
        icon: Database,
        keywords: `${driver.categoryKey} ${driver.badge} ${driver.languages.join(" ")}`,
        run: () => {
          window.dispatchEvent(new CustomEvent(SELECT_DRIVER_EVENT, { detail: { name: driver.short } }));
          scrollToHash("#drivers");
        },
      })),
      ...release.assets.map<Command>((pkg) => {
        const localized = platformCopy[pkg.id];
        return {
          id: `pkg-${pkg.id}`,
          group: cp.groups.download,
          label: `${localized.osLabel} · ${localized.archLabel}`,
          hint: pkg.sizeLabel,
          icon: Download,
          keywords: `download ${pkg.id} ${pkg.badge} ${localized.osLabel} ${localized.archLabel}`,
          run: () => openUrl(resolveUrl(pkg.url)),
        };
      }),
      {
        id: "theme",
        group: cp.groups.appearance,
        label: cp.themeToggle,
        icon: typeof document !== "undefined" && document.documentElement.classList.contains("dark") ? Sun : Moon,
        keywords: "theme dark light appearance 深色 浅色 主题",
        run: toggleTheme,
      },
      {
        id: "locale",
        group: cp.groups.appearance,
        label: cp.localeToggle,
        hint: cp.localeHint,
        icon: Globe,
        keywords: "language locale english chinese 中文 英文 语言 i18n",
        run: toggleLocale,
      },
      {
        id: "gh",
        group: cp.groups.links,
        label: cp.github,
        hint: "↗",
        icon: Package,
        keywords: "github source repo 源码 仓库",
        run: () => openUrl(GITHUB_REPO_URL),
      },
      {
        id: "releases",
        group: cp.groups.links,
        label: cp.releases,
        hint: "↗",
        icon: Zap,
        keywords: "releases changelog version 版本 发布",
        run: () => openUrl(GITHUB_RELEASES_URL),
      },
    ];
  }, [release, resolveUrl, cp, drivers, locale, toggleLocale]);

  const results = useMemo(() => {
    const q = query.trim().toLowerCase();
    return commands
      .map((cmd, order) => ({ cmd, order, s: score(cmd.label, cmd.keywords ?? "", q) }))
      .filter((item) => item.s > 0)
      .sort((a, b) => b.s - a.s || a.order - b.order)
      .map((item) => item.cmd);
  }, [commands, query]);

  useEffect(() => {
    if (!open) return;
    const node = listRef.current?.querySelector<HTMLElement>(`[data-index="${index}"]`);
    node?.scrollIntoView({ block: "nearest" });
  }, [index, open, results.length]);

  const run = useCallback(
    (cmd: Command | undefined) => {
      if (!cmd) return;
      close();
      // Let the exit animation start before navigating.
      requestAnimationFrame(() => cmd.run());
    },
    [close],
  );

  return (
    <AnimatePresence>
      {open ? (
        <motion.div
          key="palette"
          className="fixed inset-0 z-[100] flex items-start justify-center px-4 pt-[12vh]"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.18 }}
          role="dialog"
          aria-modal="true"
          aria-label={cp.dialogAria}
        >
          <motion.div
            className="absolute inset-0 bg-slate-950/45 backdrop-blur-sm dark:bg-black/60"
            onClick={close}
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
          />
          <motion.div
            className="relative w-full max-w-xl overflow-hidden rounded-2xl border border-zinc-900/12 bg-white shadow-2xl shadow-zinc-950/20 dark:border-white/12 dark:bg-[#0e131d]"
            initial={{ opacity: 0, scale: 0.96, y: -10 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: -6 }}
            transition={{ duration: 0.22, ease: EASE }}
          >
            <div className="flex items-center gap-3 border-b border-slate-900/[0.07] px-4 py-3 dark:border-white/[0.08]">
              <Search className="h-4 w-4 shrink-0 text-slate-400" />
              <input
                ref={inputRef}
                value={query}
                onChange={(e) => {
                  setQuery(e.target.value);
                  setIndex(0);
                }}
                onKeyDown={(e) => {
                  if (e.key === "ArrowDown") {
                    e.preventDefault();
                    setIndex((i) => Math.min(results.length - 1, i + 1));
                  } else if (e.key === "ArrowUp") {
                    e.preventDefault();
                    setIndex((i) => Math.max(0, i - 1));
                  } else if (e.key === "Enter") {
                    e.preventDefault();
                    run(results[index]);
                  }
                }}
                placeholder={cp.placeholder}
                className="h-8 flex-1 bg-transparent text-sm text-slate-900 outline-none placeholder:text-slate-400 dark:text-white"
                aria-label={cp.searchAria}
                aria-controls="palette-results"
                aria-activedescendant={results[index] ? `cmd-${results[index].id}` : undefined}
              />
              <Kbd>esc</Kbd>
            </div>

            <div ref={listRef} id="palette-results" className="max-h-[52vh] overflow-y-auto p-2" role="listbox">
              {results.length === 0 ? (
                <div className="px-3 py-10 text-center text-sm text-slate-500 dark:text-slate-400">
                  {cp.emptyPrefix}
                  {query}
                  {cp.emptySuffix}
                </div>
              ) : null}
              {results.map((cmd, i) => {
                const Icon = cmd.icon;
                const showHeader = i === 0 || results[i - 1].group !== cmd.group;
                const active = i === index;
                return (
                  <div key={cmd.id}>
                    {showHeader ? (
                      <div className="px-3 pb-1 pt-2.5 font-mono text-[10px] font-semibold uppercase tracking-wider text-slate-400 dark:text-slate-500">
                        {cmd.group}
                      </div>
                    ) : null}
                    <button
                      type="button"
                      id={`cmd-${cmd.id}`}
                      data-index={i}
                      role="option"
                      aria-selected={active}
                      onMouseEnter={() => setIndex(i)}
                      onClick={() => run(cmd)}
                      className={`flex w-full items-center gap-3 rounded-lg px-3 py-2 text-left text-sm transition-colors ${
                        active
                          ? "bg-slate-900/[0.05] text-slate-950 dark:bg-white/[0.08] dark:text-white"
                          : "text-slate-700 dark:text-slate-200"
                      }`}
                    >
                      <span className={`flex h-7 w-7 shrink-0 items-center justify-center rounded-md ${active ? "bg-emerald-600/10 text-[#177b5c] dark:bg-emerald-400/15 dark:text-emerald-300" : "bg-slate-100 text-slate-500 dark:bg-white/[0.06] dark:text-slate-400"}`}>
                        <Icon className="h-3.5 w-3.5" />
                      </span>
                      <span className="min-w-0 flex-1 truncate">{cmd.label}</span>
                      {cmd.hint ? (
                        <span className="shrink-0 font-mono text-[11px] text-slate-400 dark:text-slate-500">{cmd.hint}</span>
                      ) : null}
                      {active ? <CornerDownLeft className="h-3.5 w-3.5 shrink-0 text-slate-400" /> : null}
                    </button>
                  </div>
                );
              })}
            </div>

            <div className="flex items-center gap-4 border-t border-slate-900/[0.07] px-4 py-2 text-[11px] text-slate-500 dark:border-white/[0.08] dark:text-slate-400">
              <span className="inline-flex items-center gap-1"><Kbd><ArrowUp className="h-2.5 w-2.5" /></Kbd><Kbd><ArrowDown className="h-2.5 w-2.5" /></Kbd> {cp.footerSelect}</span>
              <span className="inline-flex items-center gap-1"><Kbd>↵</Kbd> {cp.footerOpen}</span>
              <span className="ml-auto hidden sm:inline">{cp.footerTip}</span>
            </div>
          </motion.div>
        </motion.div>
      ) : null}
    </AnimatePresence>
  );
}

export function PaletteHint({ children }: { children: ReactNode }) {
  return <span className="text-xs text-slate-500">{children}</span>;
}
