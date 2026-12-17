use super::*;

pub fn tokenize_json(src: &[u8], tokens: &mut Vec<Token>, mut folds: Option<&mut Vec<LexFoldRange>>) {
    let n = src.len();
    let mut i = 0usize;
    let mut line = 0usize;
    let mut brace_stack: Vec<usize> = Vec::new();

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
            // JSON string or object key
            b'"' => {
                let start = i;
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
                        b'"' => {
                            i += 1;
                            break;
                        }
                        _ => i += 1,
                    }
                }
                let end = i;
                // Look ahead skipping whitespace: if followed by `:`, it's a property key!
                let mut la = end;
                while la < n && matches!(src[la], b' ' | b'\t' | b'\r' | b'\n') {
                    la += 1;
                }
                let kind = if la < n && src[la] == b':' {
                    TokenKind::Property
                } else {
                    TokenKind::String
                };
                push_tok(tokens, start, end, kind);
            }
            // JSON numbers (including leading `-`)
            b'-' | b'0'..=b'9' => {
                let start = i;
                if b == b'-' {
                    i += 1;
                }
                if i < n && src[i].is_ascii_digit() {
                    while i < n && src[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i < n && src[i] == b'.' {
                        i += 1;
                        while i < n && src[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                    if i < n && matches!(src[i], b'e' | b'E') {
                        i += 1;
                        if i < n && matches!(src[i], b'+' | b'-') {
                            i += 1;
                        }
                        while i < n && src[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                    push_tok(tokens, start, i, TokenKind::Number);
                }
            }
            b'{' | b'[' => {
                push_tok(tokens, i, i + 1, TokenKind::Bracket);
                if folds.is_some() {
                    brace_stack.push(line);
                }
                i += 1;
            }
            b'}' | b']' => {
                push_tok(tokens, i, i + 1, TokenKind::Bracket);
                if let (Some(ref mut f), Some(start_line)) = (&mut folds, brace_stack.pop()) {
                    if line > start_line {
                        f.push(LexFoldRange::new(start_line as u32, line as u32));
                    }
                }
                i += 1;
            }
            b':' | b',' => {
                push_tok(tokens, i, i + 1, TokenKind::Delimiter);
                i += 1;
            }
            b't' if src[i..].starts_with(b"true")
                && !src.get(i + 4).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') =>
            {
                push_tok(tokens, i, i + 4, TokenKind::Boolean);
                i += 4;
            }
            b'f' if src[i..].starts_with(b"false")
                && !src.get(i + 5).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') =>
            {
                push_tok(tokens, i, i + 5, TokenKind::Boolean);
                i += 5;
            }
            b'n' if src[i..].starts_with(b"null")
                && !src.get(i + 4).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') =>
            {
                push_tok(tokens, i, i + 4, TokenKind::Constant);
                i += 4;
            }
            // JSONC comments support (helpful for Mongo/ES filter editors)
            b'/' if i + 1 < n && src[i + 1] == b'/' => {
                let start = i;
                i += 2;
                while i < n && src[i] != b'\n' {
                    i += 1;
                }
                push_tok(tokens, start, i, TokenKind::Comment);
            }
            b'/' if i + 1 < n && src[i + 1] == b'*' => {
                let start = i;
                i += 2;
                while i + 1 < n && !(src[i] == b'*' && src[i + 1] == b'/') {
                    if src[i] == b'\n' {
                        line += 1;
                    }
                    i += 1;
                }
                i = (i + 2).min(n);
                push_tok(tokens, start, i, TokenKind::Comment);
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

