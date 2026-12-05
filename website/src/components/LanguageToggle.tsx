"use client";

import { useLocale } from "@/i18n/LocaleContext";
import { getMessages } from "@/i18n/messages";

export function LanguageToggle() {
  const { locale, toggleLocale } = useLocale();
  const msg = getMessages(locale);

  return (
    <button
      type="button"
      onClick={toggleLocale}
      aria-label={msg.nav.languageLabel}
      title={msg.nav.languageLabel}
      className="inline-flex h-8 shrink-0 items-center justify-center rounded-lg border border-zinc-900/10 bg-white px-2.5 font-mono text-[11px] font-medium text-zinc-600 transition hover:border-zinc-900/20 hover:text-zinc-950 dark:border-white/10 dark:bg-white/[0.04] dark:text-zinc-300 dark:hover:border-white/20 dark:hover:text-white"
    >
      {msg.nav.languageButton}
    </button>
  );
}
