"use client";

import { useState } from "react";
import { Check, Copy, Cpu, Lock } from "lucide-react";
import { MCP_TOOLS } from "@/data/velodb";

type ConfigTarget = "macos" | "windows" | "linux";

const CONFIG_SNIPPETS: Record<
  ConfigTarget,
  { label: string; title: string; code: string }
> = {
  macos: {
    label: "macOS (Codex TOML)",
    title: "~/.codex/config.toml",
    code: `[mcp_servers.velodb]
command = "/Applications/VeloDB.app/Contents/MacOS/velodb"
args = ["--mcp-stdio", "--read-only"]`,
  },
  windows: {
    label: "Windows",
    title: "Codex / MCP 客户端配置",
    code: `[mcp_servers.velodb]
command = "C:\\\\path\\\\to\\\\velodb.exe"
args = ["--mcp-stdio", "--read-only"]`,
  },
  linux: {
    label: "Linux",
    title: "Codex / MCP 客户端配置",
    code: `[mcp_servers.velodb]
command = "/path/to/velodb"
args = ["--mcp-stdio", "--read-only"]`,
  },
};

export function McpSection() {
  const [target, setTarget] = useState<ConfigTarget>("macos");
  const [copied, setCopied] = useState(false);

  const snippet = CONFIG_SNIPPETS[target];

  async function handleCopy() {
    try {
      await navigator.clipboard.writeText(snippet.code);
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    } catch {
      // Clipboard API unavailable in non-secure context
    }
  }

  return (
    <section
      id="mcp"
      className="border-b border-slate-900/[0.06] bg-slate-950 py-20 text-slate-100 dark:border-white/[0.06] dark:bg-[#070a11] sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6 lg:px-8">
        <div className="grid items-start gap-10 lg:grid-cols-12">
          <div className="min-w-0 lg:col-span-6">
            <div className="inline-flex items-center gap-2 rounded-full border border-emerald-400/25 bg-emerald-400/10 px-3 py-1 font-mono text-xs text-emerald-300">
              <Cpu className="h-3.5 w-3.5" />
              <span>Agent-Ready · Local MCP Server</span>
            </div>

            <h2 className="mt-4 text-3xl font-semibold tracking-tight text-white sm:text-4xl">
              不塞臃肿 AI 面板，原生内置本地 MCP Server
            </h2>
            <p className="mt-4 text-base leading-relaxed text-slate-300">
              打开「偏好设置 → MCP 服务 → 客户端接入」，一键复制配置给 Codex、Claude Code、Cursor 或 Antigravity。MCP 服务通过 stdio 按需由客户端拉起，
              <strong className="font-medium text-white">
                退出 VeloDB 桌面应用后依然可用
              </strong>
              。
            </p>

            <div className="mt-6 flex items-start gap-3 rounded-2xl border border-white/10 bg-white/[0.04] p-4">
              <Lock className="mt-0.5 h-4 w-4 shrink-0 text-emerald-400" />
              <div className="text-xs leading-relaxed text-slate-300 sm:text-sm">
                支持全局 <code className="font-mono text-emerald-300">--read-only</code>{" "}
                只读模式与连接级 <code className="font-mono text-emerald-300">mcp_allowed</code>{" "}
                授权开关，让外部 Agent 只接触你明确允许的连接与数据库。
              </div>
            </div>

            <div className="mt-6 grid grid-cols-1 gap-2.5 sm:grid-cols-2">
              {MCP_TOOLS.map((tool) => (
                <div
                  key={tool.name}
                  className="rounded-xl border border-white/[0.08] bg-white/[0.03] px-3.5 py-2.5"
                >
                  <div className="font-mono text-xs font-medium text-emerald-300">
                    {tool.name}
                  </div>
                  <div className="mt-0.5 text-xs text-slate-400">
                    {tool.desc}
                  </div>
                </div>
              ))}
            </div>
          </div>

          <div className="min-w-0 lg:col-span-6">
            <div className="overflow-hidden rounded-2xl border border-white/12 bg-[#0b101b] shadow-2xl">
              <div className="flex flex-wrap items-center justify-between gap-2 border-b border-white/10 bg-white/[0.03] px-4 py-3">
                <div className="flex items-center gap-1.5">
                  {(["macos", "windows", "linux"] as ConfigTarget[]).map(
                    (key) => (
                      <button
                        key={key}
                        type="button"
                        onClick={() => {
                          setTarget(key);
                          setCopied(false);
                        }}
                        className={`rounded-md px-2.5 py-1 text-xs font-medium transition ${
                          target === key
                            ? "bg-emerald-500/20 text-emerald-300"
                            : "text-slate-400 hover:bg-white/[0.06] hover:text-slate-200"
                        }`}
                      >
                        {CONFIG_SNIPPETS[key].label}
                      </button>
                    )
                  )}
                </div>

                <button
                  type="button"
                  onClick={handleCopy}
                  className="inline-flex items-center gap-1.5 rounded-md border border-white/10 bg-white/[0.05] px-2.5 py-1 text-xs font-medium text-slate-200 transition hover:bg-white/10"
                >
                  {copied ? (
                    <>
                      <Check className="h-3.5 w-3.5 text-emerald-400" />
                      <span>已复制</span>
                    </>
                  ) : (
                    <>
                      <Copy className="h-3.5 w-3.5 text-slate-400" />
                      <span>复制配置</span>
                    </>
                  )}
                </button>
              </div>

              <div className="px-5 py-4">
                <div className="mb-2 font-mono text-[11px] text-slate-500">
                  {snippet.title}
                </div>
                <pre className="overflow-x-auto font-mono text-xs leading-6 text-slate-200 sm:text-[13px]">
                  <code>{snippet.code}</code>
                </pre>
              </div>

              <div className="border-t border-white/10 bg-white/[0.02] px-5 py-4">
                <div className="font-mono text-[11px] font-semibold uppercase tracking-wider text-slate-400">
                  典型多连接调用流程
                </div>
                <ol className="mt-2.5 space-y-1.5 text-xs text-slate-300">
                  <li>
                    1. 调用 <code className="font-mono text-sky-300">list_connections</code> 获取可用连接 ID
                  </li>
                  <li>
                    2. 调用 <code className="font-mono text-sky-300">list_databases</code> 查看该连接下的数据库列表
                  </li>
                  <li>
                    3. 调用{" "}
                    <code className="font-mono text-sky-300">
                      connect_database(&#123;&quot;connection_id&quot;, &quot;database&quot;&#125;)
                    </code>{" "}
                    锁定会话，后续查询与 EXPLAIN 自动复用该上下文
                  </li>
                </ol>
              </div>
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}
