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
    "基于 Rust 与 GPUI 构建的跨平台原生数据库工作台：内置 15 种纯 Rust 数据库驱动，安装包约 15 MB、常驻内存 21 MB、空闲 CPU 0.0%。暂存事务 SQL、交互式 ER 关系图、整库 Schema Diff、Cypher / CQL 直通与 MCP 2.0 Server 全部内置，无 JVM、无 Electron。",
};

const THEME_INIT_SCRIPT = `(function(){try{var q=new URLSearchParams(location.search).get('theme');var t=q==='dark'||q==='light'?q:localStorage.getItem('velodb-theme');var d=t==='dark'||(t!=='light'&&window.matchMedia('(prefers-color-scheme: dark)').matches);document.documentElement.classList.toggle('dark',d);}catch(e){}})();`;

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode;
}>) {
  return (
    <html
      lang="zh-CN"
      suppressHydrationWarning
      className={`${geistSans.variable} ${geistMono.variable} antialiased`}
    >
      <body className="min-h-full flex flex-col bg-[#fafafa] text-zinc-950 selection:bg-emerald-500/20 selection:text-emerald-950 dark:bg-[#07090e] dark:text-zinc-100 dark:selection:text-emerald-200">
        <Script id="velodb-theme-init" strategy="beforeInteractive">
          {THEME_INIT_SCRIPT}
        </Script>
        {children}
      </body>
    </html>
  );
}
