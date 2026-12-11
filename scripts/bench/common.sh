#!/usr/bin/env bash
set -euo pipefail

BENCH_ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BENCH_OUT_DIR="${BENCH_OUT_DIR:-$BENCH_ROOT_DIR/target/bench}"
mkdir -p "$BENCH_OUT_DIR"

resolve_release_bin() {
  local override="${BENCH_VELODECK_BIN:-${BENCH_VELODB_BIN:-}}"
  if [[ -n "$override" ]]; then
    if [[ ! -f "$override" || ! -x "$override" ]]; then
      echo "BENCH_VELODECK_BIN is not an executable file: $override" >&2
      return 1
    fi
    printf '%s\n' "$override"
    return
  fi
  local bin_path="$BENCH_ROOT_DIR/target/release/velodeck"
  if [[ ! -x "$bin_path" ]]; then
    echo "Building release binary (velodeck)..." >&2
    (cd "$BENCH_ROOT_DIR" && cargo build --release --bin velodeck --bin velodeck-mcp)
  fi
  echo "$bin_path"
}

prepare_bench_config_dir() {
  local dir="$1"
  local default_limit="${2:-100}"
  mkdir -p "$dir"
  cat > "$dir/settings.json" <<EOF
{
  "auto_check_updates": false,
  "language": "en",
  "theme": "dark",
  "default_limit": $default_limit,
  "mcp_enabled": false
}
EOF
  echo "[]" > "$dir/connections.json"
}

has_gui_session() {
  if [[ "$(uname -s)" == "Darwin" ]]; then
    local mgr
    mgr="$(launchctl managername 2>/dev/null || true)"
    [[ "$mgr" == "Aqua" ]]
  else
    [[ -n "${DISPLAY:-}" || -n "${WAYLAND_DISPLAY:-}" ]]
  fi
}

create_bench_sqlite_db() {
  local db_path="$1"
  local order_rows="${2:-100000}"
  local user_rows="${3:-10000}"
  python3 - "$db_path" "$order_rows" "$user_rows" <<'PY'
import os, sqlite3, sys

db_path = sys.argv[1]
order_rows = int(sys.argv[2])
user_rows = int(sys.argv[3])

if os.path.exists(db_path):
    conn = sqlite3.connect(db_path)
    try:
        cnt = conn.execute("SELECT COUNT(*) FROM orders").fetchone()[0]
        if cnt == order_rows:
            sys.exit(0)
    except Exception:
        pass
    finally:
        conn.close()
    os.remove(db_path)

conn = sqlite3.connect(db_path)
conn.executescript("""
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    email TEXT NOT NULL,
    tier TEXT NOT NULL,
    country TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL,
    category TEXT NOT NULL,
    status TEXT NOT NULL,
    amount REAL NOT NULL,
    currency TEXT NOT NULL,
    region TEXT NOT NULL,
    created_at TEXT NOT NULL,
    notes TEXT,
    payload TEXT NOT NULL
);
""")

categories = ["electronics", "books", "apparel", "home", "sports", "cloud"]
statuses = ["paid", "pending", "shipped", "refunded"]
tiers = ["free", "pro", "team", "enterprise"]
countries = ["US", "CN", "JP", "DE", "GB", "SG"]

with conn:
    conn.executemany(
        "INSERT INTO users (id, name, email, tier, country, created_at) VALUES (?, ?, ?, ?, ?, ?)",
        (
            (
                i,
                f"User {i}",
                f"user{i}@example.com",
                tiers[i % 4],
                countries[i % 6],
                "2026-01-15 08:30:00",
            )
            for i in range(1, user_rows + 1)
        ),
    )
    conn.executemany(
        "INSERT INTO orders (id, user_id, category, status, amount, currency, region, created_at, notes, payload) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        (
            (
                i,
                (i * 37) % user_rows + 1,
                categories[i % 6],
                statuses[i % 4],
                round(((i * 7919) % 100000) / 100.0 + 1.0, 2),
                "USD",
                countries[i % 6],
                "2026-12-04 10:15:30",
                None if i % 5 == 0 else f"order note #{i}",
                f'{{"sku":"SKU-{i % 5000:06d}","qty":{(i % 7) + 1},"vip":{str(i % 9 == 0).lower()}}}',
            )
            for i in range(1, order_rows + 1)
        ),
    )

conn.executescript("""
CREATE INDEX idx_orders_user_id ON orders(user_id);
CREATE INDEX idx_orders_status_amount ON orders(status, amount);
CREATE INDEX idx_orders_category ON orders(category);
ANALYZE;
""")
conn.close()
PY
}
