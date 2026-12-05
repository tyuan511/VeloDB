use super::*;

pub(super) const SQL_KEYWORDS: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "AND",
    "OR",
    "NOT",
    "IN",
    "IS NULL",
    "IS NOT NULL",
    "LIKE",
    "BETWEEN",
    "JOIN",
    "LEFT JOIN",
    "RIGHT JOIN",
    "INNER JOIN",
    "OUTER JOIN",
    "ON",
    "AS",
    "DISTINCT",
    "GROUP BY",
    "HAVING",
    "ORDER BY",
    "ASC",
    "DESC",
    "LIMIT",
    "OFFSET",
    "UNION",
    "UNION ALL",
    "INSERT INTO",
    "VALUES",
    "UPDATE",
    "SET",
    "DELETE FROM",
    "CREATE TABLE",
    "ALTER TABLE",
    "DROP TABLE",
    "EXPLAIN",
    "SHOW TABLES",
    "SHOW DATABASES",
    "DESCRIBE",
    "CASE",
    "WHEN",
    "THEN",
    "ELSE",
    "END",
    "WITH",
    "EXISTS",
];

pub(super) const SQL_FUNCTIONS: &[(&str, &str)] = &[
    ("COUNT(*)", "Aggregate row count"),
    ("SUM()", "Aggregate sum"),
    ("AVG()", "Aggregate average"),
    ("MIN()", "Aggregate minimum"),
    ("MAX()", "Aggregate maximum"),
    ("COALESCE()", "Return first non-NULL expression"),
    ("IFNULL()", "MySQL: return fallback when NULL"),
    ("CONCAT()", "Concatenate strings"),
    ("SUBSTRING()", "Extract substring"),
    ("LOWER()", "Convert to lowercase"),
    ("UPPER()", "Convert to uppercase"),
    ("TRIM()", "Strip leading/trailing whitespace"),
    ("NOW()", "Current timestamp"),
    ("DATABASE()", "Current MySQL database name"),
    ("CURRENT_SCHEMA()", "Current PostgreSQL schema name"),
    ("JSON_EXTRACT()", "Extract value from JSON"),
];

pub(super) fn extract_prefix_and_qualifier(text: &Rope, offset: usize) -> (Option<String>, String) {
    let end = text.floor_char_boundary(offset.min(text.len()));
    let len = text
        .bytes_at(end)
        .reversed()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(*b, b'_' | b'.' | b'`' | b'"'))
        .count();
    let token = text.slice(end - len..end).to_string();
    if let Some(dot_pos) = token.rfind('.') {
        let qualifier = token[..dot_pos]
            .trim_matches(|c| c == '`' || c == '"')
            .to_lowercase();
        let prefix = token[dot_pos + 1..]
            .trim_matches(|c| c == '`' || c == '"')
            .to_lowercase();
        (Some(qualifier), prefix)
    } else {
        let prefix = token.trim_matches(|c| c == '`' || c == '"').to_lowercase();
        (None, prefix)
    }
}

pub(super) fn word_at_offset(text: &Rope, offset: usize) -> Option<String> {
    if offset > text.len() || !text.is_char_boundary(offset) {
        return None;
    }
    let is_ident = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
    let before = text
        .bytes_at(offset)
        .reversed()
        .take_while(is_ident)
        .count();
    let after = text.bytes_at(offset).take_while(is_ident).count();
    (before + after > 0).then(|| text.slice(offset - before..offset + after).to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SqlClauseContext {
    FromOrJoin,
    OnClause,
    ColumnExpr,
    Other,
}

pub(super) fn strip_ident_quotes(s: &str) -> String {
    s.trim_matches(|c| matches!(c, '`' | '"' | '[' | ']'))
        .to_ascii_lowercase()
}

pub(super) fn is_clause_stopper(word_upper: &str) -> bool {
    matches!(
        word_upper,
        "WHERE"
            | "ON"
            | "SET"
            | "JOIN"
            | "INNER"
            | "LEFT"
            | "RIGHT"
            | "FULL"
            | "OUTER"
            | "CROSS"
            | "ORDER"
            | "GROUP"
            | "HAVING"
            | "LIMIT"
            | "OFFSET"
            | "UNION"
            | "EXCEPT"
            | "INTERSECT"
            | "VALUES"
            | "SELECT"
            | "FROM"
            | "AND"
            | "OR"
            | "USING"
            | "WINDOW"
            | "RETURNING"
    )
}

/// Extracts `(alias_to_table, referenced_tables)` from a SQL query.
pub(super) fn extract_sql_aliases(sql: &str) -> (HashMap<String, String>, Vec<String>) {
    let mut aliases = HashMap::new();
    let mut tables = Vec::new();
    let tokens: Vec<String> = sql
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | ';'))
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect();
    let mut i = 0;
    while i < tokens.len() {
        let upper = tokens[i].to_ascii_uppercase();
        if matches!(upper.as_str(), "FROM" | "JOIN" | "UPDATE" | "INTO") {
            if let Some(raw_tbl) = tokens.get(i + 1) {
                let tbl_upper = raw_tbl.to_ascii_uppercase();
                if !is_clause_stopper(&tbl_upper) {
                    let tbl = raw_tbl
                        .rsplit('.')
                        .next()
                        .map(strip_ident_quotes)
                        .unwrap_or_default();
                    if !tbl.is_empty() {
                        if !tables.contains(&tbl) {
                            tables.push(tbl.clone());
                        }
                        // Check for optional `[AS] alias`
                        let mut next_idx = i + 2;
                        if tokens
                            .get(next_idx)
                            .is_some_and(|t| t.eq_ignore_ascii_case("AS"))
                        {
                            next_idx += 1;
                        }
                        if let Some(cand) = tokens.get(next_idx) {
                            let cand_upper = cand.to_ascii_uppercase();
                            if !is_clause_stopper(&cand_upper)
                                && cand
                                    .chars()
                                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '`' | '"'))
                            {
                                let alias = strip_ident_quotes(cand);
                                if !alias.is_empty() && alias != tbl {
                                    aliases.insert(alias, tbl.clone());
                                }
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
    (aliases, tables)
}

pub(super) fn detect_sql_clause(sql_before_cursor: &str) -> SqlClauseContext {
    for tok in sql_before_cursor
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .rev()
        .filter(|t| !t.is_empty())
    {
        match tok.to_ascii_uppercase().as_str() {
            "FROM" | "JOIN" | "INTO" | "UPDATE" => return SqlClauseContext::FromOrJoin,
            "ON" => return SqlClauseContext::OnClause,
            "SELECT" | "WHERE" | "HAVING" | "SET" | "BY" => return SqlClauseContext::ColumnExpr,
            _ => {}
        }
    }
    SqlClauseContext::Other
}

