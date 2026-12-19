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

/// Coarse clause of the statement at one nesting level, which decides how `,` and `(` behave.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    None,
    Select,
    From,
    On,
    Other,
}

#[derive(Clone, Copy)]
struct Frame {
    state: SqlClauseContext,
    section: Section,
    /// State to restore when this `(` closes.
    resume: SqlClauseContext,
}

impl Frame {
    fn new() -> Self {
        Self {
            state: SqlClauseContext::StatementStart,
            section: Section::None,
            resume: SqlClauseContext::StatementStart,
        }
    }

    fn set(&mut self, section: Section, state: SqlClauseContext) {
        self.section = section;
        self.state = state;
    }
}

/// `(` after `FROM` / `JOIN` / `AS` / a set operation opens a nested statement; anywhere else
/// (`count(`, `IN (`, `t (`) it is an expression or argument list that keeps the current clause.
fn open_paren(stack: &mut Vec<Frame>, prev_word: &str) {
    let outer = stack.last().copied().unwrap_or_else(Frame::new);
    let (state, resume) = match prev_word {
        "AS" => (SqlClauseContext::StatementStart, SqlClauseContext::StatementStart),
        "FROM" | "JOIN" | "STRAIGHT_JOIN" | "LATERAL" => {
            (SqlClauseContext::StatementStart, SqlClauseContext::AfterTable)
        }
        "EXISTS" | "UNION" | "EXCEPT" | "INTERSECT" | "MINUS" | "ALL" | "DISTINCT" | "WITH" => {
            (SqlClauseContext::StatementStart, outer.state)
        }
        _ if outer.state == SqlClauseContext::ExpectTable => {
            (SqlClauseContext::StatementStart, SqlClauseContext::AfterTable)
        }
        _ => (SqlClauseContext::ColumnExpr, outer.state),
    };
    stack.push(Frame {
        state,
        section: Section::None,
        resume,
    });
}

fn apply_word(frame: &mut Frame, upper: &str, prev_word: &str) {
    use SqlClauseContext::*;
    match upper {
        "SELECT" => frame.set(Section::Select, ColumnExpr),
        "FROM" | "JOIN" | "STRAIGHT_JOIN" => frame.set(Section::From, ExpectTable),
        "INNER" | "LEFT" | "RIGHT" | "FULL" | "OUTER" | "CROSS" | "NATURAL" | "LATERAL" => {
            frame.set(Section::From, AfterTable)
        }
        "ON" => frame.set(Section::On, OnClause),
        "UPDATE" | "DELETE" | "INSERT" | "INTO" | "DROP" | "TRUNCATE" => {
            frame.set(Section::From, ExpectTable)
        }
        "WHERE" | "HAVING" | "PREWHERE" | "QUALIFY" | "GROUP" | "ORDER" | "BY" | "WINDOW"
        | "SET" | "RETURNING" | "USING" => frame.set(Section::Other, ColumnExpr),
        "LIMIT" | "OFFSET" | "FETCH" => frame.set(Section::Other, AfterTable),
        "AS" => frame.state = ExpectAlias,
        "UNION" | "EXCEPT" | "INTERSECT" | "MINUS" => frame.set(Section::None, StatementStart),
        "CREATE" | "ALTER" | "SHOW" | "DESCRIBE" | "DESC" | "EXPLAIN" => {
            frame.set(Section::None, StatementStart)
        }
        "TABLE" => {
            frame.section = Section::From;
            frame.state = if prev_word == "CREATE" {
                ExpectAlias
            } else {
                ExpectTable
            };
        }
        "AND" | "OR" | "NOT" | "IN" | "IS" | "LIKE" | "ILIKE" | "RLIKE" | "BETWEEN" | "EXISTS"
        | "CASE" | "WHEN" | "THEN" | "ELSE" | "END" | "VALUES" | "DISTINCT" | "ALL" | "OVER"
        | "FOR" | "TOP" => frame.state = ColumnExpr,
        "WITH" if frame.state == StatementStart => {}
        _ => {
            // Identifier (or quoted identifier): completes a pending table name or alias.
            if matches!(frame.state, ExpectTable | ExpectAlias) {
                frame.state = AfterTable;
            }
        }
    }
}

/// Classifies what the user is expected to type at the cursor from the SQL before it, with the
/// typed `prefix` removed. A linear token walk keeps this allocation-light and grammar-free.
pub(super) fn detect_sql_clause(sql_before_cursor: &str, prefix: &str) -> SqlClauseContext {
    use velodb_core::lexer::Sig::*;
    let before_prefix = strip_trailing_prefix(sql_before_cursor, prefix);
    if before_prefix.trim().is_empty() {
        return SqlClauseContext::StatementStart;
    }
    let sigs = velodb_core::lexer::scan_significant(before_prefix, false);
    let mut stack = vec![Frame::new()];
    let mut prev_word = String::new();
    for sig in sigs {
        match sig {
            LParen => open_paren(&mut stack, &prev_word),
            RParen => {
                let resume = if stack.len() > 1 {
                    stack.pop().map(|f| f.resume)
                } else {
                    Some(SqlClauseContext::AfterTable)
                };
                if let Some(resume) = resume {
                    stack.last_mut().unwrap().state = resume;
                }
            }
            Comma => {
                let top = stack.last_mut().unwrap();
                top.state = match top.section {
                    Section::From => SqlClauseContext::ExpectTable,
                    _ if top.state == SqlClauseContext::StatementStart => {
                        SqlClauseContext::StatementStart
                    }
                    _ => SqlClauseContext::ColumnExpr,
                };
            }
            Semi => {
                stack.clear();
                stack.push(Frame::new());
                prev_word.clear();
            }
            Word(word) => {
                let upper = word.to_ascii_uppercase();
                let frame = stack.last_mut().unwrap();
                apply_word(frame, &upper, &prev_word);
                prev_word = upper;
            }
            Quoted(_) => {
                let frame = stack.last_mut().unwrap();
                apply_word(frame, "", "");
            }
            Dot | Other => {}
        }
    }
    stack.last().map(|f| f.state).unwrap_or(SqlClauseContext::StatementStart)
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

