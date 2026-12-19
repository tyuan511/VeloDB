<p align="center">
  <img src="assets/app_icon_256.png" width="96" height="96" alt="VeloDB App Icon">
</p>

<h1 align="center">VeloDB</h1>
<p align="center"><strong>Native cross-platform database GUI &amp; SQL client built with Rust and GPUI — 15 built-in pure-Rust drivers &amp; native MCP server</strong></p>
<p align="center">
  <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a>
</p>
<p align="center">
  <a href="https://velodb.fastvibe.dev">Website</a> ·
  <a href="https://github.com/tyuan511/VeloDB/releases/latest">Download (macOS / Windows / Linux)</a> ·
  <a href="#supported-databases-15-built-in-pure-rust-drivers">15 Databases</a> ·
  <a href="#mcp-server-for-ai-agents">MCP Setup</a> ·
  <a href="#build-from-source">Build from Source</a>
</p>

**VeloDB** is a fast, lightweight, GPU-accelerated desktop database client and SQL workbench for **macOS, Windows, and Linux**, written in **Rust** with **GPUI** — no Electron, no JVM, ~14 MB download, and a ~22 MB app heap at idle.

Navigate relational data via foreign-key links, inspect nested JSONB trees, preview staged transactional SQL before committing, compare schemas with Schema Diff, visualize ER diagrams, or share your saved connections directly with AI coding agents via the built-in **Model Context Protocol (MCP)** server.

![VeloDB data browser showing PostgreSQL objects on the left, the orders table in the center, and the JSONB cell inspector on the right](docs/screenshots/data-browser.png)

*VeloDB native window connected to a local PostgreSQL (`velodb_demo`) `orders` table, featuring foreign-key jump links, status badges, and the right-hand JSONB inspector.*

## Why VeloDB

- **15 databases, zero driver downloads** — PostgreSQL, MySQL, MariaDB, SQL Server, CockroachDB, Supabase, SQLite, ClickHouse, MongoDB, Redis, Valkey, Elasticsearch, OpenSearch, Neo4j, and Apache Cassandra compiled directly into a single pure-Rust binary.
- **Native speed & tiny footprint** — GPU-rendered GPUI interface, ~14 MB installer, ~22 MB idle app heap, and 0.0% idle CPU (85–105 MB total footprint on a Retina Mac, about half of it the window's GPU pixel buffers — reproduce with `scripts/bench/memory.sh`). No Chromium or JRE overhead.
- **Built-in MCP server for AI agents** — Expose saved database connections to **Claude Desktop, Cursor, Codex, Claude Code, Windsurf, and Zed** over stdio with read-only guards and automatic PII masking (`sample_table_rows`).
- **One-click migration** — Import existing connections from **TablePlus, DBeaver, DataGrip / JetBrains IDEs, Navicat, MySQL Workbench, pgAdmin 4, Sequel Ace, and Sequel Pro**.

## Quick Start

1. Download the latest build from [GitHub Releases](https://github.com/tyuan511/VeloDB/releases/latest):
   - **macOS (Apple Silicon)**: `*-macos-arm64.dmg` — open and drag VeloDB to `Applications`
   - **macOS (Intel)**: `*-macos-x86_64.dmg`
   - **Windows (x64)**: `*-windows-x86_64.zip` — extract and run `velodb.exe`
   - **Linux (x64)**: `*-linux-x86_64.tar.gz` — extract and run `velodb`
2. Open **New Connection**, browse by category or search by name/alias (such as `mssql` or `atlas`), enter credentials, and click **Test Connection** or **Save & Connect**. For SQLite, pick an existing `.db` / `.sqlite` file directly.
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
      <td>Staged grid editing, DDL &amp; structure editor, Schema Diff, ER diagram, EXPLAIN, live session monitor, SSH tunnel</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/mysql.svg" width="24" height="24" alt="MySQL"></td>
      <td><strong>MySQL</strong></td>
      <td>Relational</td>
      <td>Staged grid editing, DDL &amp; structure editor, Schema Diff, EXPLAIN, import/export, SSH tunnel</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/mariadb.png" width="24" height="24" alt="MariaDB"></td>
      <td><strong>MariaDB</strong></td>
      <td>Relational</td>
      <td>Staged grid editing, DDL &amp; structure editor, Schema Diff, EXPLAIN, import/export, SSH tunnel</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/sqlserver.svg" width="24" height="24" alt="Microsoft SQL Server"></td>
      <td><strong>Microsoft SQL Server</strong></td>
      <td>Relational</td>
      <td>Object browser, paginated filtering, T-SQL &amp; DDL execution, Schema Diff, cross-table search</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/cockroachdb.png" width="24" height="24" alt="CockroachDB"></td>
      <td><strong>CockroachDB</strong></td>
      <td>Relational</td>
      <td>Staged grid editing, DDL, Schema Diff, EXPLAIN, cross-table search</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/supabase.svg" width="24" height="24" alt="Supabase"></td>
      <td><strong>Supabase (Postgres)</strong></td>
      <td>Relational</td>
      <td>Staged grid editing, DDL, Schema Diff, EXPLAIN, live session monitor</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/sqlite.gif" width="24" height="24" alt="SQLite"></td>
      <td><strong>SQLite</strong></td>
      <td>Embedded</td>
      <td>Direct local file access, staged grid editing, DDL, EXPLAIN, import/export</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/clickhouse.svg" width="24" height="24" alt="ClickHouse"></td>
      <td><strong>ClickHouse</strong></td>
      <td>Analytics / OLAP</td>
      <td>Object browser, DDL &amp; write SQL execution, server monitoring, cross-table search</td>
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
      <td>Colon-delimited namespace tree, plain-text CLI, type &amp; SCAN MATCH filters, inline TTL/value editing, atomic save, monitor</td>
    </tr>
    <tr>
      <td align="center"><img src="assets/databases/valkey.png" width="24" height="24" alt="Valkey"></td>
      <td><strong>Valkey</strong></td>
      <td>Key-Value</td>
      <td>Colon-delimited namespace tree, plain-text CLI, type filter, inline TTL/value editing, atomic save, monitor</td>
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
| Connection Management | Color-code and tag dev, staging, and production environments. Sync connections and preferences across devices via S3-compatible storage or WebDAV. |
| Data Exploration | Search and pin tables in the sidebar, sort columns, filter with `WHERE` autocomplete, and jump across foreign-key relationships in one click. |
| Complex Field Inspection | Format, validate, and browse JSON/JSONB as an interactive tree in the side inspector, or switch to the vertical Row Form for wide tables. |
| Safe Data Editing | Edit, insert, or delete rows inline. Changes collect in a staging bar so you can inspect the exact transactional SQL before committing or discarding. |
| Schema, ER & Diff | Inspect columns, indexes, constraints, and `CREATE TABLE` DDL alongside data; explore interactive ER diagrams and run full-database Schema Diff. |
| Live Database Monitoring | Monitor PostgreSQL active sessions (PID, state, duration, SQL), cancel queries, and track connection counts, cache hit ratio, and table storage rankings. |

> [!TIP]
> Press **⌘K** (`Ctrl+K`) to open the Command Palette to jump to tables, switch connections/databases, create queries, or open server monitoring.

## Engine-Tailored Views (PostgreSQL · MongoDB · Redis)

VeloDB adapts its browsing and editing experience to each engine: relational databases get foreign-key navigation, live metrics, and query plans; MongoDB gets auto-inferred tables and document cards; Redis and Valkey get hierarchical namespace trees with structured value and TTL editors.

| PostgreSQL Live Monitor | MongoDB Document Card View |
| --- | --- |
| [![PostgreSQL live monitor showing active connections, cache hit ratio, sessions, and table storage](docs/screenshots/pg-monitor.png)](docs/screenshots/pg-monitor.png) | [![MongoDB document card view showing nested arrays and objects in the orders collection](docs/screenshots/mongodb-documents.png)](docs/screenshots/mongodb-documents.png) |
| Live polling of `pg_stat_activity` and `pg_stat_database` for connections, cache hit rate, and table/index storage size. | Switch to Document view to inspect nested `items` arrays and `shipping` objects with inline editing and JSON copy. |

| MongoDB Auto-Inferred Table View | Redis Namespace Tree & Hash Editor |
| --- | --- |
| [![MongoDB table view showing inferred column types and array fields in the users collection](docs/screenshots/mongodb-table.png)](docs/screenshots/mongodb-table.png) | [![Redis keyspace browser showing colon-delimited namespace tree and Hash field editor](docs/screenshots/redis-browser.png)](docs/screenshots/redis-browser.png) |
| Automatically infers column types (`Number` / `String` / `Array`) with `FILTER` support and color-coded status tags. | Collapses keys by colon prefix (`product` / `session` / `user:profile`) with inline Hash field and TTL editing. |

## SQL Workbench & Query Plan Analyzer

The SQL editor offers database-aware LSP autocompletion (table names, lazy-loaded columns, alias resolution, and `JOIN ON` foreign-key hints), query history, reusable snippets, column summary statistics, and Markdown/TSV/JSONL/CSV export. Click **EXPLAIN** to inspect execution plans visually.

| Query Results | Visual EXPLAIN Plan |
| --- | --- |
| [![SQL editor and query results aggregating order items by product category](docs/screenshots/sql-workbench.png)](docs/screenshots/sql-workbench.png) | [![PostgreSQL EXPLAIN plan showing Sort, Aggregate, Gather Merge, Hash Join, and Seq Scan operators](docs/screenshots/query-plan.png)](docs/screenshots/query-plan.png) |
| Joins `order_items` and `products` to summarize order lines, units sold, and revenue by category. | Visualizes operator trees, actual rows, timing shares, cache hits, and full-table scan (`Seq Scan`) index hints. |

## MCP Server for AI Agents

VeloDB includes a native **Model Context Protocol (MCP)** stdio server so AI assistants (**Claude Desktop, Cursor, Codex, Claude Code, Windsurf, Zed**) can safely query and inspect your saved connections without keeping the VeloDB GUI open.

Open **Preferences → MCP Server → Client Setup**, select your AI client, and copy the generated configuration.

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

On Windows, point `command` to `velodb.exe`; on Linux, point it to the extracted `velodb` binary. Toggle read-only mode or allowed connections anytime under **Preferences → MCP Server → Access & Tools**.

### Available MCP Tools

- `list_connections` — List connections authorized for AI agent access
- `list_databases` — Discover databases available on a connection
- `connect_database` — Bind the MCP session to a specific `connection_id` and `database`
- `list_schemas` / `search_objects` — Browse schemas and search tables, views, or collections
- `describe_table` — Inspect columns, data types, primary/foreign keys, and indexes
- `sample_table_rows` — Sample rows with automatic PII masking (`password`, `token`, `email`, `phone`)
- `run_read_query` — Execute read-only queries safely under read-only enforcement
- `explain_query` — Analyze query execution plans to diagnose slow queries
- `get_server_health` — Inspect active/slow queries, connection health, and cache hit ratio

The standalone `velodb-mcp` binary supports the same workflow (remove any legacy `--connection` flag to enable multi-connection mode).

## Build from Source

Requires **Rust stable**. Platform prerequisites:

- **macOS**: Xcode + Metal toolchain (`xcodebuild -downloadComponent metalToolchain` if `xcrun metal --version` fails). Use `--features runtime-shaders` as a fallback when the Metal compiler is unavailable; it shifts shader compilation back to launch.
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
