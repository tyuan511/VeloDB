import Image from "next/image";
import {
  GITHUB_RELEASES_LATEST_URL,
  GITHUB_REPO_URL,
  VELODB_VERSION,
} from "@/data/velodb";

export function Footer() {
  return (
    <footer className="bg-white py-10 dark:bg-[#0b0f17]">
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
            <div className="text-sm font-semibold text-slate-900 dark:text-white">
              VeloDB {VELODB_VERSION}
            </div>
            <div className="text-xs text-slate-500 dark:text-slate-400">
              Rust + GPUI 原生跨平台数据库工作台 · macOS / Windows / Linux
            </div>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-5 text-xs font-medium text-slate-600 dark:text-slate-400">
          <a href="#features" className="hover:text-slate-950 dark:hover:text-white">
            核心功能
          </a>
          <a href="#drivers" className="hover:text-slate-950 dark:hover:text-white">
            支持数据库
          </a>
          <a href="#mcp" className="hover:text-slate-950 dark:hover:text-white">
            接入 MCP
          </a>
          <a href="#download" className="hover:text-slate-950 dark:hover:text-white">
            下载地址
          </a>
          <a
            href={GITHUB_RELEASES_LATEST_URL}
            target="_blank"
            rel="noopener noreferrer"
            className="hover:text-slate-950 dark:hover:text-white"
          >
            GitHub Releases
          </a>
          <a
            href={GITHUB_REPO_URL}
            target="_blank"
            rel="noopener noreferrer"
            className="hover:text-slate-950 dark:hover:text-white"
          >
            源代码仓库
          </a>
        </div>
      </div>
    </footer>
  );
}
