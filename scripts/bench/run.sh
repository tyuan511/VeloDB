#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$SCRIPT_DIR/common.sh"

QUICK=0
SKIP_GUI=0
RELEASE_LTO=0
COMPARE_JSON=""
SAVE_BASELINE=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --quick)
      QUICK=1
      shift
      ;;
    --skip-gui)
      SKIP_GUI=1
      shift
      ;;
    --release-lto)
      RELEASE_LTO=1
      shift
      ;;
    --compare)
      COMPARE_JSON="$2"
      shift 2
      ;;
    --save-baseline)
      SAVE_BASELINE="$2"
      shift 2
      ;;
    -h|--help)
      cat <<EOF
Usage: ./scripts/bench/run.sh [options]
  --quick                  Run scaled-down iterations for a fast smoke check
  --skip-gui               Skip GUI window benchmarks (startup/idle/grid scroll)
  --release-lto            Build GUI binaries with [profile.release] (thin LTO, stripped)
  --compare <file.json>    Compare results against a saved baseline report.json
  --save-baseline <path>   Copy generated report.json to <path>
EOF
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 1
      ;;
  esac
done

cd "$BENCH_ROOT_DIR"

echo "==> Building binaries & benchmark harness..."
if [[ "$RELEASE_LTO" -eq 1 ]]; then
  cargo build --release --bin velodeck --bin velodeck-mcp
else
  cargo build --profile bench --bin velodeck --bin velodeck-mcp
fi
cargo bench --bench velodeck_bench --no-run

META_JSON="$BENCH_OUT_DIR/meta.json"
STARTUP_JSON="$BENCH_OUT_DIR/startup.json"
MEMORY_JSON="$BENCH_OUT_DIR/memory.json"
GRID_JSON="$BENCH_OUT_DIR/grid.json"
RUST_JSON="$BENCH_OUT_DIR/rust_bench.json"
REPORT_MD="$BENCH_OUT_DIR/report.md"
REPORT_JSON="$BENCH_OUT_DIR/report.json"
DOCS_MD="$BENCH_ROOT_DIR/docs/benchmarks/latest.md"

python3 - "$BENCH_ROOT_DIR" "$META_JSON" <<'PY'
import json, os, platform, subprocess, sys

root, out = sys.argv[1:3]

def cmd(args):
    try:
        return subprocess.check_output(args, cwd=root, text=True).strip()
    except Exception:
        return "unknown"

if platform.system() == "Darwin":
    cpu = cmd(["sysctl", "-n", "machdep.cpu.brand_string"])
    cores = cmd(["sysctl", "-n", "hw.ncpu"])
    mem_bytes = int(cmd(["sysctl", "-n", "hw.memsize"]) or 0)
    os_str = f"macOS {cmd(['sw_vers', '-productVersion'])} ({cmd(['sw_vers', '-buildVersion'])})"
else:
    cpu = platform.processor() or "unknown"
    cores = str(os.cpu_count() or 0)
    mem_bytes = 0
    try:
        with open("/proc/meminfo") as f:
            for line in f:
                if line.startswith("MemTotal:"):
                    mem_bytes = int(line.split()[1]) * 1024
                    break
    except Exception:
        pass
    os_str = f"{platform.system()} {platform.release()}"

velodeck_bin = os.path.join(root, "target/release/velodeck")
mcp_bin = os.path.join(root, "target/release/velodeck-mcp")

meta = {
    "git_commit": cmd(["git", "rev-parse", "--short", "HEAD"]),
    "git_branch": cmd(["git", "rev-parse", "--abbrev-ref", "HEAD"]),
    "cpu": cpu,
    "cores": int(cores) if cores.isdigit() else cores,
    "ram_gb": round(mem_bytes / (1024 ** 3), 1) if mem_bytes else None,
    "os": os_str,
    "arch": platform.machine(),
    "rustc": cmd(["rustc", "--version"]),
    "velodeck_bin_mb": round(os.path.getsize(velodeck_bin) / (1024 * 1024), 2) if os.path.exists(velodeck_bin) else None,
    "velodeck_mcp_bin_mb": round(os.path.getsize(mcp_bin) / (1024 * 1024), 2) if os.path.exists(mcp_bin) else None,
}
with open(out, "w") as f:
    json.dump(meta, f, indent=2)
PY

if [[ "$SKIP_GUI" -eq 1 ]]; then
  echo "==> Skipping GUI benchmarks (--skip-gui)"
  for p in "$STARTUP_JSON" "$MEMORY_JSON" "$GRID_JSON"; do
    echo '{"skipped": true, "reason": "skipped via --skip-gui"}' > "$p"
  done
else
  if [[ "$QUICK" -eq 1 ]]; then
    export BENCH_STARTUP_RUNS=2
    export BENCH_MEMORY_SAMPLE_SECS=2
    export BENCH_GRID_LIMIT=25000
    export BENCH_SCROLL_STEPS=60
  fi
  echo "==> [1/4] Startup benchmark"
  "$SCRIPT_DIR/startup.sh" "$STARTUP_JSON"
  echo "==> [2/4] Idle memory & CPU benchmark"
  "$SCRIPT_DIR/memory.sh" "$MEMORY_JSON"
  echo "==> [3/4] Large grid load & virtual scroll benchmark"
  "$SCRIPT_DIR/grid.sh" "$GRID_JSON"
fi

echo "==> [4/4] Rust core engine benchmarks"
RUST_ARGS=(--json "$RUST_JSON")
if [[ "$QUICK" -eq 1 ]]; then
  RUST_ARGS+=(--quick)
fi
cargo bench --bench velodeck_bench -- "${RUST_ARGS[@]}"

REPORT_ARGS=(
  --meta "$META_JSON"
  --startup "$STARTUP_JSON"
  --memory "$MEMORY_JSON"
  --grid "$GRID_JSON"
  --rust "$RUST_JSON"
  --out-md "$REPORT_MD"
  --out-json "$REPORT_JSON"
  --docs-md "$DOCS_MD"
)
if [[ -n "$COMPARE_JSON" ]]; then
  REPORT_ARGS+=(--compare "$COMPARE_JSON")
fi

python3 "$SCRIPT_DIR/report.py" "${REPORT_ARGS[@]}"

if [[ -n "$SAVE_BASELINE" ]]; then
  mkdir -p "$(dirname "$SAVE_BASELINE")"
  cp "$REPORT_JSON" "$SAVE_BASELINE"
  echo "Saved baseline JSON to $SAVE_BASELINE"
fi

echo "==> Done! Report: $REPORT_MD (and $DOCS_MD)"
