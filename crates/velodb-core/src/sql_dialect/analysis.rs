use super::*;

/// Skip leading whitespace, `-- ...` line comments, and `/* ... */` (including nested) block comments.
pub fn strip_sql_leading_comments(mut s: &str) -> &str {
    loop {
        s = s.trim_start();
        if let Some(rest) = s.strip_prefix("--") {
            match rest.find('\n') {
                Some(nl) => s = &rest[nl + 1..],
                None => return "",
            }
            continue;
        }
        if let Some(rest) = s.strip_prefix("/*") {
            let bytes = rest.as_bytes();
            let mut i = 0usize;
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
            if depth > 0 {
                return "";
            }
            s = &rest[i..];
            continue;
        }
        return s;
    }
}

/// Strip leading comments, trailing semicolons, and any existing `EXPLAIN ...` prefix.
pub fn strip_explain_prefix(sql: &str) -> &str {
    let mut s = strip_sql_leading_comments(sql)
        .trim_end()
        .trim_end_matches(';')
        .trim();
    if s.len() < 7 || !s[..7].eq_ignore_ascii_case("EXPLAIN") {
        return s;
    }
    let after_kw = &s[7..];
    if !after_kw
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_whitespace() || c == '(')
    {
        return s;
    }
    s = strip_sql_leading_comments(after_kw);
    if let Some(rest) = s.strip_prefix('(') {
        let mut depth = 1usize;
        let mut end = None;
        for (idx, ch) in rest.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(idx + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        if let Some(end_idx) = end {
            return strip_sql_leading_comments(&rest[end_idx..]);
        }
        return s;
    }
    if s.len() >= 5 && s[..5].eq_ignore_ascii_case("QUERY") {
        let r = strip_sql_leading_comments(&s[5..]);
        if r.len() >= 4
            && r[..4].eq_ignore_ascii_case("PLAN")
            && r[4..].chars().next().is_some_and(|c| c.is_ascii_whitespace())
        {
            return strip_sql_leading_comments(&r[4..]);
        }
    }
    loop {
        s = strip_sql_leading_comments(s);
        let tok_end = s
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(s.len());
        let tok = &s[..tok_end];
        let upper = tok.to_ascii_uppercase();
        if upper == "FORMAT" {
            let after_fmt = strip_sql_leading_comments(&s[tok_end..]);
            let val_end = after_fmt
                .find(|c: char| c.is_ascii_whitespace())
                .unwrap_or(after_fmt.len());
            if val_end > 0 {
                s = &after_fmt[val_end..];
                continue;
            }
        }
        if matches!(
            upper.as_str(),
            "ANALYZE"
                | "ANALYSE"
                | "VERBOSE"
                | "EXTENDED"
                | "PARTITIONS"
                | "AST"
                | "SYNTAX"
                | "PLAN"
                | "PIPELINE"
                | "ESTIMATE"
                | "TREE"
        ) || upper.starts_with("FORMAT=")
        {
            s = &s[tok_end..];
            continue;
        }
        break;
    }
    strip_sql_leading_comments(s)
}

fn same_order_col(driver: DbDriver, a: &str, b: &str) -> bool {
    if matches!(
        driver,
        DbDriver::Mysql | DbDriver::Mariadb | DbDriver::Sqlserver | DbDriver::Sqlite
    ) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Whether a column's declared type supports standard `ORDER BY` comparison on `driver`.
pub fn is_orderable_column_type(driver: DbDriver, data_type: &str) -> bool {
    let ty = data_type.trim().to_ascii_lowercase();
    match driver {
        DbDriver::Postgres | DbDriver::Supabase | DbDriver::Cockroachdb => {
            !matches!(
                ty.as_str(),
                "json"
                    | "_json"
                    | "json[]"
                    | "xml"
                    | "_xml"
                    | "xml[]"
                    | "point"
                    | "_point"
                    | "lseg"
                    | "_lseg"
                    | "box"
                    | "_box"
                    | "path"
                    | "_path"
                    | "polygon"
                    | "_polygon"
                    | "circle"
                    | "_circle"
            )
        }
        DbDriver::Mysql | DbDriver::Mariadb => {
            let base = ty.split('(').next().unwrap_or(&ty).trim();
            !matches!(
                base,
                "geometry"
                    | "point"
                    | "linestring"
                    | "polygon"
                    | "multipoint"
                    | "multilinestring"
                    | "multipolygon"
                    | "geometrycollection"
                    | "geomcollection"
            )
        }
        DbDriver::Sqlserver => {
            let base = ty.split('(').next().unwrap_or(&ty).trim();
            !matches!(
                base,
                "text" | "ntext" | "image" | "xml" | "geography" | "geometry" | "sql_variant"
            )
        }
        DbDriver::Clickhouse => {
            let mut inner = ty.as_str();
            loop {
                if let Some(rest) = inner
                    .strip_prefix("nullable(")
                    .and_then(|s| s.strip_suffix(')'))
                {
                    inner = rest.trim();
                } else if let Some(rest) = inner
                    .strip_prefix("lowcardinality(")
                    .and_then(|s| s.strip_suffix(')'))
                {
                    inner = rest.trim();
                } else {
                    break;
                }
            }
            !(inner.starts_with("array(")
                || inner.starts_with("map(")
                || inner.starts_with("nested(")
                || inner.starts_with("object(")
                || inner.starts_with("aggregatefunction(")
                || inner.starts_with("simpleaggregatefunction(")
                || matches!(
                    inner,
                    "json" | "point" | "ring" | "polygon" | "multipolygon"
                ))
        }
        _ => true,
    }
}

pub fn build_stable_order_terms<'a>(
    driver: DbDriver,
    sort_col: Option<&'a str>,
    sort_asc: bool,
    columns: &'a [ColumnDef],
    fallback_keys: &'a [String],
) -> Vec<String> {
    let mut terms = Vec::new();
    let mut seen: Vec<&'a str> = Vec::new();

    if let Some(sc) = sort_col {
        let dir = if sort_asc { "ASC" } else { "DESC" };
        terms.push(format!("{} {dir}", driver.quote_ident(sc)));
        seen.push(sc);
    }

    let push_asc = |name: &'a str, terms: &mut Vec<String>, seen: &mut Vec<&'a str>| {
        if !seen.iter().any(|&s| same_order_col(driver, s, name)) {
            terms.push(format!("{} ASC", driver.quote_ident(name)));
            seen.push(name);
        }
    };

    let has_pk = columns.iter().any(|c| c.is_pk);
    if has_pk {
        for col in columns.iter().filter(|c| c.is_pk) {
            push_asc(&col.name, &mut terms, &mut seen);
        }
    }

    let pk_is_strictly_unique = has_pk
        && driver != DbDriver::Clickhouse
        && (driver != DbDriver::Sqlite
            || columns
                .iter()
                .filter(|c| c.is_pk)
                .all(|c| !c.nullable || c.data_type.trim().eq_ignore_ascii_case("integer")));

    if !pk_is_strictly_unique && !fallback_keys.is_empty() {
        for key in fallback_keys {
            push_asc(key, &mut terms, &mut seen);
        }
    }

    let need_all_columns =
        driver == DbDriver::Clickhouse || (!pk_is_strictly_unique && fallback_keys.is_empty());
    if need_all_columns {
        for col in columns {
            if is_orderable_column_type(driver, &col.data_type) {
                push_asc(&col.name, &mut terms, &mut seen);
            }
        }
    }

    terms
}

pub fn strip_redis_leading_comments(input: &str) -> &str {
    let mut rest = input;
    loop {
        let trimmed = rest.trim_start();
        if trimmed.starts_with('#') || trimmed.starts_with("--") {
            match trimmed.find('\n') {
                Some(nl) => rest = &trimmed[nl + 1..],
                None => return "",
            }
        } else {
            return trimmed;
        }
    }
}

pub fn parse_redis_cli_commands(input: &str) -> Result<Vec<Vec<serde_json::Value>>, String> {
    let mut commands = Vec::new();
    for (line_no, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("--") {
            continue;
        }
        let mut tokens = Vec::new();
        let mut cur = String::new();
        let mut in_token = false;
        let mut quote: Option<char> = None;
        let mut chars = line.chars().peekable();
        while let Some(ch) = chars.next() {
            if let Some(q) = quote {
                if ch == '\\' {
                    if let Some(next) = chars.next() {
                        match (q, next) {
                            ('"', 'n') => cur.push('\n'),
                            ('"', 'r') => cur.push('\r'),
                            ('"', 't') => cur.push('\t'),
                            ('"', '"') => cur.push('"'),
                            ('"', '\\') => cur.push('\\'),
                            ('\'', '\'') => cur.push('\''),
                            ('\'', '\\') => cur.push('\\'),
                            (_, other) => {
                                cur.push('\\');
                                cur.push(other);
                            }
                        }
                    } else {
                        cur.push('\\');
                    }
                } else if ch == q {
                    quote = None;
                } else {
                    cur.push(ch);
                }
            } else if !in_token && (ch == '"' || ch == '\'') {
                quote = Some(ch);
                in_token = true;
            } else if ch.is_whitespace() {
                if in_token {
                    tokens.push(serde_json::Value::String(std::mem::take(&mut cur)));
                    in_token = false;
                }
            } else {
                cur.push(ch);
                in_token = true;
            }
        }
        if quote.is_some() {
            return Err(tf!(
                "第 {} 行引号未闭合",
                "Unterminated quote on line {}",
                line_no + 1
            ));
        }
        if in_token {
            tokens.push(serde_json::Value::String(cur));
        }
        if !tokens.is_empty() {
            commands.push(tokens);
        }
    }
    if commands.is_empty() {
        return Err(tr("没有可执行的 Redis 命令", "No executable Redis command").into());
    }
    Ok(commands)
}
