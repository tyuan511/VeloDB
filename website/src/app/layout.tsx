import type { Metadata } from "next";
import Script from "next/script";
import { Geist, Geist_Mono } from "next/font/google";
import "./globals.css";

const geistSans = Geist({
  variable: "--font-geist-sans",
  subsets: ["latin"],
});

const geistMono = Geist_Mono({
  variable: "--font-geist-mono",
  subsets: ["latin"],
});

export const metadata: Metadata = {
  title: "VeloDB — 为 macOS、Windows 和 Linux 打造的纯 Rust 原生数据库工作台",
  description:
    "基于 Rust 与 GPUI 构建的跨平台原生数据库工作台，内置 15 种纯 Rust 数据库驱动，支持暂存事务 SQL 提交、交互式 ER 关系图、跨库 Schema Diff 与本地 MCP Server。",
};

const THEME_INIT_SCRIPT = `(function(){try{var t=localStorage.getItem('velodb-theme');var d=t==='dark'||(t!=='light'&&window.matchMedia('(prefers-color-scheme: dark)').matches);document.documentElement.classList.toggle('dark',d);}catch(e){}})();`;

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode;
}>) {
  return (
    <html
      lang="zh-CN"
      suppressHydrationWarning
      className={`${geistSans.variable} ${geistMono.variable} h-full antialiased`}
    >
      <body className="min-h-full flex flex-col bg-[#f8fafc] text-slate-900 selection:bg-emerald-500/20 selection:text-emerald-900 dark:bg-[#0b0f17] dark:text-slate-100 dark:selection:text-emerald-200">
        <Script id="velodb-theme-init" strategy="beforeInteractive">
          {THEME_INIT_SCRIPT}
        </Script>
        {children}
      </body>
    </html>
  );
}
