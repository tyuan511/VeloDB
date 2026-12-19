#!/usr/bin/env bash
set -euo pipefail
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/common.sh"

OUT_JSON="${1:-$BENCH_OUT_DIR/memory.json}"
SAMPLE_SECS="${BENCH_MEMORY_SAMPLE_SECS:-5}"
BIN_PATH="$(resolve_release_bin)"

if ! has_gui_session; then
  python3 - "$OUT_JSON" <<'PY'
import json, sys
with open(sys.argv[1], "w") as f:
    json.dump({"skipped": True, "reason": "no GUI session available"}, f, indent=2)
PY
  echo "Skipping idle memory/CPU benchmark (no GUI session)"
  exit 0
fi

TMP_CFG="$(mktemp -d)"
trap 'rm -rf "$TMP_CFG"' EXIT
prepare_bench_config_dir "$TMP_CFG" 100

echo "Running idle memory & CPU benchmark (${SAMPLE_SECS}s sampling window)..."
python3 - "$BIN_PATH" "$TMP_CFG" "$SAMPLE_SECS" "$OUT_JSON" <<'PY'
import json, os, platform, re, shutil, signal, subprocess, sys, time

bin_path, cfg_dir, secs_str, out_json = sys.argv[1:5]
sample_secs = float(secs_str)
env = os.environ.copy()
env["VELODB_BENCH_MODE"] = "idle"
env["VELODB_CONFIG_DIR"] = cfg_dir

proc = subprocess.Popen(
    [bin_path],
    env=env,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    text=True,
)

try:
    deadline = time.time() + 20.0
    ready = False
    while time.time() < deadline:
        line = proc.stdout.readline()
        if not line:
            if proc.poll() is not None:
                break
            time.sleep(0.05)
            continue
        if "VELODB_BENCH_READY" in line:
            ready = True
            break
    if not ready:
        stderr = proc.stderr.read()
        raise RuntimeError(f"velodb idle bench did not become ready: {stderr}")

    # Let initial window animations/compositor settle
    time.sleep(2.0)

    rss_samples_mb = []
    vsz_samples_mb = []
    cpu_samples_pct = []
    thread_counts = []

    steps = max(4, int(sample_secs / 0.5))
    for _ in range(steps):
        ps_out = subprocess.check_output(
            ["ps", "-o", "rss=,vsz=,%cpu=", "-p", str(proc.pid)],
            text=True,
        ).strip()
        parts = ps_out.split()
        if len(parts) >= 3:
            rss_kb = float(parts[0])
            vsz_kb = float(parts[1])
            cpu_pct = float(parts[2])
            rss_samples_mb.append(rss_kb / 1024.0)
            vsz_samples_mb.append(vsz_kb / 1024.0)
            cpu_samples_pct.append(cpu_pct)

        if platform.system() == "Darwin":
            try:
                threads_out = subprocess.check_output(
                    ["ps", "-M", "-p", str(proc.pid)],
                    text=True,
                )
                # header + thread rows
                t_cnt = max(1, len(threads_out.strip().splitlines()) - 1)
                thread_counts.append(t_cnt)
            except Exception:
                pass
        time.sleep(0.5)

    footprint_mb = None
    # Dirty bytes by category from `footprint`, so the headline number can be split into the
    # app heap and the window's GPU pixel buffers (which scale with window size × Retina scale).
    breakdown = {}
    if platform.system() == "Darwin" and shutil.which("footprint"):
        try:
            fp_out = subprocess.check_output(
                ["footprint", str(proc.pid)],
                stderr=subprocess.STDOUT,
                text=True,
                timeout=10,
            )

            def to_mb(val, unit):
                unit = unit.upper()
                if unit == "B":
                    return val / (1024.0 * 1024.0)
                if unit == "KB":
                    return val / 1024.0
                if unit == "GB":
                    return val * 1024.0
                return val

            m = re.search(r"phys_footprint:\s*([\d.]+)\s*([KMGT]?B)", fp_out, re.IGNORECASE)
            if not m:
                m = re.search(r"Footprint:\s*([\d.]+)\s*([KMGT]?B)", fp_out, re.IGNORECASE)
            if m:
                footprint_mb = to_mb(float(m.group(1)), m.group(2))
            row = re.compile(
                r"^\s*([\d.]+)\s(B|KB|MB|GB)\s+[\d.]+\s(B|KB|MB|GB)\s+[\d.]+\s(B|KB|MB|GB)\s+\d+\s+(.+?)\s*$"
            )
            for line in fp_out.splitlines():
                rm = row.match(line)
                if rm and "B" in rm.group(3):
                    breakdown[rm.group(5).strip()] = round(to_mb(float(rm.group(1)), rm.group(2)), 1)
        except Exception:
            pass
    gpu_mb = round(
        sum(v for k, v in breakdown.items() if k.startswith("IOSurface") or k.startswith("IOAccelerator")),
        1,
    ) if breakdown else None
    heap_mb = round(
        sum(
            v
            for k, v in breakdown.items()
            if k.startswith("Malloc") or k in ("__DATA", "__DATA_DIRTY", "__DATA_CONST", "__AUTH", "__TPRO_CONST")
        ),
        1,
    ) if breakdown else None

    report = {
        "skipped": False,
        "sample_seconds": sample_secs,
        "samples": len(rss_samples_mb),
        "idle_rss_mb_avg": sum(rss_samples_mb) / len(rss_samples_mb),
        "idle_rss_mb_max": max(rss_samples_mb),
        "idle_vsz_mb_avg": sum(vsz_samples_mb) / len(vsz_samples_mb),
        "idle_phys_footprint_mb": footprint_mb,
        "idle_gpu_surfaces_mb": gpu_mb,
        "idle_app_heap_mb": heap_mb,
        "idle_footprint_breakdown_mb": breakdown,
        "idle_cpu_pct_avg": sum(cpu_samples_pct) / len(cpu_samples_pct),
        "idle_cpu_pct_max": max(cpu_samples_pct),
        "thread_count_avg": (sum(thread_counts) / len(thread_counts)) if thread_counts else None,
    }
    with open(out_json, "w") as f:
        json.dump(report, f, indent=2)
    fp_str = f" | footprint={footprint_mb:.1f} MB" if footprint_mb is not None else ""
    if heap_mb is not None and gpu_mb is not None:
        fp_str += f" (app heap {heap_mb:.1f} MB · window/GPU surfaces {gpu_mb:.1f} MB)"
    print(f"  Idle RSS={report['idle_rss_mb_avg']:.1f} MB (max {report['idle_rss_mb_max']:.1f} MB){fp_str} | CPU avg={report['idle_cpu_pct_avg']:.2f}% (max {report['idle_cpu_pct_max']:.2f}%)")
finally:
    if proc.poll() is None:
        proc.send_signal(signal.SIGTERM)
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
PY
