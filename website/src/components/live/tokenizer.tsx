import type { ReactNode } from "react";

export type Lang = "sql" | "mongo" | "redis" | "cypher" | "cql" | "json" | "toml" | "shell" | "text";

export type TokenKind =
  | "kw"
  | "fn"
  | "str"
  | "num"
  | "type"
  | "op"
  | "comment"
  | "ident"
  | "key"
  | "punct";

export interface Token {
  kind: TokenKind;
  text: string;
}

class StringSet {
  private readonly set: Set<string>;

  constructor(items: string[]) {
    this.set = new Set(items);
  }

  has(value: string): boolean {
    return this.set.has(value);
  }
}

const KEYWORDS = new StringSet([
  "SELECT", "FROM", "WHERE", "JOIN", "LEFT", "RIGHT", "INNER", "OUTER", "FULL", "CROSS", "ON", "GROUP", "BY",
  "ORDER", "DESC", "ASC", "AS", "AND", "OR", "NOT", "NULL", "IS", "IN", "LIKE", "ILIKE", "LIMIT", "OFFSET",
  "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE", "CREATE", "TABLE", "INDEX", "DROP", "ALTER", "ADD",
  "COLUMN", "PRIMARY", "KEY", "FOREIGN", "REFERENCES", "UNIQUE", "DEFAULT", "EXPLAIN", "ANALYZE", "WITH",
  "HAVING", "DISTINCT", "UNION", "ALL", "CASE", "WHEN", "THEN", "ELSE", "END", "BEGIN", "COMMIT", "ROLLBACK",
  "RETURNING", "USING", "BETWEEN", "EXISTS", "OVER", "PARTITION", "TRUE", "FALSE", "IF", "MATERIALIZED",
  // Mongo pipeline
  "AGGREGATE", "PIPELINE", "COLLECTION", "MATCH", "GROUP", "PROJECT", "SORT", "SKIP", "UNWIND", "COUNT", "FIND",
  // Redis CLI
  "SCAN", "TYPE", "TTL", "PTTL", "PERSIST", "EXPIRE", "KEYS", "GET", "DEL", "EXISTS", "MULTI", "EXEC",
  "DISCARD", "WATCH", "HGETALL", "HSET", "HGET", "HDEL", "HMSET", "LPUSH", "RPUSH", "LRANGE", "LLEN", "SADD",
  "SMEMBERS", "SREM", "ZADD", "ZRANGE", "ZSCORE", "ZREM", "INFO", "DBSIZE", "CLIENT", "CONFIG", "CLUSTER",
  "RENAMENX", "RENAME", "UNLINK", "MGET", "INCR", "DECRBY", "FLUSHALL", "FLUSHDB",
  // Cypher
  "MERGE", "DETACH", "REMOVE", "RETURN", "OPTIONAL", "NODES", "REL", "RELATIONSHIP", "CONTAINS", "PLACED",
  // CQL
  "APPLY", "ALLOW", "FILTERING", "PER", "DESCRIBE", "DESC", "LIST", "KEYSPACES", "TABLES", "COLUMNS",
  "CLUSTERING", "COMPACT", "STORAGE", "WRITETIME", "TIMESTAMP", "TUPLE", "FROZEN", "CAST", "JSON",
]);

const TYPES = new StringSet([
  "INT", "INTEGER", "TINYINT", "SMALLINT", "BIGINT", "SERIAL", "BIGSERIAL", "SMALLSERIAL", "UUID", "NUMERIC",
  "REAL", "DOUBLE", "PRECISION", "BOOLEAN", "BOOL", "VARCHAR", "CHAR", "TEXT", "TIMESTAMPTZ", "TIMESTAMP",
  "DATE", "TIME", "JSONB", "FLOAT", "DECIMAL", "OBJECTID", "INT32", "INT64", "DECIMAL128", "MAP", "LIST",
  "STRING", "HASH", "ZSET", "STREAM", "ID",
]);

const UPPERCASE_KEYWORD_LANGS = new StringSet(["redis", "cql"]);

const TOKEN_RE =
  /(--[^\n]*|\/\/[^\n]*|#[^\n]*)|("(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|`(?:[^`\\]|\\.)*`)|(\b\d+(?:\.\d+)?\b)|(\$[A-Za-z_]\w*)|([A-Za-z_][\w]*)|(\s+)|([^\sA-Za-z_0-9])/g;

function classifyIdent(text: string, lang: Lang, nextNonSpace: string): TokenKind {
  const upper = text.toUpperCase();
  if (KEYWORDS.has(upper)) return "kw";
  if (TYPES.has(upper)) return "type";
  if (UPPERCASE_KEYWORD_LANGS.has(lang) && text === upper && text.length >= 2 && /^[A-Z]+$/.test(text)) {
    return "kw";
  }
  if (lang === "cypher" && /^[A-Z][a-z]+$/.test(text)) return "type";
  if (nextNonSpace === "(") return "fn";
  if (lang === "json" || lang === "toml") return "key";
  return "ident";
}

/** Tiny, dependency-free tokenizer for the code previews on the landing page. */
export function tokenize(line: string, lang: Lang): Token[] {
  const tokens: Token[] = [];
  const re = new RegExp(TOKEN_RE.source, TOKEN_RE.flags);
  let m: RegExpExecArray | null;
  while ((m = re.exec(line)) !== null) {
    const [full, comment, str, num, op, ident, space, punct] = m;
    if (comment) tokens.push({ kind: "comment", text: comment });
    else if (str) tokens.push({ kind: "str", text: str });
    else if (num) tokens.push({ kind: "num", text: num });
    else if (op) tokens.push({ kind: "op", text: op });
    else if (ident) {
      const rest = line.slice(re.lastIndex);
      const next = rest.match(/\S/);
      tokens.push({ kind: classifyIdent(ident, lang, next ? next[0] : ""), text: ident });
    } else if (space) tokens.push({ kind: "punct", text: space });
    else if (punct) tokens.push({ kind: "punct", text: punct });
    else tokens.push({ kind: "punct", text: full });
    if (full.length === 0) re.lastIndex++;
  }
  return tokens;
}

export const TOKEN_CLASS: Record<TokenKind, string> = {
  kw: "text-blue-700 dark:text-sky-300",
  fn: "text-violet-700 dark:text-violet-300",
  str: "text-emerald-700 dark:text-emerald-300",
  num: "text-amber-700 dark:text-amber-300",
  type: "text-teal-700 dark:text-teal-300",
  op: "text-fuchsia-700 dark:text-fuchsia-300",
  comment: "italic text-slate-400 dark:text-slate-500",
  ident: "text-slate-800 dark:text-slate-200",
  key: "text-slate-700 dark:text-slate-300",
  punct: "text-slate-500 dark:text-slate-400",
};

/** Render a whole snippet line by line as highlighted spans. */
export function highlight(code: string, lang: Lang): ReactNode {
  return code.split("\n").map((line, i) => (
    <span key={i} className="block">
      {tokenize(line, lang).map((tok, j) => (
        <span key={j} className={TOKEN_CLASS[tok.kind]}>
          {tok.text}
        </span>
      ))}
      {line.length === 0 ? " " : null}
    </span>
  ));
}
