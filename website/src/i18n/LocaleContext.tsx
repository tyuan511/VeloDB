"use client";

import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useSyncExternalStore,
  type ReactNode,
} from "react";

export type Locale = "zh" | "en";

const STORAGE_KEY = "velodb-locale";
const LOCALE_EVENT = "velodb-locale-change";
const DEFAULT_LOCALE: Locale = "zh";

interface LocaleContextValue {
  locale: Locale;
  setLocale: (next: Locale) => void;
  toggleLocale: () => void;
}

const LocaleContext = createContext<LocaleContextValue>({
  locale: DEFAULT_LOCALE,
  setLocale: () => {},
  toggleLocale: () => {},
});

function normalizeLocale(value: string | null | undefined): Locale | null {
  if (!value) return null;
  const lower = value.trim().toLowerCase();
  if (lower === "zh" || lower === "zh-cn" || lower === "zh-hans" || lower.startsWith("zh")) {
    return "zh";
  }
  if (lower === "en" || lower.startsWith("en-")) {
    return "en";
  }
  return null;
}

function getQueryLocale(): Locale | null {
  if (typeof window === "undefined") return null;
  try {
    const params = new URLSearchParams(window.location.search);
    return normalizeLocale(params.get("lang") ?? params.get("locale"));
  } catch {
    return null;
  }
}

function getSnapshot(): Locale {
  if (typeof window === "undefined") return DEFAULT_LOCALE;
  const queryLocale = getQueryLocale();
  if (queryLocale) return queryLocale;

  try {
    const stored = normalizeLocale(window.localStorage.getItem(STORAGE_KEY));
    if (stored) return stored;
  } catch {
    // localStorage unavailable
  }

  const navLang = typeof navigator !== "undefined" ? navigator.language : "";
  if (navLang) {
    return navLang.toLowerCase().startsWith("zh") ? "zh" : "en";
  }
  return DEFAULT_LOCALE;
}

function getServerSnapshot(): Locale {
  return DEFAULT_LOCALE;
}

function subscribe(callback: () => void) {
  window.addEventListener(LOCALE_EVENT, callback);
  window.addEventListener("storage", callback);
  window.addEventListener("popstate", callback);
  return () => {
    window.removeEventListener(LOCALE_EVENT, callback);
    window.removeEventListener("storage", callback);
    window.removeEventListener("popstate", callback);
  };
}

const DOCUMENT_META: Record<Locale, { htmlLang: string; title: string; description: string }> = {
  zh: {
    htmlLang: "zh-CN",
    title: "VeloDB — Native Database GUI & SQL Client (Rust + GPUI) | 原生跨平台数据库工作台",
    description:
      "基于 Rust 与 GPUI 构建的跨平台原生数据库 GUI 与 SQL 客户端（macOS / Windows / Linux）：内置 15 种纯 Rust 驱动，安装包约 15 MB、常驻内存 21 MB，内置暂存事务 SQL、ER 关系图、Schema Diff 与面向 AI Agent 的原生 MCP Server。",
  },
  en: {
    htmlLang: "en",
    title: "VeloDB — Native Database GUI & SQL Client (Rust + GPUI)",
    description:
      "Cross-platform native database GUI and SQL client built with Rust and GPUI (macOS / Windows / Linux): 15 built-in pure-Rust drivers, ~15 MB binary, 21 MB idle RAM, staged transactions, interactive ER diagrams, Schema Diff, and native MCP 2.0.",
  },
};

export function LocaleProvider({ children }: { children: ReactNode }) {
  const locale = useSyncExternalStore(subscribe, getSnapshot, getServerSnapshot);

  useEffect(() => {
    const meta = DOCUMENT_META[locale];
    document.documentElement.lang = meta.htmlLang;
    document.title = meta.title;
    const descTag = document.querySelector('meta[name="description"]');
    if (descTag) {
      descTag.setAttribute("content", meta.description);
    }
  }, [locale]);

  const setLocale = useCallback((next: Locale) => {
    try {
      window.localStorage.setItem(STORAGE_KEY, next);
    } catch {
      // localStorage unavailable
    }

    try {
      const url = new URL(window.location.href);
      if (url.searchParams.has("lang") || url.searchParams.has("locale")) {
        url.searchParams.set("lang", next);
        url.searchParams.delete("locale");
        window.history.replaceState(null, "", url.toString());
      }
    } catch {
      // history.replaceState unavailable
    }

    window.dispatchEvent(new Event(LOCALE_EVENT));
  }, []);

  const toggleLocale = useCallback(() => {
    setLocale(locale === "zh" ? "en" : "zh");
  }, [locale, setLocale]);

  return (
    <LocaleContext.Provider value={{ locale, setLocale, toggleLocale }}>
      {children}
    </LocaleContext.Provider>
  );
}

export function useLocale() {
  return useContext(LocaleContext);
}
