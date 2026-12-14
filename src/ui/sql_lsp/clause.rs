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
    ExpectTable,
    AfterTable,
    ExpectAlias,
    OnClause,
    ColumnExpr,
    StatementStart,
}

thread_local! {
    static SQL_PARSER: std::cell::RefCell<tree_sitter::Parser> = {
        let mut parser = tree_sitter::Parser::new();
        let lang: tree_sitter::Language = tree_sitter_sequel::LANGUAGE.into();
        parser
            .set_language(&lang)
            .expect("failed to load tree-sitter-sequel grammar");
        std::cell::RefCell::new(parser)
    };
}

pub(super) fn strip_trailing_prefix<'a>(sql_before_cursor: &'a str, prefix: &str) -> &'a str {
    if prefix.is_empty() {
        return sql_before_cursor;
    }
    let bytes = sql_before_cursor.as_bytes();
    let mut start = bytes.len();
    while start > 0 {
        let b = bytes[start - 1];
        if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'`' | b'"') {
            start -= 1;
        } else {
            break;
        }
    }
    let tail = &sql_before_cursor[start..];
    let trimmed = tail.trim_matches(|c| c == '`' || c == '"');
    if trimmed.eq_ignore_ascii_case(prefix) {
        &sql_before_cursor[..start]
    } else {
        sql_before_cursor
    }
}

fn is_ignorable_leaf(node: tree_sitter::Node<'_>) -> bool {
    if node.kind() == "comment" || node.is_missing() {
        return true;
    }
    if node.start_byte() == node.end_byte()
        && (node.kind().starts_with("keyword_") || matches!(node.kind(), ")" | ";"))
    {
        return true;
    }
    false
}

fn rightmost_leaf(node: tree_sitter::Node<'_>) -> Option<tree_sitter::Node<'_>> {
    let count = node.child_count();
    if count == 0 {
        return (!is_ignorable_leaf(node)).then_some(node);
    }
    for i in (0..count).rev() {
        if let Some(child) = node.child(i) {
            if is_ignorable_leaf(child) {
                continue;
            }
            if let Some(found) = rightmost_leaf(child) {
                return Some(found);
            }
        }
    }
    None
}

fn prev_meaningful_sibling(node: tree_sitter::Node<'_>) -> Option<tree_sitter::Node<'_>> {
    let mut cur = node.prev_sibling();
    while let Some(s) = cur {
        if !is_ignorable_leaf(s) {
            return Some(s);
        }
        cur = s.prev_sibling();
    }
    None
}

fn from_ends_with_relation(node: tree_sitter::Node<'_>) -> bool {
    node.kind() == "from"
        && node
            .children(&mut node.walk())
            .last()
            .is_some_and(|c| c.kind() == "relation")
}

fn classify_error_node(err: tree_sitter::Node<'_>) -> Option<SqlClauseContext> {
    let count = err.child_count();
    for i in (0..count).rev() {
        let Some(c) = err.child(i) else { continue };
        if is_ignorable_leaf(c) {
            continue;
        }
        match c.kind() {
            "keyword_on" => return Some(SqlClauseContext::OnClause),
            "keyword_where" | "keyword_having" | "keyword_select" | "keyword_set"
            | "keyword_values" | "keyword_returning" | "keyword_and" | "keyword_or" => {
                return Some(SqlClauseContext::ColumnExpr);
            }
            "keyword_from" | "keyword_join" | "keyword_into" | "keyword_update"
            | "keyword_table" | "keyword_truncate" => {
                return Some(SqlClauseContext::ExpectTable);
            }
            "relation" | "object_reference" | "identifier" => {
                return Some(SqlClauseContext::AfterTable);
            }
            _ => {}
        }
    }
    None
}

pub(super) fn detect_sql_clause(sql_before_cursor: &str, prefix: &str) -> SqlClauseContext {
    let before_prefix = strip_trailing_prefix(sql_before_cursor, prefix);
    if before_prefix.trim().is_empty() {
        return SqlClauseContext::StatementStart;
    }
    let tree = SQL_PARSER.with(|parser| parser.borrow_mut().parse(before_prefix, None));
    let Some(tree) = tree else {
        return SqlClauseContext::StatementStart;
    };
    let Some(leaf) = rightmost_leaf(tree.root_node()) else {
        return SqlClauseContext::StatementStart;
    };

    match leaf.kind() {
        ";" => return SqlClauseContext::StatementStart,
        "keyword_as" => return SqlClauseContext::ExpectAlias,
        "keyword_from" | "keyword_join" | "keyword_into" | "keyword_update"
        | "keyword_truncate" => return SqlClauseContext::ExpectTable,
        "keyword_table" => {
            if prev_meaningful_sibling(leaf).is_some_and(|s| s.kind() == "keyword_create") {
                return SqlClauseContext::ExpectAlias;
            }
            return SqlClauseContext::ExpectTable;
        }
        "keyword_exists" => {
            if prev_meaningful_sibling(leaf).is_some_and(|s| s.kind() == "keyword_if") {
                return SqlClauseContext::ExpectTable;
            }
            return SqlClauseContext::StatementStart;
        }
        "keyword_on" => return SqlClauseContext::OnClause,
        "keyword_select" | "keyword_where" | "keyword_having" | "keyword_set"
        | "keyword_by" | "keyword_and" | "keyword_or" | "keyword_not" | "keyword_in"
        | "keyword_like" | "keyword_between" | "keyword_values" | "keyword_returning"
        | "keyword_using" | "keyword_case" | "keyword_when" | "keyword_then"
        | "keyword_else" => return SqlClauseContext::ColumnExpr,
        "keyword_union" | "keyword_except" | "keyword_intersect" => {
            return SqlClauseContext::StatementStart;
        }
        "keyword_all" => {
            if prev_meaningful_sibling(leaf).is_some_and(|s| s.kind() == "keyword_union") {
                return SqlClauseContext::StatementStart;
            }
            return SqlClauseContext::ColumnExpr;
        }
        "," => {
            let parent_kind = leaf.parent().map(|p| p.kind());
            if matches!(parent_kind, Some("from" | "join" | "cross_join")) {
                return SqlClauseContext::ExpectTable;
            }
            if parent_kind == Some("ERROR") {
                if let Some(prev) = leaf.parent().and_then(prev_meaningful_sibling) {
                    if from_ends_with_relation(prev) {
                        return SqlClauseContext::ExpectTable;
                    }
                    if prev.kind() == "statement"
                        && prev
                            .children(&mut prev.walk())
                            .last()
                            .is_some_and(from_ends_with_relation)
                    {
                        return SqlClauseContext::ExpectTable;
                    }
                }
            }
            return SqlClauseContext::ColumnExpr;
        }
        "(" => {
            if let Some(prev) = prev_meaningful_sibling(leaf) {
                if matches!(
                    prev.kind(),
                    "keyword_from"
                        | "keyword_join"
                        | "keyword_as"
                        | "keyword_exists"
                        | "keyword_union"
                        | "keyword_all"
                        | "keyword_with"
                ) {
                    return SqlClauseContext::StatementStart;
                }
            }
            if leaf
                .parent()
                .and_then(prev_meaningful_sibling)
                .is_some_and(|s| {
                    matches!(
                        s.kind(),
                        "keyword_from" | "keyword_join" | "keyword_as" | "keyword_exists"
                    )
                })
            {
                return SqlClauseContext::StatementStart;
            }
            return SqlClauseContext::ColumnExpr;
        }
        ")" => {
            if let Some(p) = leaf.parent() {
                match p.kind() {
                    "cte" => return SqlClauseContext::StatementStart,
                    "subquery" => {
                        if p.parent().is_some_and(|gp| gp.kind() == "relation") {
                            return SqlClauseContext::AfterTable;
                        }
                    }
                    "list" => {
                        if p.parent()
                            .is_some_and(|gp| matches!(gp.kind(), "join" | "ERROR"))
                        {
                            return SqlClauseContext::AfterTable;
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }

    let mut cur = Some(leaf);
    while let Some(node) = cur {
        match node.kind() {
            "object_reference" => {
                let pkind = node.parent().map(|p| p.kind());
                if matches!(
                    pkind,
                    Some("relation" | "from" | "drop_table" | "truncate" | "ERROR")
                ) {
                    if node.start_byte() == node.end_byte() {
                        return SqlClauseContext::ExpectTable;
                    } else {
                        return SqlClauseContext::AfterTable;
                    }
                }
            }
            "relation" => return SqlClauseContext::AfterTable,
            "ERROR" => {
                if let Some(c) = classify_error_node(node) {
                    return c;
                }
            }
            "join" | "cross_join" | "lateral_join" => {
                let has_on = node
                    .children(&mut node.walk())
                    .any(|c| c.kind() == "keyword_on");
                if has_on {
                    return SqlClauseContext::OnClause;
                } else {
                    return SqlClauseContext::AfterTable;
                }
            }
            "where" | "select" | "select_expression" | "group_by" | "order_by"
            | "having" | "assignment" | "returning" | "values" | "column" | "list" => {
                return SqlClauseContext::ColumnExpr;
            }
            "from" | "limit" => return SqlClauseContext::AfterTable,
            _ => {}
        }
        cur = node.parent();
    }

    SqlClauseContext::StatementStart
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

