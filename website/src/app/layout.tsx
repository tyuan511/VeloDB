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

const SITE_URL = "https://velodb.fastvibe.dev";

export const metadata: Metadata = {
  metadataBase: new URL(SITE_URL),
  title:
    "VeloDB — Native Database GUI & SQL Client (Rust + GPUI) | 原生跨平台数据库工作台",
  description:
    "基于 Rust 与 GPUI 构建的跨平台原生数据库 GUI 与 SQL 客户端（macOS / Windows / Linux）：内置 15 种纯 Rust 驱动（PostgreSQL、MySQL、SQLite、SQL Server、ClickHouse、MongoDB、Redis、Elasticsearch、Neo4j、Cassandra 等），安装包约 15 MB、常驻内存 21 MB，内置暂存事务 SQL、ER 关系图、Schema Diff 与面向 AI Agent 的原生 MCP Server。",
  keywords: [
    "VeloDB",
    "database GUI",
    "SQL client",
    "database client",
    "PostgreSQL GUI",
    "MySQL client",
    "SQLite viewer",
    "MongoDB GUI",
    "Redis client",
    "ClickHouse client",
    "Rust",
    "GPUI",
    "MCP server",
    "AI agents",
    "TablePlus alternative",
    "DBeaver alternative",
    "DataGrip alternative",
    "数据库客户端",
    "原生数据库工作台",
  ],
  applicationName: "VeloDB",
  alternates: {
    canonical: "/",
  },
  openGraph: {
    type: "website",
    url: SITE_URL,
    siteName: "VeloDB",
    title:
      "VeloDB — Native Cross-Platform Database GUI & SQL Client (Rust + GPUI)",
    description:
      "15 built-in pure-Rust drivers (PostgreSQL, MySQL, SQLite, SQL Server, ClickHouse, MongoDB, Redis & more), ~15 MB native binary, and built-in MCP server for AI agents.",
    images: [
      {
        url: "/images/og-cover.png",
        width: 1280,
        height: 640,
        alt: "VeloDB — Native Database GUI & SQL Client built with Rust and GPUI",
      },
    ],
  },
  twitter: {
    card: "summary_large_image",
    title:
      "VeloDB — Native Cross-Platform Database GUI & SQL Client (Rust + GPUI)",
    description:
      "15 built-in pure-Rust drivers (PostgreSQL, MySQL, SQLite, MongoDB, Redis, ClickHouse & more) with native MCP server for AI agents.",
    images: ["/images/og-cover.png"],
  },
  robots: {
    index: true,
    follow: true,
  },
};

const SOFTWARE_JSON_LD = {
  "@context": "https://schema.org",
  "@type": "SoftwareApplication",
  name: "VeloDB",
  applicationCategory: "DeveloperApplication",
  operatingSystem: "macOS, Windows, Linux",
  url: SITE_URL,
  downloadUrl: "https://github.com/tyuan511/VeloDB/releases/latest",
  image: `${SITE_URL}/images/og-cover.png`,
  description:
    "Native cross-platform database GUI and SQL client built with Rust and GPUI. Includes 15 built-in pure-Rust database drivers (PostgreSQL, MySQL, MariaDB, SQL Server, CockroachDB, Supabase, SQLite, ClickHouse, MongoDB, Redis, Valkey, Elasticsearch, OpenSearch, Neo4j, Cassandra) and a native MCP server for AI agents.",
  softwareRequirements: "macOS (Apple Silicon / Intel), Windows x64, or Linux x64",
  offers: {
    "@type": "Offer",
    price: "0",
    priceCurrency: "USD",
  },
  featureList: [
    "15 built-in pure-Rust database drivers with zero external runtimes",
    "Native GPU-accelerated desktop UI built with Rust and GPUI",
    "Built-in MCP server for Claude Desktop, Cursor, Codex, Claude Code, Windsurf, and Zed",
    "Staged transactional SQL editing, visual EXPLAIN plan analyzer, interactive ER diagram, and Schema Diff",
    "One-click connection import from DBeaver, DataGrip, Navicat, TablePlus, MySQL Workbench, pgAdmin 4, Sequel Ace, and Sequel Pro",
  ],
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
        <script
          type="application/ld+json"
          dangerouslySetInnerHTML={{ __html: JSON.stringify(SOFTWARE_JSON_LD) }}
        />
        {children}
      </body>
    </html>
  );
}
