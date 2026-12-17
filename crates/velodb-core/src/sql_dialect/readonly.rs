use crate::lexer::{tokenize_sql, Token, TokenKind};
use crate::sql_dialect::strip_explain_prefix;
use std::cell::RefCell;
use tree_sitter::{Node, Parser};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqlReadDialect {
    Postgres,
    Mysql,
    Clickhouse,
    Sqlserver,
    Sqlite,
}

thread_local! {
    static SQL_READONLY_PARSER: RefCell<Parser> = {
        let mut parser = Parser::new();
        let lang: tree_sitter::Language = tree_sitter_sequel::LANGUAGE.into();
        parser
            .set_language(&lang)
            .expect("failed to load tree-sitter-sequel grammar");
        RefCell::new(parser)
    };
}

/// Returns true when `sql` is a single read-only SQL statement for `dialect`.
///
/// Validation strategy:
/// 1. Tokenize with `velodb-core::lexer::tokenize_sql` to strip `--`, `#`, and nested `/* */`
///    comments and enforce single-statement execution (`;` outside strings/comments).
/// 2. Unwrap outer `EXPLAIN ...` options (`EXPLAIN (ANALYZE)`, `EXPLAIN FORMAT=JSON`, etc.)
///    and validate the inner statement.
/// 3. Parse with `tree-sitter-sequel` CST; when error-free, inspect the AST directly.
/// 4. When dialect-specific read-only syntax (e.g. `SHOW DATABASES`, `DESCRIBE`, `VALUES`,
///    `EXISTS TABLE`, `SELECT ... FORMAT JSON`, `SELECT TOP ...`) produces a CST error node,
///    fall back to a strict comment/string-aware token scanner for that dialect.
pub fn is_sql_read_only_for_dialect(sql: &str, dialect: SqlReadDialect) -> bool {
    is_single_read_only_sql(sql, dialect, true)
}

/// Returns true when `sql` is a read-only query that can safely run with `EXPLAIN (ANALYZE, ...)`.
pub fn is_explainable_read_only_sql_ast(sql: &str) -> bool {
    let mut tokens = Vec::new();
    tokenize_sql(sql.as_bytes(), &mut tokens, None);
    let Some(stmt_sql) = extract_single_statement(sql, &tokens) else {
        return false;
    };
    let inner = strip_explain_prefix(stmt_sql);
    let mut inner_tokens = Vec::new();
    tokenize_sql(inner.as_bytes(), &mut inner_tokens, None);
    let Some(first) = first_statement_word(inner, &inner_tokens) else {
        return false;
    };
    if !matches!(
        first.to_ascii_uppercase().as_str(),
        "SELECT" | "VALUES" | "TABLE" | "WITH"
    ) {
        return false;
    }
    is_single_read_only_sql(inner, SqlReadDialect::Postgres, false)
}

fn is_single_read_only_sql(sql: &str, dialect: SqlReadDialect, allow_explain: bool) -> bool {
    let mut tokens = Vec::new();
    tokenize_sql(sql.as_bytes(), &mut tokens, None);
    let Some(stmt_sql) = extract_single_statement(sql, &tokens) else {
        return false;
    };

    let mut stmt_tokens = Vec::new();
    tokenize_sql(stmt_sql.as_bytes(), &mut stmt_tokens, None);
    let Some(first_word) = first_statement_word(stmt_sql, &stmt_tokens) else {
        return false;
    };
    let first_upper = first_word.to_ascii_uppercase();

    if first_upper == "EXPLAIN" {
        if !allow_explain {
            return false;
        }
        let inner = strip_explain_prefix(stmt_sql);
        if inner.is_empty() {
            return false;
        }
        // Prevent recursive `EXPLAIN EXPLAIN ...`
        let mut inner_tokens = Vec::new();
        tokenize_sql(inner.as_bytes(), &mut inner_tokens, None);
        if first_statement_word(inner, &inner_tokens)
            .is_some_and(|w| w.eq_ignore_ascii_case("EXPLAIN"))
        {
            return false;
        }
        return is_single_read_only_sql(inner, dialect, false);
    }

    // Replace `# ...` line comments with spaces so `tree-sitter-sequel` doesn't choke on them.
    let normalized = blank_hash_comments(stmt_sql, &stmt_tokens);
    let tree = SQL_READONLY_PARSER.with(|parser| parser.borrow_mut().parse(&normalized, None));
    if let Some(tree) = tree {
        let root = tree.root_node();
        if !root.has_error() {
            return check_cst_read_only(root);
        }
    }

    // Fallback for valid dialect-specific read-only syntax that `tree-sitter-sequel` doesn't cover.
    check_tokens_read_only(stmt_sql, &stmt_tokens, dialect, &first_upper)
}

/// Ensures there is exactly one non-empty SQL statement (ignoring comments and trailing `;`)
/// and returns its slice without leading/trailing whitespace or trailing `;`.
fn extract_single_statement<'a>(sql: &'a str, tokens: &[Token]) -> Option<&'a str> {
    let bytes = sql.as_bytes();
    let mut segments: Vec<(usize, usize)> = Vec::new();
    let mut seg_start = 0usize;

    for tok in tokens {
        if tok.kind == TokenKind::Delimiter && &sql[tok.start as usize..tok.end as usize] == ";" {
            if has_non_comment_content(sql, tokens, seg_start, tok.start as usize) {
                segments.push((seg_start, tok.start as usize));
            }
            seg_start = tok.end as usize;
        }
    }
    if seg_start < bytes.len() && has_non_comment_content(sql, tokens, seg_start, bytes.len()) {
        segments.push((seg_start, bytes.len()));
    }

    if segments.len() != 1 {
        return None;
    }
    let (s, e) = segments[0];
    Some(sql[s..e].trim())
}

fn has_non_comment_content(sql: &str, tokens: &[Token], start: usize, end: usize) -> bool {
    let bytes = sql.as_bytes();
    let mut i = start;
    let mut tok_idx = tokens.partition_point(|t| (t.end as usize) <= start);
    while i < end {
        while tok_idx < tokens.len() && (tokens[tok_idx].end as usize) <= i {
            tok_idx += 1;
        }
        if tok_idx < tokens.len() {
            let t = tokens[tok_idx];
            if t.kind == TokenKind::Comment && (t.start as usize) <= i && i < (t.end as usize) {
                i = (t.end as usize).min(end);
                continue;
            }
        }
        if !bytes[i].is_ascii_whitespace() {
            return true;
        }
        i += 1;
    }
    false
}

fn blank_hash_comments(sql: &str, tokens: &[Token]) -> String {
    let has_hash = tokens.iter().any(|t| {
        t.kind == TokenKind::Comment && sql.as_bytes().get(t.start as usize) == Some(&b'#')
    });
    if !has_hash {
        return sql.to_string();
    }
    let mut bytes = sql.as_bytes().to_vec();
    for t in tokens {
        if t.kind == TokenKind::Comment && bytes.get(t.start as usize) == Some(&b'#') {
            for b in &mut bytes[t.start as usize..t.end as usize] {
                if *b != b'\n' && *b != b'\r' {
                    *b = b' ';
                }
            }
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| sql.to_string())
}

/// Returns the first non-comment, non-`(` ASCII identifier/keyword in `stmt_sql`.
fn first_statement_word<'a>(stmt_sql: &'a str, tokens: &[Token]) -> Option<&'a str> {
    let bytes = stmt_sql.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let mut tok_idx = 0usize;

    while i < n {
        while tok_idx < tokens.len() && (tokens[tok_idx].end as usize) <= i {
            tok_idx += 1;
        }
        if tok_idx < tokens.len() {
            let t = tokens[tok_idx];
            if t.kind == TokenKind::Comment && (t.start as usize) <= i && i < (t.end as usize) {
                i = t.end as usize;
                continue;
            }
        }
        let b = bytes[i];
        if b.is_ascii_whitespace() || b == b'(' {
            i += 1;
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < n && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            return Some(&stmt_sql[start..i]);
        }
        return None;
    }
    None
}

fn check_cst_read_only(root: Node<'_>) -> bool {
    let mut top_stmts: Vec<Node<'_>> = Vec::new();
    let mut cursor = root.walk();
    for child in root.children(&mut cursor) {
        let kind = child.kind();
        if kind == "comment" || kind == "marginalia" || kind == ";" {
            continue;
        }
        top_stmts.push(child);
    }
    if top_stmts.len() != 1 || top_stmts[0].kind() != "statement" {
        return false;
    }

    let stmt = top_stmts[0];
    let is_show_stmt = {
        let mut c = stmt.walk();
        let found = stmt
            .children(&mut c)
            .find(|ch| !matches!(ch.kind(), "comment" | "marginalia" | "("))
            .is_some_and(|ch| ch.kind() == "keyword_show");
        found
    };

    let mut has_read_root = false;
    let mut stack = vec![stmt];
    while let Some(node) = stack.pop() {
        let kind = node.kind();
        if matches!(kind, "select" | "set_operation" | "keyword_show") {
            has_read_root = true;
        }
        if is_show_stmt && kind == "keyword_create" {
            // `SHOW CREATE TABLE/VIEW/...` is read-only metadata inspection.
        } else if is_disallowed_cst_node(kind) {
            return false;
        }
        let mut child_cursor = node.walk();
        for child in node.children(&mut child_cursor) {
            stack.push(child);
        }
    }
    has_read_root
}

fn is_disallowed_cst_node(kind: &str) -> bool {
    if kind.starts_with("create_") || kind.starts_with("alter_") || kind.starts_with("drop_") {
        return true;
    }
    matches!(
        kind,
        "insert"
            | "update"
            | "delete"
            | "transaction"
            | "block"
            | "while_statement"
            | "grant_statement"
            | "revoke_statement"
            | "comment_statement"
            | "set_statement"
            | "reset_statement"
            | "set_configuration"
            | "set_schema"
            | "keyword_insert"
            | "keyword_replace"
            | "keyword_update"
            | "keyword_delete"
            | "keyword_truncate"
            | "keyword_copy"
            | "keyword_create"
            | "keyword_alter"
            | "keyword_drop"
            | "keyword_rename"
            | "keyword_merge"
            | "keyword_grant"
            | "keyword_revoke"
            | "keyword_into"
            | "keyword_unload"
            | "keyword_vacuum"
            | "keyword_refresh"
            | "keyword_optimize"
            | "keyword_execute"
            | "keyword_call"
            | "keyword_do"
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScanWordKind {
    Word,
    Dot,
    As,
    CloseParen,
    Other,
}

fn check_tokens_read_only(
    stmt_sql: &str,
    tokens: &[Token],
    dialect: SqlReadDialect,
    first_upper: &str,
) -> bool {
    let allowed_start = match dialect {
        SqlReadDialect::Postgres => {
            matches!(first_upper, "SELECT" | "WITH" | "SHOW" | "VALUES" | "TABLE")
        }
        SqlReadDialect::Mysql => matches!(
            first_upper,
            "SELECT" | "WITH" | "SHOW" | "DESCRIBE" | "DESC" | "VALUES" | "TABLE"
        ),
        SqlReadDialect::Clickhouse => matches!(
            first_upper,
            "SELECT" | "WITH" | "SHOW" | "DESCRIBE" | "DESC" | "VALUES" | "TABLE" | "EXISTS"
        ),
        SqlReadDialect::Sqlserver => {
            matches!(first_upper, "SELECT" | "WITH" | "SHOW" | "VALUES")
        }
        SqlReadDialect::Sqlite => matches!(first_upper, "SELECT" | "WITH" | "VALUES"),
    };
    if !allowed_start {
        return false;
    }

    // Scan unquoted words in `stmt_sql` while skipping Comments, Strings, and Quoted Identifiers (`Property`).
    // Also track `.`, `AS`, and `)` so column names like `t.update` or `SELECT x AS delete` aren't flagged
    // while `WITH c AS (...) DELETE c` IS caught.
    let bytes = stmt_sql.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let mut tok_idx = 0usize;
    let mut prev_kind = ScanWordKind::Other;
    let mut words: Vec<(String, ScanWordKind)> = Vec::new();

    while i < n {
        while tok_idx < tokens.len() && (tokens[tok_idx].end as usize) <= i {
            tok_idx += 1;
        }
        if tok_idx < tokens.len() {
            let t = tokens[tok_idx];
            if (t.start as usize) <= i
                && i < (t.end as usize)
                && matches!(
                    t.kind,
                    TokenKind::Comment | TokenKind::String | TokenKind::Property
                )
            {
                i = t.end as usize;
                prev_kind = ScanWordKind::Other;
                continue;
            }
        }

        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'.' {
            prev_kind = ScanWordKind::Dot;
            i += 1;
            continue;
        }
        if b == b')' {
            prev_kind = ScanWordKind::CloseParen;
            i += 1;
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < n && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let upper = stmt_sql[start..i].to_ascii_uppercase();
            let this_kind = if upper == "AS" {
                ScanWordKind::As
            } else {
                ScanWordKind::Word
            };
            words.push((upper, prev_kind));
            prev_kind = this_kind;
            continue;
        }
        prev_kind = ScanWordKind::Other;
        i += 1;
    }

    for idx in 0..words.len() {
        let (ref word, prev) = words[idx];
        // Member access (`t.update`) or explicit alias (`AS delete`) is an identifier, not a statement keyword.
        if matches!(prev, ScanWordKind::Dot | ScanWordKind::As) {
            continue;
        }
        let next_word = words.get(idx + 1).map(|(w, _)| w.as_str());
        if matches!(
            word.as_str(),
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
                | "EXEC"
                | "EXECUTE"
                | "ATTACH"
                | "DETACH"
                | "UNLOAD"
                | "OUTFILE"
                | "DUMPFILE"
        ) {
            // Allow benign `SHOW CREATE ...` / `SHOW GRANTS` etc. when statement starts with `SHOW`.
            if first_upper == "SHOW"
                && idx == 1
                && matches!(word.as_str(), "CREATE" | "GRANTS")
            {
                continue;
            }
            if first_upper == "SELECT"
                && matches!(
                    word.as_str(),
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
                        | "DO"
                        | "ATTACH"
                        | "DETACH"
                )
            {
                continue;
            }
            if first_upper == "WITH"
                && prev != ScanWordKind::CloseParen
                && !looks_like_write_clause(word, next_word)
            {
                continue;
            }
            return false;
        }
        // Catch `SELECT ... INTO new_table` / `SELECT ... INTO OUTFILE` / `SELECT ... INTO DUMPFILE`
        if word == "INTO" && matches!(first_upper, "SELECT" | "WITH") {
            return false;
        }
    }

    true
}

fn looks_like_write_clause(word: &str, next: Option<&str>) -> bool {
    match word {
        "DELETE" => matches!(next, Some("FROM") | Some("ONLY")),
        "INSERT" => matches!(next, Some("INTO") | Some("OVERWRITE") | Some("IGNORE")),
        "TRUNCATE" => next.is_some(),
        "MERGE" => matches!(next, Some("INTO")) || next.is_some(),
        "CREATE" | "ALTER" | "DROP" => matches!(
            next,
            Some(
                "TABLE"
                    | "VIEW"
                    | "INDEX"
                    | "DATABASE"
                    | "SCHEMA"
                    | "FUNCTION"
                    | "PROCEDURE"
                    | "TRIGGER"
                    | "TYPE"
                    | "ROLE"
                    | "USER"
                    | "EXTENSION"
                    | "SEQUENCE"
                    | "POLICY"
                    | "TEMP"
                    | "TEMPORARY"
                    | "OR"
                    | "UNIQUE"
                    | "MATERIALIZED"
                    | "IF"
            )
        ),
        "UPDATE" => !matches!(
            next,
            None | Some("FROM" | "WHERE" | "AS" | "AND" | "OR" | "ON" | "GROUP" | "ORDER" | "LIMIT")
        ),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ast_and_fallback_readonly_handles_comments_cte_and_dialects() {
        // Basic & commented read queries
        assert!(is_sql_read_only_for_dialect("SELECT 1", SqlReadDialect::Postgres));
        assert!(is_sql_read_only_for_dialect("/* leading comment */ SELECT 1;", SqlReadDialect::Postgres));
        assert!(is_sql_read_only_for_dialect("/* leading comment */ SELECT * FROM users", SqlReadDialect::Mysql));
        assert!(is_sql_read_only_for_dialect("# hash comment\nSELECT * FROM users", SqlReadDialect::Mysql));
        assert!(is_sql_read_only_for_dialect("(SELECT 1) UNION (SELECT 2)", SqlReadDialect::Postgres));
        assert!(is_sql_read_only_for_dialect("SELECT REPLACE('abc', 'a', 'b')", SqlReadDialect::Mysql));

        // CTE with column names matching write keywords must NOT false-positive
        assert!(is_sql_read_only_for_dialect(
            "WITH t AS (SELECT update_at, call, delete_flag FROM logs) SELECT * FROM t",
            SqlReadDialect::Postgres
        ));
        assert!(is_sql_read_only_for_dialect(
            "WITH t AS (SELECT t.update, t.call AS delete FROM logs t) SELECT * FROM t",
            SqlReadDialect::Postgres
        ));

        // Semicolons inside comments/strings must NOT trigger multi-statement rejection
        assert!(is_sql_read_only_for_dialect(
            "SELECT 'a;b' /* ; DROP TABLE x */ FROM users; -- done",
            SqlReadDialect::Clickhouse
        ));

        // Dialect-specific read-only statements
        assert!(is_sql_read_only_for_dialect("SHOW DATABASES", SqlReadDialect::Mysql));
        assert!(is_sql_read_only_for_dialect("SHOW CREATE TABLE users", SqlReadDialect::Mysql));
        assert!(is_sql_read_only_for_dialect("SHOW CREATE VIEW active_users", SqlReadDialect::Mysql));
        assert!(is_sql_read_only_for_dialect("SHOW TABLES", SqlReadDialect::Mysql));
        assert!(is_sql_read_only_for_dialect("SHOW search_path", SqlReadDialect::Postgres));
        assert!(is_sql_read_only_for_dialect("DESCRIBE users", SqlReadDialect::Mysql));
        assert!(is_sql_read_only_for_dialect("DESC\nusers", SqlReadDialect::Mysql));
        assert!(is_sql_read_only_for_dialect("EXISTS TABLE users", SqlReadDialect::Clickhouse));
        assert!(is_sql_read_only_for_dialect("SELECT TOP 10 * FROM users", SqlReadDialect::Sqlserver));
        assert!(is_sql_read_only_for_dialect("EXPLAIN (ANALYZE, BUFFERS) SELECT 1", SqlReadDialect::Postgres));
        assert!(is_sql_read_only_for_dialect("EXPLAIN FORMAT=JSON SELECT 1", SqlReadDialect::Mysql));

        // Writable CTEs & SELECT INTO & multi-statements MUST be blocked
        assert!(!is_sql_read_only_for_dialect(
            "WITH d AS (DELETE FROM users RETURNING *) SELECT * FROM d",
            SqlReadDialect::Postgres
        ));
        assert!(!is_sql_read_only_for_dialect(
            "WITH c AS (SELECT 1 AS id) DELETE FROM users WHERE id IN (SELECT id FROM c)",
            SqlReadDialect::Sqlserver
        ));
        assert!(!is_sql_read_only_for_dialect(
            "WITH c AS (SELECT TOP 10 id FROM users) DELETE c",
            SqlReadDialect::Sqlserver
        ));
        assert!(!is_sql_read_only_for_dialect(
            "SELECT * INTO new_users FROM users",
            SqlReadDialect::Sqlserver
        ));
        assert!(!is_sql_read_only_for_dialect(
            "SELECT * FROM users INTO OUTFILE '/tmp/u.csv'",
            SqlReadDialect::Mysql
        ));
        assert!(!is_sql_read_only_for_dialect(
            "SELECT 1; DROP TABLE users",
            SqlReadDialect::Postgres
        ));
        assert!(!is_sql_read_only_for_dialect(
            "OPTIMIZE TABLE users",
            SqlReadDialect::Clickhouse
        ));
        assert!(!is_sql_read_only_for_dialect(
            "EXPLAIN ANALYZE DELETE FROM users",
            SqlReadDialect::Postgres
        ));
    }
}
