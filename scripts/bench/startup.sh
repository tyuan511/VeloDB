#!/usr/bin/env bash
set -euo pipefail
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/common.sh"

OUT_JSON="${1:-$BENCH_OUT_DIR/startup.json}"
RUNS="${BENCH_STARTUP_RUNS:-5}"
BIN_PATH="$(resolve_release_bin)"

if ! has_gui_session; then
  python3 - "$OUT_JSON" <<'PY'
import json, sys
with open(sys.argv[1], "w") as f:
    json.dump({"skipped": True, "reason": "no GUI session available"}, f, indent=2)
PY
  echo "Skipping GUI startup benchmark (no GUI session)"
  exit 0
fi

TMP_CFG="$(mktemp -d)"
trap 'rm -rf "$TMP_CFG"' EXIT
prepare_bench_config_dir "$TMP_CFG" 100

echo "Running startup benchmark ($RUNS measured runs, 1 warmup)..."
python3 - "$BIN_PATH" "$TMP_CFG" "$RUNS" "$OUT_JSON" <<'PY'
import json, os, subprocess, sys, time

bin_path, cfg_dir, runs_str, out_json = sys.argv[1:5]
runs = int(runs_str)
if runs < 1:
    raise ValueError("BENCH_STARTUP_RUNS must be positive")
env = os.environ.copy()
env["VELODB_BENCH_MODE"] = "startup"
env["VELODB_CONFIG_DIR"] = cfg_dir

samples = []
for i in range(runs + 1):
    t0 = time.perf_counter()
    proc = subprocess.run(
        [bin_path],
        env=env,
        capture_output=True,
        text=True,
        timeout=30,
    )
    wall_ms = (time.perf_counter() - t0) * 1000.0
    if proc.returncode != 0:
        raise RuntimeError(f"velodeck startup bench failed (rc={proc.returncode}): {proc.stderr}")
    payload = None
    for line in proc.stdout.splitlines():
        if line.startswith("VELODB_BENCH_JSON:"):
            payload = json.loads(line.split(":", 1)[1])
            break
    if payload is None:
        raise RuntimeError(f"missing VELODB_BENCH_JSON in stdout: {proc.stdout!r}")
    payload["process_wall_ms"] = wall_ms
    if i == 0:
        warmup = payload
        print(f"  [warmup] first_frame={payload['first_frame_ms']:.1f} ms | wall={wall_ms:.1f} ms")
    else:
        samples.append(payload)
        print(f"  [run {i}/{runs}] runtime={payload['runtime_init_ms']:.1f} ms | window={payload['window_create_ms']:.1f} ms | first_frame={payload['first_frame_ms']:.1f} ms | wall={wall_ms:.1f} ms")

def summarize(values):
    vals = sorted(values)
    n = len(vals)
    return {
        "min": vals[0],
        "median": vals[n // 2],
        "mean": sum(vals) / n,
        "p95": vals[((n - 1) * 95) // 100],
        "max": vals[-1],
    }

report = {
    "skipped": False,
    "runs": runs,
    "warmup_first_frame_ms": warmup["first_frame_ms"],
    **{key: summarize(s[key] for s in samples) for key in (
        "runtime_init_ms", "window_create_ms", "first_frame_ms", "process_wall_ms",
    )},
}
stages = samples[0].get("startup_stages_ms", {})
if stages:
    report["startup_stages_ms"] = {
        key: summarize(s["startup_stages_ms"][key] for s in samples)
        for key in sorted(stages, key=stages.get)
    }
    for key, stats in report["startup_stages_ms"].items():
        print(f"  [stage] {key}: {stats['median']:.1f} ms from main")
with open(out_json, "w") as f:
    json.dump(report, f, indent=2)
print(f"Startup median first_frame={report['first_frame_ms']['median']:.1f} ms, wall={report['process_wall_ms']['median']:.1f} ms")
PY
