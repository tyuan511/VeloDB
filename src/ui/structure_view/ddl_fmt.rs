use super::*;

/// Split SQL text into top-level statements separated by `;`, ignoring semicolons
/// inside string literals, quoted identifiers, or comments.
pub(super) fn split_ddl_statements(sql: &str) -> Vec<&str> {
    let bytes = sql.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut quote: Option<u8> = None;
    let mut in_line_comment = false;
    let mut in_block_comment = false;

    while i < bytes.len() {
        let b = bytes[i];
        if in_line_comment {
            if b == b'\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }
        if in_block_comment {
            if b == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                in_block_comment = false;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if let Some(q) = quote {
            if b == b'\\' && q != b'`' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                if i + 1 < bytes.len() && bytes[i + 1] == q {
                    i += 2;
                    continue;
                }
                quote = None;
            }
            i += 1;
            continue;
        }

        match b {
            b'\'' | b'"' | b'`' => quote = Some(b),
            b'-' if i + 1 < bytes.len() && bytes[i + 1] == b'-' => in_line_comment = true,
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                in_block_comment = true;
                i += 2;
                continue;
            }
            b';' => {
                let piece = sql[start..i].trim();
                if !piece.is_empty() {
                    out.push(piece);
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }

    let tail = sql[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

/// Collapse runs of ASCII whitespace outside quotes/comments into single spaces.
fn normalize_inline_ws(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    let mut quote: Option<u8> = None;
    let mut prev_space = true;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            if b == b'\\' && q != b'`' && i + 1 < bytes.len() {
                let next_ch = s[i + 1..].chars().next().unwrap();
                out.push(next_ch);
                i += 1 + next_ch.len_utf8();
                continue;
            }
            if b == q {
                if i + 1 < bytes.len() && bytes[i + 1] == q {
                    out.push(q as char);
                    i += 2;
                    continue;
                }
                quote = None;
            }
            i += ch.len_utf8();
            prev_space = false;
            continue;
        }

        if matches!(b, b'\'' | b'"' | b'`') {
            quote = Some(b);
            out.push(b as char);
            i += 1;
            prev_space = false;
            continue;
        }

        let ch = s[i..].chars().next().unwrap();
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
        i += ch.len_utf8();
    }

    out.trim().to_string()
}

/// Split top-level comma-separated clauses inside `CREATE TABLE (...)`.
fn split_top_level_commas(body: &str) -> Vec<String> {
    let bytes = body.as_bytes();
    let mut items = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut in_line_comment = false;
    let mut in_block_comment = false;

    while i < bytes.len() {
        let b = bytes[i];
        if in_line_comment {
            if b == b'\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }
        if in_block_comment {
            if b == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                in_block_comment = false;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if let Some(q) = quote {
            if b == b'\\' && q != b'`' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                if i + 1 < bytes.len() && bytes[i + 1] == q {
                    i += 2;
                    continue;
                }
                quote = None;
            }
            i += 1;
            continue;
        }

        match b {
            b'\'' | b'"' | b'`' => quote = Some(b),
            b'-' if i + 1 < bytes.len() && bytes[i + 1] == b'-' => in_line_comment = true,
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                in_block_comment = true;
                i += 2;
                continue;
            }
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                let item = normalize_inline_ws(&body[start..i]);
                if !item.is_empty() {
                    items.push(item);
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }

    let last = normalize_inline_ws(&body[start..]);
    if !last.is_empty() {
        items.push(last);
    }
    items
}

/// Tokenize MySQL/Postgres table tail options into logical option clauses.
fn split_table_options(tail: &str) -> Vec<String> {
    let bytes = tail.as_bytes();
    let mut raw_tokens = Vec::new();
    let mut start = None;
    let mut i = 0usize;
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' && q != b'`' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                if i + 1 < bytes.len() && bytes[i + 1] == q {
                    i += 2;
                    continue;
                }
                quote = None;
            }
            i += 1;
            continue;
        }

        match b {
            b'\'' | b'"' | b'`' => {
                if start.is_none() {
                    start = Some(i);
                }
                quote = Some(b);
            }
            b'(' => {
                if start.is_none() {
                    start = Some(i);
                }
                depth += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
            }
            b' ' | b'\t' | b'\n' | b'\r' if depth == 0 => {
                if let Some(s) = start.take() {
                    raw_tokens.push(tail[s..i].to_string());
                }
            }
            _ => {
                if start.is_none() {
                    start = Some(i);
                }
            }
        }
        i += 1;
    }
    if let Some(s) = start {
        raw_tokens.push(tail[s..].to_string());
    }

    let mut clauses = Vec::new();
    let mut idx = 0usize;
    while idx < raw_tokens.len() {
        let tok = &raw_tokens[idx];
        let upper = tok.to_ascii_uppercase();
        if upper == "DEFAULT" && idx + 1 < raw_tokens.len() {
            let next_upper = raw_tokens[idx + 1].to_ascii_uppercase();
            if next_upper.starts_with("CHARACTER") && idx + 2 < raw_tokens.len() {
                clauses.push(format!(
                    "{} {} {}",
                    tok,
                    raw_tokens[idx + 1],
                    raw_tokens[idx + 2]
                ));
                idx += 3;
                continue;
            }
            clauses.push(format!("{} {}", tok, raw_tokens[idx + 1]));
            idx += 2;
            continue;
        }
        if upper == "CHARACTER" && idx + 2 < raw_tokens.len() {
            clauses.push(format!(
                "{} {} {}",
                tok,
                raw_tokens[idx + 1],
                raw_tokens[idx + 2]
            ));
            idx += 3;
            continue;
        }
        if (upper == "PARTITION" || upper == "SUBPARTITION") && idx + 1 < raw_tokens.len() {
            clauses.push(raw_tokens[idx..].join(" "));
            break;
        }
        if idx + 2 < raw_tokens.len() && raw_tokens[idx + 1] == "=" {
            clauses.push(format!("{}={}", tok, raw_tokens[idx + 2]));
            idx += 3;
            continue;
        }
        clauses.push(tok.clone());
        idx += 1;
    }
    clauses
}

/// Find the byte range `(open_paren_idx, close_paren_idx)` of the first top-level `(...)`.
fn find_first_paren_block(stmt: &str) -> Option<(usize, usize)> {
    let bytes = stmt.as_bytes();
    let mut i = 0usize;
    let mut depth = 0usize;
    let mut open_idx = None;
    let mut quote: Option<u8> = None;

    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' && q != b'`' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                if i + 1 < bytes.len() && bytes[i + 1] == q {
                    i += 2;
                    continue;
                }
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' | b'"' | b'`' => quote = Some(b),
            b'(' => {
                if depth == 0 {
                    open_idx = Some(i);
                }
                depth += 1;
            }
            b')' => {
                if depth > 0 {
                    depth -= 1;
                    if depth == 0 {
                        return open_idx.map(|o| (o, i));
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn is_create_table_stmt(stmt: &str) -> bool {
    let prefix = normalize_inline_ws(stmt).to_ascii_uppercase();
    prefix.starts_with("CREATE TABLE ")
        || prefix.starts_with("CREATE TEMPORARY TABLE ")
        || prefix.starts_with("CREATE UNLOGGED TABLE ")
}

/// Format a database DDL string (MySQL `SHOW CREATE TABLE` or PostgreSQL DDL)
/// with consistent indentation, readable table options, and trailing semicolons.
pub fn format_ddl(raw: &str, indent_spaces: u8) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.starts_with("--") && !trimmed.contains('\n') {
        return trimmed.to_string();
    }

    let indent = " ".repeat(indent_spaces.clamp(2, 8) as usize);
    let stmts = split_ddl_statements(trimmed);
    if stmts.is_empty() {
        return trimmed.to_string();
    }

    let mut formatted_stmts = Vec::with_capacity(stmts.len());
    for stmt in stmts {
        let mut comment_lines = Vec::new();
        let mut body_lines = Vec::new();
        let mut past_leading_comments = false;
        for line in stmt.lines() {
            let l = line.trim();
            if !past_leading_comments && (l.starts_with("--") || l.is_empty()) {
                if !l.is_empty() {
                    comment_lines.push(l.to_string());
                }
            } else {
                past_leading_comments = true;
                body_lines.push(line);
            }
        }
        let body = body_lines.join("\n").trim().to_string();
        if body.is_empty() {
            if !comment_lines.is_empty() {
                formatted_stmts.push(comment_lines.join("\n"));
            }
            continue;
        }

        let formatted_body = if is_create_table_stmt(&body) {
            if let Some((open_idx, close_idx)) = find_first_paren_block(&body) {
                let header = normalize_inline_ws(&body[..open_idx]);
                let inner = &body[open_idx + 1..close_idx];
                let tail = normalize_inline_ws(&body[close_idx + 1..]);
                let items = split_top_level_commas(inner);

                let mut out = format!("{header} (\n");
                for (ix, item) in items.iter().enumerate() {
                    out.push_str(&indent);
                    out.push_str(item);
                    if ix + 1 < items.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                out.push(')');

                if !tail.is_empty() {
                    let options = split_table_options(&tail);
                    if options.len() <= 1 {
                        out.push(' ');
                        out.push_str(&tail);
                    } else {
                        for (ix, opt) in options.iter().enumerate() {
                            if ix == 0 {
                                out.push(' ');
                                out.push_str(opt);
                            } else {
                                out.push('\n');
                                out.push_str(&indent);
                                out.push_str(opt);
                            }
                        }
                    }
                }
                out.push(';');
                out
            } else {
                format!("{};", normalize_inline_ws(&body))
            }
        } else {
            let mut f = format_sql(&body, true, indent_spaces.clamp(2, 8));
            if !f.ends_with(';') {
                f.push(';');
            }
            f
        };

        if comment_lines.is_empty() {
            formatted_stmts.push(formatted_body);
        } else {
            formatted_stmts.push(format!("{}\n{}", comment_lines.join("\n"), formatted_body));
        }
    }

    formatted_stmts.join("\n\n")
}

