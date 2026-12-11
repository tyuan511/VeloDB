use crate::catalog::DbDriver;
use crate::i18n::tr;
use crate::row_store::RowStore;
use crate::tf;
use crate::types::{ColumnDef, ExportFormat, StagedChange, StagedChangeKind};

pub fn postgres_quote_ident(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

pub fn mysql_quote_ident(ident: &str) -> String {
    format!("`{}`", ident.replace('`', "``"))
}

pub fn postgres_sql_literal(val: &Option<String>) -> String {
    match val {
        None => "NULL".to_string(),
        Some(s) => format!("'{}'", s.replace('\'', "''")),
    }
}

pub fn mysql_sql_literal(val: &Option<String>) -> String {
    match val {
        None => "NULL".to_string(),
        Some(s) => format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''")),
    }
}

pub fn csv_escape_cell(cell: &str) -> String {
    if cell.contains(',') || cell.contains('"') || cell.contains('\n') || cell.contains('\r') {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_string()
    }
}

pub fn format_qualified_table(driver: DbDriver, schema: &str, table: &str) -> String {
    if schema.trim().is_empty() || driver == DbDriver::Sqlite {
        driver.quote_ident(table)
    } else {
        format!(
            "{}.{}",
            driver.quote_ident(schema),
            driver.quote_ident(table)
        )
    }
}

fn pk_where_clause_for_driver(driver: DbDriver, ch: &StagedChange) -> String {
    let pairs = ch.pk_pairs();
    if pairs.is_empty() || pairs.iter().any(|(_, v)| v.is_none()) {
        return "FALSE /* missing PK */".to_string();
    }
    pairs
        .into_iter()
        .map(|(col, val)| {
            format!(
                "{} = {}",
                driver.quote_ident(col),
                driver.sql_literal(&val.map(str::to_string))
            )
        })
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// Format a single staged row mutation for `driver` (`Postgres`/`Sqlite` or `Mysql`/`Mariadb`).
pub fn staged_statement_for_driver(driver: DbDriver, ch: &StagedChange) -> String {
    let fq = format!(
        "{}.{}",
        driver.quote_ident(&ch.schema),
        driver.quote_ident(&ch.table)
    );
    match &ch.kind {
        StagedChangeKind::Update { col, new_val, .. } => {
            let pk_cond = pk_where_clause_for_driver(driver, ch);
            format!(
                "UPDATE {fq} SET {} = {} WHERE {pk_cond};",
                driver.quote_ident(col),
                driver.sql_literal(new_val)
            )
        }
        StagedChangeKind::Insert { values } => {
            if values.is_empty() {
                if driver.is_mysql_family() {
                    format!("INSERT INTO {fq} () VALUES ();")
                } else {
                    format!("INSERT INTO {fq} DEFAULT VALUES;")
                }
            } else {
                let cols: Vec<String> = values.keys().map(|k| driver.quote_ident(k)).collect();
                let vals: Vec<String> = values.values().map(|v| driver.sql_literal(v)).collect();
                format!(
                    "INSERT INTO {fq} ({}) VALUES ({});",
                    cols.join(", "),
                    vals.join(", ")
                )
            }
        }
        StagedChangeKind::Delete => {
            let pk_cond = pk_where_clause_for_driver(driver, ch);
            format!("DELETE FROM {fq} WHERE {pk_cond};")
        }
    }
}

pub fn generate_staged_sql_for_driver(driver: DbDriver, changes: &[StagedChange]) -> String {
    let begin = if driver.is_mysql_family() {
        "START TRANSACTION;"
    } else {
        "BEGIN;"
    };
    let mut lines = Vec::with_capacity(changes.len() + 2);
    lines.push(begin.to_string());
    lines.extend(
        changes
            .iter()
            .map(|ch| staged_statement_for_driver(driver, ch)),
    );
    lines.push("COMMIT;".to_string());
    lines.join("\n")
}

pub fn generate_staged_sql(changes: &[StagedChange]) -> String {
    generate_staged_sql_for_driver(DbDriver::Postgres, changes)
}

pub fn generate_mysql_staged_sql(changes: &[StagedChange]) -> String {
    generate_staged_sql_for_driver(DbDriver::Mysql, changes)
}

pub fn format_dump_ddl(
    driver: DbDriver,
    schema: &str,
    table: &str,
    raw_ddl: &str,
    include_drop: bool,
) -> String {
    let mut out = String::new();
    let q_tbl = format_qualified_table(driver, schema, table);
    out.push_str(&format!(
        "-- ----------------------------\n-- Table: {q_tbl}\n-- ----------------------------\n"
    ));
    if include_drop {
        out.push_str(&format!("DROP TABLE IF EXISTS {q_tbl};\n"));
    }
    let ddl = raw_ddl.trim();
    if !ddl.is_empty() {
        out.push_str(ddl);
        if !ddl.ends_with(';') {
            out.push(';');
        }
        out.push('\n');
    }
    out
}

fn is_dump_numeric_type(data_type: &str) -> bool {
    let dt = data_type.to_ascii_lowercase();
    dt.contains("int")
        || dt.contains("float")
        || dt.contains("double")
        || dt.contains("decimal")
        || dt.contains("numeric")
        || dt.contains("real")
        || dt.contains("serial")
}

pub fn format_dump_inserts(
    driver: DbDriver,
    schema: &str,
    table: &str,
    columns: &[ColumnDef],
    rows: &RowStore,
) -> String {
    if columns.is_empty() || rows.is_empty() {
        return String::new();
    }
    let q_tbl = format_qualified_table(driver, schema, table);
    let q_cols = columns
        .iter()
        .map(|c| driver.quote_ident(&c.name))
        .collect::<Vec<_>>()
        .join(", ");
    let num_flags: Vec<bool> = columns
        .iter()
        .map(|c| is_dump_numeric_type(&c.data_type))
        .collect();
    let mut out = String::new();
    let mut start = 0usize;
    while start < rows.len() {
        let end = (start + 50).min(rows.len());
        let value_tuples: Vec<String> = (start..end)
            .filter_map(|ri| rows.get(ri))
            .map(|row| {
                let vals = (0..columns.len())
                    .map(|ci| {
                        let cell = row.cell(ci);
                        if let Some(raw) = cell {
                            let trimmed = raw.trim();
                            if num_flags[ci]
                                && !trimmed.is_empty()
                                && trimmed.parse::<f64>().is_ok_and(f64::is_finite)
                            {
                                return trimmed.to_string();
                            }
                        }
                        driver.sql_literal(&cell.map(str::to_owned))
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("({vals})")
            })
            .collect();
        out.push_str(&format!(
            "INSERT INTO {q_tbl} ({q_cols}) VALUES\n  {};\n",
            value_tuples.join(",\n  ")
        ));
        start = end;
    }
    out
}

pub fn export_rows(
    columns: &[String],
    rows: &[Vec<Option<String>>],
    schema: &str,
    table: &str,
    fmt: ExportFormat,
) -> String {
    export_rows_for_driver(DbDriver::Postgres, columns, rows, schema, table, fmt)
}

pub fn export_rows_for_driver(
    driver: DbDriver,
    columns: &[String],
    rows: &[Vec<Option<String>>],
    schema: &str,
    table: &str,
    fmt: ExportFormat,
) -> String {
    match fmt {
        ExportFormat::Csv => {
            let mut out = Vec::with_capacity(rows.len() + 1);
            out.push(
                columns
                    .iter()
                    .map(|c| csv_escape_cell(c))
                    .collect::<Vec<_>>()
                    .join(","),
            );
            for r in rows {
                let line: Vec<String> = r
                    .iter()
                    .map(|cell| match cell {
                        None => String::new(),
                        Some(s) => csv_escape_cell(s),
                    })
                    .collect();
                out.push(line.join(","));
            }
            out.join("\n")
        }
        ExportFormat::Tsv => {
            let clean = |s: &str| s.replace('\t', " ").replace('\r', "").replace('\n', " ");
            let mut out = Vec::with_capacity(rows.len() + 1);
            out.push(
                columns
                    .iter()
                    .map(|c| clean(c))
                    .collect::<Vec<_>>()
                    .join("\t"),
            );
            for r in rows {
                let line: Vec<String> = (0..columns.len())
                    .map(|idx| {
                        r.get(idx)
                            .and_then(|v| v.as_deref())
                            .map(clean)
                            .unwrap_or_default()
                    })
                    .collect();
                out.push(line.join("\t"));
            }
            out.join("\n")
        }
        ExportFormat::Xlsx => {
            tf!(
                "Excel 工作簿 (.xlsx) 预览：{table}\n列 ({})：{}\n当前预览行数：{} 行（保存时自动启用首行冻结、表头加粗与自适应列宽，长数字保持文本防止科学计数法截断）",
                "Excel workbook (.xlsx) preview: {table}\nColumns ({}): {}\nPreview rows: {} (auto-enables frozen header row, bold headers, auto-fit column widths, and preserves long numbers as text on save)",
                columns.len(),
                columns.join(", "),
                rows.len()
            )
        }
        ExportFormat::Json | ExportFormat::Ndjson => {
            let to_obj = |r: &Vec<Option<String>>| {
                let mut map = serde_json::Map::new();
                for (idx, col) in columns.iter().enumerate() {
                    let jv = match r.get(idx).and_then(|v| v.as_ref()) {
                        None => serde_json::Value::Null,
                        Some(s) => serde_json::Value::String(s.clone()),
                    };
                    map.insert(col.clone(), jv);
                }
                serde_json::Value::Object(map)
            };
            if fmt == ExportFormat::Json {
                let json_rows: Vec<serde_json::Value> = rows.iter().map(to_obj).collect();
                serde_json::to_string_pretty(&json_rows).unwrap_or_else(|_| "[]".to_string())
            } else {
                rows.iter()
                    .map(|r| {
                        serde_json::to_string(&to_obj(r)).unwrap_or_else(|_| "{}".to_string())
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        ExportFormat::Markdown => {
            if columns.is_empty() {
                return String::new();
            }
            let mut out = Vec::with_capacity(rows.len() + 2);
            out.push(format!(
                "| {} |",
                columns
                    .iter()
                    .map(|c| escape_markdown_cell(c))
                    .collect::<Vec<_>>()
                    .join(" | ")
            ));
            out.push(format!("| {} |", vec!["---"; columns.len()].join(" | ")));
            for r in rows {
                let line = (0..columns.len())
                    .map(|idx| {
                        r.get(idx)
                            .and_then(|v| v.as_deref())
                            .map(escape_markdown_cell)
                            .unwrap_or_else(|| "NULL".to_string())
                    })
                    .collect::<Vec<_>>()
                    .join(" | ");
                out.push(format!("| {line} |"));
            }
            out.join("\n")
        }
        ExportFormat::SqlInsert => {
            let fq = if schema.trim().is_empty() {
                driver.quote_ident(table)
            } else {
                format!(
                    "{}.{}",
                    driver.quote_ident(schema),
                    driver.quote_ident(table)
                )
            };
            let col_list = columns
                .iter()
                .map(|c| driver.quote_ident(c))
                .collect::<Vec<_>>()
                .join(", ");
            rows.iter()
                .map(|r| {
                    let vals = r
                        .iter()
                        .map(|cell| driver.sql_literal(cell))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("INSERT INTO {fq} ({col_list}) VALUES ({vals});")
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
    }
}

pub fn format_sql(sql: &str, uppercase_keywords: bool, indent_spaces: u8) -> String {
    let options = sqlformat::FormatOptions {
        indent: sqlformat::Indent::Spaces(indent_spaces),
        uppercase: Some(uppercase_keywords),
        lines_between_queries: 2,
        ..Default::default()
    };
    sqlformat::format(sql, &sqlformat::QueryParams::None, &options)
}

pub fn contains_write_sql_keyword(sql: &str) -> bool {
    let bytes = sql.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i < bytes.len() && depth > 0 {
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if b == b'\'' || b == b'"' {
            let q = b;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == q {
                    if i + 1 < bytes.len() && bytes[i + 1] == q {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'$' {
            let mut j = i + 1;
            if j < bytes.len() && !bytes[j].is_ascii_digit() {
                while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                    j += 1;
                }
            }
            if j < bytes.len() && bytes[j] == b'$' && (j == i + 1 || !bytes[i + 1].is_ascii_digit())
            {
                let tag = &bytes[i..=j];
                i = j + 1;
                let mut found = false;
                while i + tag.len() <= bytes.len() {
                    if &bytes[i..i + tag.len()] == tag {
                        i += tag.len();
                        found = true;
                        break;
                    }
                    i += 1;
                }
                if !found {
                    i = bytes.len();
                }
                continue;
            }
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &sql[start..i];
            if matches!(
                word.to_ascii_uppercase().as_str(),
                "INSERT"
                    | "UPDATE"
                    | "DELETE"
                    | "MERGE"
                    | "CREATE"
                    | "ALTER"
                    | "DROP"
                    | "TRUNCATE"
                    | "COPY"
                    | "GRANT"
                    | "REVOKE"
                    | "CALL"
                    | "DO"
            ) {
                return true;
            }
            continue;
        }
        i += 1;
    }
    false
}

pub fn is_postgres_read_only_sql(sql: &str) -> bool {
    let stripped = strip_sql_leading_comments(sql);
    let tok_end = stripped
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .unwrap_or(stripped.len());
    let first = stripped[..tok_end].to_ascii_uppercase();
    match first.as_str() {
        "SELECT" | "SHOW" | "VALUES" | "TABLE" => true,
        "WITH" | "EXPLAIN" => !contains_write_sql_keyword(stripped),
        _ => false,
    }
}

pub fn is_mysql_read_only_sql(sql: &str) -> bool {
    let trimmed = sql.trim_start();
    let upper = trimmed
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            !t.starts_with("--") && !t.starts_with('#')
        })
        .collect::<Vec<_>>()
        .join(" ")
        .trim_start()
        .to_uppercase();
    upper.starts_with("SELECT")
        || upper.starts_with("WITH")
        || upper.starts_with("EXPLAIN")
        || upper.starts_with("SHOW")
        || upper.starts_with("DESCRIBE")
        || upper.starts_with("DESC ")
        || upper.starts_with("VALUES")
}

/// Returns true when `sql` is a read-only statement that can safely be passed to `EXPLAIN (ANALYZE, ...)`.
pub fn is_explainable_read_only_sql(sql: &str) -> bool {
    let inner = strip_explain_prefix(sql);
    let tok_end = inner
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .unwrap_or(inner.len());
    let first = inner[..tok_end].to_ascii_uppercase();
    matches!(first.as_str(), "SELECT" | "VALUES" | "TABLE" | "WITH")
        && !contains_write_sql_keyword(inner)
}

/// Escape a cell value for GitHub-Flavored Markdown table output without breaking `\|` sequences.
pub fn escape_markdown_cell(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                let mut backslashes = 1usize;
                while chars.peek() == Some(&'\\') {
                    chars.next();
                    backslashes += 1;
                }
                if chars.peek() == Some(&'|') {
                    chars.next();
                    for _ in 0..(backslashes * 2) {
                        out.push('\\');
                    }
                    out.push_str("\\|");
                } else {
                    for _ in 0..backslashes {
                        out.push('\\');
                    }
                }
            }
            '|' => out.push_str("\\|"),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push_str("<br>");
            }
            '\n' => out.push_str("<br>"),
            other => out.push(other),
        }
    }
    out
}

mod analysis;
pub use analysis::*;
