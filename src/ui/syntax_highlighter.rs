use gpui::{Context, HighlightStyle, SharedString, StyledText, Window};
use gpui_base::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter,
    InputHighlighterFactory,
};
use ropey::Rope;
use std::ops::Range;
use std::rc::Rc;

/// Compact semantic token kind (1 byte) mapped to `HighlightStyleResolver` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum TokenKind {
    Keyword,
    Type,
    Function,
    String,
    Comment,
    Number,
    Boolean,
    Constant,
    Property,
    VariableSpecial,
    Operator,
    Bracket,
    Delimiter,
}

impl TokenKind {
    #[inline]
    fn style_name(self) -> &'static str {
        match self {
            Self::Keyword => "keyword",
            Self::Type => "type",
            Self::Function => "function",
            Self::String => "string",
            Self::Comment => "comment",
            Self::Number => "number",
            Self::Boolean => "boolean",
            Self::Constant => "constant",
            Self::Property => "property",
            Self::VariableSpecial => "variable.special",
            Self::Operator => "operator",
            Self::Bracket => "punctuation.bracket",
            Self::Delimiter => "punctuation.delimiter",
        }
    }
}

/// Compact token span (12 bytes vs 24+ bytes for Range<usize> + SharedString).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Token {
    start: u32,
    end: u32,
    kind: TokenKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LexerLang {
    Sql,
    Json,
}

/// Fast single-pass byte-slice highlighter for SQL and JSON.
/// Replaces the 13 MB `tree-sitter-sequel` grammar and avoids 2-5ms synchronous
/// tree-sitter re-parses on every keystroke.
pub struct FastCodeHighlighter {
    lang: LexerLang,
    language_name: SharedString,
    tokens: Vec<Token>,
    folds: Vec<FoldRange>,
    /// Reusable contiguous byte buffer to avoid reallocating on every edit.
    buf: Vec<u8>,
}

impl FastCodeHighlighter {
    fn new(lang: LexerLang, name: &'static str) -> Self {
        Self {
            lang,
            language_name: SharedString::new_static(name),
            tokens: Vec::new(),
            folds: Vec::new(),
            buf: Vec::new(),
        }
    }

    fn copy_rope_into_buf(&mut self, text: &Rope) {
        self.buf.clear();
        let len = text.len();
        if self.buf.capacity() < len {
            self.buf.reserve(len - self.buf.capacity());
        }
        for chunk in text.chunks() {
            self.buf.extend_from_slice(chunk.as_bytes());
        }
        // If the buffer shrank dramatically (e.g. after closing a huge blob), reclaim memory.
        if self.buf.capacity() > 256 * 1024 && len * 4 < self.buf.capacity() {
            self.buf.shrink_to(len.max(4096));
        }
    }

    fn retokenize(&mut self, text: &Rope, compute_folds: bool) {
        self.tokens.clear();
        self.folds.clear();
        if text.len() > MAX_HIGHLIGHT_BYTES {
            self.buf.clear();
            if self.buf.capacity() > 64 * 1024 {
                self.buf.shrink_to(0);
            }
            if self.tokens.capacity() > 8192 {
                self.tokens.shrink_to(0);
            }
            if self.folds.capacity() > 2048 {
                self.folds.shrink_to(0);
            }
            return;
        }
        self.copy_rope_into_buf(text);
        match self.lang {
            LexerLang::Sql => tokenize_sql(&self.buf, &mut self.tokens, compute_folds.then_some(&mut self.folds)),
            LexerLang::Json => tokenize_json(&self.buf, &mut self.tokens, compute_folds.then_some(&mut self.folds)),
        }
        // Reclaim Vec capacity after closing or clearing a large buffer.
        if self.tokens.capacity() > 8192 && self.tokens.len().saturating_mul(4) < self.tokens.capacity() {
            self.tokens.shrink_to(self.tokens.len().max(1024));
        }
        if self.folds.capacity() > 2048 && self.folds.len().saturating_mul(4) < self.folds.capacity() {
            self.folds.shrink_to(self.folds.len().max(256));
        }
    }
}

impl InputHighlighter for FastCodeHighlighter {
    fn language(&self) -> SharedString {
        self.language_name.clone()
    }

    fn update(
        &mut self,
        _edit: Option<InputEdit>,
        text: &Rope,
        folding: bool,
        _window: &mut Window,
        _cx: &mut Context<EditorState>,
    ) {
        self.retokenize(text, folding);
    }

    fn update_batch(
        &mut self,
        edits: &[(InputEdit, Rope)],
        folding: bool,
        _window: &mut Window,
        _cx: &mut Context<EditorState>,
    ) {
        if let Some((_, last_text)) = edits.last() {
            self.retokenize(last_text, folding);
        }
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        if range.start >= range.end {
            return Vec::new();
        }
        let start_u32 = range.start.min(u32::MAX as usize) as u32;
        let first_idx = self.tokens.partition_point(|t| t.end <= start_u32);

        let mut runs = Vec::with_capacity(32);
        let mut cursor = range.start;

        for tok in &self.tokens[first_idx..] {
            let ts = tok.start as usize;
            let te = tok.end as usize;
            if ts >= range.end {
                break;
            }
            let clamped_start = ts.max(range.start);
            let clamped_end = te.min(range.end);
            if clamped_start >= clamped_end {
                continue;
            }
            if clamped_start > cursor {
                runs.push((cursor..clamped_start, HighlightStyle::default()));
            }
            let style = resolver.style(tok.kind.style_name()).unwrap_or_default();
            runs.push((clamped_start..clamped_end, style));
            cursor = clamped_end;
        }

        if cursor < range.end {
            runs.push((cursor..range.end, HighlightStyle::default()));
        }
        runs
    }

    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> {
        self.folds.clone()
    }
}

/// Maximum input length for synchronous SQL highlighting.
const MAX_HIGHLIGHT_BYTES: usize = 2 * 1024 * 1024;

/// Shared factory installed on every `EditorState` in VeloDB.
pub fn fast_highlighter_factory() -> InputHighlighterFactory {
    Rc::new(|lang: &str| {
        if lang.eq_ignore_ascii_case("sql")
            || lang.eq_ignore_ascii_case("postgresql")
            || lang.eq_ignore_ascii_case("mysql")
            || lang.eq_ignore_ascii_case("sqlite")
            || lang.eq_ignore_ascii_case("cql")
            || lang.eq_ignore_ascii_case("cypher")
        {
            Some(Box::new(FastCodeHighlighter::new(LexerLang::Sql, "sql")))
        } else if lang.eq_ignore_ascii_case("json") || lang.eq_ignore_ascii_case("jsonc") {
            Some(Box::new(FastCodeHighlighter::new(LexerLang::Json, "json")))
        } else {
            None
        }
    })
}

/// Compute sorted, non-overlapping highlight runs for a SQL string.
pub fn sql_highlight_runs(
    sql: &str,
    resolver: &dyn HighlightStyleResolver,
) -> Vec<(Range<usize>, HighlightStyle)> {
    if sql.is_empty() || sql.len() > MAX_HIGHLIGHT_BYTES {
        return Vec::new();
    }
    let mut tokens = Vec::new();
    tokenize_sql(sql.as_bytes(), &mut tokens, None);
    let mut runs = Vec::with_capacity(tokens.len());
    let mut last_end = 0usize;
    for tok in tokens {
        let start = tok.start as usize;
        let end = tok.end as usize;
        if start >= end
            || end > sql.len()
            || start < last_end
            || !sql.is_char_boundary(start)
            || !sql.is_char_boundary(end)
        {
            continue;
        }
        let Some(style) = resolver.style(tok.kind.style_name()) else {
            continue;
        };
        runs.push((start..end, style));
        last_end = end;
    }
    runs
}

/// Build a syntax-highlighted `StyledText` element for read-only SQL previews.
pub fn highlight_sql_styled_text(
    sql: impl Into<SharedString>,
    resolver: &dyn HighlightStyleResolver,
) -> StyledText {
    let sql = sql.into();
    let runs = sql_highlight_runs(sql.as_ref(), resolver);
    StyledText::new(sql).with_highlights(runs)
}

#[inline]
fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

#[inline]
fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn push_tok(tokens: &mut Vec<Token>, start: usize, end: usize, kind: TokenKind) {
    if start < end {
        tokens.push(Token {
            start: start as u32,
            end: end as u32,
            kind,
        });
    }
}

fn tokenize_sql(src: &[u8], tokens: &mut Vec<Token>, mut folds: Option<&mut Vec<FoldRange>>) {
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
                        f.push(FoldRange::new(start_line, line));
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
                                f.push(FoldRange::new(start_line, line));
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
                        f.push(FoldRange::new(start_line, line));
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
                                        f.push(FoldRange::new(start_line, line));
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

fn tokenize_json(src: &[u8], tokens: &mut Vec<Token>, mut folds: Option<&mut Vec<FoldRange>>) {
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
                        f.push(FoldRange::new(start_line, line));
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

fn dedup_folds(folds: &mut Vec<FoldRange>) {
    folds.sort_by_key(|r| (r.start_line, std::cmp::Reverse(r.end_line)));
    // Keep at most one fold range per start_line (outermost wins).
    folds.dedup_by_key(|r| r.start_line);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestResolver;
    impl HighlightStyleResolver for TestResolver {
        fn style(&self, name: &str) -> Option<HighlightStyle> {
            let color = match name {
                "keyword" => gpui::blue(),
                "string" => gpui::green(),
                "comment" => gpui::black(),
                "number" => gpui::yellow(),
                "property" => gpui::red(),
                _ => return None,
            };
            Some(HighlightStyle {
                color: Some(color),
                ..Default::default()
            })
        }
    }

    #[test]
    fn sql_highlighter_covers_full_range_and_tokens() {
        let sql = "-- greet\nSELECT count(id), 'hi''s', $$body$$, :uid, 42.5 FROM \"users\" WHERE active = true;\n";
        let mut h = FastCodeHighlighter::new(LexerLang::Sql, "sql");
        let rope = Rope::from(sql);
        h.retokenize(&rope, true);

        assert!(h.tokens.iter().any(|t| t.kind == TokenKind::Comment));
        assert!(h.tokens.iter().any(|t| t.kind == TokenKind::Keyword));
        assert!(h.tokens.iter().any(|t| t.kind == TokenKind::Function));
        assert!(h.tokens.iter().any(|t| t.kind == TokenKind::String));
        assert!(h.tokens.iter().any(|t| t.kind == TokenKind::VariableSpecial));
        assert!(h.tokens.iter().any(|t| t.kind == TokenKind::Number));
        assert!(h.tokens.iter().any(|t| t.kind == TokenKind::Boolean));

        let runs = h.styles(&(0..sql.len()), &TestResolver);
        assert_eq!(runs.first().unwrap().0.start, 0);
        assert_eq!(runs.last().unwrap().0.end, sql.len());
        for w in runs.windows(2) {
            assert_eq!(w[0].0.end, w[1].0.start, "runs must be contiguous");
        }
    }

    #[test]
    fn json_highlighter_detects_keys_values_and_folds() {
        let json = "{\n  \"name\": \"VeloDB\",\n  \"count\": 123,\n  \"ok\": true,\n  \"meta\": null,\n  \"items\": [\n    1,\n    2\n  ]\n}";
        let mut h = FastCodeHighlighter::new(LexerLang::Json, "json");
        let rope = Rope::from(json);
        h.retokenize(&rope, true);

        let prop_count = h.tokens.iter().filter(|t| t.kind == TokenKind::Property).count();
        assert_eq!(prop_count, 5);
        assert_eq!(h.folds.len(), 2);
        assert_eq!(h.folds[0].start_line, 0);
        assert_eq!(h.folds[0].end_line, 9);
        assert_eq!(h.folds[1].start_line, 5);
        assert_eq!(h.folds[1].end_line, 8);

        let sub = h.styles(&(4..40), &TestResolver);
        assert_eq!(sub.first().unwrap().0.start, 4);
        assert_eq!(sub.last().unwrap().0.end, 40);
        for w in sub.windows(2) {
            assert_eq!(w[0].0.end, w[1].0.start);
        }
    }

    #[test]
    fn sql_highlighter_handles_backslashes_hash_ops_and_nested_case_folds() {
        // 1. Standard SQL string ending with backslash `'C:\'` must terminate before SELECT
        let sql_bs = "SELECT 'C:\\', E'escaped\\'ok', #temp_tbl, a #- '{k}' # mysql comment\nFROM t;";
        let mut h = FastCodeHighlighter::new(LexerLang::Sql, "sql");
        h.retokenize(&Rope::from(sql_bs), true);
        let strings: Vec<&str> = h
            .tokens
            .iter()
            .filter(|t| t.kind == TokenKind::String)
            .map(|t| &sql_bs[t.start as usize..t.end as usize])
            .collect();
        assert_eq!(strings, vec!["'C:\\'", "E'escaped\\'ok'", "'{k}'"]);
        let comments: Vec<&str> = h
            .tokens
            .iter()
            .filter(|t| t.kind == TokenKind::Comment)
            .map(|t| &sql_bs[t.start as usize..t.end as usize])
            .collect();
        assert_eq!(comments, vec!["# mysql comment"]);

        // 2. BEGIN ... CASE ... END / END IF ... END must preserve the outer BEGIN fold
        let sql_fold = "BEGIN\n  IF x > 0 THEN\n    SELECT CASE\n      WHEN a = 1 THEN 1\n    END;\n  END IF;\nEND;";
        h.retokenize(&Rope::from(sql_fold), true);
        assert!(
            h.folds.iter().any(|f| f.start_line == 0 && f.end_line == 6),
            "expected outer BEGIN..END fold (0..6), got {:?}",
            h.folds
        );
        assert!(
            h.folds.iter().any(|f| f.start_line == 2 && f.end_line == 4),
            "expected inner CASE..END fold (2..4), got {:?}",
            h.folds
        );
    }

    #[test]
    fn sql_highlight_runs_produces_valid_sorted_char_boundary_runs() {
        let sql = "START TRANSACTION;\nUPDATE `velodb_demo`.`customers` SET `email` = '测试@example.com' WHERE `id` = '4';\nCOMMIT;";
        let runs = sql_highlight_runs(sql, &TestResolver);
        assert!(!runs.is_empty());
        let mut prev_end = 0;
        for (range, _) in &runs {
            assert!(range.start >= prev_end, "runs must be sorted and non-overlapping");
            assert!(range.start < range.end);
            assert!(sql.is_char_boundary(range.start));
            assert!(sql.is_char_boundary(range.end));
            prev_end = range.end;
        }
        let highlighted_slices: Vec<&str> = runs.iter().map(|(r, _)| &sql[r.clone()]).collect();
        assert!(highlighted_slices.contains(&"START"));
        assert!(highlighted_slices.contains(&"TRANSACTION"));
        assert!(highlighted_slices.contains(&"UPDATE"));
        assert!(highlighted_slices.contains(&"`velodb_demo`"));
        assert!(highlighted_slices.contains(&"'测试@example.com'"));
        assert!(highlighted_slices.contains(&"COMMIT"));
    }
}
