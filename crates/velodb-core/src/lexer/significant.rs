//! Significant SQL tokens for lightweight structural analysis (read-only validation,
//! clause-aware completion): comments, strings, and quoted identifiers never carry keywords,
//! so they are skipped or collapsed before any word is inspected.

use super::{tokenize_sql, Token, TokenKind};

/// A token that matters for statement structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sig<'a> {
    /// Unquoted ASCII identifier or keyword (original case).
    Word(&'a str),
    /// Body of a quoted identifier (`"t"`, `` `t` ``, SQL Server `[t]`), without the quotes.
    Quoted(&'a str),
    LParen,
    RParen,
    Comma,
    Semi,
    Dot,
    /// Numbers, strings, operators, parameters, and any other punctuation.
    Other,
}

/// Tokenizes `sql` and collapses it into significant tokens.
pub fn scan_significant(sql: &str, sqlserver_brackets: bool) -> Vec<Sig<'_>> {
    let mut tokens = Vec::new();
    tokenize_sql(sql.as_bytes(), &mut tokens, None);
    scan_significant_with_tokens(sql, &tokens, sqlserver_brackets)
}

/// Same as [`scan_significant`], reusing tokens already produced by [`tokenize_sql`] for `sql`.
pub fn scan_significant_with_tokens<'a>(
    sql: &'a str,
    tokens: &[Token],
    sqlserver_brackets: bool,
) -> Vec<Sig<'a>> {
    let bytes = sql.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let mut tok_idx = 0usize;
    let mut out: Vec<Sig<'a>> = Vec::new();
    let mut pending_other = false;
    let flush_other = |out: &mut Vec<Sig<'a>>, pending: &mut bool| {
        if *pending {
            *pending = false;
            out.push(Sig::Other);
        }
    };

    while i < n {
        while tok_idx < tokens.len() && (tokens[tok_idx].end as usize) <= i {
            tok_idx += 1;
        }
        if tok_idx < tokens.len() {
            let t = tokens[tok_idx];
            if (t.start as usize) <= i && i < (t.end as usize) {
                let start = t.start as usize;
                let end = t.end as usize;
                match t.kind {
                    TokenKind::Comment => i = end,
                    TokenKind::String | TokenKind::VariableSpecial => {
                        i = end;
                        pending_other = true;
                    }
                    TokenKind::Property => {
                        // `"t"` / `` `t` `` (possibly unterminated while the user is typing).
                        let body = sql
                            .get(start + 1..end)
                            .unwrap_or("")
                            .strip_suffix(|c| c == '"' || c == '`')
                            .unwrap_or_else(|| sql.get(start + 1..end).unwrap_or(""));
                        flush_other(&mut out, &mut pending_other);
                        out.push(Sig::Quoted(body));
                        i = end;
                    }
                    _ => {}
                }
                if matches!(
                    t.kind,
                    TokenKind::Comment
                        | TokenKind::String
                        | TokenKind::VariableSpecial
                        | TokenKind::Property
                ) {
                    continue;
                }
            }
        }

        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'[' && sqlserver_brackets {
            // Bracket-quoted identifier: `[delete]` is a name, never a keyword.
            let start = i + 1;
            i += 1;
            while i < n && bytes[i] != b']' {
                i += 1;
            }
            flush_other(&mut out, &mut pending_other);
            out.push(Sig::Quoted(&sql[start..i.min(n)]));
            i = (i + 1).min(n);
            continue;
        }
        let (sig, next_i) = match b {
            b'(' => (Some(Sig::LParen), i + 1),
            b')' => (Some(Sig::RParen), i + 1),
            b',' => (Some(Sig::Comma), i + 1),
            b';' => (Some(Sig::Semi), i + 1),
            b'.' => (Some(Sig::Dot), i + 1),
            _ if b.is_ascii_alphabetic() || b == b'_' => {
                let start = i;
                let mut end = i + 1;
                while end < n
                    && (bytes[end].is_ascii_alphanumeric()
                        || bytes[end] == b'_'
                        || bytes[end] == b'$')
                {
                    end += 1;
                }
                (Some(Sig::Word(&sql[start..end])), end)
            }
            _ => (None, i + 1),
        };
        if let Some(sig) = sig {
            flush_other(&mut out, &mut pending_other);
            out.push(sig);
        } else {
            pending_other = true;
        }
        i = next_i;
    }
    flush_other(&mut out, &mut pending_other);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapses_ignored_spans_and_keeps_structure() {
        assert_eq!(
            scan_significant(
                "SELECT a, count(b) FROM \"t\" -- x\n WHERE c = 'd;e'",
                false
            ),
            vec![
                Sig::Word("SELECT"),
                Sig::Word("a"),
                Sig::Comma,
                Sig::Word("count"),
                Sig::LParen,
                Sig::Word("b"),
                Sig::RParen,
                Sig::Word("FROM"),
                Sig::Quoted("t"),
                Sig::Word("WHERE"),
                Sig::Word("c"),
                Sig::Other,
            ]
        );
        assert_eq!(
            scan_significant("(a)+(b)", false),
            vec![
                Sig::LParen,
                Sig::Word("a"),
                Sig::RParen,
                Sig::Other,
                Sig::LParen,
                Sig::Word("b"),
                Sig::RParen
            ]
        );
        assert_eq!(scan_significant("`x`", false), vec![Sig::Quoted("x")]);
        assert_eq!(scan_significant("\"x", false), vec![Sig::Quoted("x")]);
        assert_eq!(
            scan_significant("SELECT E'\\x', $$y$$, N'n', $1, :p, @v, ?", false),
            vec![
                Sig::Word("SELECT"),
                Sig::Other,
                Sig::Comma,
                Sig::Other,
                Sig::Comma,
                Sig::Other,
                Sig::Comma,
                Sig::Other,
                Sig::Comma,
                Sig::Other,
                Sig::Comma,
                Sig::Other,
                Sig::Comma,
                Sig::Other,
            ]
        );
    }

    #[test]
    fn bracket_identifiers_only_when_enabled() {
        assert_eq!(
            scan_significant("[delete] + 1", true),
            vec![Sig::Quoted("delete"), Sig::Other]
        );
        assert_eq!(
            scan_significant("[delete]", false),
            vec![Sig::Other, Sig::Word("delete"), Sig::Other]
        );
    }
}
