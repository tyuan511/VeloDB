use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::time::Instant;
use velodb_core::i18n::tr;
use velodb_core::{DbDriver, RowStore};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataDiffRowStatus {
    Added,
    Removed,
    Changed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldDiff {
    pub column: String,
    pub source_val: Option<String>,
    pub target_val: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDiffRow {
    pub pk_display: String,
    pub pk_values: Vec<(String, Option<String>)>,
    pub status: DataDiffRowStatus,
    pub field_diffs: Vec<FieldDiff>,
    pub source_row: Option<Vec<Option<String>>>,
    pub selected: bool,
}

#[derive(Debug, Clone)]
pub struct DataDiffReport {
    pub source_rows: usize,
    pub target_rows: usize,
    pub added_count: usize,
    pub removed_count: usize,
    pub changed_count: usize,
    pub identical_count: usize,
    pub elapsed_ms: f64,
    pub truncated: bool,
    pub columns: Vec<String>,
    pub pk_columns: Vec<String>,
    pub rows: Vec<DataDiffRow>,
}

fn hash_row_cells(cells: &[Option<&str>]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for cell in cells {
        cell.hash(&mut hasher);
    }
    hasher.finish()
}

fn format_pk_display(pk_cols: &[String], pk_vals: &[Option<String>]) -> String {
    pk_cols
        .iter()
        .zip(pk_vals.iter())
        .map(|(k, v)| format!("{k}={}", v.as_deref().unwrap_or("NULL")))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Compares source and target row batches aligned by `pk_columns`, producing field-level diffs.
pub fn compute_data_diff(
    source_cols: &[String],
    source_rows: &RowStore,
    target_cols: &[String],
    target_rows: &RowStore,
    pk_columns: &[String],
) -> Result<DataDiffReport, String> {
    compute_data_diff_with_truncation(
        source_cols,
        source_rows,
        target_cols,
        target_rows,
        pk_columns,
        false,
    )
}

/// Same as [`compute_data_diff`], recording whether either side was truncated by row limits.
/// When `truncated` is `true`, `Removed` rows are unselected by default and excluded from
/// sync SQL generation to prevent accidental deletion of live target rows outside the sample window.
pub fn compute_data_diff_with_truncation(
    source_cols: &[String],
    source_rows: &RowStore,
    target_cols: &[String],
    target_rows: &RowStore,
    pk_columns: &[String],
    truncated: bool,
) -> Result<DataDiffReport, String> {
    let start = Instant::now();
    if pk_columns.is_empty() {
        return Err(tr(
            "表缺少主键列，无法按主键进行行级数据比对",
            "Table has no primary key; row-level data diff requires primary key columns",
        )
        .into());
    }

    let mut common_cols: Vec<String> = Vec::new();
    let mut src_col_idx: Vec<usize> = Vec::new();
    let mut dst_col_idx: Vec<usize> = Vec::new();
    for (si, scol) in source_cols.iter().enumerate() {
        if let Some(di) = target_cols
            .iter()
            .position(|tc| tc.eq_ignore_ascii_case(scol))
        {
            // Use target column casing so quoted sync SQL matches the target table's schema.
            common_cols.push(target_cols[di].clone());
            src_col_idx.push(si);
            dst_col_idx.push(di);
        }
    }
    if common_cols.is_empty() {
        return Err(tr(
            "源表与目标表没有共同列可比对",
            "Source and target share no common columns",
        )
        .into());
    }

    let mut src_pk_pos = Vec::with_capacity(pk_columns.len());
    let mut dst_pk_pos = Vec::with_capacity(pk_columns.len());
    let mut target_pk_cols = Vec::with_capacity(pk_columns.len());
    for pk in pk_columns {
        let Some(si) = source_cols.iter().position(|c| c.eq_ignore_ascii_case(pk)) else {
            return Err(format!("Source table missing PK column: {pk}"));
        };
        let Some(di) = target_cols.iter().position(|c| c.eq_ignore_ascii_case(pk)) else {
            return Err(format!("Target table missing PK column: {pk}"));
        };
        src_pk_pos.push(si);
        dst_pk_pos.push(di);
        target_pk_cols.push(target_cols[di].clone());
    }

    // Index target rows by PK tuple -> (row_idx, row_hash)
    let mut target_index: HashMap<Vec<Option<String>>, (usize, u64)> =
        HashMap::with_capacity(target_rows.len());
    let mut scratch_cells: Vec<Option<&str>> = Vec::with_capacity(common_cols.len());
    for ri in 0..target_rows.len() {
        let Some(row) = target_rows.get(ri) else {
            continue;
        };
        let pk_key: Vec<Option<String>> = dst_pk_pos
            .iter()
            .map(|&ci| row.cell(ci).map(str::to_owned))
            .collect();
        scratch_cells.clear();
        for &ci in &dst_col_idx {
            scratch_cells.push(row.cell(ci));
        }
        let h = hash_row_cells(&scratch_cells);
        target_index.insert(pk_key, (ri, h));
    }

    let mut diffs = Vec::new();
    let mut added_count = 0usize;
    let mut changed_count = 0usize;
    let mut identical_count = 0usize;

    for ri in 0..source_rows.len() {
        let Some(srow) = source_rows.get(ri) else {
            continue;
        };
        let pk_key: Vec<Option<String>> = src_pk_pos
            .iter()
            .map(|&ci| srow.cell(ci).map(str::to_owned))
            .collect();
        scratch_cells.clear();
        for &ci in &src_col_idx {
            scratch_cells.push(srow.cell(ci));
        }
        let sh = hash_row_cells(&scratch_cells);

        if let Some((dst_ri, dh)) = target_index.remove(&pk_key) {
            if sh == dh {
                let drow = target_rows.get(dst_ri);
                let exact_match = drow.is_some_and(|dr| {
                    src_col_idx
                        .iter()
                        .zip(dst_col_idx.iter())
                        .all(|(&sci, &dci)| srow.cell(sci) == dr.cell(dci))
                });
                if exact_match {
                    identical_count += 1;
                    continue;
                }
            }
            let Some(drow) = target_rows.get(dst_ri) else {
                continue;
            };
            let mut field_diffs = Vec::new();
            for ((col_name, &sci), &dci) in common_cols
                .iter()
                .zip(src_col_idx.iter())
                .zip(dst_col_idx.iter())
            {
                let sv = srow.cell(sci);
                let dv = drow.cell(dci);
                if sv != dv {
                    field_diffs.push(FieldDiff {
                        column: col_name.clone(),
                        source_val: sv.map(str::to_owned),
                        target_val: dv.map(str::to_owned),
                    });
                }
            }
            if field_diffs.is_empty() {
                identical_count += 1;
            } else {
                changed_count += 1;
                let pk_display = format_pk_display(&target_pk_cols, &pk_key);
                let pk_values = target_pk_cols.iter().cloned().zip(pk_key).collect();
                diffs.push(DataDiffRow {
                    pk_display,
                    pk_values,
                    status: DataDiffRowStatus::Changed,
                    field_diffs,
                    source_row: None,
                    selected: true,
                });
            }
        } else {
            added_count += 1;
            let pk_display = format_pk_display(&target_pk_cols, &pk_key);
            let pk_values = target_pk_cols.iter().cloned().zip(pk_key).collect();
            let src_vals: Vec<Option<String>> = src_col_idx
                .iter()
                .map(|&sci| srow.cell(sci).map(str::to_owned))
                .collect();
            let field_diffs: Vec<FieldDiff> = common_cols
                .iter()
                .zip(src_vals.iter())
                .map(|(c, v)| FieldDiff {
                    column: c.clone(),
                    source_val: v.clone(),
                    target_val: None,
                })
                .collect();
            diffs.push(DataDiffRow {
                pk_display,
                pk_values,
                status: DataDiffRowStatus::Added,
                field_diffs,
                source_row: Some(src_vals),
                selected: true,
            });
        }
    }

    // Remaining entries in target_index exist only in target -> Removed
    let mut remaining: Vec<(usize, Vec<Option<String>>)> = target_index
        .into_iter()
        .map(|(k, (ri, _))| (ri, k))
        .collect();
    remaining.sort_by_key(|(ri, _)| *ri);
    let removed_count = remaining.len();
    for (dst_ri, pk_key) in remaining {
        let field_diffs = if let Some(drow) = target_rows.get(dst_ri) {
            common_cols
                .iter()
                .zip(dst_col_idx.iter())
                .map(|(c, &dci)| FieldDiff {
                    column: c.clone(),
                    source_val: None,
                    target_val: drow.cell(dci).map(str::to_owned),
                })
                .collect()
        } else {
            Vec::new()
        };
        let pk_display = format_pk_display(&target_pk_cols, &pk_key);
        let pk_values = target_pk_cols.iter().cloned().zip(pk_key).collect();
        diffs.push(DataDiffRow {
            pk_display,
            pk_values,
            status: DataDiffRowStatus::Removed,
            field_diffs,
            source_row: None,
            selected: !truncated,
        });
    }

    Ok(DataDiffReport {
        source_rows: source_rows.len(),
        target_rows: target_rows.len(),
        added_count,
        removed_count,
        changed_count,
        identical_count,
        elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
        truncated,
        columns: common_cols,
        pk_columns: target_pk_cols,
        rows: diffs,
    })
}

fn qualify_target(driver: DbDriver, schema: &str, table: &str) -> String {
    if schema.trim().is_empty()
        || (driver == DbDriver::Sqlite && schema.trim().eq_ignore_ascii_case("main"))
    {
        driver.quote_ident(table.trim())
    } else {
        format!(
            "{}.{}",
            driver.quote_ident(schema.trim()),
            driver.quote_ident(table.trim())
        )
    }
}

fn build_pk_where(driver: DbDriver, pk_values: &[(String, Option<String>)]) -> String {
    pk_values
        .iter()
        .map(|(col, val)| match val {
            Some(_) => format!("{} = {}", driver.quote_ident(col), driver.sql_literal(val)),
            None => format!("{} IS NULL", driver.quote_ident(col)),
        })
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// Generates individual executable synchronization statements (without BEGIN/COMMIT wrapper)
/// for all selected rows in `report`.
pub fn generate_data_sync_statements(
    driver: DbDriver,
    target_schema: &str,
    target_table: &str,
    report: &DataDiffReport,
) -> Vec<String> {
    let fq = qualify_target(driver, target_schema, target_table);
    let mut stmts = Vec::new();
    for row in report.rows.iter().filter(|r| r.selected) {
        match row.status {
            DataDiffRowStatus::Added => {
                if let Some(vals) = &row.source_row {
                    let cols_sql = report
                        .columns
                        .iter()
                        .map(|c| driver.quote_ident(c))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let vals_sql = vals
                        .iter()
                        .map(|v| driver.sql_literal(v))
                        .collect::<Vec<_>>()
                        .join(", ");
                    stmts.push(format!(
                        "INSERT INTO {fq} ({cols_sql}) VALUES ({vals_sql});"
                    ));
                }
            }
            DataDiffRowStatus::Changed => {
                if !row.field_diffs.is_empty() {
                    let mut set_map = BTreeMap::new();
                    for fd in &row.field_diffs {
                        set_map.insert(&fd.column, &fd.source_val);
                    }
                    let sets = set_map
                        .into_iter()
                        .map(|(col, val)| {
                            format!("{} = {}", driver.quote_ident(col), driver.sql_literal(val))
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    let cond = build_pk_where(driver, &row.pk_values);
                    stmts.push(format!("UPDATE {fq} SET {sets} WHERE {cond};"));
                }
            }
            DataDiffRowStatus::Removed => {
                // Never emit destructive DELETEs from a truncated sample window.
                if report.truncated {
                    continue;
                }
                let cond = build_pk_where(driver, &row.pk_values);
                stmts.push(format!("DELETE FROM {fq} WHERE {cond};"));
            }
        }
    }
    stmts
}

/// Generates a full transactional synchronization script for preview/copy.
pub fn generate_data_sync_script(
    driver: DbDriver,
    target_schema: &str,
    target_table: &str,
    report: &DataDiffReport,
) -> String {
    let stmts = generate_data_sync_statements(driver, target_schema, target_table, report);
    if stmts.is_empty() {
        return "-- No selected row differences to synchronize.".to_string();
    }
    if driver == DbDriver::Sqlserver {
        let mut lines = Vec::with_capacity(stmts.len() + 3);
        lines.push("SET XACT_ABORT ON;".to_string());
        lines.push("BEGIN TRANSACTION;".to_string());
        lines.extend(stmts);
        lines.push("COMMIT TRANSACTION;".to_string());
        return lines.join("\n");
    }
    let (begin, commit) = if driver.is_mysql_family() {
        ("START TRANSACTION;", "COMMIT;")
    } else {
        ("BEGIN;", "COMMIT;")
    };
    let mut lines = Vec::with_capacity(stmts.len() + 2);
    lines.push(begin.to_string());
    lines.extend(stmts);
    lines.push(commit.to_string());
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_added_removed_changed_and_generates_transactional_sync_sql() {
        let cols = vec!["id".into(), "name".into(), "balance".into()];
        let src = RowStore::from_vecs(vec![
            vec![Some("1".into()), Some("Alice".into()), Some("100".into())],
            vec![
                Some("2".into()),
                Some("Bob Updated".into()),
                Some("250".into()),
            ],
            vec![Some("4".into()), Some("Dave".into()), None],
        ]);
        let dst = RowStore::from_vecs(vec![
            vec![Some("1".into()), Some("Alice".into()), Some("100".into())],
            vec![Some("2".into()), Some("Bob".into()), Some("200".into())],
            vec![Some("3".into()), Some("Charlie".into()), Some("300".into())],
        ]);
        let mut report =
            compute_data_diff(&cols, &src, &cols, &dst, &["id".into()]).expect("diff ok");
        assert_eq!(report.identical_count, 1);
        assert_eq!(report.changed_count, 1);
        assert_eq!(report.added_count, 1);
        assert_eq!(report.removed_count, 1);
        assert_eq!(report.rows.len(), 3);

        let script = generate_data_sync_script(DbDriver::Postgres, "public", "accounts", &report);
        assert!(script.starts_with("BEGIN;\n"));
        assert!(script.contains("UPDATE \"public\".\"accounts\" SET \"balance\" = '250', \"name\" = 'Bob Updated' WHERE \"id\" = '2';"));
        assert!(script.contains("INSERT INTO \"public\".\"accounts\" (\"id\", \"name\", \"balance\") VALUES ('4', 'Dave', NULL);"));
        assert!(script.contains("DELETE FROM \"public\".\"accounts\" WHERE \"id\" = '3';"));
        assert!(script.ends_with("\nCOMMIT;"));

        // Unchecking a row omits it from sync SQL
        report.rows[0].selected = false;
        let partial = generate_data_sync_statements(DbDriver::Mysql, "shop", "accounts", &report);
        assert_eq!(partial.len(), 2);
    }
}
