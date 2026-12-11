use gpui::{Context, HighlightStyle, SharedString, StyledText, Window};
use gpui_base::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter,
    InputHighlighterFactory,
};
use ropey::Rope;
use std::ops::Range;
use std::rc::Rc;
use velodeck_sql::lexer::{tokenize_json, tokenize_sql, Token};
#[cfg(test)]
use velodeck_sql::lexer::TokenKind;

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
        if compute_folds {
            let mut lex_folds = Vec::new();
            match self.lang {
                LexerLang::Sql => tokenize_sql(&self.buf, &mut self.tokens, Some(&mut lex_folds)),
                LexerLang::Json => tokenize_json(&self.buf, &mut self.tokens, Some(&mut lex_folds)),
            }
            self.folds = lex_folds
                .into_iter()
                .map(|r| FoldRange::new(r.start_line as usize, r.end_line as usize))
                .collect();
        } else {
            match self.lang {
                LexerLang::Sql => tokenize_sql(&self.buf, &mut self.tokens, None),
                LexerLang::Json => tokenize_json(&self.buf, &mut self.tokens, None),
            }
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
