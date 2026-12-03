import Image from "next/image";
import { Download, ArrowUpRight } from "lucide-react";
import { GITHUB_REPO_URL, VELODB_VERSION } from "@/data/velodb";
import { ThemeToggle } from "@/components/ThemeToggle";

const NAV_LINKS = [
  { href: "#features", label: "核心功能" },
  { href: "#drivers", label: "15 种原生驱动" },
  { href: "#mcp", label: "接入 MCP" },
  { href: "#download", label: "下载安装包" },
];

export function Navbar() {
  return (
    <header className="sticky top-0 z-50 border-b border-slate-900/[0.07] bg-white/80 backdrop-blur-xl dark:border-white/[0.08] dark:bg-[#0b0f17]/80">
      <div className="mx-auto flex h-16 max-w-6xl items-center justify-between px-4 sm:px-6 lg:px-8">
        <a href="#" className="group flex items-center gap-2.5">
          <Image
            src="/images/app-icon.png"
            alt="VeloDB 图标"
            width={32}
            height={32}
            className="h-8 w-8 rounded-[9px] shadow-sm transition-transform duration-200 group-hover:scale-105"
          />
          <span className="text-[17px] font-semibold tracking-tight text-slate-900 dark:text-white">
            VeloDB
          </span>
          <span className="rounded-full border border-emerald-600/20 bg-emerald-50 px-2 py-0.5 font-mono text-[11px] font-medium text-emerald-700 dark:border-emerald-400/25 dark:bg-emerald-500/15 dark:text-emerald-300">
            {VELODB_VERSION}
          </span>
        </a>

        <nav className="hidden items-center gap-7 text-sm font-medium text-slate-600 dark:text-slate-300 md:flex">
          {NAV_LINKS.map((link) => (
            <a
              key={link.href}
              href={link.href}
              className="transition-colors hover:text-slate-950 dark:hover:text-white"
            >
              {link.label}
            </a>
          ))}
        </nav>

        <div className="flex items-center gap-2">
          <ThemeToggle />
          <a
            href={GITHUB_REPO_URL}
            target="_blank"
            rel="noopener noreferrer"
            className="inline-flex shrink-0 whitespace-nowrap items-center gap-1 rounded-lg border border-slate-900/10 bg-white px-2.5 py-1.5 text-xs font-medium text-slate-700 transition hover:border-slate-900/20 hover:bg-slate-50 hover:text-slate-950 dark:border-white/12 dark:bg-white/[0.05] dark:text-slate-200 dark:hover:border-white/25 dark:hover:bg-white/10 dark:hover:text-white sm:px-3 sm:text-sm"
          >
            <span>GitHub</span>
            <ArrowUpRight className="h-3.5 w-3.5 text-slate-400" />
          </a>
          <a
            href="#download"
            className="inline-flex shrink-0 whitespace-nowrap items-center gap-1.5 rounded-lg bg-[#177b5c] px-3 py-1.5 text-xs font-medium text-white shadow-sm transition hover:bg-[#13684d] dark:bg-emerald-600 dark:hover:bg-emerald-500 sm:px-3.5 sm:text-sm"
          >
            <Download className="h-3.5 w-3.5" />
            <span>立即下载</span>
          </a>
        </div>
      </div>
    </header>
  );
}
