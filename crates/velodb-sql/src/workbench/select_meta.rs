#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectColumnOrigin {
    /// `SELECT *` or `SELECT table.*` — result column matches table column by name.
    Wildcard,
    /// Direct column reference `[qualifier.]col_name [[AS] output_name]`.
    Column {
        source_col: String,
        output_name: String,
    },
    /// Expression, literal, or function call that does not map directly to a writable column.
    Computed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SingleTableSelectInfo {
    pub schema: Option<String>,
    pub schema_quoted: bool,
    pub table: String,
    pub table_quoted: bool,
    pub alias: Option<String>,
    pub columns: Vec<SelectColumnOrigin>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TokKind {
    Word,
    QuotedIdent,
    String,
    Number,
    Punct(char),
    Op,
}

#[derive(Debug, Clone)]
struct Tok {
    kind: TokKind,
    text: String,
}

impl Tok {
    fn is_word(&self, upper: &str) -> bool {
        self.kind == TokKind::Word && self.text.eq_ignore_ascii_case(upper)
    }

    fn is_ident(&self) -> bool {
        matches!(self.kind, TokKind::Word | TokKind::QuotedIdent)
    }

    fn ident_value(&self) -> (String, bool) {
        match self.kind {
            TokKind::QuotedIdent => (self.text.clone(), true),
            _ => (self.text.clone(), false),
        }
    }
}

fn tokenize_select(sql: &str) -> Vec<Tok> {
    let bytes = sql.as_bytes();
    let n = bytes.len();
    let mut out = Vec::new();
    let mut i = 0usize;

    while i < n {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // Line comment --
        if b == b'-' && i + 1 < n && bytes[i + 1] == b'-' {
            i += 2;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // MySQL line comment #
        if b == b'#' {
            i += 1;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comment /* ... */
        if b == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i < n && depth > 0 {
                if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if i + 1 < n && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // Quoted identifier "..." or `...`
        if b == b'"' || b == b'`' {
            let q = b;
            i += 1;
            let mut ident = String::new();
            while i < n {
                if bytes[i] == q {
                    if i + 1 < n && bytes[i + 1] == q {
                        ident.push(q as char);
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                let ch = sql[i..].chars().next().unwrap();
                ident.push(ch);
                i += ch.len_utf8();
            }
            out.push(Tok {
                kind: TokKind::QuotedIdent,
                text: ident,
            });
            continue;
        }
        // Single-quoted string '...'
        if b == b'\'' {
            i += 1;
            let mut s = String::new();
            while i < n {
                if bytes[i] == b'\\' && i + 1 < n {
                    let next_ch = sql[i + 1..].chars().next().unwrap();
                    s.push(next_ch);
                    i += 1 + next_ch.len_utf8();
                    continue;
                }
                if bytes[i] == b'\'' {
                    if i + 1 < n && bytes[i + 1] == b'\'' {
                        s.push('\'');
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                let ch = sql[i..].chars().next().unwrap();
                s.push(ch);
                i += ch.len_utf8();
            }
            out.push(Tok {
                kind: TokKind::String,
                text: s,
            });
            continue;
        }
        // Dollar-quoted string $tag$...$tag$
        if b == b'$' {
            if let Some((tag_end, tag)) = super::parse_dollar_tag(bytes, i) {
                i = tag_end;
                let start = i;
                while i + tag.len() <= n {
                    if &bytes[i..i + tag.len()] == tag.as_slice() {
                        break;
                    }
                    i += 1;
                }
                let text = sql[start..i.min(n)].to_string();
                if i + tag.len() <= n {
                    i += tag.len();
                } else {
                    i = n;
                }
                out.push(Tok {
                    kind: TokKind::String,
                    text,
                });
                continue;
            }
        }
        // Punctuation
        if matches!(b, b'(' | b')' | b',' | b'.' | b';') {
            out.push(Tok {
                kind: TokKind::Punct(b as char),
                text: (b as char).to_string(),
            });
            i += 1;
            continue;
        }
        // Numbers
        if b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < n
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_')
            {
                i += 1;
            }
            out.push(Tok {
                kind: TokKind::Number,
                text: sql[start..i].to_string(),
            });
            continue;
        }
        // Word / unquoted identifier
        if b.is_ascii_alphabetic() || b == b'_' || b >= 0x80 {
            let start = i;
            let ch = sql[i..].chars().next().unwrap();
            i += ch.len_utf8();
            while i < n {
                let nb = bytes[i];
                if nb.is_ascii_alphanumeric() || nb == b'_' || nb == b'$' || nb >= 0x80 {
                    let nch = sql[i..].chars().next().unwrap();
                    i += nch.len_utf8();
                } else {
                    break;
                }
            }
            let word = &sql[start..i];
            // Handle typed string literals like E'...', N'...', X'...', B'...'
            if word.len() == 1
                && i < n
                && bytes[i] == b'\''
                && matches!(
                    word.as_bytes()[0],
                    b'e' | b'E' | b'n' | b'N' | b'x' | b'X' | b'b' | b'B'
                )
            {
                i += 1;
                let mut s = String::new();
                while i < n {
                    if bytes[i] == b'\\' && i + 1 < n {
                        let next_ch = sql[i + 1..].chars().next().unwrap();
                        s.push(next_ch);
                        i += 1 + next_ch.len_utf8();
                        continue;
                    }
                    if bytes[i] == b'\'' {
                        if i + 1 < n && bytes[i + 1] == b'\'' {
                            s.push('\'');
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    let nch = sql[i..].chars().next().unwrap();
                    s.push(nch);
                    i += nch.len_utf8();
                }
                out.push(Tok {
                    kind: TokKind::String,
                    text: s,
                });
                continue;
            }
            out.push(Tok {
                kind: TokKind::Word,
                text: word.to_string(),
            });
            continue;
        }
        // Operators (*, +, -, /, =, <, >, etc.)
        let start = i;
        let ch = sql[i..].chars().next().unwrap();
        i += ch.len_utf8();
        out.push(Tok {
            kind: TokKind::Op,
            text: sql[start..i].to_string(),
        });
    }
    out
}

fn is_from_clause_stopper(word_upper: &str) -> bool {
    matches!(
        word_upper,
        "WHERE"
            | "ORDER"
            | "GROUP"
            | "HAVING"
            | "LIMIT"
            | "OFFSET"
            | "FETCH"
            | "FOR"
            | "LOCK"
            | "UNION"
            | "INTERSECT"
            | "EXCEPT"
            | "WINDOW"
            | "JOIN"
            | "INNER"
            | "LEFT"
            | "RIGHT"
            | "FULL"
            | "CROSS"
            | "NATURAL"
            | "STRAIGHT_JOIN"
            | "USE"
            | "FORCE"
            | "IGNORE"
            | "INTO"
            | "SET"
            | "ON"
            | "USING"
            | "RETURNING"
            | "FORMAT"
    )
}

fn is_disallowed_top_level_keyword(word_upper: &str) -> bool {
    matches!(
        word_upper,
        "JOIN"
            | "INNER"
            | "LEFT"
            | "RIGHT"
            | "FULL"
            | "CROSS"
            | "NATURAL"
            | "STRAIGHT_JOIN"
            | "UNION"
            | "INTERSECT"
            | "EXCEPT"
            | "GROUP"
            | "HAVING"
            | "WINDOW"
            | "INTO"
            | "FROM"
            | "PIVOT"
            | "UNPIVOT"
    )
}

fn classify_projection_item(item: &[Tok]) -> Option<SelectColumnOrigin> {
    if item.is_empty() {
        return None;
    }
    // `*`
    if item.len() == 1 && item[0].kind == TokKind::Op && item[0].text == "*" {
        return Some(SelectColumnOrigin::Wildcard);
    }
    // `t.*` or `db.t.*`
    if item.len() == 3
        && item[0].is_ident()
        && item[1].kind == TokKind::Punct('.')
        && item[2].kind == TokKind::Op
        && item[2].text == "*"
    {
        return Some(SelectColumnOrigin::Wildcard);
    }
    if item.len() == 5
        && item[0].is_ident()
        && item[1].kind == TokKind::Punct('.')
        && item[2].is_ident()
        && item[3].kind == TokKind::Punct('.')
        && item[4].kind == TokKind::Op
        && item[4].text == "*"
    {
        return Some(SelectColumnOrigin::Wildcard);
    }

    // Parse `[qualifier .] col` at start of item
    let (col_tok, after_col_idx) = if item.len() >= 5
        && item[0].is_ident()
        && item[1].kind == TokKind::Punct('.')
        && item[2].is_ident()
        && item[3].kind == TokKind::Punct('.')
        && item[4].is_ident()
    {
        (&item[4], 5usize)
    } else if item.len() >= 3
        && item[0].is_ident()
        && item[1].kind == TokKind::Punct('.')
        && item[2].is_ident()
    {
        (&item[2], 3usize)
    } else if item[0].is_ident() {
        (&item[0], 1usize)
    } else {
        return Some(SelectColumnOrigin::Computed);
    };

    if col_tok.kind == TokKind::Word {
        let up = col_tok.text.to_ascii_uppercase();
        if matches!(up.as_str(), "NULL" | "TRUE" | "FALSE" | "CASE" | "EXISTS") {
            return Some(SelectColumnOrigin::Computed);
        }
    }

    let rest = &item[after_col_idx..];
    if rest.is_empty() {
        return Some(SelectColumnOrigin::Column {
            source_col: col_tok.text.clone(),
            output_name: col_tok.text.clone(),
        });
    }
    if rest.len() == 2
        && rest[0].is_word("AS")
        && (rest[1].is_ident() || rest[1].kind == TokKind::String)
    {
        return Some(SelectColumnOrigin::Column {
            source_col: col_tok.text.clone(),
            output_name: rest[1].text.clone(),
        });
    }
    if rest.len() == 1 && (rest[0].is_ident() || rest[0].kind == TokKind::String) {
        return Some(SelectColumnOrigin::Column {
            source_col: col_tok.text.clone(),
            output_name: rest[0].text.clone(),
        });
    }

    Some(SelectColumnOrigin::Computed)
}

/// Analyzes a single SQL statement to determine whether it is a single-table `SELECT`
/// whose rows map 1-to-1 to rows of one base table.
pub fn analyze_single_table_select(sql: &str) -> Option<SingleTableSelectInfo> {
    let mut tokens = tokenize_select(sql);
    while tokens
        .last()
        .is_some_and(|t| t.kind == TokKind::Punct(';'))
    {
        tokens.pop();
    }
    if tokens.is_empty() || !tokens[0].is_word("SELECT") {
        return None;
    }

    let mut idx = 1usize;
    if tokens.get(idx).is_some_and(|t| {
        t.is_word("DISTINCT") || t.is_word("DISTINCTROW")
    }) {
        return None;
    }
    if tokens.get(idx).is_some_and(|t| t.is_word("ALL")) {
        idx += 1;
    }

    // Scan SELECT projection list until top-level FROM.
    let mut depth = 0usize;
    let mut item_start = idx;
    let mut columns = Vec::new();
    let mut from_idx = None;
    while idx < tokens.len() {
        let tok = &tokens[idx];
        match tok.kind {
            TokKind::Punct('(') => depth += 1,
            TokKind::Punct(')') => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
            }
            TokKind::Punct(',') if depth == 0 => {
                columns.push(classify_projection_item(&tokens[item_start..idx])?);
                item_start = idx + 1;
            }
            TokKind::Word if depth == 0 && tok.is_word("INTO") => return None,
            TokKind::Word if depth == 0 && tok.is_word("FROM") => {
                columns.push(classify_projection_item(&tokens[item_start..idx])?);
                from_idx = Some(idx);
                break;
            }
            _ => {}
        }
        idx += 1;
    }

    let from_pos = from_idx?;
    if columns.is_empty() {
        return None;
    }

    // Parse `[schema.]table` (or `catalog.schema.table`) after FROM.
    let mut pos = from_pos + 1;
    let first = tokens.get(pos)?;
    if !first.is_ident() {
        return None;
    }
    if first.kind == TokKind::Word && is_from_clause_stopper(&first.text.to_ascii_uppercase()) {
        return None;
    }
    let (schema, schema_quoted, table, table_quoted) = if tokens
        .get(pos + 1)
        .is_some_and(|t| t.kind == TokKind::Punct('.'))
        && tokens.get(pos + 2).is_some_and(|t| t.is_ident())
    {
        if tokens
            .get(pos + 3)
            .is_some_and(|t| t.kind == TokKind::Punct('.'))
            && tokens.get(pos + 4).is_some_and(|t| t.is_ident())
        {
            let (sch, sch_q) = tokens[pos + 2].ident_value();
            let (tbl, tbl_q) = tokens[pos + 4].ident_value();
            pos += 5;
            (Some(sch), sch_q, tbl, tbl_q)
        } else {
            let (sch, sch_q) = first.ident_value();
            let (tbl, tbl_q) = tokens[pos + 2].ident_value();
            pos += 3;
            (Some(sch), sch_q, tbl, tbl_q)
        }
    } else {
        let (tbl, tbl_q) = first.ident_value();
        pos += 1;
        (None, false, tbl, tbl_q)
    };

    // Optional table alias `[AS] alias`
    let mut alias = None;
    if tokens.get(pos).is_some_and(|t| t.is_word("AS")) {
        let alias_tok = tokens.get(pos + 1)?;
        if !alias_tok.is_ident() {
            return None;
        }
        alias = Some(alias_tok.text.clone());
        pos += 2;
    } else if let Some(cand) = tokens.get(pos) {
        if cand.is_ident()
            && !(cand.kind == TokKind::Word
                && is_from_clause_stopper(&cand.text.to_ascii_uppercase()))
        {
            alias = Some(cand.text.clone());
            pos += 1;
        }
    }

    // Verify remaining top-level tokens contain no comma-joins, JOINs, GROUP BY, UNION, etc.
    let mut tail_depth = 0usize;
    for tok in &tokens[pos..] {
        match tok.kind {
            TokKind::Punct('(') => tail_depth += 1,
            TokKind::Punct(')') => {
                if tail_depth == 0 {
                    return None;
                }
                tail_depth -= 1;
            }
            TokKind::Punct(',') if tail_depth == 0 => return None,
            TokKind::Punct(';') => return None,
            TokKind::Word if tail_depth == 0 => {
                let up = tok.text.to_ascii_uppercase();
                if is_disallowed_top_level_keyword(&up) {
                    return None;
                }
            }
            _ => {}
        }
    }

    Some(SingleTableSelectInfo {
        schema,
        schema_quoted,
        table,
        table_quoted,
        alias,
        columns,
    })
}
