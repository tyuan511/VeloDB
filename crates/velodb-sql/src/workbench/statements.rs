use super::*;

/// Extracts top-level uppercase SQL tokens outside quotes, comments, and parenthesized sub-expressions.
pub(super) fn sql_top_level_keywords(sql: &str) -> Vec<String> {
    let bytes = sql.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    let mut paren_depth = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // Line comment --
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comment /* ... */
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            let mut depth = 1usize;
            while i < bytes.len() && depth > 0 {
                if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // PostgreSQL dollar-quoted string ($tag$...$tag$)
        if b == b'$' {
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'$' {
                let tag = &bytes[i..=j];
                i = j + 1;
                while i + tag.len() <= bytes.len() {
                    if &bytes[i..i + tag.len()] == tag {
                        i += tag.len();
                        break;
                    }
                    i += 1;
                }
                continue;
            }
        }
        // Quoted string or identifier
        if b == b'\'' || b == b'"' || b == b'`' {
            let q = b;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && q == b'\'' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == q {
                    if bytes.get(i + 1) == Some(&q) {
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
        if b == b'(' {
            paren_depth += 1;
            i += 1;
            continue;
        }
        if b == b')' {
            paren_depth = paren_depth.saturating_sub(1);
            i += 1;
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            if paren_depth == 0 {
                tokens.push(sql[start..i].to_ascii_uppercase());
            }
            continue;
        }
        i += 1;
    }
    tokens
}

/// Inspects statements before execution and returns human-readable warnings for
/// destructive operations (DROP, TRUNCATE, DELETE/UPDATE without WHERE, ALTER ... DROP,
/// or Redis FLUSHDB/FLUSHALL).
pub fn detect_dangerous_sql(statements: &[String], uses_json: bool) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut push_unique = |msg: String| {
        if !warnings.contains(&msg) {
            warnings.push(msg);
        }
    };

    for stmt in statements {
        let trimmed = stmt.trim();
        if trimmed.is_empty() {
            continue;
        }
        if uses_json {
            if trimmed.starts_with('{') {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
                    let mut check_redis_cmd = |arr: &[serde_json::Value]| {
                        if let Some(cmd) = arr.first().and_then(|v| v.as_str()) {
                            let upper = cmd.to_ascii_uppercase();
                            if matches!(
                                upper.as_str(),
                                "FLUSHDB" | "FLUSHALL" | "SHUTDOWN" | "SWAPDB" | "EVAL" | "EVALSHA"
                            ) {
                                push_unique(tf!(
                                    "包含高危 Redis 命令 {upper}（可能清空/替换数据、执行脚本或停服）",
                                    "Contains dangerous Redis command {upper} (may flush/replace data, run scripts, or shut down)"
                                ));
                            }
                        }
                    };
                    if let Some(arr) = val.get("command").and_then(|c| c.as_array()) {
                        check_redis_cmd(arr);
                    }
                    if let Some(cmds) = val.get("commands").and_then(|c| c.as_array()) {
                        for item in cmds {
                            if let Some(arr) = item.as_array() {
                                check_redis_cmd(arr);
                            }
                        }
                    }
                    let pipeline_stages = val
                        .get("aggregate")
                        .or_else(|| val.get("pipeline"))
                        .and_then(|p| p.as_array());
                    if let Some(stages) = pipeline_stages {
                        if stages.iter().any(|stage| {
                            stage.as_object().is_some_and(|obj| {
                                obj.contains_key("$out") || obj.contains_key("$merge")
                            })
                        }) {
                            push_unique(
                                tr(
                                    "聚合管道包含 $out / $merge 写阶段（可能覆盖目标集合数据）",
                                    "Aggregation pipeline contains $out / $merge write stage (may overwrite target collection)",
                                )
                                .to_string(),
                            );
                        }
                    }
                    if val.get("drop").is_some()
                        || val
                            .get("op")
                            .and_then(|o| o.as_str())
                            .is_some_and(|o| o.eq_ignore_ascii_case("drop_collection"))
                        || val
                            .get("action")
                            .and_then(|a| a.as_str())
                            .is_some_and(|a| a.eq_ignore_ascii_case("drop"))
                    {
                        push_unique(
                            tr(
                                "包含删除集合/数据库操作",
                                "Contains collection/database drop operation",
                            )
                            .to_string(),
                        );
                    }
                }
            } else if let Ok(cmds) = parse_redis_cli_commands(trimmed) {
                for argv in cmds {
                    if let Some(first) = argv.first().and_then(|v| v.as_str()) {
                        let upper = first.to_ascii_uppercase();
                        if matches!(
                            upper.as_str(),
                            "FLUSHDB" | "FLUSHALL" | "SHUTDOWN" | "SWAPDB" | "EVAL" | "EVALSHA"
                        ) {
                            push_unique(tf!(
                                "包含高危 Redis 命令 {upper}（可能清空/替换数据、执行脚本或停服）",
                                "Contains dangerous Redis command {upper} (may flush/replace data, run scripts, or shut down)"
                            ));
                        }
                    }
                }
            } else {
                for line in trimmed.lines() {
                    let l = line.trim();
                    if l.is_empty() || l.starts_with('#') || l.starts_with("--") {
                        continue;
                    }
                    let first = l
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .trim_matches(|c| c == '"' || c == '\'')
                        .to_ascii_uppercase();
                    if matches!(
                        first.as_str(),
                        "FLUSHDB" | "FLUSHALL" | "SHUTDOWN" | "SWAPDB" | "EVAL" | "EVALSHA"
                    ) {
                        push_unique(tf!(
                            "包含高危 Redis 命令 {first}（可能清空/替换数据、执行脚本或停服）",
                            "Contains dangerous Redis command {first} (may flush/replace data, run scripts, or shut down)"
                        ));
                    }
                }
            }
            continue;
        }

        let kws = sql_top_level_keywords(trimmed);
        let Some(first) = kws.first().map(|s| s.as_str()) else {
            continue;
        };
        // For CTEs (`WITH ... DELETE/UPDATE ...`), inspect from the top-level DML verb onward.
        let (verb, rest): (&str, &[String]) = if first == "WITH" {
            match kws.iter().position(|k| {
                matches!(
                    k.as_str(),
                    "DELETE" | "UPDATE" | "INSERT" | "SELECT" | "MERGE"
                )
            }) {
                Some(idx) => (kws[idx].as_str(), &kws[idx + 1..]),
                None => continue,
            }
        } else {
            (first, &kws[1..])
        };
        match verb {
            "DROP" => {
                let target = rest
                    .first()
                    .map(|s| s.as_str())
                    .unwrap_or(tr("对象", "object"));
                push_unique(tf!(
                    "包含 DROP {target} 语句（将永久删除对象及数据）",
                    "Contains DROP {target} statement (permanently deletes object and data)"
                ));
            }
            "TRUNCATE" => {
                push_unique(
                    tr(
                        "包含 TRUNCATE 语句（将不可恢复地清空整表数据）",
                        "Contains TRUNCATE statement (irreversibly empties the entire table)",
                    )
                    .to_string(),
                );
            }
            "DELETE" if !rest.iter().any(|k| k == "WHERE") => {
                push_unique(
                    tr(
                        "DELETE 语句缺少 WHERE 条件（将删除整表所有数据）",
                        "DELETE statement has no WHERE clause (will delete all rows)",
                    )
                    .to_string(),
                );
            }
            "UPDATE" if !rest.iter().any(|k| k == "WHERE") => {
                push_unique(
                    tr(
                        "UPDATE 语句缺少 WHERE 条件（将修改整表所有数据）",
                        "UPDATE statement has no WHERE clause (will modify all rows)",
                    )
                    .to_string(),
                );
            }
            "ALTER" if rest.iter().any(|k| k == "DROP") => {
                push_unique(
                    tr(
                        "包含 ALTER ... DROP 语句（将删除表列、索引或约束）",
                        "Contains ALTER ... DROP statement (will drop columns, indexes, or constraints)",
                    )
                    .to_string(),
                );
            }
            _ => {}
        }
    }

    warnings
}

/// Splits SQL text on top-level semicolons while ignoring semicolons inside
/// quotes, comments, or PostgreSQL dollar-quoted strings.
pub fn split_sql_statements(text: &str) -> Vec<SqlStatementSpan> {
    split_sql_statements_with_escapes(text, false)
}

pub fn split_sql_statements_with_escapes(
    text: &str,
    backslash_escapes: bool,
) -> Vec<SqlStatementSpan> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut stmt_start = 0usize;
    let mut i = 0usize;

    let push_span = |spans: &mut Vec<SqlStatementSpan>, raw_start: usize, raw_end: usize| {
        if raw_start >= raw_end || raw_end > text.len() {
            return;
        }
        let slice = &text[raw_start..raw_end];
        let trimmed_start_ws = slice.len() - slice.trim_start().len();
        let trimmed_end_ws = slice.len() - slice.trim_end().len();
        let start = raw_start + trimmed_start_ws;
        let end = raw_end - trimmed_end_ws;
        if start < end && has_executable_sql(&text[start..end]) {
            spans.push(SqlStatementSpan {
                start,
                end,
                sql: text[start..end].to_string(),
            });
        }
    };

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\'' || b == b'"' || b == b'`' {
            let quote = b;
            let is_pg_escape_str = quote == b'\''
                && i > 0
                && matches!(bytes[i - 1], b'E' | b'e')
                && (i == 1 || !(bytes[i - 2].is_ascii_alphanumeric() || bytes[i - 2] == b'_'));
            let allow_backslash = quote == b'\'' && (backslash_escapes || is_pg_escape_str);
            i += 1;
            while i < bytes.len() {
                if allow_backslash && bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    if i + 1 < bytes.len() && bytes[i + 1] == quote {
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
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            let mut depth = 1usize;
            while i < bytes.len() && depth > 0 {
                if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if b == b'$' {
            if let Some((after_open, tag)) = parse_dollar_tag(bytes, i) {
                i = after_open;
                while i < bytes.len() {
                    if bytes[i..].starts_with(&tag) {
                        i += tag.len();
                        break;
                    }
                    i += 1;
                }
                continue;
            }
        }
        if b == b';' {
            push_span(&mut spans, stmt_start, i);
            i += 1;
            stmt_start = i;
            continue;
        }
        i += 1;
    }

    push_span(&mut spans, stmt_start, bytes.len());
    spans
}

pub fn statement_at_cursor(
    text: &str,
    cursor_byte: usize,
    backslash_escapes: bool,
) -> Option<String> {
    let spans = split_sql_statements_with_escapes(text, backslash_escapes);
    if spans.is_empty() {
        return None;
    }
    let cursor = cursor_byte.min(text.len());
    if let Some(found) = spans.iter().find(|s| cursor >= s.start && cursor <= s.end) {
        return Some(found.sql.clone());
    }
    // If cursor is on trailing whitespace/semicolon right after a statement, pick the preceding one.
    if let Some(prev) = spans.iter().rev().find(|s| s.end <= cursor) {
        return Some(prev.sql.clone());
    }
    spans.first().map(|s| s.sql.clone())
}

pub fn select_sql_to_run(
    text: &str,
    selection: std::ops::Range<usize>,
    cursor_byte: usize,
    run_behavior: &str,
    uses_json: bool,
    backslash_escapes: bool,
) -> Vec<String> {
    if !selection.is_empty() && selection.end <= text.len() {
        let selected = &text[selection];
        if !selected.trim().is_empty() {
            if uses_json {
                return vec![selected.trim().to_string()];
            }
            return split_sql_statements_with_escapes(selected, backslash_escapes)
                .into_iter()
                .map(|s| s.sql)
                .collect();
        }
    }
    if uses_json {
        let trimmed = text.trim();
        return if trimmed.is_empty() {
            Vec::new()
        } else {
            vec![trimmed.to_string()]
        };
    }
    if run_behavior == "statement" {
        statement_at_cursor(text, cursor_byte, backslash_escapes)
            .into_iter()
            .collect()
    } else {
        split_sql_statements_with_escapes(text, backslash_escapes)
            .into_iter()
            .map(|s| s.sql)
            .collect()
    }
}

/// Returns `(1-based current statement index, total executable statements)` for the cursor position.
pub fn cursor_statement_index(
    text: &str,
    cursor_byte: usize,
    backslash_escapes: bool,
) -> Option<(usize, usize)> {
    let spans = split_sql_statements_with_escapes(text, backslash_escapes);
    let total = spans.len();
    if total == 0 {
        return None;
    }
    let cursor = cursor_byte.min(text.len());
    if let Some(pos) = spans.iter().position(|s| cursor >= s.start && cursor <= s.end) {
        return Some((pos + 1, total));
    }
    if let Some(pos) = spans.iter().rposition(|s| s.end <= cursor) {
        return Some((pos + 1, total));
    }
    Some((1, total))
}

/// Lexer-backed extraction of the target table identifier for destructive statements
/// (`DELETE FROM [ONLY] tbl`, `UPDATE [ONLY] tbl`, `TRUNCATE [TABLE] [ONLY] tbl`) so
/// the UI can safely run a read-only `SELECT COUNT(*)` impact estimate before confirmation.
/// Returns `None` for multi-table targets (`TRUNCATE a, b`), subqueries, or invalid syntax.
pub fn extract_dangerous_target_table(sql: &str) -> Option<String> {
    use velodb_core::lexer::{scan_significant, Sig};
    let sigs = scan_significant(sql, true);
    let first = match sigs.first() {
        Some(Sig::Word(w)) => w.to_ascii_uppercase(),
        _ => return None,
    };
    let mut idx = match first.as_str() {
        "DELETE" => {
            if matches!(sigs.get(1), Some(Sig::Word(w)) if w.eq_ignore_ascii_case("FROM")) {
                2
            } else {
                return None;
            }
        }
        "UPDATE" => 1,
        "TRUNCATE" => {
            if matches!(sigs.get(1), Some(Sig::Word(w)) if w.eq_ignore_ascii_case("TABLE")) {
                2
            } else {
                1
            }
        }
        _ => return None,
    };
    if matches!(sigs.get(idx), Some(Sig::Word(w)) if w.eq_ignore_ascii_case("ONLY")) {
        idx += 1;
    }
    let fmt_ident = |sig: &Sig<'_>| -> Option<String> {
        match sig {
            Sig::Word(w) => Some((*w).to_string()),
            Sig::Quoted(q) if !q.is_empty() && !q.contains('\0') => {
                Some(format!("\"{}\"", q.replace('"', "\"\"")))
            }
            _ => None,
        }
    };
    let part1 = fmt_ident(sigs.get(idx)?)?;
    idx += 1;
    let target = if matches!(sigs.get(idx), Some(Sig::Dot)) {
        idx += 1;
        let part2 = fmt_ident(sigs.get(idx)?)?;
        idx += 1;
        format!("{part1}.{part2}")
    } else {
        part1
    };
    // Reject comma-separated multi-table targets (e.g. `TRUNCATE a, b` would become a Cartesian join).
    if matches!(sigs.get(idx), Some(Sig::Comma)) {
        return None;
    }
    Some(target)
}

/// Returns true when a table WHERE filter has no SQL comparison/logical operator
/// and will therefore fall back to a full-table bare-term search across text columns.
pub fn is_bare_term_filter(where_clause: &str) -> bool {
    let trimmed = where_clause.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let has_op = trimmed.contains('=')
        || trimmed.contains('>')
        || trimmed.contains('<')
        || trimmed.contains('!')
        || lower.contains(" like ")
        || lower.contains(" ilike ")
        || lower.contains(" in ")
        || lower.contains(" in(")
        || lower.contains(" is ")
        || lower.contains(" between ")
        || lower.contains(" regexp ")
        || lower.contains(" match ");
    !has_op
}

