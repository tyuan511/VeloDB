"use client";

import { useState } from "react";
import {
  Download,
  ExternalLink,
  Copy,
  Check,
  TerminalSquare,
  Apple,
  Monitor,
  Server,
} from "lucide-react";
import {
  GITHUB_RELEASES_URL,
  GITHUB_REPO_URL,
  RELEASE_HIGHLIGHTS,
  type LatestReleaseData,
  type PlatformId,
} from "@/data/velodb";
import { useDetectedPlatform } from "@/components/useDetectedPlatform";
import { useDownloadRoute } from "@/components/DownloadRouteContext";

const PLATFORM_ICONS: Record<PlatformId, typeof Apple> = {
  "macos-arm64": Apple,
  "macos-x86_64": Apple,
  "windows-x86_64": Monitor,
  "linux-x86_64": Server,
};

const SOURCE_COMMAND = `git clone ${GITHUB_REPO_URL}.git
cd VeloDB
cargo run --locked --bin velodb`;

const LINUX_DEPS_COMMAND = `sudo apt install libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \\
  wayland-protocols libfontconfig1-dev libfreetype6-dev libssl-dev pkg-config`;

function formatPublishDate(publishedAt: string | null): string | null {
  if (!publishedAt) return null;
  const date = new Date(publishedAt);
  if (Number.isNaN(date.getTime())) return null;
  return date.toISOString().slice(0, 10);
}

export function DownloadSection({ release }: { release: LatestReleaseData }) {
  const detectedPlatform = useDetectedPlatform();
  const { resolveUrl } = useDownloadRoute();
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const publishDate = formatPublishDate(release.publishedAt);

  async function copyText(key: string, text: string) {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      setTimeout(() => {
        setCopiedKey((prev) => (prev === key ? null : prev));
      }, 1800);
    } catch {
      // Clipboard API unavailable
    }
  }

  return (
    <section
      id="download"
      className="border-b border-slate-900/[0.06] bg-[#f8fafc] py-20 dark:border-white/[0.06] dark:bg-[#0f1522] sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6 lg:px-8">
        <div className="flex flex-col justify-between gap-4 md:flex-row md:items-end">
          <div className="max-w-2xl">
            <span className="font-mono text-xs font-semibold uppercase tracking-wider text-[#177b5c] dark:text-emerald-400">
              Download VeloDB · {release.tag}
            </span>
            <h2 className="mt-2 text-3xl font-semibold tracking-tight text-slate-950 dark:text-white sm:text-4xl">
              获取最新版本，全平台原生运行
            </h2>
            <p className="mt-3 text-base text-slate-600 dark:text-slate-300">
              全平台安装包自动同步自{" "}
              <a
                href={release.releaseUrl}
                target="_blank"
                rel="noopener noreferrer"
                className="font-mono font-semibold text-slate-900 underline decoration-emerald-600/35 underline-offset-4 hover:text-[#177b5c] dark:text-white dark:decoration-emerald-400/40 dark:hover:text-emerald-300"
              >
                GitHub Releases ({release.tag})
              </a>
              {publishDate ? `（发布于 ${publishDate}）` : ""}，支持直接下载或核验 SHA-256 摘要。
            </p>
          </div>

          <a
            href={GITHUB_RELEASES_URL}
            target="_blank"
            rel="noopener noreferrer"
            className="inline-flex shrink-0 items-center gap-1.5 rounded-xl border border-slate-900/12 bg-white px-4 py-2.5 text-sm font-medium text-slate-700 shadow-2xs transition hover:border-slate-900/25 hover:text-slate-950 dark:border-white/12 dark:bg-white/[0.05] dark:text-slate-200 dark:hover:border-white/25 dark:hover:bg-white/10 dark:hover:text-white"
          >
            <span>前往 GitHub Releases 全部版本</span>
            <ExternalLink className="h-4 w-4 text-slate-400" />
          </a>
        </div>

        {/* 4 Platform Download Cards */}
        <div className="mt-10 grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
          {release.assets.map((pkg) => {
            const Icon = PLATFORM_ICONS[pkg.id];
            const isRecommended =
              detectedPlatform === pkg.id ||
              (detectedPlatform === null && pkg.id === "macos-arm64");
            const isShaCopied = copiedKey === pkg.id;

            return (
              <div
                key={pkg.id}
                className={`shadow-card flex flex-col justify-between rounded-2xl border p-6 transition ${
                  isRecommended
                    ? "border-emerald-600/35 bg-white ring-1 ring-emerald-600/15 dark:border-emerald-400/45 dark:bg-[#151c2c] dark:ring-emerald-400/25"
                    : "border-slate-900/[0.08] bg-white dark:border-white/[0.08] dark:bg-[#151c2c]"
                }`}
              >
                <div>
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex h-10 w-10 items-center justify-center rounded-xl bg-slate-100 text-slate-800 dark:bg-white/[0.08] dark:text-slate-100">
                      <Icon className="h-5 w-5" />
                    </div>
                    <div className="flex flex-col items-end gap-1">
                      <span className="rounded-md bg-slate-100 px-2 py-0.5 font-mono text-[11px] font-medium text-slate-700 dark:bg-white/[0.08] dark:text-slate-300">
                        {pkg.badge}
                      </span>
                      {detectedPlatform === pkg.id && (
                        <span className="rounded-full bg-emerald-50 px-2 py-0.5 text-[10px] font-medium text-emerald-700 dark:bg-emerald-500/15 dark:text-emerald-300">
                          当前设备推荐
                        </span>
                      )}
                    </div>
                  </div>

                  <h3 className="mt-4 text-lg font-semibold text-slate-950 dark:text-white">
                    {pkg.osLabel}
                  </h3>
                  <p className="text-xs font-medium text-slate-500 dark:text-slate-400">
                    {pkg.archLabel}
                    {pkg.sizeLabel ? ` · ${pkg.sizeLabel}` : ""}
                  </p>

                  <p className="mt-3 text-xs leading-relaxed text-slate-600 dark:text-slate-300">
                    {pkg.installNote}
                  </p>
                </div>

                <div className="mt-6 space-y-2.5">
                  <a
                    href={resolveUrl(pkg.url)}
                    className={`flex w-full items-center justify-center gap-2 rounded-xl px-4 py-2.5 text-sm font-medium transition ${
                      isRecommended
                        ? "bg-[#177b5c] text-white shadow-sm hover:bg-[#13684d] dark:bg-emerald-600 dark:hover:bg-emerald-500"
                        : "border border-slate-900/12 bg-slate-900 text-white hover:bg-slate-800 dark:border-white/15 dark:bg-white dark:text-slate-950 dark:hover:bg-slate-200"
                    }`}
                  >
                    <Download className="h-4 w-4" />
                    <span>下载安装包</span>
                  </a>

                  <div
                    className="truncate font-mono text-[11px] text-slate-500 dark:text-slate-400"
                    title={pkg.filename}
                  >
                    {pkg.filename}
                  </div>

                  {pkg.sha256 && (
                    <div className="flex items-center justify-between gap-1.5 rounded-lg border border-slate-900/[0.07] bg-slate-50 px-2.5 py-1.5 dark:border-white/[0.08] dark:bg-black/25">
                      <div className="flex min-w-0 items-center gap-1.5">
                        <span className="shrink-0 font-mono text-[10px] uppercase tracking-wider text-slate-400">
                          SHA256
                        </span>
                        <code
                          className="truncate font-mono text-[10px] text-slate-600 dark:text-slate-300"
                          title={pkg.sha256}
                        >
                          {pkg.sha256}
                        </code>
                      </div>
                      <button
                        type="button"
                        onClick={() => copyText(pkg.id, pkg.sha256!)}
                        aria-label={`复制 ${pkg.filename} 的 SHA-256`}
                        className="inline-flex shrink-0 items-center gap-1 rounded border border-slate-900/10 bg-white px-1.5 py-0.5 text-[10px] font-medium text-slate-600 transition hover:bg-slate-100 hover:text-slate-900 dark:border-white/12 dark:bg-white/[0.06] dark:text-slate-300 dark:hover:bg-white/12 dark:hover:text-white"
                      >
                        {isShaCopied ? (
                          <>
                            <Check className="h-2.5 w-2.5 text-emerald-600 dark:text-emerald-400" />
                            <span>已复制</span>
                          </>
                        ) : (
                          <>
                            <Copy className="h-2.5 w-2.5" />
                            <span>复制</span>
                          </>
                        )}
                      </button>
                    </div>
                  )}

                  <div className="text-[11px] text-emerald-700 dark:text-emerald-400">
                    {pkg.updateNote}
                  </div>
                </div>
              </div>
            );
          })}
        </div>

        {/* Build from Source + Release Notes */}
        <div className="mt-10 grid gap-6 lg:grid-cols-12">
          <div className="min-w-0 rounded-2xl border border-slate-900/[0.08] bg-white p-6 shadow-card dark:border-white/[0.08] dark:bg-[#151c2c] lg:col-span-5">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2">
                <TerminalSquare className="h-4 w-4 text-[#177b5c] dark:text-emerald-400" />
                <h3 className="text-base font-semibold text-slate-950 dark:text-white">
                  从源码编译运行
                </h3>
              </div>
              <button
                type="button"
                onClick={() => copyText("source", SOURCE_COMMAND)}
                className="inline-flex items-center gap-1 rounded-lg border border-slate-900/10 bg-slate-50 px-2.5 py-1 text-xs font-medium text-slate-600 transition hover:bg-slate-100 hover:text-slate-900 dark:border-white/10 dark:bg-white/[0.06] dark:text-slate-300 dark:hover:bg-white/10 dark:hover:text-white"
              >
                {copiedKey === "source" ? (
                  <>
                    <Check className="h-3.5 w-3.5 text-emerald-600 dark:text-emerald-400" />
                    <span>已复制</span>
                  </>
                ) : (
                  <>
                    <Copy className="h-3.5 w-3.5" />
                    <span>复制命令</span>
                  </>
                )}
              </button>
            </div>

            <p className="mt-2 text-xs leading-relaxed text-slate-600 dark:text-slate-300">
              需要 Rust stable 工具链：macOS 需 Xcode 与 Metal 工具链，Windows 需 MSVC Build Tools。
            </p>

            <pre className="mt-4 overflow-x-auto rounded-xl bg-slate-950 p-4 font-mono text-xs leading-6 text-slate-100 dark:border dark:border-white/10 dark:bg-[#090d16]">
              <code>{SOURCE_COMMAND}</code>
            </pre>

            <div className="mt-4">
              <div className="text-xs font-medium text-slate-700 dark:text-slate-300">
                Linux 构建系统依赖（Debian / Ubuntu）：
              </div>
              <pre className="mt-2 overflow-x-auto rounded-xl bg-slate-100 p-3 font-mono text-[11px] leading-5 text-slate-700 dark:border dark:border-white/10 dark:bg-black/40 dark:text-slate-300">
                <code>{LINUX_DEPS_COMMAND}</code>
              </pre>
            </div>
          </div>

          <div className="min-w-0 rounded-2xl border border-slate-900/[0.08] bg-white p-6 shadow-card dark:border-white/[0.08] dark:bg-[#151c2c] lg:col-span-7">
            <div className="flex items-center justify-between">
              <h3 className="text-base font-semibold text-slate-950 dark:text-white">
                近期版本更新日志
              </h3>
              <a
                href={GITHUB_RELEASES_URL}
                target="_blank"
                rel="noopener noreferrer"
                className="text-xs font-medium text-[#177b5c] hover:underline dark:text-emerald-400"
              >
                查看全部 Release Notes →
              </a>
            </div>

            <div className="mt-5 space-y-5">
              {RELEASE_HIGHLIGHTS.map((rel) => (
                <div
                  key={rel.version}
                  className="border-l-2 border-emerald-600/25 pl-4 dark:border-emerald-400/30"
                >
                  <div className="flex flex-wrap items-center gap-2">
                    <a
                      href={`${GITHUB_REPO_URL}/releases/tag/${rel.version}`}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="rounded-md bg-emerald-50 px-2 py-0.5 font-mono text-xs font-semibold text-emerald-800 hover:bg-emerald-100 dark:bg-emerald-500/15 dark:text-emerald-300 dark:hover:bg-emerald-500/25"
                    >
                      {rel.version}
                    </a>
                    <span className="font-mono text-xs text-slate-400">
                      {rel.date}
                    </span>
                    <span className="text-sm font-semibold text-slate-900 dark:text-white">
                      {rel.title}
                    </span>
                  </div>
                  <ul className="mt-2 space-y-1 text-xs leading-relaxed text-slate-600 dark:text-slate-300">
                    {rel.items.map((item) => (
                      <li key={item}>• {item}</li>
                    ))}
                  </ul>
                </div>
              ))}
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}
