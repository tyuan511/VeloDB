use super::*;

pub fn tokenize_sql(src: &[u8], tokens: &mut Vec<Token>, mut folds: Option<&mut Vec<LexFoldRange>>) {
    let n = src.len();
    let mut i = 0usize;
    let mut line = 0usize;
    let mut paren_stack: Vec<usize> = Vec::new();
    let mut begin_stack: Vec<(bool, usize)> = Vec::new();

    while i < n {
        let b = src[i];
        match b {
            b'\n' => {
                line += 1;
                i += 1;
            }
            b' ' | b'\t' | b'\r' => {
                i += 1;
            }
            // Line comment: `-- ...`
            b'-' if i + 1 < n && src[i + 1] == b'-' => {
                let start = i;
                i += 2;
                while i < n && src[i] != b'\n' {
                    i += 1;
                }
                push_tok(tokens, start, i, TokenKind::Comment);
            }
            // MySQL line comment: `# ...` (only when followed by whitespace, `#`, or EOL so
            // Postgres `#>`/`#>>`/`#-` operators and SQL Server `#temp` tables aren't eaten)
            b'#' if i + 1 >= n || matches!(src[i + 1], b' ' | b'\t' | b'\r' | b'\n' | b'#') => {
                let start = i;
                i += 1;
                while i < n && src[i] != b'\n' {
                    i += 1;
                }
                push_tok(tokens, start, i, TokenKind::Comment);
            }
            // Block comment: `/* ... */`
            b'/' if i + 1 < n && src[i + 1] == b'*' => {
                let start = i;
                let start_line = line;
                i += 2;
                let mut depth = 1usize;
                while i < n && depth > 0 {
                    if src[i] == b'\n' {
                        line += 1;
                        i += 1;
                    } else if i + 1 < n && src[i] == b'/' && src[i + 1] == b'*' {
                        depth += 1;
                        i += 2;
                    } else if i + 1 < n && src[i] == b'*' && src[i + 1] == b'/' {
                        depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                push_tok(tokens, start, i, TokenKind::Comment);
                if let Some(ref mut f) = folds {
                    if line > start_line {
                        f.push(LexFoldRange::new(start_line as u32, line as u32));
                    }
                }
            }
            // Standard SQL single-quoted string literal `'...'` (escapes via `''`;
            // backslash escapes are handled by `E'...'` above so `'C:\'` terminates cleanly)
            b'\'' => {
                let start = i;
                i += 1;
                while i < n {
                    match src[i] {
                        b'\n' => {
                            line += 1;
                            i += 1;
                        }
                        b'\'' => {
                            i += 1;
                            if i < n && src[i] == b'\'' {
                                i += 1; // escaped ''
                            } else {
                                break;
                            }
                        }
                        _ => i += 1,
                    }
                }
                push_tok(tokens, start, i, TokenKind::String);
            }
            // Quoted identifier `"..."` or `` `...` ``
            b'"' | b'`' => {
                let quote = b;
                let start = i;
                i += 1;
                while i < n {
                    if src[i] == b'\n' {
                        line += 1;
                        i += 1;
                    } else if src[i] == quote {
                        i += 1;
                        if i < n && src[i] == quote {
                            i += 1;
                        } else {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
                push_tok(tokens, start, i, TokenKind::Property);
            }
            // Dollar-quoted string `$$...$$` / `$tag$...$tag$` or positional param `$1`
            b'$' => {
                if let Some((tag_end, is_dollar_quote)) = scan_dollar_prefix(src, i) {
                    if is_dollar_quote {
                        let start = i;
                        let start_line = line;
                        let tag = &src[i..tag_end];
                        i = tag_end;
                        while i < n {
                            if src[i] == b'\n' {
                                line += 1;
                                i += 1;
                            } else if src[i] == b'$' && src[i..].starts_with(tag) {
                                i += tag.len();
                                break;
                            } else {
                                i += 1;
                            }
                        }
                        push_tok(tokens, start, i, TokenKind::String);
                        if let Some(ref mut f) = folds {
                            if line > start_line {
                                f.push(LexFoldRange::new(start_line as u32, line as u32));
                            }
                        }
                    } else {
                        push_tok(tokens, i, tag_end, TokenKind::VariableSpecial);
                        i = tag_end;
                    }
                } else {
                    i += 1;
                }
            }
            // Parameter placeholder `:name` (not `::` Postgres cast) or `@var`
            b':' if i + 1 < n && src[i + 1] == b':' => {
                push_tok(tokens, i, i + 2, TokenKind::Operator);
                i += 2;
            }
            b':' | b'@' if i + 1 < n && is_ident_start(src[i + 1]) => {
                let start = i;
                i += 2;
                while i < n && is_ident_continue(src[i]) {
                    i += 1;
                }
                push_tok(tokens, start, i, TokenKind::VariableSpecial);
            }
            b'?' => {
                push_tok(tokens, i, i + 1, TokenKind::VariableSpecial);
                i += 1;
            }
            // Numbers (int, float, hex, scientific)
            b'0'..=b'9' => {
                let start = i;
                if b == b'0' && i + 1 < n && matches!(src[i + 1], b'x' | b'X') {
                    i += 2;
                    while i < n && (src[i].is_ascii_hexdigit() || src[i] == b'_') {
                        i += 1;
                    }
                } else {
                    i += 1;
                    while i < n && (src[i].is_ascii_digit() || src[i] == b'_') {
                        i += 1;
                    }
                    if i < n && src[i] == b'.' && i + 1 < n && src[i + 1].is_ascii_digit() {
                        i += 1;
                        while i < n && (src[i].is_ascii_digit() || src[i] == b'_') {
                            i += 1;
                        }
                    }
                    if i < n && matches!(src[i], b'e' | b'E') {
                        let exp_start = i;
                        i += 1;
                        if i < n && matches!(src[i], b'+' | b'-') {
                            i += 1;
                        }
                        if i < n && src[i].is_ascii_digit() {
                            while i < n && src[i].is_ascii_digit() {
                                i += 1;
                            }
                        } else {
                            i = exp_start;
                        }
                    }
                }
                push_tok(tokens, start, i, TokenKind::Number);
            }
            // Brackets (with multi-line fold tracking for parens)
            b'(' => {
                push_tok(tokens, i, i + 1, TokenKind::Bracket);
                if folds.is_some() {
                    paren_stack.push(line);
                }
                i += 1;
            }
            b')' => {
                push_tok(tokens, i, i + 1, TokenKind::Bracket);
                if let (Some(ref mut f), Some(start_line)) = (&mut folds, paren_stack.pop()) {
                    if line > start_line {
                        f.push(LexFoldRange::new(start_line as u32, line as u32));
                    }
                }
                i += 1;
            }
            b'[' | b']' | b'{' | b'}' => {
                push_tok(tokens, i, i + 1, TokenKind::Bracket);
                i += 1;
            }
            b',' | b';' | b'.' => {
                push_tok(tokens, i, i + 1, TokenKind::Delimiter);
                i += 1;
            }
            // Operators
            b'=' | b'<' | b'>' | b'!' | b'+' | b'-' | b'*' | b'/' | b'%' | b'|' | b'&' | b'^'
            | b'~' | b'#' => {
                let start = i;
                i += 1;
                while i < n
                    && matches!(
                        src[i],
                        b'=' | b'>' | b'<' | b'|' | b'&' | b'*' | b'~' | b'@'
                    )
                    && i - start < 3
                {
                    i += 1;
                }
                push_tok(tokens, start, i, TokenKind::Operator);
            }
            // Identifiers, keywords, types, functions, and typed string prefixes (E'...', B'...', X'...', N'...')
            _ if is_ident_start(b) => {
                let start = i;
                i += 1;
                while i < n && is_ident_continue(src[i]) {
                    i += 1;
                }
                let word = &src[start..i];
                // Check for typed string literal prefix like E'...', X'...', B'...', N'...'
                if word.len() == 1
                    && i < n
                    && src[i] == b'\''
                    && matches!(word[0], b'e' | b'E' | b'b' | b'B' | b'x' | b'X' | b'n' | b'N')
                {
                    i += 1;
                    while i < n {
                        match src[i] {
                            b'\n' => {
                                line += 1;
                                i += 1;
                            }
                            b'\\' if i + 1 < n => {
                                if src[i + 1] == b'\n' {
                                    line += 1;
                                }
                                i += 2;
                            }
                            b'\'' => {
                                i += 1;
                                if i < n && src[i] == b'\'' {
                                    i += 1;
                                } else {
                                    break;
                                }
                            }
                            _ => i += 1,
                        }
                    }
                    push_tok(tokens, start, i, TokenKind::String);
                    continue;
                }

                // Look ahead for `(` to detect function calls
                let mut la = i;
                while la < n && matches!(src[la], b' ' | b'\t') {
                    la += 1;
                }
                let followed_by_paren = la < n && src[la] == b'(';

                if let Some(kind) = classify_sql_word(word, followed_by_paren) {
                    if folds.is_some() && kind == TokenKind::Keyword {
                        if word.eq_ignore_ascii_case(b"BEGIN") {
                            begin_stack.push((false, line));
                        } else if word.eq_ignore_ascii_case(b"CASE") {
                            begin_stack.push((true, line));
                        } else if word.eq_ignore_ascii_case(b"END") {
                            // Peek next word so `END IF` / `END LOOP` / `END WHILE` don't pop `BEGIN`.
                            let next_word = peek_next_ascii_word(src, i);
                            let is_subblock_end = next_word.is_some_and(|w| {
                                w.eq_ignore_ascii_case(b"IF")
                                    || w.eq_ignore_ascii_case(b"LOOP")
                                    || w.eq_ignore_ascii_case(b"WHILE")
                                    || w.eq_ignore_ascii_case(b"REPEAT")
                                    || w.eq_ignore_ascii_case(b"FOR")
                            });
                            if !is_subblock_end {
                                let is_end_case =
                                    next_word.is_some_and(|w| w.eq_ignore_ascii_case(b"CASE"));
                                let popped = if is_end_case {
                                    if begin_stack.last().is_some_and(|(is_case, _)| *is_case) {
                                        begin_stack.pop()
                                    } else {
                                        None
                                    }
                                } else {
                                    begin_stack.pop()
                                };
                                if let (Some(ref mut f), Some((_, start_line))) =
                                    (&mut folds, popped)
                                {
                                    if line > start_line {
                                        f.push(LexFoldRange::new(start_line as u32, line as u32));
                                    }
                                }
                            }
                        }
                    }
                    push_tok(tokens, start, i, kind);
                }
            }
            _ => {
                i += 1;
            }
        }
    }

    if let Some(f) = folds {
        dedup_folds(f);
    }
}

fn scan_dollar_prefix(src: &[u8], start: usize) -> Option<(usize, bool)> {
    let n = src.len();
    if start + 1 >= n {
        return None;
    }
    // Positional parameter `$1`, `$2`, ...
    if src[start + 1].is_ascii_digit() {
        let mut i = start + 2;
        while i < n && src[i].is_ascii_digit() {
            i += 1;
        }
        return Some((i, false));
    }
    // `$$`
    if src[start + 1] == b'$' {
        return Some((start + 2, true));
    }
    // `$tag$` (cap tag length at 64 bytes to prevent O(n^2) scanning on unclosed tags)
    if is_ident_start(src[start + 1]) {
        const MAX_DOLLAR_TAG_LEN: usize = 64;
        let limit = n.min(start + 1 + MAX_DOLLAR_TAG_LEN);
        let mut i = start + 2;
        while i < limit && (src[i].is_ascii_alphanumeric() || src[i] == b'_') {
            i += 1;
        }
        if i < n && src[i] == b'$' {
            return Some((i + 1, true));
        }
    }
    None
}

fn peek_next_ascii_word(src: &[u8], mut i: usize) -> Option<&[u8]> {
    let n = src.len();
    while i < n && matches!(src[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    if i >= n || !is_ident_start(src[i]) {
        return None;
    }
    let start = i;
    i += 1;
    while i < n && (src[i].is_ascii_alphanumeric() || src[i] == b'_') {
        i += 1;
    }
    Some(&src[start..i])
}

fn classify_sql_word(word: &[u8], followed_by_paren: bool) -> Option<TokenKind> {
    if word.len() > 32 {
        return followed_by_paren.then_some(TokenKind::Function);
    }
    let mut upper = [0u8; 32];
    for (dst, &b) in upper.iter_mut().zip(word.iter()) {
        *dst = b.to_ascii_uppercase();
    }
    let s = &upper[..word.len()];

    if matches!(s, b"TRUE" | b"FALSE") {
        return Some(TokenKind::Boolean);
    }
    if s == b"NULL" {
        return Some(TokenKind::Constant);
    }

    if is_sql_keyword(s) {
        return Some(TokenKind::Keyword);
    }
    if is_sql_type(s) {
        return Some(TokenKind::Type);
    }
    if followed_by_paren || is_sql_builtin_func(s) {
        return Some(TokenKind::Function);
    }
    None
}

fn is_sql_keyword(s: &[u8]) -> bool {
    matches!(
        s,
        b"SELECT"
            | b"FROM"
            | b"WHERE"
            | b"JOIN"
            | b"INNER"
            | b"LEFT"
            | b"RIGHT"
            | b"FULL"
            | b"OUTER"
            | b"CROSS"
            | b"NATURAL"
            | b"LATERAL"
            | b"ON"
            | b"USING"
            | b"AS"
            | b"AND"
            | b"OR"
            | b"NOT"
            | b"IN"
            | b"IS"
            | b"LIKE"
            | b"ILIKE"
            | b"SIMILAR"
            | b"RLIKE"
            | b"REGEXP"
            | b"BETWEEN"
            | b"EXISTS"
            | b"ANY"
            | b"SOME"
            | b"ALL"
            | b"CASE"
            | b"WHEN"
            | b"THEN"
            | b"ELSE"
            | b"END"
            | b"GROUP"
            | b"BY"
            | b"ORDER"
            | b"ASC"
            | b"DESC"
            | b"NULLS"
            | b"FIRST"
            | b"LAST"
            | b"HAVING"
            | b"LIMIT"
            | b"OFFSET"
            | b"FETCH"
            | b"NEXT"
            | b"ROWS"
            | b"ROW"
            | b"ONLY"
            | b"TOP"
            | b"PERCENT"
            | b"DISTINCT"
            | b"UNION"
            | b"INTERSECT"
            | b"EXCEPT"
            | b"INSERT"
            | b"INTO"
            | b"VALUES"
            | b"VALUE"
            | b"UPDATE"
            | b"SET"
            | b"DELETE"
            | b"MERGE"
            | b"MATCHED"
            | b"REPLACE"
            | b"UPSERT"
            | b"CREATE"
            | b"ALTER"
            | b"DROP"
            | b"TRUNCATE"
            | b"RENAME"
            | b"TABLE"
            | b"TABLES"
            | b"VIEW"
            | b"MATERIALIZED"
            | b"INDEX"
            | b"UNIQUE"
            | b"PRIMARY"
            | b"FOREIGN"
            | b"KEY"
            | b"REFERENCES"
            | b"CONSTRAINT"
            | b"DEFAULT"
            | b"CHECK"
            | b"AUTO_INCREMENT"
            | b"AUTOINCREMENT"
            | b"GENERATED"
            | b"ALWAYS"
            | b"IDENTITY"
            | b"STORED"
            | b"VIRTUAL"
            | b"ADD"
            | b"COLUMN"
            | b"MODIFY"
            | b"CHANGE"
            | b"IF"
            | b"CASCADE"
            | b"RESTRICT"
            | b"NO"
            | b"ACTION"
            | b"WITH"
            | b"RECURSIVE"
            | b"OVER"
            | b"PARTITION"
            | b"WINDOW"
            | b"RANGE"
            | b"UNBOUNDED"
            | b"PRECEDING"
            | b"FOLLOWING"
            | b"CURRENT"
            | b"FILTER"
            | b"WITHIN"
            | b"RETURNING"
            | b"CONFLICT"
            | b"DO"
            | b"NOTHING"
            | b"DUPLICATE"
            | b"EXPLAIN"
            | b"ANALYZE"
            | b"VERBOSE"
            | b"COSTS"
            | b"BUFFERS"
            | b"FORMAT"
            | b"BEGIN"
            | b"START"
            | b"TRANSACTION"
            | b"COMMIT"
            | b"ROLLBACK"
            | b"SAVEPOINT"
            | b"RELEASE"
            | b"ISOLATION"
            | b"LEVEL"
            | b"READ"
            | b"WRITE"
            | b"COMMITTED"
            | b"UNCOMMITTED"
            | b"REPEATABLE"
            | b"SERIALIZABLE"
            | b"GRANT"
            | b"REVOKE"
            | b"PRIVILEGES"
            | b"TO"
            | b"ROLE"
            | b"USER"
            | b"SCHEMA"
            | b"DATABASE"
            | b"KEYSPACE"
            | b"USE"
            | b"SHOW"
            | b"DESCRIBE"
            | b"PRAGMA"
            | b"VACUUM"
            | b"REINDEX"
            | b"ATTACH"
            | b"DETACH"
            | b"TEMP"
            | b"TEMPORARY"
            | b"UNLOGGED"
            | b"TRIGGER"
            | b"FUNCTION"
            | b"PROCEDURE"
            | b"RETURNS"
            | b"LANGUAGE"
            | b"DECLARE"
            | b"EXEC"
            | b"EXECUTE"
            | b"CALL"
            | b"FOR"
            | b"SHARE"
            | b"NOWAIT"
            | b"SKIP"
            | b"LOCKED"
            | b"COLLATE"
            | b"COMMENT"
            | b"ENGINE"
            | b"CHARSET"
            | b"CHARACTER"
            | b"TABLESPACE"
            | b"OWNER"
            | b"SEQUENCE"
            | b"EXTENSION"
            | b"TYPE"
            | b"DOMAIN"
            | b"POLICY"
            | b"RULE"
            | b"PUBLICATION"
            | b"SUBSCRIPTION"
            | b"COPY"
            | b"STDIN"
            | b"STDOUT"
            | b"CLUSTER"
            | b"CONCURRENTLY"
            | b"INCLUDE"
            | b"WITHOUT"
            | b"ZONE"
            | b"AT"
            | b"ALLOW"
            | b"FILTERING"
            | b"MATCH"
            | b"OPTIONAL"
            | b"RETURN"
            | b"UNWIND"
            | b"YIELD"
            | b"REMOVE"
            | b"FINAL"
            | b"SAMPLE"
            | b"PREWHERE"
            | b"SETTINGS"
            | b"QUALIFY"
            | b"PIVOT"
            | b"UNPIVOT"
    )
}

fn is_sql_type(s: &[u8]) -> bool {
    matches!(
        s,
        b"INT"
            | b"INT2"
            | b"INT4"
            | b"INT8"
            | b"INT16"
            | b"INT32"
            | b"INT64"
            | b"UINT8"
            | b"UINT16"
            | b"UINT32"
            | b"UINT64"
            | b"INTEGER"
            | b"BIGINT"
            | b"SMALLINT"
            | b"TINYINT"
            | b"MEDIUMINT"
            | b"SERIAL"
            | b"BIGSERIAL"
            | b"SMALLSERIAL"
            | b"DECIMAL"
            | b"NUMERIC"
            | b"FLOAT"
            | b"FLOAT4"
            | b"FLOAT8"
            | b"FLOAT32"
            | b"FLOAT64"
            | b"DOUBLE"
            | b"PRECISION"
            | b"REAL"
            | b"MONEY"
            | b"VARCHAR"
            | b"NVARCHAR"
            | b"CHAR"
            | b"NCHAR"
            | b"TEXT"
            | b"TINYTEXT"
            | b"MEDIUMTEXT"
            | b"LONGTEXT"
            | b"CLOB"
            | b"STRING"
            | b"BOOLEAN"
            | b"BOOL"
            | b"BIT"
            | b"DATE"
            | b"TIME"
            | b"TIMETZ"
            | b"TIMESTAMP"
            | b"TIMESTAMPTZ"
            | b"DATETIME"
            | b"DATETIME2"
            | b"DATETIME64"
            | b"SMALLDATETIME"
            | b"YEAR"
            | b"INTERVAL"
            | b"JSON"
            | b"JSONB"
            | b"UUID"
            | b"UNIQUEIDENTIFIER"
            | b"BYTEA"
            | b"BLOB"
            | b"LONGBLOB"
            | b"MEDIUMBLOB"
            | b"TINYBLOB"
            | b"BINARY"
            | b"VARBINARY"
            | b"ENUM"
            | b"ARRAY"
            | b"MAP"
            | b"TUPLE"
            | b"NULLABLE"
            | b"INET"
            | b"CIDR"
            | b"MACADDR"
            | b"XML"
            | b"GEOMETRY"
            | b"GEOGRAPHY"
            | b"UNSIGNED"
            | b"SIGNED"
            | b"VARYING"
    )
}

fn is_sql_builtin_func(s: &[u8]) -> bool {
    matches!(
        s,
        b"CURRENT_TIMESTAMP"
            | b"CURRENT_DATE"
            | b"CURRENT_TIME"
            | b"CURRENT_USER"
            | b"SESSION_USER"
            | b"LOCALTIME"
            | b"LOCALTIMESTAMP"
    )
}

