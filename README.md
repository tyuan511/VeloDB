<p align="center">
  <img src="assets/app_icon_256.png" width="96" height="96" alt="VeloDB App Icon">
</p>

<h1 align="center">VeloDB</h1>
<p align="center"><strong>Native cross-platform database GUI &amp; SQL workbench built with Rust and GPUI — 15 built-in pure-Rust drivers &amp; MCP 2.0 server</strong></p>
<p align="center">
  <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a>
</p>
<p align="center">
  <a href="https://velodb.fastvibe.dev">Website</a> ·
  <a href="https://github.com/tyuan511/VeloDB/releases/latest">Download (macOS / Windows / Linux)</a> ·
  <a href="#supported-databases-15-built-in-pure-rust-drivers">15 Databases</a> ·
  <a href="#workspace-features">Features</a> ·
  <a href="#mcp-server-for-ai-agents">MCP Setup</a> ·
  <a href="#build-from-source">Build from Source</a>
</p>

**VeloDB** is a fast, lightweight, GPU-accelerated desktop database client and SQL workbench for **macOS, Windows, and Linux**, written in **Rust** with **GPUI** — no Electron, no JVM, ~14 MB download (~25 MiB Apple Silicon binary), and a ~22 MB app heap at idle.

Explore tables with spreadsheet-grade range selection, sticky frozen columns, and inline **FK Peek** popovers; preview staged transactional SQL diffs before committing; run single-table or full-database **Data Diff** and **Schema Diff**; manage **Users & Privileges**; inspect interactive **ER diagrams**; or connect AI coding agents directly to your saved databases via the built-in **MCP 2.0** server (stdio & Streamable HTTP).

![VeloDB data browser showing PostgreSQL objects on the left, the orders table in the center, and the JSONB cell inspector on the right](docs/screenshots/data-browser.png)

*VeloDB native window connected to a local PostgreSQL (`velodb_demo`) `orders` table, featuring foreign-key jump links, status badges, and the right-hand JSONB inspector.*

## Why VeloDB

- **15 databases, zero driver downloads** — PostgreSQL, MySQL, MariaDB, SQL Server, CockroachDB, Supabase, SQLite, ClickHouse, MongoDB, Redis (incl. Cluster & Sentinel), Valkey, Elasticsearch, OpenSearch, Neo4j, and Apache Cassandra compiled into a single pure-Rust binary, with built-in **SSH, SOCKS5, and HTTP CONNECT** proxy tunnels.
- **Native GPU speed & Liquid Glass UI** — GPUI native interface with macOS Liquid Glass vibrancy, full-height floating sidebar with fused traffic lights, and a standalone native Settings window. ~14 MB DMG (~25 MiB `velodb` / ~13 MiB `velodb-mcp` on Apple Silicon), ~22 MB idle app heap, and 0.0% idle CPU (85–105 MB total physical footprint on a Retina Mac, about half of it the window's GPU pixel buffers — reproduce with `scripts/bench/memory.sh`).
- **Complete diff, structure & backup toolkit** — Single-table and full-database **Data Diff** with atomic transactional sync, **Schema Diff**, interactive **ER diagrams**, **Users & Privileges** manager, advanced table structure designer, **GB18030** CSV/Excel import, and compressed **`.vbak`** backup archives with SHA-256 verification.
- **Built-in MCP 2.0 server for AI agents** — Expose saved connections to **Claude Desktop, Cursor, Codex, Claude Code, Windsurf, and Zed** over **stdio** or **Streamable HTTP** (`--mcp-http`), with 12 tools, `db://` resources, tiered write policies & approval modals, custom PII masking, live audit logs, and one-click **Copy for AI** — without embedding a chat window inside your database client.
- **One-click migration** — Import existing connections from **TablePlus, DBeaver, DataGrip / JetBrains IDEs, Navicat, MySQL Workbench, pgAdmin 4, Sequel Ace, and Sequel Pro**.

## Quick Start

1. Download the latest build from [GitHub Releases](https://github.com/tyuan511/VeloDB/releases/latest):
   - **macOS (Apple Silicon)**: `*-macos-arm64.dmg` — open and drag VeloDB to `Applications`
   - **macOS (Intel)**: `*-macos-x86_64.dmg`
   - **Windows (x64)**: `*-windows-x86_64.zip` — extract and run `velodb.exe`
   - **Linux (x64)**: `*-linux-x86_64.tar.gz` — extract and run `velodb`
2. Open **New Connection**, browse by category or search by name/alias (such as `mssql` or `atlas`), enter credentials (and optional **SSH / SOCKS5 / HTTP** proxy tunnel settings), and click **Test Connection** or **Save & Connect**. For SQLite, pick an existing `.db` / `.sqlite` file directly.
3. Open any table, collection, index, or keyspace from the sidebar. Press **⌘T** (`Ctrl+T`) for a new query and **⌘↩** (`Ctrl+Enter`) to execute:
   - SQL engines: `SELECT 1`
   - MongoDB: `{"collection":"orders","filter":{"status":"paid"},"limit":20}`
   - Redis / Valkey: `{"command":["GET","sample"]}` (or plain Redis CLI commands)

VeloDB checks for updates on startup by default. On macOS, updates can be downloaded and applied in-app via **Preferences → Software Update**. On Windows and Linux, update notifications open the Releases page.

### Import Connections from Other Database Clients

Switching from **TablePlus, DBeaver, DataGrip, Navicat, pgAdmin 4, MySQL Workbench, Sequel Ace, or Sequel Pro**? Click **Import Connections** on the welcome screen or in Connection Manager, pick the source app, review detected connections, and import in one click.

| Source Client | Configuration Location Read by VeloDB |
| --- | --- |
| DBeaver | Workspace project connection configs (default workspace or `DBEAVER_WORKSPACE` / `DBEAVER_DATA`). [DBeaver docs](https://dbeaver.com/docs/dbeaver/Workspace-Location/) |
| DataGrip / JetBrains IDE | Global IDE data sources, DataGrip project directories, and recently opened IDE projects. [JetBrains docs](https://www.jetbrains.com/help/datagrip/managing-data-sources.html) |
| Navicat | macOS local connection store `conn.plist` and legacy preferences. [Navicat docs](https://help.navicat.com/hc/en-us/articles/219566088-How-secure-is-Navicat) |
| TablePlus | macOS standalone & Setapp `Connections.plist` (passwords stay in system Keychain). [TablePlus docs](https://tableplus.com/docs/gui-tools/manage-connections) |
| MySQL Workbench | Standard TCP/IP connections in `~/Library/Application Support/MySQL/Workbench/connections.xml`. [Workbench docs](https://dev.mysql.com/doc/workbench/en/wb-configuring-files.html) |
| pgAdmin 4 | Registered desktop servers in `~/.pgadmin/pgadmin4.db`. [pgAdmin docs](https://www.pgadmin.org/docs/pgadmin4/latest/config_py.html) |
| Sequel Ace | Sandboxed `Sequel Ace/Data/Favorites.plist` (including subfolders). [Sequel Ace docs](https://sequel-ace.com/get-started/migrating-from-sequel-pro.html) |
| Sequel Pro | `~/Library/Application Support/Sequel Pro/Data/Favorites.plist` (including subfolders). [Sequel Pro docs](https://sequel-ace.com/get-started/migrating-from-sequel-pro.html) |

Supports migrating basic connection settings for PostgreSQL, CockroachDB, MySQL, MariaDB, SQLite, SQL Server, ClickHouse, MongoDB, Redis, and Valkey. Complete usernames/passwords in **Edit Connection** before the first connect if they are stored in external keychains.

## Supported Databases (15 Built-in Pure-Rust Drivers)

<table>
  <thead>
    <tr>
      <th>Logo</th>
      <th>Database / Service</th>
      <th>Category</th>
      <th>Key Capabilities</th>
    </tr>
  </thead>
  <tbody>
    <tr>
      <td align="center"><img src="assets/databases/postgresql.svg" width="24" height="24" alt="PostgreSQL"></td>
      <td><strong>PostgreSQL</strong></td>
      <td>Relational</td>
      <td>Staged grid editing, dedicated SQL sessions &amp; manual tx, structure designer, Schema &amp; Data Diff, ER diagram, EXPLAIN, Users &amp; Privileges, live monitor, SSH/SOCKS5/HTTP tunnels</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/mysql.svg" width="24" height="24" alt="MySQL"></td>
      <td><strong>MySQL</strong></td>
      <td>Relational</td>
      <td>Staged grid editing, dedicated SQL sessions &amp; manual tx, structure designer, Schema &amp; Data Diff, EXPLAIN, Users &amp; Privileges, import/export &amp; <code>.vbak</code>, proxy tunnels</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/mariadb.png" width="24" height="24" alt="MariaDB"></td>
      <td><strong>MariaDB</strong></td>
      <td>Relational</td>
      <td>Staged grid editing, dedicated SQL sessions &amp; manual tx, structure designer, Schema &amp; Data Diff, EXPLAIN, Users &amp; Privileges, import/export &amp; <code>.vbak</code>, proxy tunnels</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/sqlserver.svg" width="24" height="24" alt="Microsoft SQL Server"></td>
      <td><strong>Microsoft SQL Server</strong></td>
      <td>Relational</td>
      <td>Transactional staged grid editing, visual <code>SHOWPLAN_XML</code> plans, live monitor &amp; <code>KILL</code> control, Users &amp; Privileges, Schema &amp; Data Diff, T-SQL &amp; DDL execution</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/cockroachdb.png" width="24" height="24" alt="CockroachDB"></td>
      <td><strong>CockroachDB</strong></td>
      <td>Relational</td>
      <td>Staged grid editing, structure designer, Schema &amp; Data Diff, EXPLAIN, cross-table search</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/supabase.svg" width="24" height="24" alt="Supabase"></td>
      <td><strong>Supabase (Postgres)</strong></td>
      <td>Relational</td>
      <td>Staged grid editing, dedicated sessions &amp; manual tx, Schema &amp; Data Diff, EXPLAIN, live session monitor</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/sqlite.gif" width="24" height="24" alt="SQLite"></td>
      <td><strong>SQLite</strong></td>
      <td>Embedded</td>
      <td>Direct local file access, staged grid editing, structure designer, Data Diff, EXPLAIN, import/export &amp; <code>.vbak</code></td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/clickhouse.svg" width="24" height="24" alt="ClickHouse"></td>
      <td><strong>ClickHouse</strong></td>
      <td>Analytics / OLAP</td>
      <td>Object browser, table &amp; column comment DDL, write SQL execution, server monitoring, cross-table search</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/mongodb.png" width="24" height="24" alt="MongoDB"></td>
      <td><strong>MongoDB (incl. Atlas)</strong></td>
      <td>Document</td>
      <td>Auto-inferred table view, document card view, aggregation pipelines, lossless document CRUD, index viewer</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/redis.png" width="24" height="24" alt="Redis"></td>
      <td><strong>Redis</strong></td>
      <td>Key-Value</td>
      <td>Standalone, <strong>Cluster</strong> (<code>redis+cluster://</code>) &amp; <strong>Sentinel</strong> (<code>redis+sentinel://</code>) topologies, namespace tree, plain-text CLI, type &amp; SCAN filters, inline TTL/value editing, atomic save, monitor</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/valkey.png" width="24" height="24" alt="Valkey"></td>
      <td><strong>Valkey</strong></td>
      <td>Key-Value</td>
      <td>Standalone, <strong>Cluster</strong> &amp; <strong>Sentinel</strong> topologies, namespace tree, plain-text CLI, type filter, inline TTL/value editing, atomic save, monitor</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/elasticsearch.svg" width="24" height="24" alt="Elasticsearch"></td>
      <td><strong>Elasticsearch</strong></td>
      <td>Search</td>
      <td>Index browser, Query DSL read-only queries, JSON document inspector (HTTPS by default)</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/opensearch.webp" width="24" height="24" alt="OpenSearch"></td>
      <td><strong>OpenSearch</strong></td>
      <td>Search</td>
      <td>Index browser, Query DSL read-only queries, JSON document inspector (HTTPS by default)</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/neo4j.png" width="24" height="24" alt="Neo4j"></td>
      <td><strong>Neo4j</strong></td>
      <td>Graph</td>
      <td>Native Cypher passthrough with multi-column results, node/label browsing, read-only guard</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/cassandra.png" width="24" height="24" alt="Apache Cassandra"></td>
      <td><strong>Apache Cassandra</strong></td>
      <td>Wide-Column</td>
      <td>Native CQL passthrough, keyspace/table browser, partition &amp; clustering key inspection</td>
    </tr>
  </tbody>
</table>

All 15 drivers are compiled in pure Rust with no external runtime or plugin downloads. Elasticsearch and OpenSearch default to HTTPS; for local HTTP instances use `elasticsearch+http://localhost:9200` or `opensearch+http://localhost:9200`.

## Workspace Features

| Workflow | How VeloDB Helps |
| --- | --- |
| Connection Management & Tunnels | Color-code and tag dev, staging, and production environments (production connections show a 3px red top guardrail strip). Connect through **SSH, SOCKS5, or HTTP CONNECT** proxy tunnels with encrypted secret vault persistence, and sync configs across devices via S3-compatible storage or WebDAV. |
| Spreadsheet-Grade Data Grid | Select rectangular cell ranges (`Shift+Arrow` / `Shift+Click`), copy as TSV (`⌘C`), undo/redo staged edits (`⌘Z` / `⌘⇧Z`), set nullable cells to `NULL` (`Backspace`/`Delete`), pin **frozen columns** to the left edge, jump straight to any column on wide tables, and read live status-bar aggregations (`Count / Non-null / Sum / Avg / Min / Max`). |
| FK Peek & Field Inspection | `Option+Click` any foreign-key cell to open an inline **FK Peek** popover without leaving your table, or jump straight to the referenced row. Format, validate, and browse JSON/JSONB as an interactive tree in the side inspector, or switch to the vertical Row Form for wide tables. |
| Safe Staged Editing & Guardrails | Inline edits, inserts, and deletes collect in a staging bar with a **Changes Diff + transactional SQL** preview and in-flight commit lock. Dangerous SQL prompts asynchronously estimate affected row counts and require typing the target name to confirm on production. |
| Single-Table & Full-Database Data Diff | Compare tables across connections or schemas aligned by primary key — either one table at a time or an entire database concurrently — inspect field-level diffs, and preview or execute atomic single-transaction sync SQL with automatic `DELETE` protection beyond the 100k-row sample window. |
| Schema Designer, ER & Schema Diff | Inspect and edit columns, table/column comments, indexes, `CHECK` constraints, triggers, and partitions with live DDL; explore interactive **ER diagrams**; and run full-database **Schema Diff**. |
| Users & Privileges | Inspect database accounts and object grants and generate/execute `CREATE USER`, `DROP USER`, `GRANT`, and `REVOKE` with live SQL preview for PostgreSQL, MySQL, MariaDB, and SQL Server. |
| Import, Export & `.vbak` Backups | Import CSV, TSV, and Excel files with automatic UTF-8 / UTF-16 / **GB18030** encoding detection and leading header-row skipping (`0 / 1 / 2`). Export Markdown, TSV, JSONL, CSV, or SQL, and create/restore compressed **`.vbak`** archives with per-table Gzip chunks, SHA-256 verification, and partial table recovery. |
| Live Server Monitoring | Monitor active sessions (PID/SPID, state, duration, SQL), cancel or `KILL` queries safely, and track connection counts, cache hit ratio, and table storage rankings. |
| Native Desktop Polish | macOS **Liquid Glass** translucency with a live opacity slider (`50%–100%`), full-height floating sidebar with fused macOS traffic lights, per-database table-tab restore, and a standalone native Settings window (`⌘,`). |

> [!TIP]
> Press **⌘K** (`Ctrl+K`) to open the Command Palette to jump to tables, switch connections/databases, create queries, or open Data Diff, Schema Diff, Users & Privileges, or Server Monitoring.

## Engine-Tailored Views (PostgreSQL · MongoDB · Redis)

VeloDB adapts its browsing and editing experience to each engine: relational databases get foreign-key peek/navigation, live metrics, and visual query plans; MongoDB gets auto-inferred tables and document cards; Redis and Valkey get hierarchical namespace trees with Cluster/Sentinel support and structured value/TTL editors.

| PostgreSQL Live Monitor | MongoDB Document Card View |
| --- | --- |
| [![PostgreSQL live monitor showing active connections, cache hit ratio, sessions, and table storage](docs/screenshots/pg-monitor.png)](docs/screenshots/pg-monitor.png) | [![MongoDB document card view showing nested arrays and objects in the orders collection](docs/screenshots/mongodb-documents.png)](docs/screenshots/mongodb-documents.png) |
| Live polling of `pg_stat_activity` and `pg_stat_database` for connections, cache hit rate, and table/index storage size. | Switch to Document view to inspect nested `items` arrays and `shipping` objects with inline editing and JSON copy. |

| MongoDB Auto-Inferred Table View | Redis Namespace Tree & Hash Editor |
| --- | --- |
| [![MongoDB table view showing inferred column types and array fields in the users collection](docs/screenshots/mongodb-table.png)](docs/screenshots/mongodb-table.png) | [![Redis keyspace browser showing colon-delimited namespace tree and Hash field editor](docs/screenshots/redis-browser.png)](docs/screenshots/redis-browser.png) |
| Automatically infers column types (`Number` / `String` / `Array`) with `FILTER` support and color-coded status tags. | Collapses keys by colon prefix (`product` / `session` / `user:profile`) with inline Hash field and TTL editing. |

## SQL Workbench & Query Plan Analyzer

The SQL Workbench combines a lexer-backed editor with deep session and result tooling:

- **Dedicated SQL Sessions & Manual Transactions** (PostgreSQL, MySQL, MariaDB) — Each tab binds to a pinned session so `USE`, `SET @var`, and temp tables persist across runs. Switch between **Auto-commit** and **Manual Tx** with explicit `COMMIT` / `ROLLBACK` controls and safe uncommitted-transaction prompts on close or disconnect.
- **Multi-Statement Flow & Inline Diagnostics** — Live current-statement indicator (`Current (2/5)` / `All (5)`), preserved multi-statement result tabs, clickable error-location jump (`L{line}:C{col} ↗`) with inline diagnostics, and one-click **Copy for AI** in the error banner.
- **Pin Result Snapshots & Quick Chart** — Pin up to 5 read-only result snapshots per tab with row-count delta badges, or switch to the **Chart** tab (**Bar** / **Line**) with automatic X/Y numeric detection and `SUM / AVG / MIN / MAX` summary stats.
- **Flexible Split & Visual EXPLAIN** — Toggle **Top Split / Side Split** or maximize either pane, use clause-aware autocompletion (tables, columns, aliases, `JOIN ON` FK hints), browse execution history & reusable snippets, and inspect visual **EXPLAIN** plans (including SQL Server `SHOWPLAN_XML`).

| Query Results | Visual EXPLAIN Plan |
| --- | --- |
| [![SQL editor and query results aggregating order items by product category](docs/screenshots/sql-workbench.png)](docs/screenshots/sql-workbench.png) | [![PostgreSQL EXPLAIN plan showing Sort, Aggregate, Gather Merge, Hash Join, and Seq Scan operators](docs/screenshots/query-plan.png)](docs/screenshots/query-plan.png) |
| Joins `order_items` and `products` to summarize order lines, units sold, and revenue by category. | Visualizes operator trees, actual rows, timing shares, cache hits, and full-table scan (`Seq Scan`) index hints. |

## MCP Server for AI Agents

VeloDB ships with a built-in **MCP 2.0** server supporting both **stdio** (`--mcp-stdio`) and **Streamable HTTP** (`--mcp-http [addr]`, default `127.0.0.1:7432`, Bearer token authentication + loopback `Host`/`Origin` protection), so AI assistants (**Claude Desktop, Cursor, Codex, Claude Code, Windsurf, Zed**) can safely inspect and query your saved connections without keeping the GUI open.

Open **Preferences → MCP Server → Client Setup**, pick your AI client, and copy the generated configuration.

Example for **Codex** (`~/.codex/config.toml`):

```toml
[mcp_servers.velodb]
command = "/Applications/VeloDB.app/Contents/MacOS/velodb"
args = ["--mcp-stdio", "--read-only"]
```

Example for **Claude Desktop / Cursor / Windsurf**:

```json
{
  "mcpServers": {
    "velodb": {
      "command": "/Applications/VeloDB.app/Contents/MacOS/velodb",
      "args": ["--mcp-stdio", "--read-only"]
    }
  }
}
```

Example for **Claude Code**:

```sh
claude mcp add velodb -- /Applications/VeloDB.app/Contents/MacOS/velodb --mcp-stdio --read-only
```

Example for **Streamable HTTP** (local loopback with Bearer token):

```sh
/Applications/VeloDB.app/Contents/MacOS/velodb --mcp-http 127.0.0.1:7432 --token "<your-secret-token>" --read-only
```

On Windows, point `command` to `velodb.exe`; on Linux, point it to the extracted `velodb` binary. The standalone `velodb-mcp` binary supports the same flags and multi-connection workflow.

### Safety Guardrails, Resources & Audit Log

- **Read-Only by Default & Tiered Write Policies** — Read-only mode is enforced via a SQL lexer guard (`run_read_query` rejects any write or multi-statement smuggling). When opt-in writes are enabled under **Preferences → MCP Server → Access & Tools**, you can enforce **Force Production Read-Only**, optionally **Auto-Allow Safe Writes on Local/Dev**, and review all other writes in the desktop **MCP Write SQL Approval** modal before execution.
- **`db://` Resources & Copy for AI** — Exposes table schemas as MCP Resources (`db://{connection_id}/{schema}/{table}`). Use **Copy for AI** from the sidebar table menu or SQL error banner to copy structured DDL/error context and `db://` URIs straight into your AI prompt.
- **Custom PII Masking & Live Audit Log** — Configure custom sensitive-column masking presets for `sample_table_rows` and monitor tool invocations in real time from the **Agent Activity & Audit Log** panel.

### Available MCP Tools (12)

- `list_connections` — List connections authorized for AI agent access
- `list_databases` — Discover databases available on a connection
- `connect_database` — Bind the MCP session to a specific `connection_id` and `database`
- `list_schemas` / `search_objects` — Browse schemas and search tables, views, functions, or collections
- `describe_table` — Inspect columns, data types, primary/foreign keys, indexes, and DDL
- `table_stats` — Fetch estimated row count, column count, keys, and index summary for query planning
- `sample_table_rows` — Sample rows with long-cell truncation and automatic + custom PII masking (`password`, `token`, `email`, `phone`, etc.)
- `run_read_query` — Execute read-only SQL or NoSQL JSON queries under lexer-backed read-only enforcement
- `run_write_query` — Execute opt-in write/DDL queries governed by tiered write policies and desktop approval
- `explain_query` — Analyze query execution plans to diagnose slow queries
- `get_server_health` — Inspect active/slow queries, connection stats, cache hit ratio, and largest tables

## Build from Source

Requires **Rust stable**. Platform prerequisites:

- **macOS**: Xcode + Metal toolchain for precompiled shaders (`xcodebuild -downloadComponent metalToolchain` if `xcrun metal --version` fails). Automatically falls back to runtime Metal shaders when only Command Line Tools are installed (or pass `--features runtime-shaders`).
- **Windows**: MSVC toolchain (Visual Studio Build Tools)
- **Linux** (Debian/Ubuntu):

```sh
sudo apt install libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  wayland-protocols libfontconfig1-dev libfreetype6-dev libssl-dev pkg-config
```

Clone and run:

```sh
git clone https://github.com/tyuan511/VeloDB.git
cd VeloDB
cargo run --locked --bin velodb
```

## License

VeloDB is licensed under the [MIT License](LICENSE).
