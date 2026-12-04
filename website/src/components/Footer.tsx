"use client";

import Image from "next/image";
import { Command } from "lucide-react";
import { GITHUB_RELEASES_LATEST_URL, GITHUB_REPO_URL } from "@/data/velodb";

export function Footer({ tag }: { tag: string }) {
  return (
    <footer className="bg-white py-10 dark:bg-[#090c13]">
      <div className="mx-auto flex max-w-6xl flex-col items-start justify-between gap-6 px-4 sm:flex-row sm:items-center sm:px-6 lg:px-8">
        <div className="flex items-center gap-3">
          <Image
            src="/images/app-icon.png"
            alt="VeloDB"
            width={28}
            height={28}
            className="h-7 w-7 rounded-lg"
          />
          <div>
            <div className="text-sm font-semibold text-zinc-950 dark:text-white">
              VeloDB {tag}
            </div>
            <div className="text-xs text-zinc-500 dark:text-zinc-400">
              Rust + GPUI 原生跨平台数据库工作台 · macOS / Windows / Linux
            </div>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-5 text-xs font-medium text-zinc-500 dark:text-zinc-400">
          <a href="#drivers" className="transition hover:text-zinc-950 dark:hover:text-white">
            15 种驱动
          </a>
          <a href="#features" className="transition hover:text-zinc-950 dark:hover:text-white">
            核心能力
          </a>
          <a href="#mcp" className="transition hover:text-zinc-950 dark:hover:text-white">
            MCP 2.0
          </a>
          <a href="#download" className="transition hover:text-zinc-950 dark:hover:text-white">
            下载
          </a>
          <a
            href={GITHUB_RELEASES_LATEST_URL}
            target="_blank"
            rel="noopener noreferrer"
            className="transition hover:text-zinc-950 dark:hover:text-white"
          >
            Releases
          </a>
          <a
            href={GITHUB_REPO_URL}
            target="_blank"
            rel="noopener noreferrer"
            className="transition hover:text-zinc-950 dark:hover:text-white"
          >
            GitHub
          </a>
          <button
            type="button"
            onClick={() => window.dispatchEvent(new CustomEvent("velodb:open-palette"))}
            className="inline-flex items-center gap-1 rounded-md border border-zinc-900/10 px-2 py-1 font-medium text-zinc-600 transition hover:bg-zinc-50 hover:text-zinc-950 dark:border-white/10 dark:text-zinc-300 dark:hover:bg-white/[0.06] dark:hover:text-white"
          >
            <Command className="h-3 w-3" />K
          </button>
        </div>
      </div>
    </footer>
  );
}
