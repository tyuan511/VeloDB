use super::*;
use super::cells::{is_bool_type, is_clickhouse_numeric_type, is_int_type, is_numeric_type};

pub fn rebind_preserved_inserts(
    tab_id: &str,
    schema: &str,
    table: &str,
    columns: &[ColumnDef],
    rows: &mut crate::adapter::RowStore,
    added_rows: &mut HashSet<usize>,
    staged_changes: &mut Vec<StagedChange>,
) -> (usize, bool) {
    let mut had_non_insert_staged = false;
    staged_changes.retain(|c| {
        if c.tab_id == tab_id && !matches!(c.kind, StagedChangeKind::Insert { .. }) {
            had_non_insert_staged = true;
            false
        } else {
            true
        }
    });
    let mut preserved = 0usize;
    for change in staged_changes.iter_mut() {
        if change.tab_id == tab_id && change.schema == schema && change.table == table {
            if let StagedChangeKind::Insert { values } = &change.kind {
                let row: Vec<Option<String>> = columns
                    .iter()
                    .map(|col| {
                        values
                            .get(&col.name)
                            .cloned()
                            .unwrap_or_else(|| col.default_expr.clone())
                    })
                    .collect();
                let new_idx = rows.len();
                rows.push(row);
                added_rows.insert(new_idx);
                change.row_idx = new_idx;
                preserved += 1;
            }
        }
    }
    (preserved, had_non_insert_staged)
}

pub fn format_staged_bar_labels(
    changes: &[StagedChange],
) -> (String, String, &'static str) {
    let mut inserts = 0usize;
    let mut updates = 0usize;
    let mut deletes = 0usize;
    for c in changes {
        match c.kind {
            StagedChangeKind::Insert { .. } => inserts += 1,
            StagedChangeKind::Update { .. } => updates += 1,
            StagedChangeKind::Delete => deletes += 1,
        }
    }
    let summary = if inserts > 0 && updates == 0 && deletes == 0 {
        tf!("● {inserts} 行待提交新增", "● {inserts} staged inserts")
    } else {
        let total = changes.len();
        tf!("● {total} 项待提交修改", "● {total} staged changes")
    };
    let mut parts = Vec::new();
    if inserts > 0 {
        parts.push(tf!("新增 {inserts}", "+{inserts} insert"));
    }
    if updates > 0 {
        parts.push(tf!("修改 {updates}", "{updates} update"));
    }
    if deletes > 0 {
        parts.push(tf!("删除 {deletes}", "{deletes} delete"));
    }
    let detail = if parts.len() > 1 {
        parts.join(" · ")
    } else {
        String::new()
    };
    let locate_label = if inserts > 0 && updates == 0 && deletes == 0 {
        tr("定位新增行", "Locate New Row")
    } else {
        tr("定位修改", "Locate Change")
    };
    (summary, detail, locate_label)
}

pub fn is_inline_editable_col(col: &ColumnDef) -> bool {
    let dt = col.data_type.trim().to_ascii_lowercase();
    !is_boolean_col_type(&dt) && !matches!(dt.as_str(), "json" | "jsonb" | "array")
}

pub fn pick_initial_insert_col(
    columns: &[ColumnDef],
    hidden_cols: &HashSet<String>,
    edited_values: Option<&BTreeMap<String, Option<String>>>,
) -> usize {
    let visible: Vec<usize> = columns
        .iter()
        .enumerate()
        .filter(|(_, c)| !hidden_cols.contains(&c.name))
        .map(|(i, _)| i)
        .collect();
    if visible.is_empty() {
        return 0;
    }
    let is_unedited = |i: usize| {
        edited_values.is_none_or(|vals| !vals.contains_key(&columns[i].name))
    };
    // 1. Required, unedited, no default, non-auto PK
    if let Some(&idx) = visible.iter().find(|&&i| {
        let c = &columns[i];
        !is_auto_generated_pk(c) && c.default_expr.is_none() && !c.nullable && is_unedited(i)
    }) {
        return idx;
    }
    // 2. Unedited, no default, non-auto PK
    if let Some(&idx) = visible.iter().find(|&&i| {
        let c = &columns[i];
        !is_auto_generated_pk(c) && c.default_expr.is_none() && is_unedited(i)
    }) {
        return idx;
    }
    // 3. Unedited, non-auto PK
    if let Some(&idx) = visible.iter().find(|&&i| {
        let c = &columns[i];
        !is_auto_generated_pk(c) && is_unedited(i)
    }) {
        return idx;
    }
    // 4. Non-auto PK
    if let Some(&idx) = visible.iter().find(|&&i| !is_auto_generated_pk(&columns[i])) {
        return idx;
    }
    visible[0]
}

pub fn reveal_table_cell(
    ts: &TableTabState,
    row_idx: usize,
    col_idx: usize,
    pin_top: bool,
) {
    let displayed = compute_displayed_table_rows(ts);
    if let Some(vis_row) = displayed.iter().position(|&r| r == row_idx) {
        let strategy = if pin_top {
            gpui::ScrollStrategy::Top
        } else {
            gpui::ScrollStrategy::Nearest
        };
        ts.vertical_scroll.scroll_to_item(vis_row, strategy);
    }
    let (frozen_cols, scroll_cols) = ordered_table_visible_cols(ts);
    if frozen_cols.contains(&col_idx) {
        // Frozen columns are always pinned in view at the left edge.
        return;
    }
    let frozen_width: f32 = frozen_cols
        .iter()
        .map(|&i| column_width(ts, &ts.columns[i]))
        .sum();
    let sticky_w = ROW_NUMBER_WIDTH + frozen_width;
    let mut left = sticky_w;
    let mut width = 0.0;
    for &i in &scroll_cols {
        let w = column_width(ts, &ts.columns[i]);
        if i == col_idx {
            width = w;
            break;
        }
        left += w;
    }
    if width > 0.0 {
        let viewport = f32::from(ts.horizontal_scroll.bounds().size.width);
        if viewport > 0.0 {
            let offset = ts.horizontal_scroll.offset();
            let visible_left = -f32::from(offset.x);
            let max_left = (left - sticky_w).max(0.0);
            let min_left = (left + width - viewport).max(0.0).min(max_left);
            let target = visible_left.clamp(min_left, max_left);
            if target != visible_left {
                ts.horizontal_scroll
                    .set_offset(gpui::point(px(-target.max(0.0)), offset.y));
            }
        }
    }
}

pub fn compute_displayed_table_rows(ts: &TableTabState) -> Vec<usize> {
    let needle = ts.grid_search_query.trim();
    if ts.grid_search_open && ts.grid_search_filter_rows && !needle.is_empty() {
        let visible_cols: Vec<usize> = ts
            .columns
            .iter()
            .enumerate()
            .filter(|(_, c)| !ts.hidden_cols.contains(&c.name))
            .map(|(i, _)| i)
            .collect();
        let matched_rows: Vec<usize> =
            collect_grid_search_matches(&ts.rows, &visible_cols, needle)
                .into_iter()
                .map(|(r, _)| r)
                .collect();
        build_displayed_table_rows(
            ts.rows.len(),
            &ts.added_rows,
            &ts.cancelled_added_rows,
            Some(&matched_rows),
        )
    } else {
        build_displayed_table_rows(
            ts.rows.len(),
            &ts.added_rows,
            &ts.cancelled_added_rows,
            None,
        )
    }
}

pub fn extract_ctx_copy_rows(
    app: &VeloDbApp,
    is_sql: bool,
    row_idx: usize,
) -> Option<(
    Vec<String>,
    Option<Vec<String>>,
    Vec<Vec<Option<String>>>,
    Option<(String, String, Vec<ColumnDef>)>,
)> {
    if is_sql {
        let ss = app
            .active_tab()
            .and_then(|t| t.sql_state.as_ref())?;
        let res = ss.active_result()?;
        let row = res.rows.get(row_idx)?.to_owned_vec();
        let types: Vec<String> = (0..res.columns.len())
            .map(|ci| ss.active_result_col_type(ci).unwrap_or("").to_string())
            .collect();
        let types = types.iter().any(|t| !t.is_empty()).then_some(types);
        let table_meta = ss.active_result_meta().and_then(|meta| {
            if !meta.is_editable() {
                return None;
            }
            let defs: Option<Vec<ColumnDef>> = meta.result_columns.iter().cloned().collect();
            defs.map(|d| (meta.schema.clone(), meta.table.clone(), d))
        });
        Some((res.columns.clone(), types, vec![row], table_meta))
    } else {
        let ts = app.active_tab().and_then(|t| t.table_state.as_ref())?;
        let use_checked = ts.checked_rows.len() > 1 || ts.checked_rows.contains(&row_idx);
        let indices: Vec<usize> = if use_checked {
            let mut v: Vec<usize> = ts.checked_rows.iter().copied().collect();
            v.sort_unstable();
            v
        } else {
            vec![row_idx]
        };
        let rows: Vec<Vec<Option<String>>> = indices
            .into_iter()
            .filter_map(|ri| ts.rows.get(ri).map(|r| r.to_owned_vec()))
            .collect();
        if rows.is_empty() {
            return None;
        }
        let cols: Vec<String> = ts.columns.iter().map(|c| c.name.clone()).collect();
        let types: Vec<String> = ts.columns.iter().map(|c| c.data_type.clone()).collect();
        Some((
            cols,
            Some(types),
            rows,
            Some((ts.schema.clone(), ts.table.clone(), ts.columns.to_vec())),
        ))
    }
}

pub fn next_sort_state(
    current_col: Option<&str>,
    current_asc: bool,
    clicked_col: &str,
) -> (Option<String>, bool) {
    if current_col == Some(clicked_col) {
        if current_asc {
            (Some(clicked_col.to_string()), false)
        } else {
            (None, true)
        }
    } else {
        (Some(clicked_col.to_string()), true)
    }
}

pub fn next_limit_step(current: usize) -> usize {
    match current {
        0..=49 => 50,
        50..=99 => 100,
        100..=199 => 200,
        200..=499 => 500,
        500..=999 => 1000,
        1000..=1999 => 2000,
        _ => 50,
    }
}

pub fn compute_auto_fit_col_width(
    col_name: &str,
    data_type: &str,
    rows: &crate::adapter::RowStore,
    col_idx: usize,
) -> f32 {
    let badge = compact_type_badge_label(data_type);
    let header_chars = col_name.chars().count() + badge.chars().count().min(14) + 6;
    let mut max_chars = header_chars;
    for row in rows.iter().take(200) {
        if let Some(val) = row.cell(col_idx) {
            let line_len = val
                .lines()
                .next()
                .map(|l| l.trim().chars().count())
                .unwrap_or(0)
                .min(60);
            if line_len > max_chars {
                max_chars = line_len;
            }
        }
    }
    ((max_chars as f32) * 7.6 + 34.0).clamp(90.0, 460.0)
}

pub use velodb_core::GridSearchNeedle;

pub fn collect_grid_search_matches(
    rows: &crate::adapter::RowStore,
    visible_cols: &[usize],
    query: &str,
) -> Vec<(usize, usize)> {
    let Some(needle) = GridSearchNeedle::new(query) else {
        return Vec::new();
    };
    let mut hits = Vec::new();
    for (ri, row) in rows.iter().enumerate() {
        for &ci in visible_cols {
            if needle.matches(row.cell(ci)) {
                hits.push((ri, ci));
            }
        }
    }
    hits
}

pub fn current_timestamp_for_timezone(timezone: &str) -> String {
    if timezone.eq_ignore_ascii_case("local") {
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
    } else {
        chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string()
    }
}

pub fn is_auto_generated_pk(col: &ColumnDef) -> bool {
    if !col.is_pk {
        return false;
    }
    if col.is_auto_increment {
        return true;
    }
    let dt = col.data_type.trim().to_ascii_lowercase();
    if dt.contains("serial") {
        return true;
    }
    if let Some(def) = col.default_expr.as_deref() {
        let d = def.to_ascii_lowercase();
        if d.contains("nextval(")
            || d.contains("auto_increment")
            || d.contains("autoincrement")
            || d.contains("identity")
            || d.contains("gen_random_uuid")
            || d.contains("uuid_generate")
        {
            return true;
        }
    }
    false
}

pub fn build_duplicated_row(
    columns: &[ColumnDef],
    source_row: &[Option<String>],
) -> (Vec<Option<String>>, BTreeMap<String, Option<String>>) {
    let mut new_row = Vec::with_capacity(columns.len());
    let mut insert_values = BTreeMap::new();
    for (idx, col) in columns.iter().enumerate() {
        if is_auto_generated_pk(col) {
            new_row.push(col.default_expr.clone());
            continue;
        }
        let val = source_row.get(idx).cloned().unwrap_or(None);
        insert_values.insert(col.name.clone(), val.clone());
        new_row.push(val);
    }
    (new_row, insert_values)
}

pub fn json_value_for_cell(
    val: Option<&str>,
    data_type: Option<&str>,
) -> serde_json::Value {
    let Some(raw) = val else {
        return serde_json::Value::Null;
    };
    let trimmed = raw.trim();
    if let Some(dt) = data_type {
        if is_bool_type(dt) {
            match trimmed.to_ascii_lowercase().as_str() {
                "true" | "t" | "1" => return serde_json::Value::Bool(true),
                "false" | "f" | "0" => return serde_json::Value::Bool(false),
                _ => {}
            }
        }
        if is_int_type(dt) || is_clickhouse_numeric_type(dt) || is_numeric_type(dt) {
            if let Ok(i) = trimmed.parse::<i64>() {
                return serde_json::Value::Number(i.into());
            }
            if let Ok(u) = trimmed.parse::<u64>() {
                return serde_json::Value::Number(u.into());
            }
            if let Ok(f) = trimmed.parse::<f64>() {
                if let Some(n) = serde_json::Number::from_f64(f) {
                    return serde_json::Value::Number(n);
                }
            }
        }
        if is_json_type(dt) || dt.eq_ignore_ascii_case("object") {
            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(trimmed) {
                return parsed;
            }
        }
    } else if (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
    {
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(trimmed) {
            return parsed;
        }
    }
    serde_json::Value::String(raw.to_string())
}

pub fn format_rows_as_json(
    columns: &[String],
    col_types: Option<&[String]>,
    rows: &[&Vec<Option<String>>],
) -> String {
    let row_to_obj = |row: &Vec<Option<String>>| -> serde_json::Value {
        let mut map = serde_json::Map::new();
        for (i, col_name) in columns.iter().enumerate() {
            let cell = row.get(i).and_then(|v| v.as_deref());
            let dt = col_types.and_then(|ts| ts.get(i)).map(String::as_str);
            map.insert(col_name.clone(), json_value_for_cell(cell, dt));
        }
        serde_json::Value::Object(map)
    };
    if rows.len() == 1 {
        serde_json::to_string_pretty(&row_to_obj(rows[0])).unwrap_or_default()
    } else {
        let arr: Vec<serde_json::Value> = rows.iter().map(|r| row_to_obj(r)).collect();
        serde_json::to_string_pretty(&arr).unwrap_or_default()
    }
}

pub fn format_rows_as_csv(
    columns: &[String],
    rows: &[&Vec<Option<String>>],
) -> String {
    format_rows_delimited(columns, rows, ',', velodb_core::csv_escape_cell)
}

pub fn sanitize_tsv_cell(s: &str) -> String {
    s.replace('\t', " ").replace('\r', "").replace('\n', " ")
}

pub fn format_rows_as_tsv(
    columns: &[String],
    rows: &[&Vec<Option<String>>],
) -> String {
    format_rows_delimited(columns, rows, '\t', sanitize_tsv_cell)
}

pub fn format_rows_delimited(
    columns: &[String],
    rows: &[&Vec<Option<String>>],
    sep: char,
    escape: fn(&str) -> String,
) -> String {
    let sep_str = sep.to_string();
    let mut lines = Vec::with_capacity(rows.len() + 1);
    lines.push(columns.iter().map(|c| escape(c)).collect::<Vec<_>>().join(&sep_str));
    for row in rows {
        let cells: Vec<String> = (0..columns.len())
            .map(|i| {
                row.get(i)
                    .and_then(|v| v.as_deref())
                    .map(escape)
                    .unwrap_or_default()
            })
            .collect();
        lines.push(cells.join(&sep_str));
    }
    lines.join("\n")
}

pub fn sql_literal_for_col(driver: DbDriver, data_type: Option<&str>, cell: &Option<String>) -> String {
    if let (Some(dt), Some(raw)) = (data_type, cell.as_deref()) {
        let trimmed = raw.trim();
        if (is_int_type(dt) || is_numeric_type(dt) || is_clickhouse_numeric_type(dt))
            && !trimmed.is_empty()
            && trimmed.parse::<f64>().is_ok_and(f64::is_finite)
        {
            return trimmed.to_string();
        }
        if is_bool_type(dt) {
            let is_mssql = driver == DbDriver::Sqlserver;
            match trimmed.to_ascii_lowercase().as_str() {
                "true" | "t" => return if is_mssql { "1" } else { "TRUE" }.to_string(),
                "false" | "f" => return if is_mssql { "0" } else { "FALSE" }.to_string(),
                _ => {}
            }
        }
    }
    driver.sql_literal(cell)
}

pub fn format_rows_as_insert_sql(
    driver: DbDriver,
    schema: &str,
    table: &str,
    columns: &[String],
    col_types: Option<&[String]>,
    rows: &[&Vec<Option<String>>],
) -> String {
    if columns.is_empty() || rows.is_empty() {
        return String::new();
    }
    let q_tbl = velodb_core::sql_dialect::format_qualified_table(driver, schema, table);
    let cols_sql = columns
        .iter()
        .map(|c| driver.quote_ident(c))
        .collect::<Vec<_>>()
        .join(", ");
    rows.iter()
        .map(|row| {
            let vals = columns
                .iter()
                .enumerate()
                .map(|(ci, _)| {
                    let dt = col_types.and_then(|ts| ts.get(ci)).map(String::as_str);
                    sql_literal_for_col(driver, dt, row.get(ci).unwrap_or(&None))
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("INSERT INTO {q_tbl} ({cols_sql}) VALUES ({vals});")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn format_rows_as_update_sql(
    driver: DbDriver,
    schema: &str,
    table: &str,
    columns: &[ColumnDef],
    rows: &[&Vec<Option<String>>],
) -> String {
    if columns.is_empty() || rows.is_empty() {
        return String::new();
    }
    let q_tbl = velodb_core::sql_dialect::format_qualified_table(driver, schema, table);
    let pk_indices: Vec<usize> = columns
        .iter()
        .enumerate()
        .filter_map(|(i, c)| c.is_pk.then_some(i))
        .collect();
    let has_pk = !pk_indices.is_empty();
    let set_indices: Vec<usize> = if has_pk {
        let non_pk: Vec<usize> = (0..columns.len())
            .filter(|i| !columns[*i].is_pk)
            .collect();
        if non_pk.is_empty() {
            (0..columns.len()).collect()
        } else {
            non_pk
        }
    } else {
        (0..columns.len()).collect()
    };

    let mut out = Vec::new();
    if !has_pk {
        out.push(
            tr(
                "-- 注意：表无主键，WHERE 条件已按全列匹配生成",
                "-- Note: table has no primary key; WHERE clause matches all columns",
            )
            .to_string(),
        );
    }
    for row in rows {
        let set_clause = set_indices
            .iter()
            .map(|&ci| {
                let col = &columns[ci];
                let lit = sql_literal_for_col(
                    driver,
                    Some(&col.data_type),
                    row.get(ci).unwrap_or(&None),
                );
                format!("{} = {lit}", driver.quote_ident(&col.name))
            })
            .collect::<Vec<_>>()
            .join(", ");
        let where_indices = if has_pk { &pk_indices } else { &set_indices };
        let where_clause = where_indices
            .iter()
            .map(|&ci| {
                let col = &columns[ci];
                let val = row.get(ci).unwrap_or(&None);
                match val {
                    None => format!("{} IS NULL", driver.quote_ident(&col.name)),
                    Some(_) => {
                        let lit = sql_literal_for_col(driver, Some(&col.data_type), val);
                        format!("{} = {lit}", driver.quote_ident(&col.name))
                    }
                }
            })
            .collect::<Vec<_>>()
            .join(" AND ");
        if driver == DbDriver::Clickhouse {
            out.push(format!(
                "ALTER TABLE {q_tbl} UPDATE {set_clause} WHERE {where_clause};"
            ));
        } else {
            out.push(format!("UPDATE {q_tbl} SET {set_clause} WHERE {where_clause};"));
        }
    }
    out.join("\n")
}

pub fn format_loaded_row_summary(
    rows_len: usize,
    page: usize,
    limit: usize,
    has_next_page: bool,
    has_where: bool,
    total_estimate: i64,
    elapsed_ms: f64,
) -> String {
    let seen_total = page.saturating_mul(limit).saturating_add(rows_len);
    if !has_next_page {
        if page == 0 {
            let total_s = format_thousands(seen_total as i64);
            tf!(
                "共 {total_s} 行 · {elapsed_ms:.1} ms",
                "{total_s} rows · {elapsed_ms:.1} ms"
            )
        } else if rows_len == 0 {
            tf!(
                "当前页无数据 · {elapsed_ms:.1} ms",
                "No rows on this page · {elapsed_ms:.1} ms"
            )
        } else {
            let total_s = format_thousands(seen_total as i64);
            tf!(
                "显示 {rows_len} 行 / 共 {total_s} 行 · {elapsed_ms:.1} ms",
                "Showing {rows_len} / {total_s} rows · {elapsed_ms:.1} ms"
            )
        }
    } else if !has_where && total_estimate > seen_total as i64 {
        let est_s = format_thousands(total_estimate);
        tf!(
            "显示 {rows_len} 行 / 约 {est_s} 行 · {elapsed_ms:.1} ms",
            "Showing {rows_len} / ~{est_s} rows · {elapsed_ms:.1} ms"
        )
    } else {
        tf!(
            "显示 {rows_len} 行 · {elapsed_ms:.1} ms",
            "Showing {rows_len} rows · {elapsed_ms:.1} ms"
        )
    }
}

pub fn format_thousands(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 {
        out.push('-');
    }
    out.chars().rev().collect()
}

pub fn build_filter_builder_where(
    driver: DbDriver,
    columns: &[ColumnDef],
    specs: &[(String, FilterOp, String)],
    match_all: bool,
) -> String {
    let mut clauses = Vec::new();
    for (col_name, op, raw_val) in specs {
        let q_col = driver.quote_ident(col_name);
        let col_type = columns
            .iter()
            .find(|c| c.name == *col_name)
            .map(|c| c.data_type.as_str())
            .unwrap_or("");
        let is_num_col = is_numeric_type(col_type) || is_clickhouse_numeric_type(col_type);
        let format_scalar = |v: &str| -> String {
            let trimmed = v.trim();
            if is_num_col && trimmed.parse::<f64>().is_ok_and(f64::is_finite) {
                trimmed.to_string()
            } else {
                driver.sql_literal(&Some(trimmed.to_string()))
            }
        };

        let val = raw_val.trim();
        let clause = match op {
            FilterOp::IsNull => format!("{q_col} IS NULL"),
            FilterOp::IsNotNull => format!("{q_col} IS NOT NULL"),
            FilterOp::Eq
            | FilterOp::Ne
            | FilterOp::Gt
            | FilterOp::Gte
            | FilterOp::Lt
            | FilterOp::Lte => {
                if val.is_empty() {
                    continue;
                }
                let sym = match op {
                    FilterOp::Eq => "=",
                    FilterOp::Ne => "!=",
                    FilterOp::Gt => ">",
                    FilterOp::Gte => ">=",
                    FilterOp::Lt => "<",
                    FilterOp::Lte => "<=",
                    _ => unreachable!(),
                };
                format!("{q_col} {sym} {}", format_scalar(val))
            }
            FilterOp::Contains | FilterOp::StartsWith => {
                if val.is_empty() {
                    continue;
                }
                let escaped = val
                    .replace('\\', "\\\\")
                    .replace('\'', "''")
                    .replace('%', "\\%")
                    .replace('_', "\\_");
                let pat = if matches!(op, FilterOp::Contains) {
                    format!("'%{escaped}%'")
                } else {
                    format!("'{escaped}%'")
                };
                if driver.is_postgres() {
                    format!("CAST({q_col} AS TEXT) ILIKE {pat} ESCAPE '\\'")
                } else if driver == DbDriver::Clickhouse {
                    let safe = val.replace('\\', "\\\\").replace('\'', "''");
                    if matches!(op, FilterOp::Contains) {
                        format!("positionCaseInsensitive(toString({q_col}), '{safe}') > 0")
                    } else {
                        format!("startsWith(toString({q_col}), '{safe}')")
                    }
                } else if driver.is_mysql_family() {
                    format!("CAST({q_col} AS CHAR) LIKE {pat}")
                } else {
                    format!("CAST({q_col} AS TEXT) LIKE {pat} ESCAPE '\\'")
                }
            }
            FilterOp::InList => {
                let items: Vec<String> = val
                    .split(',')
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .map(format_scalar)
                    .collect();
                if items.is_empty() {
                    continue;
                }
                format!("{q_col} IN ({})", items.join(", "))
            }
        };
        clauses.push(clause);
    }
    clauses.join(if match_all { " AND " } else { " OR " })
}

