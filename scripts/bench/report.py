#!/usr/bin/env python3
"""Aggregate VeloDB benchmark JSON outputs into Markdown + baseline JSON."""
import argparse
import json
import os
import sys
from datetime import datetime, timezone


def load_json(path):
    if path and os.path.exists(path):
        with open(path, "r", encoding="utf-8") as f:
            return json.load(f)
    return None


def fmt_throughput(val, label):
    if val is None or not label:
        return "-"
    if val >= 1_000_000:
        return f"{val / 1_000_000:.2f}M {label}"
    if val >= 1_000:
        return f"{val / 1_000:.1f}K {label}"
    return f"{val:.1f} {label}"


def fmt_mem(b):
    if b is None:
        return "-"
    return f"{b / (1024 * 1024):.2f} MB"


def fmt_delta(cur, base, lower_is_better=True):
    if cur is None or base is None or base == 0:
        return "-"
    pct = ((cur - base) / base) * 100.0
    sign = "+" if pct >= 0 else ""
    if abs(pct) < 3.0:
        tag = "="
    elif (pct < 0 and lower_is_better) or (pct > 0 and not lower_is_better):
        tag = "faster" if lower_is_better else "higher"
    else:
        tag = "REGRESSION" if pct > 15.0 or (not lower_is_better and pct < -15.0) else "slower"
    return f"{sign}{pct:.1f}% ({tag})"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--meta", required=True)
    ap.add_argument("--startup")
    ap.add_argument("--memory")
    ap.add_argument("--grid")
    ap.add_argument("--rust")
    ap.add_argument("--out-md", required=True)
    ap.add_argument("--out-json", required=True)
    ap.add_argument("--docs-md")
    ap.add_argument("--compare")
    args = ap.parse_args()

    meta = load_json(args.meta) or {}
    startup = load_json(args.startup)
    memory = load_json(args.memory)
    grid = load_json(args.grid)
    rust = load_json(args.rust)
    baseline = load_json(args.compare)

    combined = {
        "generated_at_utc": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "meta": meta,
        "startup": startup,
        "memory": memory,
        "grid_scroll": grid,
        "rust_bench": rust,
    }

    os.makedirs(os.path.dirname(args.out_json), exist_ok=True)
    with open(args.out_json, "w", encoding="utf-8") as f:
        json.dump(combined, f, indent=2)

    base_rust_map = {}
    if baseline and baseline.get("rust_bench"):
        for r in baseline["rust_bench"].get("results", []):
            base_rust_map[r["name"]] = r

    lines = []
    lines.append("# VeloDB Benchmark Report")
    lines.append("")
    lines.append(f"- **Generated (UTC)**: `{combined['generated_at_utc']}`")
    lines.append(f"- **Commit / Branch**: `{meta.get('git_commit', 'unknown')}` (`{meta.get('git_branch', 'unknown')}`)")
    lines.append(f"- **Machine**: {meta.get('cpu', 'unknown')} · {meta.get('cores', '?')} cores · {meta.get('ram_gb', '?')} GB RAM · {meta.get('os', 'unknown')} ({meta.get('arch', 'unknown')})")
    lines.append(f"- **Rust Toolchain**: `{meta.get('rustc', 'unknown')}`")
    if meta.get("velodb_bin_mb") is not None:
        mcp_mb = meta.get("velodb_mcp_bin_mb")
        mcp_part = f" · `velodb-mcp`: **{mcp_mb:.2f} MB**" if mcp_mb is not None else ""
        lines.append(f"- **Release Binary Size**: `velodb`: **{meta['velodb_bin_mb']:.2f} MB**{mcp_part}")
    lines.append("")

    # Executive Summary
    lines.append("## Summary")
    lines.append("")
    lines.append("| Dimension | Metric | Measured | Notes |")
    lines.append("| --- | --- | --- | --- |")
    if startup and not startup.get("skipped"):
        lines.append(
            f"| Startup | First GPUI Frame (warm median) | **{startup['first_frame_ms']['median']:.1f} ms** | "
            f"p95 {startup['first_frame_ms']['p95']:.1f} ms · wall {startup['process_wall_ms']['median']:.1f} ms ({startup['runs']} runs) |"
        )
    elif startup:
        lines.append(f"| Startup | GUI First Frame | skipped | {startup.get('reason', '')} |")

    if memory and not memory.get("skipped"):
        fp = memory.get("idle_phys_footprint_mb")
        fp_s = f" · phys footprint {fp:.1f} MB" if fp is not None else ""
        lines.append(
            f"| Memory & CPU (Idle) | Resident Memory (RSS avg) | **{memory['idle_rss_mb_avg']:.1f} MB** | "
            f"max {memory['idle_rss_mb_max']:.1f} MB{fp_s} · idle CPU {memory['idle_cpu_pct_avg']:.2f}% |"
        )
    elif memory:
        lines.append(f"| Memory & CPU (Idle) | Idle Footprint | skipped | {memory.get('reason', '')} |")

    if grid and not grid.get("skipped"):
        lines.append(
            f"| Large Grid (GUI) | Load {grid['rows_loaded']:,} rows & Scroll | **{grid['table_load_ms']:.1f} ms** load · **{grid['avg_fps']:.1f} FPS** | "
            f"frame p50 {grid['p50_frame_ms']:.2f} ms / p95 {grid['p95_frame_ms']:.2f} ms · peak RSS {grid.get('active_rss_mb_peak', 0.0):.1f} MB |"
        )
    elif grid:
        lines.append(f"| Large Grid (GUI) | Virtual Scroll | skipped | {grid.get('reason', '')} |")

    if rust and rust.get("results"):
        by_name = {r["name"]: r for r in rust["results"]}
        for k, label in [
            ("row_store_build_100k_x16", "RowStore 100k × 16"),
            ("sqlite_page_bulk_50k", "SQLite 50k Page Load"),
            ("sqlite_aggregate_100k", "SQLite 100k Aggregate"),
            ("grid_search_100k_x16_ascii", "Grid Search 1.6M cells"),
            ("grid_sort_numeric_100k", "Grid Sort 100k rows"),
        ]:
            if k in by_name:
                r = by_name[k]
                tp = fmt_throughput(r.get("throughput_value"), r.get("throughput_label"))
                mem = fmt_mem(r.get("memory_bytes"))
                extra = f" · {mem}" if mem != "-" else ""
                lines.append(f"| Core Engine | `{k}` | **{r['median_ms']:.2f} ms** | {tp}{extra} |")
    lines.append("")

    # 1. Startup
    lines.append("## 1. Startup Performance")
    lines.append("")
    if startup and not startup.get("skipped"):
        lines.append("| Stage | Min (ms) | Median (ms) | Mean (ms) | P95 (ms) | Max (ms) |")
        lines.append("| --- | ---: | ---: | ---: | ---: | ---: |")
        for key, title in [
            ("runtime_init_ms", "Tokio + GPUI Init"),
            ("window_create_ms", "Window + App Construction"),
            ("first_frame_ms", "First GPUI Frame Rendered"),
            ("process_wall_ms", "Total Process Wall Time"),
        ]:
            s = startup[key]
            lines.append(f"| {title} | {s['min']:.2f} | **{s['median']:.2f}** | {s['mean']:.2f} | {s['p95']:.2f} | {s['max']:.2f} |")
        if stages := startup.get("startup_stages_ms"):
            lines += ["", "| Milestone | Median since main (ms) |", "| --- | ---: |"]
            for name, stats in stages.items():
                lines.append(f"| `{name}` | {stats['median']:.2f} |")
    else:
        lines.append(f"_Skipped: {(startup or {}).get('reason', 'not run')}_")
    lines.append("")

    # 2. Memory & CPU
    lines.append("## 2. Process Memory & CPU Footprint")
    lines.append("")
    if memory and not memory.get("skipped"):
        lines.append("| State | RSS Avg (MB) | RSS Peak (MB) | Physical Footprint (MB) | CPU Avg (%) | CPU Max (%) | Threads |")
        lines.append("| --- | ---: | ---: | ---: | ---: | ---: | ---: |")
        fp_idle = f"{memory['idle_phys_footprint_mb']:.1f}" if memory.get("idle_phys_footprint_mb") is not None else "-"
        th_idle = f"{memory['thread_count_avg']:.0f}" if memory.get("thread_count_avg") is not None else "-"
        lines.append(
            f"| Idle Workspace ({memory['sample_seconds']}s) | {memory['idle_rss_mb_avg']:.1f} | {memory['idle_rss_mb_max']:.1f} | {fp_idle} | {memory['idle_cpu_pct_avg']:.2f}% | {memory['idle_cpu_pct_max']:.2f}% | {th_idle} |"
        )
        if memory.get("idle_app_heap_mb") is not None and memory.get("idle_gpu_surfaces_mb") is not None:
            lines.append("")
            lines.append(
                f"- **Idle footprint split**: app heap **{memory['idle_app_heap_mb']:.1f} MB** · "
                f"window/GPU pixel buffers **{memory['idle_gpu_surfaces_mb']:.1f} MB** "
                f"(scales with window size × display scale; the README memory claim refers to the app heap)"
            )
        if grid and not grid.get("skipped"):
            fp_act = f"{grid['active_phys_footprint_mb']:.1f}" if grid.get("active_phys_footprint_mb") is not None else "-"
            rss_avg = f"{grid['active_rss_mb_avg']:.1f}" if grid.get("active_rss_mb_avg") is not None else "-"
            rss_pk = f"{grid['active_rss_mb_peak']:.1f}" if grid.get("active_rss_mb_peak") is not None else "-"
            cpu_avg = f"{grid['active_cpu_pct_avg']:.2f}%" if grid.get("active_cpu_pct_avg") is not None else "-"
            cpu_max = f"{grid['active_cpu_pct_max']:.2f}%" if grid.get("active_cpu_pct_max") is not None else "-"
            lines.append(
                f"| Active Big Grid ({grid['rows_loaded']:,} rows scrolling) | {rss_avg} | {rss_pk} | {fp_act} | {cpu_avg} | {cpu_max} | - |"
            )
    else:
        lines.append(f"_Skipped: {(memory or {}).get('reason', 'not run')}_")
    lines.append("")

    # 3. GUI Large Grid Load & Scroll
    lines.append("## 3. Large DataGrid GUI Loading & Virtual Scrolling")
    lines.append("")
    if grid and not grid.get("skipped"):
        lines.append(f"- **Dataset**: SQLite `orders` (`{grid['rows_loaded']:,}` rows × `{grid['col_count']}` cols, RowStore heap `{fmt_mem(grid['row_store_heap_bytes'])}`)")
        lines.append(f"- **Connect + Open**: `{grid['connect_ms']:.1f} ms` connect · `{grid['table_load_ms']:.1f} ms` end-to-end table load (`query_elapsed_ms={grid['query_elapsed_ms']:.1f} ms`)")
        lines.append(
            f"- **Scroll Frame Times ({grid['frames']} frames)**: p50 **{grid['p50_frame_ms']:.2f} ms** · "
            f"mean **{grid['mean_frame_ms']:.2f} ms** · p95 **{grid['p95_frame_ms']:.2f} ms** · "
            f"p99 **{grid['p99_frame_ms']:.2f} ms** · max **{grid['max_frame_ms']:.2f} ms** · "
            f"avg **{grid['avg_fps']:.1f} FPS**"
        )
        lines.append(
            f"- **Frame Budget Misses**: `> 8.33 ms (120Hz)`: **{grid['frames_over_8_33ms']}** / {grid['frames']} · "
            f"`> 16.67 ms (60Hz)`: **{grid['frames_over_16_67ms']}** / {grid['frames']}"
        )
    else:
        lines.append(f"_Skipped: {(grid or {}).get('reason', 'not run')}_")
    lines.append("")

    # 4. Rust Core Benchmarks grouped by category
    category_titles = [
        ("startup_config", "4. Startup & Config Subsystem"),
        ("memory_rowstore", "5. RowStore Memory & Scan Throughput"),
        ("data_loading", "6. Data Loading, Import & Export Speed"),
        ("sql_execution", "7. SQL Execution, Workbench, Highlighter & LSP"),
        ("large_grid", "8. Large DataGrid Virtualization, Search & Sort Kernels"),
    ]
    results = (rust or {}).get("results", [])
    for cat_key, cat_title in category_titles:
        cat_rows = [r for r in results if r["category"] == cat_key]
        if not cat_rows:
            continue
        lines.append(f"## {cat_title}")
        lines.append("")
        if base_rust_map:
            lines.append("| Benchmark | Median (ms) | P95 (ms) | Min (ms) | Throughput | Memory | Note | vs Baseline |")
            lines.append("| --- | ---: | ---: | ---: | ---: | ---: | --- | --- |")
        else:
            lines.append("| Benchmark | Median (ms) | P95 (ms) | Min (ms) | Throughput | Memory | Note |")
            lines.append("| --- | ---: | ---: | ---: | ---: | ---: | --- |")
        for r in cat_rows:
            tp = fmt_throughput(r.get("throughput_value"), r.get("throughput_label"))
            mem = fmt_mem(r.get("memory_bytes"))
            note = r.get("note") or "-"
            if base_rust_map:
                b = base_rust_map.get(r["name"])
                delta = fmt_delta(r["median_ms"], b["median_ms"] if b else None, lower_is_better=True)
                lines.append(
                    f"| `{r['name']}` | **{r['median_ms']:.3f}** | {r['p95_ms']:.3f} | {r['min_ms']:.3f} | {tp} | {mem} | {note} | {delta} |"
                )
            else:
                lines.append(
                    f"| `{r['name']}` | **{r['median_ms']:.3f}** | {r['p95_ms']:.3f} | {r['min_ms']:.3f} | {tp} | {mem} | {note} |"
                )
        lines.append("")

    lines.append("## Reproduce")
    lines.append("")
    lines.append("```bash")
    lines.append("./scripts/bench/run.sh")
    lines.append("```")
    lines.append("")

    md_text = "\n".join(lines)
    os.makedirs(os.path.dirname(args.out_md), exist_ok=True)
    with open(args.out_md, "w", encoding="utf-8") as f:
        f.write(md_text)
    if args.docs_md:
        os.makedirs(os.path.dirname(args.docs_md), exist_ok=True)
        with open(args.docs_md, "w", encoding="utf-8") as f:
            f.write(md_text)
    print(f"Wrote Markdown report to {args.out_md}")
    if args.docs_md:
        print(f"Updated {args.docs_md}")


if __name__ == "__main__":
    main()
