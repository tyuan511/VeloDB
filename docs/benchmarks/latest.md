# VeloDB Benchmark Report

- **Generated (UTC)**: `2026-12-04T16:57:36Z`
- **Commit / Branch**: `c639b3a` (`main`)
- **Machine**: Apple M4 · 10 cores · 16.0 GB RAM · macOS 27.2.1 (26B131) (arm64)
- **Rust Toolchain**: `rustc 1.99.1 (58cf8f9c3 2026-10-13)`
- **Release Binary Size**: `velodb`: **38.81 MB** · `velodb-mcp`: **19.19 MB**

## Summary

| Dimension | Metric | Measured | Notes |
| --- | --- | --- | --- |
| Startup | Cold/Warm First Frame (median) | **200.2 ms** | p95 200.5 ms · wall 222.2 ms (5 runs) |
| Memory & CPU (Idle) | Resident Memory (RSS avg) | **104.8 MB** | max 104.8 MB · phys footprint 61.0 MB · idle CPU 0.00% |
| Large Grid (GUI) | Load 50,000 rows & Scroll | **33.0 ms** load · **490.6 FPS** | frame p50 2.31 ms / p95 2.61 ms · peak RSS 153.5 MB |
| Core Engine | `row_store_build_100k_x16` | **25.80 ms** | 62.02M cells/s · 30.90 MB |
| Core Engine | `sqlite_page_bulk_50k` | **25.48 ms** | 1.96M rows/s · 12.25 MB |
| Core Engine | `sqlite_aggregate_100k` | **48.85 ms** | 2.05M rows/s |
| Core Engine | `grid_search_100k_x16_ascii` | **13.13 ms** | 121.82M cells/s · 30.90 MB |
| Core Engine | `grid_sort_numeric_100k` | **17.24 ms** | 5.80M rows/s |

## 1. Startup Performance

| Stage | Min (ms) | Median (ms) | Mean (ms) | P95 (ms) | Max (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Tokio + GPUI Init | 41.00 | **41.76** | 42.37 | 43.83 | 43.84 |
| Window + App Construction | 181.41 | **184.87** | 185.03 | 185.68 | 191.07 |
| First GPUI Frame Rendered | 196.20 | **200.19** | 200.29 | 200.51 | 206.76 |
| Total Process Wall Time | 217.28 | **222.25** | 221.99 | 222.55 | 228.24 |

## 2. Process Memory & CPU Footprint

| State | RSS Avg (MB) | RSS Peak (MB) | Physical Footprint (MB) | CPU Avg (%) | CPU Max (%) | Threads |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Idle Workspace (5.0s) | 104.8 | 104.8 | 61.0 | 0.00% | 0.00% | 10 |
| Active Big Grid (50,000 rows scrolling) | 96.1 | 153.5 | 132.0 | 29.57% | 61.40% | - |

## 3. Large DataGrid GUI Loading & Virtual Scrolling

- **Dataset**: SQLite `orders` (`50,000` rows × `10` cols, RowStore heap `12.25 MB`)
- **Connect + Open**: `0.0 ms` connect · `33.0 ms` end-to-end table load (`query_elapsed_ms=26.1 ms`)
- **Scroll Frame Times (120 frames)**: p50 **2.31 ms** · mean **2.04 ms** · p95 **2.61 ms** · p99 **2.71 ms** · max **2.78 ms** · avg **490.6 FPS**
- **Frame Budget Misses**: `> 8.33 ms (120Hz)`: **0** / 120 · `> 16.67 ms (60Hz)`: **0** / 120

## 4. Startup & Config Subsystem

| Benchmark | Median (ms) | P95 (ms) | Min (ms) | Throughput | Memory | Note |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| `settings_json_deserialize` | **0.001** | 0.001 | 0.001 | 1.09M ops/s | - | - |
| `connections_100_deserialize` | **0.050** | 0.053 | 0.049 | 2.00M conns/s | - | - |
| `tokio_runtime_4t_build` | **0.049** | 0.057 | 0.044 | - | - | - |

## 5. RowStore Memory & Scan Throughput

| Benchmark | Median (ms) | P95 (ms) | Min (ms) | Throughput | Memory | Note |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| `row_store_build_100k_x16` | **25.797** | 25.908 | 25.282 | 62.02M cells/s | 30.90 MB | 324 B/row, -62.1% vs nested Vec |
| `row_store_build_1000k_x8` | **128.099** | 128.099 | 127.558 | 62.45M cells/s | 156.40 MB | 164 B/row |
| `row_store_linear_scan_1000k_x8` | **7.598** | 7.604 | 7.596 | 1052.92M cells/s | 156.40 MB | - |
| `row_store_serde_json_roundtrip_10k_x12` | **5.093** | 5.104 | 5.087 | 1.96M rows/s | 1.42 MB | - |

## 6. Data Loading, Import & Export Speed

| Benchmark | Median (ms) | P95 (ms) | Min (ms) | Throughput | Memory | Note |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| `sqlite_page_first_100` | **0.071** | 0.082 | 0.068 | 1.40M rows/s | - | - |
| `sqlite_page_offset_50k_limit_100` | **0.999** | 1.027 | 0.984 | 100.1K rows/s | - | - |
| `sqlite_page_bulk_10k` | **5.095** | 5.180 | 5.052 | 1.96M rows/s | - | - |
| `sqlite_page_bulk_50k` | **25.481** | 25.622 | 24.699 | 1.96M rows/s | 12.25 MB | - |
| `sqlite_page_filtered_sorted_1k` | **1.338** | 1.410 | 1.261 | 747.6K rows/s | - | - |
| `csv_parse_infer_batch_50k` | **57.201** | 57.311 | 56.958 | 874.1K rows/s | - | 4.02 MB input |
| `xlsx_write_10k_x8` | **38.499** | 38.499 | 38.457 | 259.7K rows/s | - | - |
| `xlsx_parse_10k_x8` | **19.478** | 19.478 | 19.470 | 513.4K rows/s | - | - |
| `export_format_csv_50k_x10` | **15.201** | 15.230 | 15.094 | 3.29M rows/s | - | - |
| `export_format_json_50k_x10` | **49.494** | 49.840 | 48.502 | 1.01M rows/s | - | - |
| `export_format_insert_sql_50k_x10` | **42.721** | 42.860 | 42.706 | 1.17M rows/s | - | - |

## 7. SQL Execution, Workbench, Highlighter & LSP

| Benchmark | Median (ms) | P95 (ms) | Min (ms) | Throughput | Memory | Note |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| `sqlite_point_lookup_pk` | **0.010** | 0.015 | 0.010 | 100.0K queries/s | - | - |
| `sqlite_indexed_range_1k` | **0.750** | 0.771 | 0.735 | 1.33M rows/s | - | - |
| `sqlite_aggregate_100k` | **48.847** | 49.944 | 48.144 | 2.05M rows/s | - | - |
| `sqlite_join_order_limit_500` | **0.509** | 0.574 | 0.484 | 981.9K rows/s | - | - |
| `sqlite_explain_query_plan` | **0.008** | 0.009 | 0.008 | 118.2K plans/s | - | - |
| `sqlite_concurrent_4x_queries` | **0.674** | 0.683 | 0.643 | 5.9K queries/s | - | - |
| `sqlite_batch_insert_2k_tx` | **2.849** | 2.878 | 2.778 | 702.0K rows/s | - | - |
| `sql_split_1000_statements` | **0.180** | 0.183 | 0.178 | 5.57M stmts/s | - | 189.2 KB SQL |
| `sql_highlight_runs_fast_lexer` | **0.495** | 0.504 | 0.491 | 372.9 MB/s | - | 189.2 KB SQL |
| `sql_param_extract_and_sub_1k` | **0.744** | 0.768 | 0.739 | 1.34M ops/s | - | - |
| `sql_lsp_500_tables_300_queries` | **1.680** | 1.760 | 1.665 | 178.5K completions/s | - | - |

## 8. Large DataGrid Virtualization, Search & Sort Kernels

| Benchmark | Median (ms) | P95 (ms) | Min (ms) | Throughput | Memory | Note |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| `grid_col_culling_500cols_x1k` | **0.023** | 0.023 | 0.022 | 44.28M frames/s | - | - |
| `grid_displayed_rows_100k` | **0.102** | 0.102 | 0.100 | 982.80M rows/s | - | - |
| `grid_search_100k_x16_ascii` | **13.134** | 13.145 | 13.129 | 121.82M cells/s | 30.90 MB | - |
| `grid_search_100k_x16_unicode` | **51.938** | 52.091 | 51.501 | 30.81M cells/s | 30.90 MB | - |
| `grid_sort_numeric_100k` | **17.244** | 17.279 | 16.988 | 5.80M rows/s | - | - |
| `grid_sort_text_100k` | **125.039** | 125.043 | 124.959 | 799.8K rows/s | - | - |
| `grid_filter_and_sort_100k` | **19.141** | 19.214 | 19.083 | 5.22M rows/s | - | - |
| `grid_auto_fit_16_columns` | **0.034** | 0.034 | 0.034 | 469.4K cols/s | - | - |
| `grid_summarize_column_100k` | **3.542** | 3.577 | 3.499 | 28.23M rows/s | - | - |

## Reproduce

```bash
./scripts/bench/run.sh
```
