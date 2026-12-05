import type { Locale } from "@/i18n/LocaleContext";
import type { Lang } from "./tokenizer";

export interface LiveColumn {
  name: string;
  type: string;
  fk?: boolean;
  align?: "left" | "right";
}

export interface LiveTreeGroup {
  group: string;
  count: number;
  items: string[];
  active: string;
}

export interface LiveDemo {
  id: "postgres" | "mongodb" | "redis" | "neo4j";
  engine: string;
  langLabel: string;
  icon: string;
  dotClass: string;
  connection: string;
  server: string;
  dbLabel: string;
  schemaLabel: string | null;
  schemaKind: "db" | "collection" | "keyspace" | "label";
  tree: LiveTreeGroup[];
  tabs: string[];
  activeTab: number;
  lang: Lang;
  code: string;
  resultTabs: string[];
  columns: LiveColumn[];
  rows: string[][];
  ms: number;
  rowDelay: number;
  stats: string;
  statusLeft: string;
  summary: string;
}

const PG_ROWS: string[][] = [
  ["license", "33400", "100400", "23482880"],
  ["storage", "33400", "100000", "23433080"],
  ["addon", "33300", "100200", "23380434"],
  ["support", "33300", "100000", "23354586"],
  ["networking", "33300", "99800", "23332436"],
  ["compute", "33300", "99600", "23313084"],
];

export const LIVE_DEMOS_ZH: LiveDemo[] = [
  {
    id: "postgres",
    engine: "PostgreSQL",
    langLabel: "SQL",
    icon: "/images/databases/postgresql.svg",
    dotClass: "bg-sky-500",
    connection: "本地测试 PostgreSQL",
    server: "PostgreSQL 16.16",
    dbLabel: "db: velodb_demo",
    schemaLabel: "schema: public",
    schemaKind: "db",
    tree: [
      { group: "数据表", count: 5, items: ["audit_logs", "order_items", "orders", "products", "users"], active: "orders" },
      { group: "类型与扩展", count: 6, items: ["audit_logs_id_seq", "order_items_id_seq", "orders_id_seq", "products_id_seq"], active: "" },
    ],
    tabs: ["orders", "Query 1"],
    activeTab: 1,
    lang: "sql",
    code: [
      "SELECT",
      "  p.category AS \"商品分类\",",
      "  COUNT(*) AS \"订单明细数\",",
      "  SUM(oi.quantity) AS \"销售件数\",",
      "  (SUM(oi.quantity * oi.unit_price_cents) / 100)::bigint AS \"销售额 (元)\"",
      "FROM public.order_items oi",
      "JOIN public.products p ON p.id = oi.product_id",
      "GROUP BY p.category",
      "ORDER BY SUM(oi.quantity * oi.unit_price_cents) DESC;",
    ].join("\n"),
    resultTabs: ["查询结果", "执行计划", "消息日志", "查询历史"],
    columns: [
      { name: "商品分类", type: "text" },
      { name: "订单明细数", type: "int8", align: "right" },
      { name: "销售件数", type: "int8", align: "right" },
      { name: "销售额 (元)", type: "int8", align: "right" },
    ],
    rows: PG_ROWS,
    ms: 44.8,
    rowDelay: 70,
    stats: "商品分类: 非空 6/6 · 去重 6",
    statusLeft: "PostgreSQL 16.16 | Direct | db: velodb_demo · schema: public | 行 1 - 列 1",
    summary: "LSP 懒加载补全 JOIN 外键，聚合结果 6 行 · 44.8 ms",
  },
  {
    id: "mongodb",
    engine: "MongoDB",
    langLabel: "Pipeline",
    icon: "/images/databases/mongodb.png",
    dotClass: "bg-emerald-500",
    connection: "本地测试 MongoDB",
    server: "MongoDB 7.0.48",
    dbLabel: "db: velodb_demo",
    schemaLabel: null,
    schemaKind: "collection",
    tree: [
      { group: "集合", count: 4, items: ["orders", "products", "telemetry_events", "users"], active: "orders" },
    ],
    tabs: ["orders", "Query 1"],
    activeTab: 1,
    lang: "mongo",
    code: [
      "db.orders.aggregate([",
      "  { $match: { status: \"refunded\" } },",
      "  { $group: {",
      "    _id: \"$items.productId\",",
      "    refunds: { $sum: 1 },",
      "    amount: { $sum: \"$amountCents\" }",
      "  } },",
      "  { $sort: { amount: -1 } },",
      "  { $limit: 5 }",
      "])",
    ].join("\n"),
    resultTabs: ["查询结果", "消息日志", "查询历史"],
    columns: [
      { name: "_id", type: "objectId", align: "right" },
      { name: "refunds", type: "int32", align: "right" },
      { name: "amount", type: "int64", align: "right" },
    ],
    rows: [
      ["32", "37", "141900"],
      ["50", "21", "39900"],
      ["81", "12", "22800"],
      ["63", "9", "12420"],
      ["94", "6", "8514"],
    ],
    ms: 12.4,
    rowDelay: 60,
    stats: "refunds: 非空 5/5 · 去重 5",
    statusLeft: "MongoDB 7.0.48 | Direct | velodb_demo.orders | 行 1 - 列 1",
    summary: "aggregate 管道直接执行，Extended JSON v2 正确解码 · 12.4 ms",
  },
  {
    id: "redis",
    engine: "Redis",
    langLabel: "CLI",
    icon: "/images/databases/redis.png",
    dotClass: "bg-rose-500",
    connection: "本地测试 Redis",
    server: "Redis 8.12.0",
    dbLabel: "db: 0",
    schemaLabel: null,
    schemaKind: "collection",
    tree: [
      { group: "product", count: 55, items: ["HASH 1001", "HASH 1002", "HASH 1003"], active: "HASH 1001" },
      { group: "session", count: 301, items: ["STRING 9f2a", "STRING 31c0"], active: "" },
      { group: "user", count: 144, items: ["profile", "cart"], active: "" },
    ],
    tabs: ["product:1001", "CLI 1"],
    activeTab: 1,
    lang: "redis",
    code: ["-- 商品缓存：字段与剩余 TTL", "HGETALL product:1001", "TTL product:1001"].join("\n"),
    resultTabs: ["回复", "消息日志", "查询历史"],
    columns: [
      { name: "Field", type: "hash" },
      { name: "Value", type: "" },
    ],
    rows: [
      ["name", "\"无线静音鼠标 M3\""],
      ["price_cents", "19900"],
      ["stock", "842"],
      ["rating", "4.7"],
      ["updated_at", "\"2026-12-04T02:11:09Z\""],
      ["(ttl)", "7023"],
    ],
    ms: 0.3,
    rowDelay: 55,
    stats: "hash: 5 fields · ttl 7023s",
    statusLeft: "Redis 8.12.0 | Direct | db: 0 | 500 / 500 键",
    summary: "纯文本 CLI 多行执行，引号 / 转义 / 注释全兼容 · 0.3 ms",
  },
  {
    id: "neo4j",
    engine: "Neo4j",
    langLabel: "Cypher",
    icon: "/images/databases/neo4j.png",
    dotClass: "bg-violet-500",
    connection: "本地测试 Neo4j",
    server: "Neo4j 5.26",
    dbLabel: "db: neo4j",
    schemaLabel: null,
    schemaKind: "label",
    tree: [
      { group: "节点标签", count: 5, items: ["User", "Order", "LineItem", "Product", "AuditEvent"], active: "Order" },
    ],
    tabs: ["Order", "Query 1"],
    activeTab: 1,
    lang: "cypher",
    code: [
      "MATCH (u:User)-[:PLACED]->(o:Order)-[:CONTAINS]->(i:LineItem)-[:OF]->(p:Product)",
      "WHERE o.status = 'paid'",
      "RETURN p.category AS category,",
      "       count(i) AS items,",
      "       sum(i.quantity * i.unitPriceCents) / 100 AS revenue",
      "ORDER BY revenue DESC",
    ].join("\n"),
    resultTabs: ["查询结果", "消息日志", "查询历史"],
    columns: [
      { name: "category", type: "String" },
      { name: "items", type: "Integer", align: "right" },
      { name: "revenue", type: "Integer", align: "right" },
    ],
    rows: [
      ["license", "100400", "234828"],
      ["storage", "100000", "234330"],
      ["addon", "100200", "233804"],
      ["support", "100000", "233545"],
      ["networking", "99800", "233324"],
    ],
    ms: 38.2,
    rowDelay: 70,
    stats: "category: 非空 5/5 · 去重 5",
    statusLeft: "Neo4j 5.26 | Direct | neo4j | 行 1 - 列 1",
    summary: "原生 Cypher 直通，多列结果按真实类型渲染 · 38.2 ms",
  },
];

export const LIVE_DEMOS_EN: LiveDemo[] = [
  {
    id: "postgres",
    engine: "PostgreSQL",
    langLabel: "SQL",
    icon: "/images/databases/postgresql.svg",
    dotClass: "bg-sky-500",
    connection: "Local Dev PostgreSQL",
    server: "PostgreSQL 16.16",
    dbLabel: "db: velodb_demo",
    schemaLabel: "schema: public",
    schemaKind: "db",
    tree: [
      { group: "Tables", count: 5, items: ["audit_logs", "order_items", "orders", "products", "users"], active: "orders" },
      { group: "Types & Sequences", count: 6, items: ["audit_logs_id_seq", "order_items_id_seq", "orders_id_seq", "products_id_seq"], active: "" },
    ],
    tabs: ["orders", "Query 1"],
    activeTab: 1,
    lang: "sql",
    code: [
      "SELECT",
      "  p.category AS \"category\",",
      "  COUNT(*) AS \"order_lines\",",
      "  SUM(oi.quantity) AS \"units_sold\",",
      "  (SUM(oi.quantity * oi.unit_price_cents) / 100)::bigint AS \"revenue_usd\"",
      "FROM public.order_items oi",
      "JOIN public.products p ON p.id = oi.product_id",
      "GROUP BY p.category",
      "ORDER BY SUM(oi.quantity * oi.unit_price_cents) DESC;",
    ].join("\n"),
    resultTabs: ["Results", "Explain Plan", "Messages", "History"],
    columns: [
      { name: "category", type: "text" },
      { name: "order_lines", type: "int8", align: "right" },
      { name: "units_sold", type: "int8", align: "right" },
      { name: "revenue_usd", type: "int8", align: "right" },
    ],
    rows: PG_ROWS,
    ms: 44.8,
    rowDelay: 70,
    stats: "category: non-null 6/6 · distinct 6",
    statusLeft: "PostgreSQL 16.16 | Direct | db: velodb_demo · schema: public | Ln 1, Col 1",
    summary: "Lazy LSP suggested JOIN FK, 6 rows aggregated · 44.8 ms",
  },
  {
    id: "mongodb",
    engine: "MongoDB",
    langLabel: "Pipeline",
    icon: "/images/databases/mongodb.png",
    dotClass: "bg-emerald-500",
    connection: "Local Dev MongoDB",
    server: "MongoDB 7.0.48",
    dbLabel: "db: velodb_demo",
    schemaLabel: null,
    schemaKind: "collection",
    tree: [
      { group: "Collections", count: 4, items: ["orders", "products", "telemetry_events", "users"], active: "orders" },
    ],
    tabs: ["orders", "Query 1"],
    activeTab: 1,
    lang: "mongo",
    code: [
      "db.orders.aggregate([",
      "  { $match: { status: \"refunded\" } },",
      "  { $group: {",
      "    _id: \"$items.productId\",",
      "    refunds: { $sum: 1 },",
      "    amount: { $sum: \"$amountCents\" }",
      "  } },",
      "  { $sort: { amount: -1 } },",
      "  { $limit: 5 }",
      "])",
    ].join("\n"),
    resultTabs: ["Results", "Messages", "History"],
    columns: [
      { name: "_id", type: "objectId", align: "right" },
      { name: "refunds", type: "int32", align: "right" },
      { name: "amount", type: "int64", align: "right" },
    ],
    rows: [
      ["32", "37", "141900"],
      ["50", "21", "39900"],
      ["81", "12", "22800"],
      ["63", "9", "12420"],
      ["94", "6", "8514"],
    ],
    ms: 12.4,
    rowDelay: 60,
    stats: "refunds: non-null 5/5 · distinct 5",
    statusLeft: "MongoDB 7.0.48 | Direct | velodb_demo.orders | Ln 1, Col 1",
    summary: "Native aggregate pipeline with Extended JSON v2 decoded · 12.4 ms",
  },
  {
    id: "redis",
    engine: "Redis",
    langLabel: "CLI",
    icon: "/images/databases/redis.png",
    dotClass: "bg-rose-500",
    connection: "Local Dev Redis",
    server: "Redis 8.12.0",
    dbLabel: "db: 0",
    schemaLabel: null,
    schemaKind: "collection",
    tree: [
      { group: "product", count: 55, items: ["HASH 1001", "HASH 1002", "HASH 1003"], active: "HASH 1001" },
      { group: "session", count: 301, items: ["STRING 9f2a", "STRING 31c0"], active: "" },
      { group: "user", count: 144, items: ["profile", "cart"], active: "" },
    ],
    tabs: ["product:1001", "CLI 1"],
    activeTab: 1,
    lang: "redis",
    code: ["-- Product cache: fields & remaining TTL", "HGETALL product:1001", "TTL product:1001"].join("\n"),
    resultTabs: ["Reply", "Messages", "History"],
    columns: [
      { name: "Field", type: "hash" },
      { name: "Value", type: "" },
    ],
    rows: [
      ["name", "\"Wireless Silent Mouse M3\""],
      ["price_cents", "19900"],
      ["stock", "842"],
      ["rating", "4.7"],
      ["updated_at", "\"2026-12-04T02:11:09Z\""],
      ["(ttl)", "7023"],
    ],
    ms: 0.3,
    rowDelay: 55,
    stats: "hash: 5 fields · ttl 7023s",
    statusLeft: "Redis 8.12.0 | Direct | db: 0 | 500 / 500 keys",
    summary: "Plain-text CLI multi-line run with full quotes & escapes · 0.3 ms",
  },
  {
    id: "neo4j",
    engine: "Neo4j",
    langLabel: "Cypher",
    icon: "/images/databases/neo4j.png",
    dotClass: "bg-violet-500",
    connection: "Local Dev Neo4j",
    server: "Neo4j 5.26",
    dbLabel: "db: neo4j",
    schemaLabel: null,
    schemaKind: "label",
    tree: [
      { group: "Node Labels", count: 5, items: ["User", "Order", "LineItem", "Product", "AuditEvent"], active: "Order" },
    ],
    tabs: ["Order", "Query 1"],
    activeTab: 1,
    lang: "cypher",
    code: [
      "MATCH (u:User)-[:PLACED]->(o:Order)-[:CONTAINS]->(i:LineItem)-[:OF]->(p:Product)",
      "WHERE o.status = 'paid'",
      "RETURN p.category AS category,",
      "       count(i) AS items,",
      "       sum(i.quantity * i.unitPriceCents) / 100 AS revenue",
      "ORDER BY revenue DESC",
    ].join("\n"),
    resultTabs: ["Results", "Messages", "History"],
    columns: [
      { name: "category", type: "String" },
      { name: "items", type: "Integer", align: "right" },
      { name: "revenue", type: "Integer", align: "right" },
    ],
    rows: [
      ["license", "100400", "234828"],
      ["storage", "100000", "234330"],
      ["addon", "100200", "233804"],
      ["support", "100000", "233545"],
      ["networking", "99800", "233324"],
    ],
    ms: 38.2,
    rowDelay: 70,
    stats: "category: non-null 5/5 · distinct 5",
    statusLeft: "Neo4j 5.26 | Direct | neo4j | Ln 1, Col 1",
    summary: "Native Cypher pass-through with typed multi-column output · 38.2 ms",
  },
];

export function getLiveDemos(locale: Locale): LiveDemo[] {
  return locale === "en" ? LIVE_DEMOS_EN : LIVE_DEMOS_ZH;
}

export const LIVE_DEMOS: LiveDemo[] = LIVE_DEMOS_ZH;
