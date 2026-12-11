#!/usr/bin/env bash
set -euo pipefail
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/common.sh"

OUT_JSON="${1:-$BENCH_OUT_DIR/grid.json}"
GRID_LIMIT="${BENCH_GRID_LIMIT:-50000}"
SCROLL_STEPS="${BENCH_SCROLL_STEPS:-120}"
DB_PATH="${BENCH_SQLITE_DB:-$BENCH_OUT_DIR/bench_orders_100k.sqlite}"
BIN_PATH="$(resolve_release_bin)"

if ! has_gui_session; then
  python3 - "$OUT_JSON" <<'PY'
import json, sys
with open(sys.argv[1], "w") as f:
    json.dump({"skipped": True, "reason": "no GUI session available"}, f, indent=2)
PY
  echo "Skipping GUI large-grid scroll benchmark (no GUI session)"
  exit 0
fi

echo "Preparing 100k-row SQLite dataset for GUI grid scroll benchmark..."
create_bench_sqlite_db "$DB_PATH" 100000 10000

TMP_CFG="$(mktemp -d)"
trap 'rm -rf "$TMP_CFG"' EXIT
prepare_bench_config_dir "$TMP_CFG" "$GRID_LIMIT"

echo "Running GUI large-table load & virtual scroll benchmark (limit=$GRID_LIMIT, steps=$SCROLL_STEPS)..."
python3 - "$BIN_PATH" "$TMP_CFG" "$DB_PATH" "$GRID_LIMIT" "$SCROLL_STEPS" "$OUT_JSON" <<'PY'
import json, os, platform, re, shutil, subprocess, sys, threading, time

bin_path, cfg_dir, db_path, limit_str, steps_str, out_json = sys.argv[1:7]
env = os.environ.copy()
env["VELODB_BENCH_MODE"] = "grid_scroll"
env["VELODB_CONFIG_DIR"] = cfg_dir
env["VELODB_BENCH_DB"] = db_path
env["VELODB_BENCH_TABLE"] = "orders"
env["VELODB_BENCH_LIMIT"] = limit_str
env["VELODB_BENCH_SCROLL_STEPS"] = steps_str

proc = subprocess.Popen(
    [bin_path],
    env=env,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    text=True,
)

rss_samples_mb = []
cpu_samples_pct = []
stop_sampler = threading.Event()

def sample_proc():
    while not stop_sampler.is_set() and proc.poll() is None:
        try:
            ps_out = subprocess.check_output(
                ["ps", "-o", "rss=,%cpu=", "-p", str(proc.pid)],
                text=True,
            ).strip()
            parts = ps_out.split()
            if len(parts) >= 2:
                rss_samples_mb.append(float(parts[0]) / 1024.0)
                cpu_samples_pct.append(float(parts[1]))
        except Exception:
            break
        time.sleep(0.15)

sampler = threading.Thread(target=sample_proc, daemon=True)
sampler.start()

payload = None
footprint_mb = None
try:
    for line in proc.stdout:
        line = line.strip()
        if line == "VELODB_BENCH_PHASE:LOADED" and platform.system() == "Darwin" and shutil.which("footprint"):
            try:
                fp_out = subprocess.check_output(
                    ["footprint", str(proc.pid)],
                    stderr=subprocess.STDOUT,
                    text=True,
                    timeout=5,
                )
                m = re.search(r"phys_footprint:\s*([\d.]+)\s*([KMG]B)", fp_out, re.IGNORECASE)
                if not m:
                    m = re.search(r"Footprint:\s*([\d.]+)\s*([KMG]B)", fp_out, re.IGNORECASE)
                if m:
                    val = float(m.group(1))
                    unit = m.group(2).upper()
                    footprint_mb = val / 1024.0 if unit == "KB" else (val * 1024.0 if unit == "GB" else val)
            except Exception:
                pass
        elif line.startswith("VELODB_BENCH_JSON:"):
            payload = json.loads(line.split(":", 1)[1])
    rc = proc.wait(timeout=60)
    stop_sampler.set()
    sampler.join(timeout=2)
    if rc != 0:
        stderr = proc.stderr.read()
        raise RuntimeError(f"velodeck grid_scroll failed (rc={rc}): {stderr}")
finally:
    stop_sampler.set()
    if proc.poll() is None:
        proc.kill()
        proc.wait()

if payload is None or "error" in payload:
    raise RuntimeError(f"grid_scroll benchmark error: {payload}")

payload["skipped"] = False
payload["active_rss_mb_peak"] = max(rss_samples_mb) if rss_samples_mb else None
payload["active_rss_mb_avg"] = (sum(rss_samples_mb) / len(rss_samples_mb)) if rss_samples_mb else None
payload["active_phys_footprint_mb"] = footprint_mb
payload["active_cpu_pct_avg"] = (sum(cpu_samples_pct) / len(cpu_samples_pct)) if cpu_samples_pct else None
payload["active_cpu_pct_max"] = max(cpu_samples_pct) if cpu_samples_pct else None

with open(out_json, "w") as f:
    json.dump(payload, f, indent=2)

print(
    f"  Loaded {payload['rows_loaded']} rows x {payload['col_count']} cols in {payload['table_load_ms']:.1f} ms "
    f"(RowStore {payload['row_store_heap_bytes'] / (1024*1024):.2f} MB)"
)
print(
    f"  Scroll ({payload['frames']} frames): p50={payload['p50_frame_ms']:.2f} ms | "
    f"p95={payload['p95_frame_ms']:.2f} ms | p99={payload['p99_frame_ms']:.2f} ms | "
    f"avg FPS={payload['avg_fps']:.1f} | peak RSS={payload['active_rss_mb_peak']:.1f} MB"
)
PY
