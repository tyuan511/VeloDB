use crate::lexer::{scan_significant_with_tokens, tokenize_sql, Sig, Token, TokenKind};
use crate::sql_dialect::strip_explain_prefix;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqlReadDialect {
    Postgres,
    Mysql,
    Clickhouse,
    Sqlserver,
    Sqlite,
}

/// Returns true when `sql` is a single read-only SQL statement for `dialect`.
///
/// Validation is a strict comment/string-aware token scan (no parser grammar in the binary):
/// 1. Tokenize with `velodb-core::lexer::tokenize_sql` to strip `--`, `#`, and nested `/* */`
///    comments and enforce single-statement execution (`;` outside strings/comments).
/// 2. Unwrap outer `EXPLAIN ...` options (`EXPLAIN (ANALYZE)`, `EXPLAIN FORMAT=JSON`, etc.)
///    and validate the inner statement.
/// 3. Require the first word to be a read verb for the dialect, then reject any write verb in a
///    statement-initial position (statement start, after `(`, or after a set operation), writable
///    CTEs (`WITH ... ) DELETE c`), `SELECT ... INTO ...`, and `SELECT ... FOR UPDATE`.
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

fn allowed_start(dialect: SqlReadDialect, first_upper: &str) -> bool {
    match dialect {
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
    }
}

fn is_set_operation(word: &str) -> bool {
    matches!(word, "UNION" | "EXCEPT" | "INTERSECT" | "MINUS")
}

/// Verbs that open a statement which changes data, schema, or session state. Any of these in a
/// statement-initial position is a write; elsewhere they are plain identifiers (`call`, `do`).
fn is_write_verb(word: &str) -> bool {
    matches!(
        word,
        "INSERT"
            | "UPDATE"
            | "DELETE"
            | "MERGE"
            | "UPSERT"
            | "REPLACE"
            | "CREATE"
            | "ALTER"
            | "DROP"
            | "TRUNCATE"
            | "RENAME"
            | "COPY"
            | "GRANT"
            | "REVOKE"
            | "CALL"
            | "DO"
            | "EXEC"
            | "EXECUTE"
            | "PREPARE"
            | "DEALLOCATE"
            | "ATTACH"
            | "DETACH"
            | "LOAD"
            | "UNLOAD"
            | "IMPORT"
            | "BULK"
            | "VACUUM"
            | "ANALYZE"
            | "REINDEX"
            | "CLUSTER"
            | "CHECKPOINT"
            | "REFRESH"
            | "OPTIMIZE"
            | "SYSTEM"
            | "COMMENT"
            | "LOCK"
            | "BEGIN"
            | "START"
            | "COMMIT"
            | "ROLLBACK"
            | "ABORT"
            | "SAVEPOINT"
            | "RELEASE"
            | "SET"
            | "RESET"
            | "PRAGMA"
            | "USE"
            | "FLUSH"
            | "KILL"
            | "HANDLER"
            | "INSTALL"
            | "UNINSTALL"
    )
}

/// Verbs that may open the main statement of a `WITH` clause.
fn is_cte_main_read_verb(word: &str) -> bool {
    matches!(word, "SELECT" | "VALUES" | "TABLE")
}

/// What precedes the current word, which decides whether it is a keyword or an identifier.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Prev {
    /// Statement start, `(`, or `;`: the word is in statement-initial position.
    Boundary,
    /// `UNION` / `EXCEPT` / `INTERSECT` optionally followed by `ALL` / `DISTINCT`.
    SetOperation,
    /// Another unquoted word (`x.delete`, `FOR UPDATE`, `SHOW CREATE`).
    Word,
    /// Member access (`t.update`): always an identifier.
    Dot,
    /// Explicit alias (`AS delete`): always an identifier.
    As,
    CloseParen,
    Comma,
    Other,
}

/// One nesting level of a statement: the top-level statement plus one per unclosed `(`.
#[derive(Default)]
struct Frame {
    /// A `WITH` statement opened at this level.
    is_with: bool,
    /// A `)` just closed a CTE body, so the next word is the main statement verb.
    await_main_verb: bool,
    main_verb_seen: bool,
    /// This `(` directly follows `AS` / `MATERIALIZED` / `NOT`, i.e. it opens a CTE body
    /// (`AS (…)`) rather than a column list (`t(…)`) or an expression.
    is_cte_body: bool,
}

fn check_tokens_read_only(
    stmt_sql: &str,
    tokens: &[Token],
    dialect: SqlReadDialect,
    first_upper: &str,
) -> bool {
    if !allowed_start(dialect, first_upper) {
        return false;
    }
    let sigs = scan_significant_with_tokens(stmt_sql, tokens, dialect == SqlReadDialect::Sqlserver);
    let mut frames = vec![Frame::default()];
    let mut prev = Prev::Boundary;
    let mut prev_word = "";

    for sig in sigs {
        match sig {
            Sig::LParen => {
                let is_cte_body = matches!(prev_word, "AS" | "MATERIALIZED" | "NOT");
                frames.push(Frame {
                    is_cte_body,
                    ..Frame::default()
                });
                prev = Prev::Boundary;
            }
            Sig::RParen => {
                if frames.len() > 1 {
                    let closed = frames.pop().unwrap();
                    let parent = frames.last_mut().unwrap();
                    if closed.is_cte_body && parent.is_with && !parent.main_verb_seen {
                        parent.await_main_verb = true;
                    }
                }
                prev = Prev::CloseParen;
            }
            Sig::Comma => {
                frames.last_mut().unwrap().await_main_verb = false;
                prev = Prev::Comma;
            }
            Sig::Semi => prev = Prev::Boundary,
            Sig::Dot => prev = Prev::Dot,
            Sig::Quoted(_) => prev = Prev::Word,
            Sig::Other => prev = Prev::Other,
            Sig::Word(word) => {
                let upper = word.to_ascii_uppercase();
                let frame = frames.last_mut().unwrap();
                if frame.await_main_verb {
                    frame.await_main_verb = false;
                    frame.main_verb_seen = true;
                    if !is_cte_main_read_verb(&upper) {
                        return false;
                    }
                }
                if !matches!(prev, Prev::Dot | Prev::As) {
                    match prev {
                        // The top-level verb was already validated by `allowed_start`; nested
                        // statements (`WITH d AS (DELETE …)`, `UNION DELETE`) must not be writes.
                        Prev::Boundary | Prev::SetOperation if is_write_verb(&upper) => {
                            return false;
                        }
                        Prev::Boundary | Prev::SetOperation => {}
                        _ => {
                            // `SELECT … INTO new_table` / `INTO OUTFILE` / `INTO DUMPFILE`.
                            if upper == "INTO" && matches!(first_upper, "SELECT" | "WITH") {
                                return false;
                            }
                            // Row locks (`SELECT … FOR UPDATE`) are writes for our purposes.
                            if upper == "UPDATE" && prev_word == "FOR" {
                                return false;
                            }
                        }
                    }
                }
                if upper == "WITH" && prev == Prev::Boundary {
                    // `WITH` opening a statement (not a `WITH (NOLOCK)` table hint).
                    let frame = frames.last_mut().unwrap();
                    frame.is_with = true;
                    frame.await_main_verb = false;
                    frame.main_verb_seen = false;
                }
                prev = match upper.as_str() {
                    "AS" => Prev::As,
                    u if is_set_operation(u) => Prev::SetOperation,
                    "ALL" | "DISTINCT" if prev == Prev::SetOperation => Prev::SetOperation,
                    _ => Prev::Word,
                };
                prev_word = word;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const PG: SqlReadDialect = SqlReadDialect::Postgres;
    const MY: SqlReadDialect = SqlReadDialect::Mysql;
    const CH: SqlReadDialect = SqlReadDialect::Clickhouse;
    const MS: SqlReadDialect = SqlReadDialect::Sqlserver;
    const LI: SqlReadDialect = SqlReadDialect::Sqlite;

    #[test]
    fn readonly_scan_handles_comments_cte_and_dialects() {
        // Basic & commented read queries
        assert!(is_sql_read_only_for_dialect("SELECT 1", PG));
        assert!(is_sql_read_only_for_dialect("/* leading comment */ SELECT 1;", PG));
        assert!(is_sql_read_only_for_dialect("/* leading comment */ SELECT * FROM users", MY));
        assert!(is_sql_read_only_for_dialect("# hash comment\nSELECT * FROM users", MY));
        assert!(is_sql_read_only_for_dialect("(SELECT 1) UNION (SELECT 2)", PG));
        assert!(is_sql_read_only_for_dialect("SELECT REPLACE('abc', 'a', 'b')", MY));

        // CTE with column names matching write keywords must NOT false-positive
        assert!(is_sql_read_only_for_dialect(
            "WITH t AS (SELECT update_at, call, delete_flag FROM logs) SELECT * FROM t",
            PG
        ));
        assert!(is_sql_read_only_for_dialect(
            "WITH t AS (SELECT t.update, t.call AS delete FROM logs t) SELECT * FROM t",
            PG
        ));

        // Semicolons inside comments/strings must NOT trigger multi-statement rejection
        assert!(is_sql_read_only_for_dialect(
            "SELECT 'a;b' /* ; DROP TABLE x */ FROM users; -- done",
            CH
        ));

        // Dialect-specific read-only statements
        assert!(is_sql_read_only_for_dialect("SHOW DATABASES", MY));
        assert!(is_sql_read_only_for_dialect("SHOW CREATE TABLE users", MY));
        assert!(is_sql_read_only_for_dialect("SHOW CREATE VIEW active_users", MY));
        assert!(is_sql_read_only_for_dialect("SHOW TABLES", MY));
        assert!(is_sql_read_only_for_dialect("SHOW search_path", PG));
        assert!(is_sql_read_only_for_dialect("DESCRIBE users", MY));
        assert!(is_sql_read_only_for_dialect("DESC\nusers", MY));
        assert!(is_sql_read_only_for_dialect("EXISTS TABLE users", CH));
        assert!(is_sql_read_only_for_dialect("SELECT TOP 10 * FROM users", MS));
        assert!(is_sql_read_only_for_dialect("EXPLAIN (ANALYZE, BUFFERS) SELECT 1", PG));
        assert!(is_sql_read_only_for_dialect("EXPLAIN FORMAT=JSON SELECT 1", MY));

        // Writable CTEs & SELECT INTO & multi-statements MUST be blocked
        assert!(!is_sql_read_only_for_dialect(
            "WITH d AS (DELETE FROM users RETURNING *) SELECT * FROM d",
            PG
        ));
        assert!(!is_sql_read_only_for_dialect(
            "WITH c AS (SELECT 1 AS id) DELETE FROM users WHERE id IN (SELECT id FROM c)",
            MS
        ));
        assert!(!is_sql_read_only_for_dialect(
            "WITH c AS (SELECT TOP 10 id FROM users) DELETE c",
            MS
        ));
        assert!(!is_sql_read_only_for_dialect(
            "SELECT * INTO new_users FROM users",
            MS
        ));
        assert!(!is_sql_read_only_for_dialect(
            "SELECT * FROM users INTO OUTFILE '/tmp/u.csv'",
            MY
        ));
        assert!(!is_sql_read_only_for_dialect(
            "SELECT 1; DROP TABLE users",
            PG
        ));
        assert!(!is_sql_read_only_for_dialect(
            "OPTIMIZE TABLE users",
            CH
        ));
        assert!(!is_sql_read_only_for_dialect(
            "EXPLAIN ANALYZE DELETE FROM users",
            PG
        ));
    }

    #[test]
    fn readonly_scan_blocks_every_write_verb_in_statement_initial_position() {
        for sql in [
            "INSERT INTO t VALUES (1)",
            "INSERT INTO t SELECT * FROM u",
            "UPDATE t SET a = 1",
            "UPDATE t SET a = 1 WHERE id = 1",
            "DELETE FROM t",
            "DELETE t FROM t JOIN u ON t.id = u.id",
            "TRUNCATE TABLE t",
            "TRUNCATE t",
            "CREATE TABLE t (id int)",
            "CREATE TEMP TABLE t AS SELECT 1",
            "ALTER TABLE t ADD COLUMN c int",
            "DROP TABLE t",
            "DROP TABLE IF EXISTS t",
            "REPLACE INTO t VALUES (1)",
            "MERGE INTO t USING s ON t.id = s.id WHEN MATCHED THEN UPDATE SET a = 1",
            "GRANT SELECT ON t TO u",
            "REVOKE SELECT ON t FROM u",
            "CALL p(1)",
            "DO $$ BEGIN END $$",
            "EXEC p",
            "EXECUTE stmt",
            "COPY t TO '/tmp/t.csv'",
            "COPY (SELECT 1) TO '/tmp/t.csv'",
            "VACUUM t",
            "ANALYZE t",
            "REINDEX TABLE t",
            "CLUSTER t",
            "CHECKPOINT",
            "REFRESH MATERIALIZED VIEW v",
            "COMMENT ON TABLE t IS 'x'",
            "LOCK TABLE t",
            "LOAD DATA INFILE '/x' INTO TABLE t",
            "BEGIN",
            "START TRANSACTION",
            "COMMIT",
            "ROLLBACK",
            "ABORT",
            "SET search_path TO public",
            "SET @v = 1",
            "RESET search_path",
            "PREPARE p AS SELECT 1",
            "PRAGMA table_info(t)",
            "ATTACH DATABASE 'x' AS y",
            "SYSTEM RELOAD DICTIONARIES",
            "BULK INSERT t FROM 'x'",
            "KILL QUERY 1",
            "FLUSH TABLES",
            "USE db",
        ] {
            assert!(
                !is_sql_read_only_for_dialect(sql, PG) && !is_sql_read_only_for_dialect(sql, MY),
                "must be blocked: {sql}"
            );
        }
    }

    #[test]
    fn readonly_scan_blocks_nested_and_disguised_writes() {
        // Writable CTE bodies and main verbs
        let blocked = [
            "WITH d AS (DELETE FROM users RETURNING *) SELECT * FROM d",
            "WITH d AS (UPDATE users SET a = 1 RETURNING *) SELECT * FROM d",
            "WITH d AS (INSERT INTO users VALUES (1) RETURNING *) SELECT * FROM d",
            "WITH x AS (SELECT 1), d AS (DELETE FROM users RETURNING *) SELECT * FROM d",
            "WITH c AS (SELECT 1) DELETE FROM users",
            "WITH c AS (SELECT 1) UPDATE users SET a = 1",
            "WITH c AS (SELECT 1) INSERT INTO t SELECT * FROM c",
            "WITH c AS (SELECT 1) TRUNCATE t",
            "WITH c AS (SELECT 1) MERGE INTO t USING c ON t.id = c.id WHEN MATCHED THEN UPDATE SET a = 1",
            "WITH RECURSIVE t(n) AS (VALUES (1) UNION ALL SELECT n + 1 FROM t WHERE n < 10) DELETE FROM t",
            "SELECT * FROM (DELETE FROM users RETURNING *) d",
            "SELECT * FROM t WHERE NOT EXISTS (DELETE FROM u)",
            "SELECT 1 UNION DELETE FROM t",
            "SELECT 1 UNION ALL INSERT INTO t VALUES (1)",
            "SELECT 1 EXCEPT UPDATE t SET a = 1",
            "SELECT 1 INTERSECT DROP TABLE t",
            "SELECT 1; SELECT 2",
            "WITH c AS (SELECT 1) cte2 AS (SELECT 2) SELECT 3",
        ];
        for sql in blocked {
            assert!(!is_sql_read_only_for_dialect(sql, PG), "must be blocked: {sql}");
            assert!(!is_sql_read_only_for_dialect(sql, MS), "must be blocked (mssql): {sql}");
        }

        // SELECT INTO / OUTFILE / FOR UPDATE
        assert!(!is_sql_read_only_for_dialect("SELECT * FROM t INTO new_t", PG));
        assert!(!is_sql_read_only_for_dialect("SELECT * INTO TEMP TABLE t2 FROM t", PG));
        assert!(!is_sql_read_only_for_dialect("SELECT * FROM t INTO OUTFILE '/tmp/x'", MY));
        assert!(!is_sql_read_only_for_dialect("SELECT * FROM t INTO DUMPFILE '/tmp/x'", MY));
        assert!(!is_sql_read_only_for_dialect("SELECT * FROM t INTO @v", MY));
        assert!(!is_sql_read_only_for_dialect("SELECT * FROM t INTO OUTFILE '/tmp/x'", CH));
        assert!(!is_sql_read_only_for_dialect("WITH c AS (SELECT 1) SELECT * INTO t2 FROM c", MS));
        assert!(!is_sql_read_only_for_dialect("SELECT * FROM t WHERE id = 1 FOR UPDATE", PG));
        assert!(!is_sql_read_only_for_dialect("SELECT * FROM t FOR UPDATE OF t NOWAIT", PG));
        assert!(!is_sql_read_only_for_dialect("SELECT * FROM t WHERE id = 1 FOR UPDATE", MY));

        // Comments and quoted text must not smuggle statements past the single-statement check
        assert!(!is_sql_read_only_for_dialect("SELECT 1 /* ; */; UPDATE t SET a = 1 -- x", PG));
        assert!(!is_sql_read_only_for_dialect("SELECT 1 -- x\n; DROP TABLE t", PG));
        assert!(!is_sql_read_only_for_dialect("WITH d AS (/* c */ DELETE FROM t RETURNING *) SELECT * FROM d", PG));

        // Dialect-specific blocked statements
        assert!(!is_sql_read_only_for_dialect("SELECT load_extension('x') ; SELECT 1", LI));
        assert!(!is_sql_read_only_for_dialect("SELECT * FROM sqlite_master; ATTACH DATABASE 'x' AS y", LI));
        assert!(!is_sql_read_only_for_dialect("PRAGMA table_info(t)", LI));
        assert!(!is_sql_read_only_for_dialect("SELECT TOP 10 * INTO t2 FROM t", MS));
        // Lock hints and bracket identifiers keep working as reads
        assert!(is_sql_read_only_for_dialect("SELECT * FROM t WITH (UPDLOCK)", MS));
        assert!(!is_sql_read_only_for_dialect("SELECT * FROM t INTO OUTFILE 'x'", CH));
        assert!(!is_sql_read_only_for_dialect("INSERT INTO t SELECT * FROM u", CH));
        assert!(!is_sql_read_only_for_dialect("SYSTEM FLUSH LOGS", CH));
    }

    #[test]
    fn readonly_scan_allows_reads_that_merely_mention_write_keywords() {
        let allowed = [
            "SELECT call, do, update_at, delete_flag FROM t",
            "SELECT t.call, t.do FROM t",
            "SELECT a AS delete, b AS update FROM t",
            "SELECT \"delete\", `update` FROM t",
            "SELECT REPLACE('abc', 'a', 'b'), call_count FROM t",
            "SELECT * FROM t WHERE call = 'x' AND do = 1",
            "SELECT 'DROP TABLE x; DELETE FROM y' AS s",
            "SELECT * FROM t WHERE name = 'it''s; fine'",
            "SELECT E'\\x', B'1010', X'FF', N'n' FROM t",
            "SELECT $$ DELETE FROM t; $$::text",
            "SELECT 1 AS \"into\" FROM t",
            "WITH delete AS (SELECT 1) SELECT * FROM delete",
            "WITH c AS (SELECT 1) SELECT * FROM c",
            "WITH c AS (SELECT 1), d AS (SELECT 2) SELECT * FROM c, d",
            "WITH RECURSIVE t(n) AS (VALUES (1) UNION ALL SELECT n + 1 FROM t WHERE n < 10) SELECT sum(n) FROM t",
            "WITH x AS (SELECT 1) SELECT * FROM (SELECT 2) sub",
            "WITH x AS (SELECT 1) TABLE x",
            "WITH x AS (SELECT 1) VALUES (2)",
            "SELECT * FROM (SELECT 1) x",
            "SELECT * FROM (SELECT 1) AS x JOIN (VALUES (2)) v ON true",
            "SELECT * FROM (WITH y AS (SELECT 1) SELECT * FROM y) z",
            "SELECT count((SELECT max(id) FROM u)) FROM t",
            "SELECT * FROM t WHERE id IN (1, 2, 3)",
            "SELECT * FROM t WHERE id IN (SELECT id FROM u)",
            "SELECT (a + b) * 2 FROM t",
            "SELECT * FROM t WHERE created_at > '2020-01-01' -- comment\n",
            "SELECT * FROM t WHERE x = 1 AND y = 2 OR z = 3",
            "SELECT * FROM t ORDER BY id DESC LIMIT 10 OFFSET 5",
            "SELECT * FROM t GROUP BY a HAVING count(*) > 1",
            "SELECT DISTINCT a FROM t UNION ALL SELECT b FROM u",
            "SELECT 1 UNION SELECT 2 ORDER BY 1",
            "SELECT CASE WHEN a THEN 1 ELSE 2 END FROM t",
            "SELECT * FROM t WHERE EXISTS (SELECT 1 FROM u WHERE u.id = t.id)",
            "SELECT * FROM t TABLESAMPLE SYSTEM (10)",
            "SELECT * FROM ONLY t",
            "SELECT * FROM t WHERE id = ANY(ARRAY[1, 2])",
            "SELECT * FROM t WHERE id = $1 OR name = :name OR flag = @v OR x = ?",
            "SHOW search_path",
            "SHOW ALL",
            "SHOW CREATE TABLE t",
            "SHOW FULL PROCESSLIST",
            "EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) SELECT * FROM t",
            "EXPLAIN ANALYZE WITH c AS (SELECT 1) SELECT * FROM c",
            "EXPLAIN VERBOSE SELECT 1",
            "EXPLAIN (COSTS OFF) SELECT 1",
        ];
        for sql in allowed {
            assert!(is_sql_read_only_for_dialect(sql, PG), "must be allowed: {sql}");
            assert!(is_sql_read_only_for_dialect(sql, MY), "must be allowed (mysql): {sql}");
        }

        // Dialect-specific reads
        assert!(is_sql_read_only_for_dialect("SHOW CREATE VIEW v", MY));
        assert!(is_sql_read_only_for_dialect("SHOW GRANTS FOR u", MY));
        assert!(is_sql_read_only_for_dialect("DESCRIBE t", MY));
        assert!(is_sql_read_only_for_dialect("DESC t", MY));
        assert!(is_sql_read_only_for_dialect("SELECT TOP 10 * FROM t", MS));
        assert!(is_sql_read_only_for_dialect("SELECT * FROM t WITH (NOLOCK)", MS));
        assert!(is_sql_read_only_for_dialect("SELECT [delete], [update] FROM [t]", MS));
        assert!(is_sql_read_only_for_dialect("SELECT * FROM [select] WHERE [into] = 1", MS));
        assert!(is_sql_read_only_for_dialect("WITH c AS (SELECT TOP 1 id FROM t) SELECT * FROM c", MS));
        assert!(is_sql_read_only_for_dialect("SELECT * FROM t FINAL WHERE x = 1", CH));
        assert!(is_sql_read_only_for_dialect("SELECT * FROM t FORMAT JSON", CH));
        assert!(is_sql_read_only_for_dialect("DESCRIBE TABLE t", CH));
        assert!(is_sql_read_only_for_dialect("EXISTS TABLE t", CH));
        assert!(is_sql_read_only_for_dialect("SELECT * FROM sqlite_master", LI));
        assert!(is_sql_read_only_for_dialect("SELECT * FROM t WHERE x GLOB 'a*'", LI));
        assert!(is_sql_read_only_for_dialect("SELECT REPLACE('abc', 'a', 'b') FROM t", CH));

        // Brackets are only identifier quotes on SQL Server; elsewhere they are plain punctuation
        assert!(!is_sql_read_only_for_dialect("SELECT [delete] FROM t; DELETE FROM t", PG));
    }

    #[test]
    fn explainable_read_only_requires_a_query_statement() {
        assert!(is_explainable_read_only_sql_ast("SELECT 1"));
        assert!(is_explainable_read_only_sql_ast("WITH cte AS (SELECT 1) SELECT * FROM cte"));
        assert!(is_explainable_read_only_sql_ast("TABLE t"));
        assert!(is_explainable_read_only_sql_ast("VALUES (1)"));
        assert!(is_explainable_read_only_sql_ast("EXPLAIN ANALYZE SELECT 1"));
        assert!(!is_explainable_read_only_sql_ast("SHOW search_path"));
        assert!(!is_explainable_read_only_sql_ast("DELETE FROM t"));
        assert!(!is_explainable_read_only_sql_ast("SELECT * INTO t2 FROM t"));
        assert!(!is_explainable_read_only_sql_ast("SELECT * FROM t FOR UPDATE"));
        assert!(!is_explainable_read_only_sql_ast("EXPLAIN EXPLAIN SELECT 1"));
        assert!(!is_explainable_read_only_sql_ast("EXPLAIN"));
        assert!(!is_explainable_read_only_sql_ast(""));
        assert!(!is_explainable_read_only_sql_ast("   -- nothing"));
    }
}

