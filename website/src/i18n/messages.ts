import type { Locale } from "./LocaleContext";

export interface SiteMessages {
  nav: {
    homeAria: string;
    logoAlt: string;
    navAria: string;
    links: { href: string; id: string; label: string }[];
    download: string;
    languageButton: string;
    languageLabel: string;
  };
  theme: {
    toLight: string;
    toDark: string;
  };
  hero: {
    badgeSuffix: string;
    titlePrefix: string;
    phraseDrivers: string;
    phraseSizePrefix: string;
    phraseSizeSuffix: string;
    phraseSpeed: string;
    subtitle: string;
    allPlatforms: string;
    stats: {
      driversUnit: string;
      driversLabel: string;
      sizePrefix: string;
      sizeLabel: string;
      memLabel: string;
      cpuLabel: string;
    };
  };
  showcase: {
    kicker: string;
    titleMain: string;
    titleMuted: string;
    desc: string;
    tablistLabel: string;
    shortLabels: Record<string, string>;
  };
  drivers: {
    kicker: string;
    titleMain: string;
    titleMuted: string;
    desc: string;
    hubAria: string;
    categoryLabels: Record<"all" | "relational" | "embedded" | "document-kv" | "search-graph", string>;
    prevAria: string;
    nextAria: string;
    footnote: string;
  };
  features: {
    kicker: string;
    titleMain: string;
    titleMuted: string;
    desc: string;
    subNote: string;
    cards: {
      safeMode: { title: string; description: string };
      er: { title: string; description: string };
      grid: { title: string; description: string };
      diff: { title: string; description: string };
    };
    importTitle: string;
    importCount: string;
  };
  performance: {
    kicker: string;
    titleMain: string;
    titleMuted: string;
    desc: string;
    tags: string[];
    tiles: {
      memory: { label: string; unit: string; badge: string; detail: string };
      size: { label: string; unit: string; badge: string; detail: string };
      cpu: { label: string; unit: string; badge: string; detail: string };
    };
  };
  sizeRace: {
    title: string;
    subtitle: string;
    replay: string;
    velodbLabel: string;
    velodbNote: string;
  };
  mcp: {
    kicker: string;
    titleMain: string;
    titleMuted: string;
    desc: string;
    transcriptHeader: string;
    replay: string;
    calling: string;
    clientTablistAria: string;
    copy: string;
    copied: string;
    footerNotePrefix: string;
    footerNoteMiddle: string;
    footerNoteSuffix: string;
    toolsTitle: string;
    toolsSubtitle: string;
    steps: {
      userPrompt: string;
      step1Result: string;
      step2Result: string;
      agentReply: string;
    };
  };
  download: {
    kickerPrefix: string;
    title: string;
    descPrefix: string;
    descSuffix: string;
    allReleases: string;
    recommended: string;
    macArchAria: string;
    macSilicon: string;
    macIntel: string;
    downloadMacPrefix: string;
    downloadMacSuffix: string;
    downloadInstaller: string;
    copyShaAria: (filename: string) => string;
    copy: string;
    copied: string;
  };
  footer: {
    tagline: string;
    drivers: string;
    features: string;
    mcp: string;
    download: string;
    releases: string;
    github: string;
  };
  commandPalette: {
    dialogAria: string;
    searchAria: string;
    placeholder: string;
    emptyPrefix: string;
    emptySuffix: string;
    groups: {
      jump: string;
      features: string;
      drivers: string;
      download: string;
      appearance: string;
      links: string;
    };
    jumps: {
      top: string;
      showcase: string;
      drivers: string;
      features: string;
      performance: string;
      mcp: string;
      download: string;
    };
    features: {
      safeMode: string;
      er: string;
      grid: string;
      diff: string;
    };
    themeToggle: string;
    localeToggle: string;
    localeHint: string;
    github: string;
    releases: string;
    footerSelect: string;
    footerOpen: string;
    footerTip: string;
  };
  liveWorkbench: {
    engineTablistAria: string;
    pauseAuto: string;
    resumeAuto: string;
    replay: string;
    windowAria: string;
    searchPlaceholder: string;
    allTypesLabel: string;
    linesUnit: string;
    runButton: string;
    statusReady: string;
    statusRunning: string;
    rowUnitDefault: string;
    rowUnitRedis: string;
    typingHint: string;
  };
  safeModeDemo: {
    presets: { label: string; sql: string }[];
    inputAria: string;
    run: string;
    emptyPrompt: string;
    txPreviewTitle: string;
    discard: string;
    commit: string;
    confirmAria: string;
    cancel: string;
    continueRun: string;
    verdicts: {
      readonlyTitle: string;
      readonlyDetail: string;
      blockedFlushTitle: string;
      blockedFlushDetail: string;
      confirmDropTitle: string;
      confirmDropDetail: string;
      blockedWhereTitle: string;
      blockedWhereDetail: string;
      stagedTitle: string;
      stagedDetail: string;
      commitTitle: string;
      commitDetail: string;
      discardTitle: string;
      discardDetail: string;
      cancelTitle: string;
      cancelDetail: string;
      confirmedTitle: string;
      confirmedDetail: string;
    };
  };
  erDemo: {
    zoomOutAria: string;
    zoomInAria: string;
    logicalFk: string;
    copied: string;
    svgAria: string;
    movingPrefix: string;
    movingSuffix: string;
    hint: string;
  };
  gridDemo: {
    rowNotes: string[];
    headerSummary: string;
    stagedBadge: (count: number) => string;
    discard: string;
    commit: (count: number) => string;
    tableAria: string;
    editInputAria: string;
    hintLeft: string;
    hintRight: string;
    toastTitle: (rows: number) => string;
    close: string;
  };
  schemaDiffDemo: {
    singleMode: string;
    allMode: string;
    backToDiff: string;
    generateSql: string;
    txHeader: string;
    copied: string;
    copy: string;
    colIndex: string;
    baseDev: string;
    targetProd: string;
    status: string;
    selectTableAria: (name: string) => string;
    migrationComment: string;
    statuses: Record<"added" | "changed" | "missing" | "same", string>;
  };
}

export const MESSAGES: Record<Locale, SiteMessages> = {
  zh: {
    nav: {
      homeAria: "VeloDB 首页",
      logoAlt: "VeloDB 图标",
      navAria: "页面导航",
      links: [
        { href: "#showcase", id: "showcase", label: "产品实景" },
        { href: "#drivers", id: "drivers", label: "15 种驱动" },
        { href: "#features", id: "features", label: "核心能力" },
        { href: "#performance", id: "performance", label: "体积与性能" },
        { href: "#mcp", id: "mcp", label: "MCP" },
        { href: "#download", id: "download", label: "下载" },
      ],
      download: "下载",
      languageButton: "EN",
      languageLabel: "Switch to English",
    },
    theme: {
      toLight: "切换为浅色模式",
      toDark: "切换为深色模式",
    },
    hero: {
      badgeSuffix: "MCP 2.0 · Neo4j Cypher & Cassandra CQL 原生直通",
      titlePrefix: "纯 Rust 原生数据库工作台，",
      phraseDrivers: "直通 15 种数据库。",
      phraseSizePrefix: "安装包只有 ≈",
      phraseSizeSuffix: " MB。",
      phraseSpeed: "常驻内存仅 21 MB。",
      subtitle:
        "基于 Rust 与 GPUI 构建，告别 Electron 与 JVM。暂存事务、交互式 ER 图、整库 Schema Diff 与原生 MCP 2.0 全部静态编译进一个二进制。",
      allPlatforms: "全部平台安装包",
      stats: {
        driversUnit: "种",
        driversLabel: "内置纯 Rust 数据库驱动",
        sizePrefix: "≈",
        sizeLabel: "macOS 安装包 · 远小于竞品",
        memLabel: "常驻内存 · 告别 Electron / JVM",
        cpuLabel: "后台空闲 CPU 占用",
      },
    },
    showcase: {
      kicker: "Product Tour",
      titleMain: "真实原生界面，",
      titleMuted: "所见即所得",
      desc: "全部为 macOS 实际运行截图。悬停画面上的标记点可查看对应能力。",
      tablistLabel: "产品截图",
      shortLabels: {
        browser: "数据浏览",
        workbench: "SQL 工作台",
        explain: "执行计划",
        monitor: "实时监控",
        mongodb: "MongoDB",
        redis: "Redis",
      },
    },
    drivers: {
      kicker: "Built-in Rust Drivers",
      titleMain: "15 种纯 Rust 原生驱动，",
      titleMuted: "开箱即连",
      desc: "全部静态编译进单个二进制：无 JVM、无外部 CLI、无需额外下载插件。",
      hubAria: "数据库引擎星环",
      categoryLabels: {
        all: "全部",
        relational: "关系型",
        embedded: "嵌入式与分析",
        "document-kv": "文档与键值",
        "search-graph": "搜索与图宽列",
      },
      prevAria: "上一个驱动",
      nextAria: "下一个驱动",
      footnote: "Neo4j Cypher 与 Cassandra CQL 原生直通并默认只读守卫；Elasticsearch / OpenSearch 默认启用 HTTPS。",
    },
    features: {
      kicker: "Core Capabilities",
      titleMain: "把顺手与安全感，",
      titleMuted: "做到细节里",
      desc: "围绕日常查数、改库与结构迁移打磨的核心工作流。下方每张卡片都可以直接上手操作。",
      subNote: "同时内置 SSH 隧道、AES-256 加密保险库与多窗口并行",
      cards: {
        safeMode: {
          title: "暂存区事务与高危 SQL 保护",
          description: "修改先进入暂存区，预览完整事务再提交；自动拦截无 WHERE 写操作、DROP 与 Redis FLUSHALL。",
        },
        er: {
          title: "交互式 ER 关系图",
          description: "并发加载外键关系并按层级排版，支持推断同名逻辑外键、节点拖拽持久化与 Mermaid / SVG 导出。",
        },
        grid: {
          title: "数据网格行内编辑",
          description: "双击或 Enter 编辑、空格切布尔值、方向键导航，批量变更统一暂存并生成事务 SQL 提交。",
        },
        diff: {
          title: "跨库 / 整库 Schema Diff",
          description: "比对列类型与索引差异，支持单表与整库多表勾选，一键生成带事务包装的方言迁移脚本。",
        },
      },
      importTitle: "一键导入已有连接",
      importCount: "支持 8 款主流工具",
    },
    performance: {
      kicker: "Small & Fast",
      titleMain: "小到可以忽略，",
      titleMuted: "快到感觉不到",
      desc: "纯 Rust 静态编译 + GPUI GPU 渲染，正面对比主流 Electron 与 JVM 数据库客户端的体量与资源占用。",
      tags: ["Rust + GPUI", "零 Electron / JVM", "RowStore Arena"],
      tiles: {
        memory: {
          label: "常驻内存",
          unit: "MB",
          badge: "竞品约 300–800 MB",
          detail: "主流 Electron / JVM 数据库客户端常驻动辄数百 MB，VeloDB 仅占其零头，多窗口并行依然轻盈。",
        },
        size: {
          label: "安装包体积",
          unit: "MiB",
          badge: "竞品约 120–600 MB",
          detail: "无需捆绑 Chromium 或 JRE，单二进制内置 15 种数据库驱动与 MCP Server，体积小一个数量级。",
        },
        cpu: {
          label: "空闲 CPU / 堆分配",
          unit: "%",
          badge: "3 次堆分配",
          detail: "后台挂起 0.0% CPU 耗电；万行结果集经扁平 UTF-8 Arena 仅需 3 次堆分配，大表滚动零卡顿。",
        },
      },
    },
    sizeRace: {
      title: "安装包体量对比",
      subtitle: "无 Electron、无 JVM 运行时，相比常规客户端小一个数量级",
      replay: "重播",
      velodbLabel: "VeloDB",
      velodbNote: "纯 Rust 单二进制 · 含 15 种驱动与 MCP",
    },
    mcp: {
      kicker: "Agent-Ready · MCP 2.0",
      titleMain: "不塞臃肿 AI 面板，",
      titleMuted: "原生内置 MCP 2.0",
      desc: "通过原生 stdio 按需拉起，让 Claude、Cursor、Codex 等外部 Agent 在只读与脱敏约束下直接查库与排障。",
      transcriptHeader: "Agent 会话回放 · 只读模式",
      replay: "重播",
      calling: "Agent 调用中…",
      clientTablistAria: "MCP 客户端",
      copy: "复制",
      copied: "已复制",
      footerNotePrefix: "支持全局 ",
      footerNoteMiddle: " 与连接级 ",
      footerNoteSuffix: " 授权，退出桌面应用后依然可用。",
      toolsTitle: "内置 8 个工具",
      toolsSubtitle: "只读约束与脱敏诊断",
      steps: {
        userPrompt: "查一下上周退款最多的 5 个商品，注意不要暴露用户隐私。",
        step1Result: "→ 已锁定只读会话 shop",
        step2Result: "→ 200 行 · 自动脱敏 email / phone 字段",
        agentReply: "上周退款最多的是 #32 无线静音鼠标（37 单，¥1,419），其次是 #50 人体工学椅（21 单）。明细已脱敏。",
      },
    },
    download: {
      kickerPrefix: "Download",
      title: "全平台原生运行",
      descPrefix: "自动同步自 ",
      descSuffix: "，支持直接下载或核验 SHA-256。",
      allReleases: "全部历史版本",
      recommended: "当前设备推荐",
      macArchAria: "选择 macOS 芯片架构",
      macSilicon: "Apple Silicon",
      macIntel: "Intel",
      downloadMacPrefix: "下载 ",
      downloadMacSuffix: " 安装包",
      downloadInstaller: "下载安装包",
      copyShaAria: (filename: string) => `复制 ${filename} 的 SHA-256`,
      copy: "复制",
      copied: "已复制",
    },
    footer: {
      tagline: "Rust + GPUI 原生跨平台数据库工作台 · macOS / Windows / Linux",
      drivers: "15 种驱动",
      features: "核心能力",
      mcp: "MCP 2.0",
      download: "下载",
      releases: "Releases",
      github: "GitHub",
    },
    commandPalette: {
      dialogAria: "命令面板",
      searchAria: "搜索命令",
      placeholder: "搜索功能、数据库引擎、下载平台…",
      emptyPrefix: "没有匹配「",
      emptySuffix: "」的命令",
      groups: {
        jump: "跳转",
        features: "核心功能",
        drivers: "数据库引擎",
        download: "下载",
        appearance: "外观与语言",
        links: "链接",
      },
      jumps: {
        top: "回到顶部",
        showcase: "产品实景截图",
        drivers: "15 种数据库驱动",
        features: "核心功能",
        performance: "体积与性能",
        mcp: "接入 MCP Server",
        download: "下载安装包",
      },
      features: {
        safeMode: "Safe Mode 与暂存事务",
        er: "交互式 ER 关系图",
        grid: "数据网格行内编辑",
        diff: "整库 Schema Diff",
      },
      themeToggle: "切换深色 / 浅色模式",
      localeToggle: "切换语言为 English",
      localeHint: "中文 → EN",
      github: "GitHub 仓库",
      releases: "全部发布版本",
      footerSelect: "选择",
      footerOpen: "打开",
      footerTip: "和 VeloDB 里的 ⌘K 命令面板一样用",
    },
    liveWorkbench: {
      engineTablistAria: "选择演示引擎",
      pauseAuto: "暂停轮播",
      resumeAuto: "自动轮播",
      replay: "重播",
      windowAria: "VeloDB 工作台交互演示，按 Command Enter 重新运行",
      searchPlaceholder: "搜索表、命令或切换连接…",
      allTypesLabel: "全部类型 (500)",
      linesUnit: "lines",
      runButton: "运行 (⌘↩)",
      statusReady: "就绪",
      statusRunning: "执行中",
      rowUnitDefault: "row",
      rowUnitRedis: "field",
      typingHint: "正在键入查询 · 按 ⌘↩ 可随时重跑",
    },
    safeModeDemo: {
      presets: [
        { label: "无 WHERE UPDATE", sql: "UPDATE users SET role = 'admin';" },
        { label: "DROP TABLE", sql: "DROP TABLE audit_logs;" },
        { label: "带条件 DELETE", sql: "DELETE FROM orders WHERE id = 7;" },
        { label: "Redis FLUSHALL", sql: "FLUSHALL" },
      ],
      inputAria: "输入要运行的 SQL",
      run: "运行",
      emptyPrompt: "点击上方预设或输入语句，测试安全模式拦截与暂存提交",
      txPreviewTitle: "预览事务 SQL · 暂存区 (1)",
      discard: "丢弃",
      commit: "提交",
      confirmAria: "高危语句确认",
      cancel: "取消",
      continueRun: "继续执行",
      verdicts: {
        readonlyTitle: "只读查询 · 直接执行",
        readonlyDetail: "通过安全模式 · 1 行 · 3.1 ms",
        blockedFlushTitle: "已拦截 · 危险命令",
        blockedFlushDetail: "Redis FLUSHALL 会清空整个键空间，安全模式下禁止执行。",
        confirmDropTitle: "高危语句 · 需要二次确认",
        confirmDropDetail: "DROP / TRUNCATE 不可回滚，需要二次确认目标表后执行。",
        blockedWhereTitle: "已拦截 · 缺少 WHERE",
        blockedWhereDetail: "UPDATE / DELETE 必须带 WHERE 条件，避免全表误改。",
        stagedTitle: "已进入暂存区",
        stagedDetail: "提交前可预览完整事务 SQL，随时丢弃。",
        commitTitle: "事务已提交",
        commitDetail: "1 条语句 · 12.6 ms · 已同步刷新标签页",
        discardTitle: "已丢弃暂存变更",
        discardDetail: "网格恢复原始值，未执行任何 SQL。",
        cancelTitle: "已取消",
        cancelDetail: "高危语句未执行。",
        confirmedTitle: "已确认并执行",
        confirmedDetail: "审计日志已记录本次高危操作。",
      },
    },
    erDemo: {
      zoomOutAria: "缩小",
      zoomInAria: "放大",
      logicalFk: "逻辑外键",
      copied: "已复制",
      svgAria: "可拖拽的 ER 关系图演示",
      movingPrefix: "移动",
      movingSuffix: "· 坐标按连接持久化",
      hint: "拖拽节点 · 悬停高亮关联表",
    },
    gridDemo: {
      rowNotes: ["API 自动对账", "等待买家确认", "退款至原卡", "风控拦截", "企业月结入账"],
      headerSummary: "public.orders · 5 行 · 2.8 ms",
      stagedBadge: (count: number) => `暂存 ${count} 项`,
      discard: "丢弃",
      commit: (count: number) => `提交 (${count})`,
      tableAria: "可编辑数据网格",
      editInputAria: "编辑单元格",
      hintLeft: "双击 / Enter 行内编辑 · Space 切换布尔值",
      hintRight: "⌘V 粘贴 TSV",
      toastTitle: (rows: number) => `事务已提交 · ${rows} 行受影响`,
      close: "关闭",
    },
    schemaDiffDemo: {
      singleMode: "单表 orders",
      allMode: "整库对比",
      backToDiff: "返回对比",
      generateSql: "生成迁移 SQL",
      txHeader: "事务包装迁移脚本",
      copied: "已复制",
      copy: "复制",
      colIndex: "列 / 索引",
      baseDev: "基准 dev",
      targetProd: "目标 prod",
      status: "状态",
      selectTableAria: (name: string) => `选择 ${name}`,
      migrationComment: "-- PostgreSQL · 目标 prod · 4 张表受影响",
      statuses: {
        added: "新增",
        changed: "变更",
        missing: "缺失",
        same: "一致",
      },
    },
  },
  en: {
    nav: {
      homeAria: "VeloDB Home",
      logoAlt: "VeloDB Icon",
      navAria: "Primary navigation",
      links: [
        { href: "#showcase", id: "showcase", label: "Tour" },
        { href: "#drivers", id: "drivers", label: "15 Drivers" },
        { href: "#features", id: "features", label: "Features" },
        { href: "#performance", id: "performance", label: "Performance" },
        { href: "#mcp", id: "mcp", label: "MCP" },
        { href: "#download", id: "download", label: "Download" },
      ],
      download: "Download",
      languageButton: "中文",
      languageLabel: "切换为简体中文",
    },
    theme: {
      toLight: "Switch to light mode",
      toDark: "Switch to dark mode",
    },
    hero: {
      badgeSuffix: "MCP 2.0 · Native Neo4j Cypher & Cassandra CQL",
      titlePrefix: "Native Rust database client,",
      phraseDrivers: "15 engines built in.",
      phraseSizePrefix: "only ≈",
      phraseSizeSuffix: " MB installer.",
      phraseSpeed: "21 MB idle RAM.",
      subtitle:
        "Built with Rust & GPUI — zero Electron, zero JVM. Staged transactions, interactive ER diagrams, cross-database Schema Diff, and native MCP 2.0 compiled into a single binary.",
      allPlatforms: "All Platforms",
      stats: {
        driversUnit: "",
        driversLabel: "Built-in pure Rust drivers",
        sizePrefix: "≈",
        sizeLabel: "macOS DMG · fraction of legacy tools",
        memLabel: "Idle RAM · no Electron / JVM",
        cpuLabel: "Idle background CPU usage",
      },
    },
    showcase: {
      kicker: "Product Tour",
      titleMain: "True native UI, ",
      titleMuted: "what you see is what runs",
      desc: "Real screenshots captured on macOS. Hover over the hotspots to inspect each workflow.",
      tablistLabel: "Product screenshots",
      shortLabels: {
        browser: "Data Grid",
        workbench: "SQL Workbench",
        explain: "Explain Plan",
        monitor: "PG Monitor",
        mongodb: "MongoDB",
        redis: "Redis",
      },
    },
    drivers: {
      kicker: "Built-in Rust Drivers",
      titleMain: "15 native Rust drivers, ",
      titleMuted: "ready out of the box",
      desc: "Statically compiled into one binary: no JVM, no external CLIs, and zero extra plugins.",
      hubAria: "Database engine constellation",
      categoryLabels: {
        all: "All",
        relational: "Relational",
        embedded: "Embedded & OLAP",
        "document-kv": "Document & KV",
        "search-graph": "Search & Graph",
      },
      prevAria: "Previous driver",
      nextAria: "Next driver",
      footnote: "Neo4j Cypher & Cassandra CQL ship with default read-only guards; Elasticsearch & OpenSearch default to HTTPS.",
    },
    features: {
      kicker: "Core Capabilities",
      titleMain: "Speed and safety, ",
      titleMuted: "engineered into every detail",
      desc: "Crafted around daily querying, safe writes, and schema migrations. Try each interactive card below.",
      subNote: "Also includes SSH tunnels, AES-256 encrypted vault, and multi-window tabs",
      cards: {
        safeMode: {
          title: "Staged Transactions & SQL Safe Mode",
          description: "Stage writes before commit and preview the full transaction; automatically blocks un-WHERE'd updates, DROP, and Redis FLUSHALL.",
        },
        er: {
          title: "Interactive ER Diagrams",
          description: "Loads foreign keys concurrently with layered layout, infers logical FKs by column name, persists node coordinates, and exports Mermaid / SVG.",
        },
        grid: {
          title: "Inline Data Grid Staging",
          description: "Double-click or press Enter to edit, Space to toggle booleans, navigate with arrows, and commit batch changes in one transaction.",
        },
        diff: {
          title: "Cross-DB / Full Schema Diff",
          description: "Compare column types and indexes side by side across tables or entire schemas and export dialect-aware transactional migration SQL.",
        },
      },
      importTitle: "1-Click Connection Import",
      importCount: "Supports 8 popular tools",
    },
    performance: {
      kicker: "Small & Fast",
      titleMain: "Negligible footprint, ",
      titleMuted: "instant response",
      desc: "Compiled natively with Rust + GPUI GPU rendering — compare bundle size and resource usage against Electron and JVM clients.",
      tags: ["Rust + GPUI", "Zero Electron / JVM", "RowStore Arena"],
      tiles: {
        memory: {
          label: "Idle Memory",
          unit: "MB",
          badge: "Others: 300–800 MB",
          detail: "Typical Electron or JVM clients idle at hundreds of MBs. VeloDB uses a tiny fraction even with multiple tabs open.",
        },
        size: {
          label: "Installer Size",
          unit: "MiB",
          badge: "Others: 120–600 MB",
          detail: "No Chromium or JRE bundled. A single binary packs 15 database drivers plus a full MCP server.",
        },
        cpu: {
          label: "Idle CPU / Allocations",
          unit: "%",
          badge: "3 heap allocs",
          detail: "0.0% idle CPU in background; flat UTF-8 Arena stores 10k result rows with just 3 heap allocations for silky scrolling.",
        },
      },
    },
    sizeRace: {
      title: "Installer Size Comparison",
      subtitle: "Zero Electron or JVM runtime — an order of magnitude smaller than legacy tools",
      replay: "Replay",
      velodbLabel: "VeloDB",
      velodbNote: "Pure Rust binary · 15 drivers & MCP included",
    },
    mcp: {
      kicker: "Agent-Ready · MCP 2.0",
      titleMain: "No bloated AI sidebar — ",
      titleMuted: "native MCP 2.0 built in",
      desc: "Spawned on demand over native stdio so Claude, Cursor, and Codex inspect real schemas safely under read-only & PII masking rules.",
      transcriptHeader: "Agent Session Replay · Read-Only",
      replay: "Replay",
      calling: "Agent running…",
      clientTablistAria: "MCP clients",
      copy: "Copy",
      copied: "Copied",
      footerNotePrefix: "Supports global ",
      footerNoteMiddle: " and per-connection ",
      footerNoteSuffix: " permissions — works even when the desktop app is closed.",
      toolsTitle: "8 Built-in Tools",
      toolsSubtitle: "Read-only guards & PII masking",
      steps: {
        userPrompt: "Show the top 5 most-refunded products last week without exposing customer PII.",
        step1Result: "→ Locked read-only session: shop",
        step2Result: "→ 200 rows · masked email / phone columns",
        agentReply: "Top refunded items last week: #32 Wireless Silent Mouse (37 refunds, $141.90), followed by #50 Ergonomic Chair (21 refunds). Details masked.",
      },
    },
    download: {
      kickerPrefix: "Download",
      title: "Native across every desktop",
      descPrefix: "Auto-synced from ",
      descSuffix: " with direct installers and SHA-256 verification.",
      allReleases: "All Releases",
      recommended: "Recommended",
      macArchAria: "Select macOS architecture",
      macSilicon: "Apple Silicon",
      macIntel: "Intel",
      downloadMacPrefix: "Download ",
      downloadMacSuffix: "",
      downloadInstaller: "Download Installer",
      copyShaAria: (filename: string) => `Copy SHA-256 for ${filename}`,
      copy: "Copy",
      copied: "Copied",
    },
    footer: {
      tagline: "Native Rust + GPUI cross-platform database workbench · macOS / Windows / Linux",
      drivers: "15 Drivers",
      features: "Features",
      mcp: "MCP 2.0",
      download: "Download",
      releases: "Releases",
      github: "GitHub",
    },
    commandPalette: {
      dialogAria: "Command Palette",
      searchAria: "Search commands",
      placeholder: "Search features, 15 engines, downloads…",
      emptyPrefix: 'No commands matching "',
      emptySuffix: '"',
      groups: {
        jump: "Jump To",
        features: "Features",
        drivers: "Database Engines",
        download: "Downloads",
        appearance: "Appearance & Language",
        links: "Links",
      },
      jumps: {
        top: "Back to top",
        showcase: "Product screenshots",
        drivers: "15 Database drivers",
        features: "Core capabilities",
        performance: "Size & performance",
        mcp: "Connect MCP Server",
        download: "Download installers",
      },
      features: {
        safeMode: "Safe Mode & Staged Transactions",
        er: "Interactive ER Diagram",
        grid: "Inline Grid Staging",
        diff: "Cross-DB Schema Diff",
      },
      themeToggle: "Toggle dark / light theme",
      localeToggle: "Switch language to 中文",
      localeHint: "EN → 中文",
      github: "GitHub Repository",
      releases: "All Releases",
      footerSelect: "select",
      footerOpen: "run",
      footerTip: "Works just like ⌘K inside VeloDB",
    },
    liveWorkbench: {
      engineTablistAria: "Select demo engine",
      pauseAuto: "Pause rotation",
      resumeAuto: "Auto rotate",
      replay: "Replay",
      windowAria: "Interactive VeloDB workbench preview; press Command Enter to re-run",
      searchPlaceholder: "Search tables, commands, or switch connections…",
      allTypesLabel: "All types (500)",
      linesUnit: "lines",
      runButton: "Run (⌘↩)",
      statusReady: "Ready",
      statusRunning: "Running",
      rowUnitDefault: "rows",
      rowUnitRedis: "fields",
      typingHint: "Typing query · press ⌘↩ anytime to re-run",
    },
    safeModeDemo: {
      presets: [
        { label: "UPDATE w/o WHERE", sql: "UPDATE users SET role = 'admin';" },
        { label: "DROP TABLE", sql: "DROP TABLE audit_logs;" },
        { label: "DELETE w/ WHERE", sql: "DELETE FROM orders WHERE id = 7;" },
        { label: "Redis FLUSHALL", sql: "FLUSHALL" },
      ],
      inputAria: "Enter SQL to execute",
      run: "Run",
      emptyPrompt: "Pick a preset above or type SQL to test Safe Mode blocking & staging",
      txPreviewTitle: "Staged Transaction SQL (1)",
      discard: "Discard",
      commit: "Commit",
      confirmAria: "Confirm destructive query",
      cancel: "Cancel",
      continueRun: "Execute anyway",
      verdicts: {
        readonlyTitle: "Read-only query · executed",
        readonlyDetail: "Allowed by Safe Mode · 1 row · 3.1 ms",
        blockedFlushTitle: "Blocked · Destructive Command",
        blockedFlushDetail: "Redis FLUSHALL wipes the entire keyspace and is forbidden in Safe Mode.",
        confirmDropTitle: "High Risk · Confirmation Required",
        confirmDropDetail: "DROP / TRUNCATE cannot be rolled back. Confirm target table to proceed.",
        blockedWhereTitle: "Blocked · Missing WHERE Clause",
        blockedWhereDetail: "UPDATE / DELETE requires a WHERE clause to prevent accidental full-table writes.",
        stagedTitle: "Added to Staging Area",
        stagedDetail: "Inspect full transaction SQL below before committing or discarding.",
        commitTitle: "Transaction Committed",
        commitDetail: "1 statement · 12.6 ms · active tab refreshed",
        discardTitle: "Staged Changes Discarded",
        discardDetail: "Grid reverted cleanly with zero SQL executed.",
        cancelTitle: "Cancelled",
        cancelDetail: "Destructive statement was not executed.",
        confirmedTitle: "Confirmed & Executed",
        confirmedDetail: "Audit log recorded this privileged operation.",
      },
    },
    erDemo: {
      zoomOutAria: "Zoom out",
      zoomInAria: "Zoom in",
      logicalFk: "Logical FKs",
      copied: "Copied",
      svgAria: "Interactive draggable ER diagram demo",
      movingPrefix: "Moved",
      movingSuffix: "· layout saved per connection",
      hint: "Drag nodes · hover to highlight related tables",
    },
    gridDemo: {
      rowNotes: ["API auto-reconciled", "Awaiting buyer confirm", "Refunded to card", "Risk blocked", "Enterprise monthly"],
      headerSummary: "public.orders · 5 rows · 2.8 ms",
      stagedBadge: (count: number) => `${count} staged`,
      discard: "Discard",
      commit: (count: number) => `Commit (${count})`,
      tableAria: "Editable data grid",
      editInputAria: "Edit cell",
      hintLeft: "Double-click or Enter to edit · Space to toggle bool",
      hintRight: "⌘V paste TSV",
      toastTitle: (rows: number) => `Transaction Committed · ${rows} rows affected`,
      close: "Close",
    },
    schemaDiffDemo: {
      singleMode: "Single: orders",
      allMode: "Full Schema",
      backToDiff: "Back to Diff",
      generateSql: "Migration SQL",
      txHeader: "Transactional Migration Script",
      copied: "Copied",
      copy: "Copy",
      colIndex: "Column / Index",
      baseDev: "Base dev",
      targetProd: "Target prod",
      status: "Status",
      selectTableAria: (name: string) => `Select ${name}`,
      migrationComment: "-- PostgreSQL · Target prod · 4 tables affected",
      statuses: {
        added: "Added",
        changed: "Changed",
        missing: "Missing",
        same: "Match",
      },
    },
  },
};

export function getMessages(locale: Locale): SiteMessages {
  return MESSAGES[locale];
}
