use crate::*;
use mysql_async::consts::{ColumnFlags, ColumnType};
use mysql_async::prelude::*;
use mysql_async::{Column, Row, Value};
use std::time::Instant;
use velodeck_core::tf;

fn mysql_value_to_string(val: Value) -> Option<String> {
    match val {
        Value::NULL => None,
        Value::Bytes(bytes) => match String::from_utf8(bytes) {
            Ok(s) => Some(s),
            Err(e) => {
                let raw = e.into_bytes();
                let preview: String = raw
                    .iter()
                    .take(32)
                    .map(|b| format!("{b:02x}"))
                    .collect();
                Some(format!("0x{preview} ({}B)", raw.len()))
            }
        },
        other => mysql_value_ref_to_string(&other),
    }
}

fn mysql_value_ref_to_string(val: &Value) -> Option<String> {
    match val {
        Value::NULL => None,
        Value::Bytes(bytes) => match std::str::from_utf8(bytes) {
            Ok(s) => Some(s.to_owned()),
            Err(_) => {
                let preview: String = bytes
                    .iter()
                    .take(32)
                    .map(|b| format!("{b:02x}"))
                    .collect();
                Some(format!("0x{preview} ({}B)", bytes.len()))
            }
        },
        Value::Int(i) => Some(i.to_string()),
        Value::UInt(u) => Some(u.to_string()),
        Value::Float(f) => Some(f.to_string()),
        Value::Double(d) => Some(d.to_string()),
        Value::Date(y, m, d, 0, 0, 0, 0) => Some(format!("{y:04}-{m:02}-{d:02}")),
        Value::Date(y, m, d, hh, mm, ss, 0) => {
            Some(format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}"))
        }
        Value::Date(y, m, d, hh, mm, ss, us) => {
            Some(format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}.{us:06}"))
        }
        Value::Time(neg, days, hh, mm, ss, us) => {
            let total_hours = *days as u64 * 24 + *hh as u64;
            let sign = if *neg { "-" } else { "" };
            if *us == 0 {
                Some(format!("{sign}{total_hours:02}:{mm:02}:{ss:02}"))
            } else {
                Some(format!("{sign}{total_hours:02}:{mm:02}:{ss:02}.{us:06}"))
            }
        }
    }
}

pub(super) fn row_str(row: &Row, idx: usize) -> Option<String> {
    row.as_ref(idx).and_then(mysql_value_ref_to_string)
}

pub(super) fn mysql_query_error(error: mysql_async::Error) -> AdapterError {
    AdapterError::Query(error.to_string())
}

pub(super) fn format_mysql_column_type(col: &Column) -> String {
    let flags = col.flags();
    let unsigned = flags.contains(ColumnFlags::UNSIGNED_FLAG);
    let is_binary_charset = col.character_set() == 63;
    let suffix = if unsigned { " unsigned" } else { "" };

    match col.column_type() {
        ColumnType::MYSQL_TYPE_TINY => {
            if col.column_length() == 1 && !unsigned {
                "tinyint(1)".to_string()
            } else {
                format!("tinyint{suffix}")
            }
        }
        ColumnType::MYSQL_TYPE_SHORT => format!("smallint{suffix}"),
        ColumnType::MYSQL_TYPE_INT24 => format!("mediumint{suffix}"),
        ColumnType::MYSQL_TYPE_LONG => format!("int{suffix}"),
        ColumnType::MYSQL_TYPE_LONGLONG => format!("bigint{suffix}"),
        ColumnType::MYSQL_TYPE_FLOAT => format!("float{suffix}"),
        ColumnType::MYSQL_TYPE_DOUBLE => format!("double{suffix}"),
        ColumnType::MYSQL_TYPE_DECIMAL | ColumnType::MYSQL_TYPE_NEWDECIMAL => {
            "decimal".to_string()
        }
        ColumnType::MYSQL_TYPE_BIT => {
            if col.column_length() == 1 {
                "bit(1)".to_string()
            } else {
                "bit".to_string()
            }
        }
        ColumnType::MYSQL_TYPE_YEAR => "year".to_string(),
        ColumnType::MYSQL_TYPE_DATE | ColumnType::MYSQL_TYPE_NEWDATE => "date".to_string(),
        ColumnType::MYSQL_TYPE_TIME | ColumnType::MYSQL_TYPE_TIME2 => "time".to_string(),
        ColumnType::MYSQL_TYPE_DATETIME | ColumnType::MYSQL_TYPE_DATETIME2 => {
            "datetime".to_string()
        }
        ColumnType::MYSQL_TYPE_TIMESTAMP | ColumnType::MYSQL_TYPE_TIMESTAMP2 => {
            "timestamp".to_string()
        }
        ColumnType::MYSQL_TYPE_JSON => "json".to_string(),
        ColumnType::MYSQL_TYPE_ENUM => "enum".to_string(),
        ColumnType::MYSQL_TYPE_SET => "set".to_string(),
        ColumnType::MYSQL_TYPE_VARCHAR | ColumnType::MYSQL_TYPE_VAR_STRING => {
            if flags.contains(ColumnFlags::BINARY_FLAG) && is_binary_charset {
                "varbinary".to_string()
            } else {
                "varchar".to_string()
            }
        }
        ColumnType::MYSQL_TYPE_STRING => {
            if flags.contains(ColumnFlags::ENUM_FLAG) {
                "enum".to_string()
            } else if flags.contains(ColumnFlags::SET_FLAG) {
                "set".to_string()
            } else if flags.contains(ColumnFlags::BINARY_FLAG) && is_binary_charset {
                "binary".to_string()
            } else {
                "char".to_string()
            }
        }
        ColumnType::MYSQL_TYPE_TINY_BLOB => {
            if is_binary_charset { "tinyblob" } else { "tinytext" }.to_string()
        }
        ColumnType::MYSQL_TYPE_MEDIUM_BLOB => {
            if is_binary_charset { "mediumblob" } else { "mediumtext" }.to_string()
        }
        ColumnType::MYSQL_TYPE_LONG_BLOB => {
            if is_binary_charset { "longblob" } else { "longtext" }.to_string()
        }
        ColumnType::MYSQL_TYPE_BLOB => {
            if is_binary_charset { "blob" } else { "text" }.to_string()
        }
        ColumnType::MYSQL_TYPE_GEOMETRY => "geometry".to_string(),
        ColumnType::MYSQL_TYPE_VECTOR => "vector".to_string(),
        ColumnType::MYSQL_TYPE_NULL => "null".to_string(),
        other => format!("{other:?}").to_lowercase(),
    }
}

pub(super) async fn collect_query_result<P: Protocol>(
    mut result_set: mysql_async::QueryResult<'_, '_, P>,
    started: Instant,
) -> AdapterResult<QueryResult> {
    let cols_arc = result_set.columns_ref();
    let columns: Vec<String> = cols_arc
        .iter()
        .map(|c| c.name_str().to_string())
        .collect();
    let column_types: Vec<String> = cols_arc.iter().map(format_mysql_column_type).collect();

    let affected_rows = result_set.affected_rows();
    let mut rows = RowStore::with_capacity(64, columns.len(), 4096);
    result_set
        .for_each(|row| {
            rows.push_row(into_cells(row));
        })
        .await
        .map_err(|e| AdapterError::Query(e.to_string()))?;

    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let message = if !columns.is_empty() {
        tf!(
            "返回 {} 行，耗时 {:.1}ms",
            "Returned {} rows ({:.1} ms)",
            rows.len(),
            elapsed_ms
        )
    } else {
        tf!(
            "执行成功，影响 {affected_rows} 行，耗时 {:.1}ms",
            "Executed, {affected_rows} rows affected ({:.1} ms)",
            elapsed_ms
        )
    };

    Ok(QueryResult {
        columns,
        column_types,
        rows,
        affected_rows,
        elapsed_ms,
        message,
    })
}

pub(super) fn into_cells(row: Row) -> Vec<Option<String>> {
    row.unwrap().into_iter().map(mysql_value_to_string).collect()
}

pub(super) fn row_i64(row: &Row, idx: usize) -> i64 {
    match row.as_ref(idx) {
        Some(Value::Int(v)) => *v,
        Some(Value::UInt(v)) => *v as i64,
        Some(Value::Bytes(b)) => std::str::from_utf8(b)
            .ok()
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0),
        Some(Value::Double(v)) => *v as i64,
        Some(Value::Float(v)) => *v as i64,
        _ => 0,
    }
}

pub(super) fn format_bytes(bytes: i64) -> String {
    let b = bytes.max(0) as f64;
    if b >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} GB", b / (1024.0 * 1024.0 * 1024.0))
    } else if b >= 1024.0 * 1024.0 {
        format!("{:.1} MB", b / (1024.0 * 1024.0))
    } else if b >= 1024.0 {
        format!("{:.1} KB", b / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub(super) fn parse_mysql_enum_values(col_type: &str) -> Vec<String> {
    let trimmed = col_type.trim();
    let lower = trimmed.to_lowercase();
    if !lower.starts_with("enum(") || !trimmed.ends_with(')') {
        return Vec::new();
    }
    let inner = &trimmed[5..trimmed.len() - 1];
    let mut vals = Vec::new();
    let mut current = String::new();
    let mut in_quote = false;
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quote {
            if c == '\'' {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                    current.push('\'');
                } else {
                    in_quote = false;
                    vals.push(std::mem::take(&mut current));
                }
            } else if c == '\\' {
                if let Some(next_c) = chars.next() {
                    current.push(next_c);
                }
            } else {
                current.push(c);
            }
        } else if c == '\'' {
            in_quote = true;
        }
    }
    vals
}

pub(super) fn parse_mysql_explain_json(raw: &str, driver: DbDriver) -> ExplainPlan {
    let mut nodes = Vec::new();
    let mut warnings = 0usize;

    if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) {
        if let Some(qb) = val.get("query_block") {
            fn walk(
                v: &serde_json::Value,
                depth: usize,
                nodes: &mut Vec<ExplainNode>,
                warnings: &mut usize,
            ) {
                if let Some(tbl) = v.get("table") {
                    let table_name = tbl
                        .get("table_name")
                        .and_then(|x| x.as_str())
                        .unwrap_or("table");
                    let access_type = tbl
                        .get("access_type")
                        .and_then(|x| x.as_str())
                        .unwrap_or("scan");
                    let key = tbl.get("key").and_then(|x| x.as_str());
                    let rows = tbl
                        .get("rows_examined_per_scan")
                        .or_else(|| tbl.get("rows"))
                        .and_then(|x| x.as_i64())
                        .unwrap_or(0);
                    let cost = tbl
                        .get("cost_info")
                        .and_then(|c| c.get("prefix_cost"))
                        .and_then(|x| x.as_str()).map(str::to_owned)
                        .or_else(|| tbl.get("cost").and_then(|n| n.as_f64()).map(|cost| cost.to_string()));
                    let is_warn = access_type.eq_ignore_ascii_case("ALL") && rows > 100;
                    if is_warn {
                        *warnings += 1;
                    }
                    let detail = match key {
                        Some(k) => format!("on {table_name} using {k}"),
                        None => format!("on {table_name}"),
                    };
                    nodes.push(ExplainNode {
                        depth,
                        operation: format!("Table Scan ({access_type})"),
                        detail,
                        actual_rows: format!("{rows} rows"),
                        time_pct: 100.0,
                        time_ms: cost.map(|cost| format!("cost {cost}")).unwrap_or_else(|| "-".into()),
                        is_warn,
                    });
                }
                if let Some(nested) = v.get("nested_loop").and_then(|x| x.as_array()) {
                    for item in nested {
                        walk(item, depth + 1, nodes, warnings);
                    }
                }
                if let Some(ord) = v.get("ordering_operation") {
                    nodes.push(ExplainNode {
                        depth,
                        operation: "Ordering (Filesort)".to_string(),
                        detail: if ord
                            .get("using_filesort")
                            .and_then(|x| x.as_bool())
                            .unwrap_or(false)
                        {
                            "using_filesort = true".to_string()
                        } else {
                            "indexed order".to_string()
                        },
                        actual_rows: "-".to_string(),
                        time_pct: 0.0,
                        time_ms: "-".to_string(),
                        is_warn: false,
                    });
                    walk(ord, depth + 1, nodes, warnings);
                }
                if let Some(grp) = v.get("grouping_operation") {
                    nodes.push(ExplainNode {
                        depth,
                        operation: "Grouping".to_string(),
                        detail: "GROUP BY".to_string(),
                        actual_rows: "-".to_string(),
                        time_pct: 0.0,
                        time_ms: "-".to_string(),
                        is_warn: false,
                    });
                    walk(grp, depth + 1, nodes, warnings);
                }
            }
            walk(qb, 0, &mut nodes, &mut warnings);
        }
    }

    if nodes.is_empty() {
        nodes.push(ExplainNode {
            depth: 0,
            operation: format!("{} Query Plan", driver.display_name()),
            detail: "See raw EXPLAIN JSON".to_string(),
            actual_rows: "-".to_string(),
            time_pct: 100.0,
            time_ms: "-".to_string(),
            is_warn: false,
        });
    }

    ExplainPlan {
        total_time_ms: 0.0,
        planning_time_ms: 0.0,
        shared_hit_blocks: 0,
        warnings,
        nodes,
        raw_json: raw.to_string(),
    }
}
