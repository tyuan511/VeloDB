mod functions;
mod json_paths;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use velodb_core::{ColumnDef, DbDriver};

use functions::{driver_functions, expand_fn_template, fn_doc};
pub use json_paths::{
    extract_json_fields_from_cells, extract_json_fields_for_columns, format_display_path,
    format_postgres_braced_path, format_single_quoted_literal, format_sql_json_path,
    is_json_column_type, json_column_names, JsonFieldHint, JsonPathStep,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhereCompletionKind {
    Column,
    Function,
    JsonPath,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum JsonQuoteMode {
    /// SQL JSONPath `'$.a.b'` (MySQL, MariaDB, SQLite, SQL Server).
    SqlJsonPath,
    /// Postgres `{a,b}` array path (`#>` / `#>>`).
    PostgresBraced,
    /// Multi-segment key literal `'a', 'b'` (ClickHouse `JSONExtract*`, Postgres `jsonb_extract_path*`).
    MultiArgLiteral { chain: Vec<String> },
    /// Single-step key `'key'` (Postgres `->` / `->>` chain).
    PostgresArrow { chain: Vec<String> },
}

pub struct WhereTokenContext {
    /// Byte range in the input text replaced when accepting a completion
    /// (includes any opening quote and matching closing quote immediately after the cursor).
    pub replace_range: Range<usize>,
    /// Prefix typed before the cursor (unquoted for SQL identifiers, path/key prefix for JSON).
    pub prefix: String,
    /// Opening quote character if the user started typing a quoted identifier.
    pub leading_quote: Option<char>,
    /// True when completing a MongoDB/ES JSON document filter key.
    pub is_json_key: bool,
    /// True when cursor is at argument 0 of a JSON function (prioritize JSON columns).
    pub prefer_json_cols: bool,
    json_target: Option<JsonTargetContext>,
}

#[derive(Clone, Debug)]
struct JsonTargetContext {
    column: ColumnDef,
    mode: JsonQuoteMode,
    dot_shorthand: bool,
}

#[derive(Clone, Debug)]
pub struct WhereCompletionItem {
    pub kind: WhereCompletionKind,
    pub label: String,
    pub insert_text: String,
    /// Byte offset inside `insert_text` where the caret should land after insertion.
    pub cursor_offset: usize,
    /// Re-open completions automatically after accepting (e.g., cursor landed inside `('$.|')` or `(|)`).
    pub auto_retrigger: bool,
    pub detail: String,
    pub doc: Option<String>,
    /// Present for `WhereCompletionKind::Column` items (used for PK/FK badges).
    pub column: Option<ColumnDef>,
    /// Optional byte range inside `label` to visually highlight.
    pub match_range: Option<Range<usize>>,
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn driver_ident_quote(driver: DbDriver) -> (char, char) {
    match driver {
        DbDriver::Mysql | DbDriver::Mariadb | DbDriver::Clickhouse => ('`', '`'),
        DbDriver::Sqlserver => ('[', ']'),
        _ => ('"', '"'),
    }
}

fn is_suppressed_sql_literal(prefix: &str, columns: &[ColumnDef]) -> bool {
    let is_literal = prefix.eq_ignore_ascii_case("NULL")
        || prefix.eq_ignore_ascii_case("TRUE")
        || prefix.eq_ignore_ascii_case("FALSE");
    is_literal && !columns.iter().any(|c| c.name.eq_ignore_ascii_case(prefix))
}

fn is_sql_reserved_word(ident: &str) -> bool {
    matches!(
        ident.to_ascii_uppercase().as_str(),
        "ALL"
            | "ALTER"
            | "AND"
            | "ANY"
            | "AS"
            | "ASC"
            | "BETWEEN"
            | "BY"
            | "CASE"
            | "CHECK"
            | "CONSTRAINT"
            | "CREATE"
            | "DEFAULT"
            | "DELETE"
            | "DESC"
            | "DISTINCT"
            | "DROP"
            | "ELSE"
            | "END"
            | "EXISTS"
            | "FALSE"
            | "FOREIGN"
            | "FROM"
            | "GROUP"
            | "HAVING"
            | "IN"
            | "INDEX"
            | "INSERT"
            | "INTO"
            | "IS"
            | "JOIN"
            | "KEY"
            | "LIKE"
            | "LIMIT"
            | "NOT"
            | "NULL"
            | "OFFSET"
            | "ON"
            | "OR"
            | "ORDER"
            | "PRIMARY"
            | "REFERENCES"
            | "SELECT"
            | "SET"
            | "TABLE"
            | "THEN"
            | "TRUE"
            | "UNION"
            | "UPDATE"
            | "USER"
            | "VALUES"
            | "WHEN"
            | "WHERE"
    )
}

fn column_needs_quoting(driver: DbDriver, name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let mut chars = name.chars();
    let first = chars.next().unwrap();
    if !(first.is_ascii_alphabetic() || first == '_') {
        return true;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return true;
    }
    if driver.is_postgres() && name.bytes().any(|b| b.is_ascii_uppercase()) {
        return true;
    }
    is_sql_reserved_word(name)
}

pub fn format_where_completion(
    col_name: &str,
    driver: DbDriver,
    leading_quote: Option<char>,
    is_json_key: bool,
) -> String {
    if is_json_key {
        let escaped = col_name.replace('\\', "\\\\").replace('"', "\\\"");
        return format!("\"{escaped}\"");
    }
    if leading_quote.is_some() || column_needs_quoting(driver, col_name) {
        driver.quote_ident(col_name)
    } else {
        col_name.to_string()
    }
}

fn extract_json_key_token(
    text: &str,
    cursor: usize,
    manual: bool,
) -> Option<WhereTokenContext> {
    let before = &text[..cursor];
    let after = &text[cursor..];
    let bytes = before.as_bytes();
    let mut i = 0;
    let mut in_string = false;
    let mut string_start = 0;
    let mut prev_structural: Option<u8> = None;
    let mut string_preceded_by_key_delim = false;

    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            if b == b'\\' {
                i = (i + 2).min(bytes.len());
                continue;
            }
            if b == b'"' {
                in_string = false;
                prev_structural = Some(b'"');
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => {
                in_string = true;
                string_start = i;
                string_preceded_by_key_delim =
                    matches!(prev_structural, None | Some(b'{') | Some(b','));
                i += 1;
            }
            b'{' | b',' | b':' | b'[' | b']' | b'}' => {
                prev_structural = Some(b);
                i += 1;
            }
            b' ' | b'\t' | b'\r' | b'\n' => {
                i += 1;
            }
            _ => {
                prev_structural = Some(b);
                i += 1;
            }
        }
    }

    if in_string {
        if !string_preceded_by_key_delim {
            return None;
        }
        let prefix = before[string_start + 1..].to_string();
        if !manual && prefix.is_empty() {
            return None;
        }
        let replace_end = if after.starts_with('"') {
            cursor + 1
        } else {
            cursor
        };
        return Some(WhereTokenContext {
            replace_range: string_start..replace_end,
            prefix,
            leading_quote: Some('"'),
            is_json_key: true,
            prefer_json_cols: false,
            json_target: None,
        });
    }

    let token_start = before
        .char_indices()
        .rev()
        .take_while(|&(_, c)| c.is_alphanumeric() || matches!(c, '_' | '$' | '.'))
        .last()
        .map(|(idx, _)| idx)
        .unwrap_or(cursor);
    let prefix = &before[token_start..];
    let preceding = before[..token_start].trim_end().as_bytes().last().copied();
    if !matches!(preceding, None | Some(b'{') | Some(b',')) {
        return None;
    }
    if prefix.is_empty() && !manual {
        return None;
    }
    if !manual && prefix.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    Some(WhereTokenContext {
        replace_range: token_start..cursor,
        prefix: prefix.to_string(),
        leading_quote: None,
        is_json_key: true,
        prefer_json_cols: false,
        json_target: None,
    })
}

fn find_column_ci<'a>(columns: &'a [ColumnDef], name: &str) -> Option<&'a ColumnDef> {
    let trimmed = name.trim();
    columns
        .iter()
        .find(|c| c.name == trimmed)
        .or_else(|| columns.iter().find(|c| c.name.eq_ignore_ascii_case(trimmed)))
}

fn strip_any_ident_quotes(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2
        && ((t.starts_with('`') && t.ends_with('`'))
            || (t.starts_with('"') && t.ends_with('"'))
            || (t.starts_with('[') && t.ends_with(']')))
        {
            return t[1..t.len() - 1].to_string();
        }
    t.to_string()
}

/// Parses a trailing identifier (quoted with `` ` ``, `"`, `[...]`, or unquoted word) at the end of `s`.
/// Returns `(start_byte, unquoted_name)`.
fn trailing_ident(s: &str) -> Option<(usize, String)> {
    let trimmed_len = s.trim_end().len();
    if trimmed_len == 0 {
        return None;
    }
    let slice = &s[..trimmed_len];
    let last = slice.chars().next_back()?;
    if matches!(last, '`' | '"' | ']') {
        let open = if last == ']' { '[' } else { last };
        let body = &slice[..trimmed_len - last.len_utf8()];
        let open_pos = body.rfind(open)?;
        let name = body[open_pos + open.len_utf8()..].to_string();
        return (!name.is_empty()).then_some((open_pos, name));
    }
    let start = slice
        .char_indices()
        .rev()
        .take_while(|&(_, c)| c.is_alphanumeric() || c == '_')
        .last()
        .map(|(idx, _)| idx)?;
    let name = &slice[start..];
    (!name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()))
        .then_some((start, name.to_string()))
}

/// Parses a trailing single-quoted string literal `'...'` at the end of `s`.
fn trailing_single_string(s: &str) -> Option<(usize, String)> {
    let trimmed_len = s.trim_end().len();
    let slice = &s[..trimmed_len];
    if !slice.ends_with('\'') {
        return None;
    }
    let inner = &slice[..trimmed_len - 1];
    let open = inner.rfind('\'')?;
    Some((open, inner[open + 1..].to_string()))
}

fn parse_json_arrow_context(
    before_q: &str,
    columns: &[ColumnDef],
    driver: DbDriver,
) -> Option<JsonTargetContext> {
    let trimmed = before_q.trim_end();
    let op = ["->>>", "#>>", "->>", "#>", "->"]
        .into_iter()
        .find(|op| *op != "->>>" && trimmed.ends_with(op))?;
    let mut cur = trimmed[..trimmed.len() - op.len()].trim_end();
    let mut chain = Vec::new();

    // Walk back any chained `->'seg'` links (e.g. `hardware->'meta'->>'`).
    while let Some((q_start, seg)) = trailing_single_string(cur) {
        let before_seg = cur[..q_start].trim_end();
        let link_op = ["->>>", "->>", "->"]
            .into_iter()
            .find(|o| *o != "->>>" && before_seg.ends_with(o))?;
        chain.push(seg);
        cur = before_seg[..before_seg.len() - link_op.len()].trim_end();
    }
    chain.reverse();

    let (_, col_name) = trailing_ident(cur)?;
    let col = find_column_ci(columns, &col_name)?.clone();
    let mode = if matches!(op, "#>" | "#>>") {
        JsonQuoteMode::PostgresBraced
    } else if driver.is_postgres() {
        JsonQuoteMode::PostgresArrow { chain }
    } else {
        JsonQuoteMode::SqlJsonPath
    };

    Some(JsonTargetContext {
        column: col,
        mode,
        dot_shorthand: false,
    })
}

fn split_top_level_args(s: &str) -> Vec<&str> {
    let mut args = Vec::new();
    let mut depth = 0usize;
    let mut in_single = false;
    let mut start = 0usize;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_single {
            if b == b'\\' {
                i = (i + 2).min(bytes.len());
                continue;
            }
            if b == b'\'' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                    i += 2;
                    continue;
                }
                in_single = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' => in_single = true,
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                args.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    args.push(s[start..].trim());
    args
}

/// Finds the enclosing function call `FN_NAME(arg0, ...)` around `pos` inside `text`.
fn enclosing_fn_call(before_pos: &str) -> Option<(String, Vec<&str>)> {
    let bytes = before_pos.as_bytes();
    let mut depth = 0isize;
    let mut i = bytes.len();
    let mut in_single = false;

    while i > 0 {
        i -= 1;
        let b = bytes[i];
        if in_single {
            if b == b'\'' {
                in_single = false;
            }
            continue;
        }
        match b {
            b'\'' => in_single = true,
            b')' => depth += 1,
            b'(' => {
                if depth == 0 {
                    let (_, fn_name) = trailing_ident(&before_pos[..i])?;
                    let inner = &before_pos[i + 1..];
                    let args = split_top_level_args(inner);
                    return Some((fn_name, args));
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

fn is_json_first_arg_fn(fn_upper: &str) -> bool {
    matches!(
        fn_upper,
        "JSON_EXTRACT"
            | "JSON_VALUE"
            | "JSON_QUERY"
            | "JSON_CONTAINS"
            | "JSON_CONTAINS_PATH"
            | "JSON_LENGTH"
            | "JSON_TYPE"
            | "JSON_KEYS"
            | "JSON_EXISTS"
            | "JSON_SEARCH"
            | "JSON_ARRAY_LENGTH"
            | "JSONB_EXTRACT_PATH"
            | "JSONB_EXTRACT_PATH_TEXT"
            | "JSON_EXTRACT_PATH"
            | "JSON_EXTRACT_PATH_TEXT"
            | "JSONB_ARRAY_LENGTH"
            | "JSONB_TYPEOF"
            | "JSONEXTRACTSTRING"
            | "JSONEXTRACTINT"
            | "JSONEXTRACTFLOAT"
            | "JSONEXTRACTBOOL"
            | "JSONEXTRACT"
            | "JSONEXTRACTRAW"
            | "JSONHAS"
            | "JSONTYPE"
            | "JSONLENGTH"
            | "ISJSON"
    )
}

fn parse_json_fn_arg_context(
    before_q: &str,
    columns: &[ColumnDef],
) -> Option<JsonTargetContext> {
    let trimmed = before_q.trim_end();
    if !trimmed.ends_with(',') {
        return None;
    }
    let (fn_name, args) = enclosing_fn_call(trimmed)?;
    // `args` ends with `""` after trailing comma, so arg index for `single_start` is `args.len() - 1`.
    let arg_idx = args.len().saturating_sub(1);
    if arg_idx == 0 {
        return None;
    }
    let col_raw = strip_any_ident_quotes(args[0]);
    let col = find_column_ci(columns, &col_raw)?.clone();
    let fn_upper = fn_name.to_ascii_uppercase();

    let is_jsonpath_fn = match fn_upper.as_str() {
        "JSON_EXTRACT" => arg_idx >= 1,
        "JSON_VALUE" | "JSON_QUERY" | "JSON_KEYS" | "JSON_LENGTH" | "JSON_TYPE"
        | "JSON_ARRAY_LENGTH" | "JSON_EXISTS" => arg_idx == 1,
        "JSON_CONTAINS" => arg_idx == 2,
        "JSON_CONTAINS_PATH" => arg_idx >= 2,
        "JSON_SEARCH" => arg_idx == 3,
        _ => false,
    };
    if is_jsonpath_fn {
        return Some(JsonTargetContext {
            column: col,
            mode: JsonQuoteMode::SqlJsonPath,
            dot_shorthand: false,
        });
    }

    let is_multi_arg_fn = matches!(
        fn_upper.as_str(),
        "JSONEXTRACTSTRING"
            | "JSONEXTRACTINT"
            | "JSONEXTRACTFLOAT"
            | "JSONEXTRACTBOOL"
            | "JSONEXTRACT"
            | "JSONEXTRACTRAW"
            | "JSONHAS"
            | "JSONTYPE"
            | "JSONLENGTH"
            | "JSONB_EXTRACT_PATH"
            | "JSONB_EXTRACT_PATH_TEXT"
            | "JSON_EXTRACT_PATH"
            | "JSON_EXTRACT_PATH_TEXT"
    );
    if is_multi_arg_fn {
        let mut chain = Vec::new();
        for a in &args[1..arg_idx] {
            let trimmed_a = a.trim();
            if trimmed_a.starts_with('\'') && trimmed_a.ends_with('\'') && trimmed_a.len() >= 2 {
                chain.push(trimmed_a[1..trimmed_a.len() - 1].to_string());
            } else {
                chain.clear();
                break;
            }
        }
        return Some(JsonTargetContext {
            column: col,
            mode: JsonQuoteMode::MultiArgLiteral { chain },
            dot_shorthand: false,
        });
    }

    None
}

fn parse_dot_json_shorthand(
    before: &str,
    cursor: usize,
    columns: &[ColumnDef],
    json_cols: &HashSet<String>,
) -> Option<WhereTokenContext> {
    let prefix_start = before
        .char_indices()
        .rev()
        .take_while(|&(_, c)| c.is_alphanumeric() || matches!(c, '_' | '.' | '[' | ']'))
        .last()
        .map(|(idx, _)| idx)
        .unwrap_or(cursor);

    let trail = &before[prefix_start..];
    // Case A: quoted column right before `.`, e.g. `` `hardware`.gp ``
    let (col_start, col_name, path_prefix) = if let Some(rest) = trail.strip_prefix('.') {
        let dot_abs = prefix_start;
        let (q_start, ident) = trailing_ident(&before[..dot_abs])?;
        (q_start, ident, rest.to_string())
    } else {
        let dot_rel = trail.find('.')?;
        // Case B: unquoted `hardware.gp` or `hardware.`
        let ident = &trail[..dot_rel];
        let path_prefix = trail.strip_prefix(ident).and_then(|r| r.strip_prefix('.'))?;
        if ident.is_empty() || ident.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        (prefix_start, ident.to_string(), path_prefix.to_string())
    };

    if !json_cols.contains(&col_name.to_ascii_lowercase()) {
        return None;
    }
    let col = find_column_ci(columns, &col_name)?.clone();
    Some(WhereTokenContext {
        replace_range: col_start..cursor,
        prefix: path_prefix,
        leading_quote: None,
        is_json_key: false,
        prefer_json_cols: false,
        json_target: Some(JsonTargetContext {
            column: col,
            mode: JsonQuoteMode::SqlJsonPath,
            dot_shorthand: true,
        }),
    })
}

pub fn extract_where_token(
    text: &str,
    cursor_byte: usize,
    driver: DbDriver,
    manual: bool,
) -> Option<WhereTokenContext> {
    extract_where_context(text, cursor_byte, &[], &HashSet::new(), driver, manual)
}

fn extract_where_context(
    text: &str,
    cursor_byte: usize,
    columns: &[ColumnDef],
    json_cols: &HashSet<String>,
    driver: DbDriver,
    manual: bool,
) -> Option<WhereTokenContext> {
    let cursor = floor_char_boundary(text, cursor_byte);
    if driver.uses_json() {
        return extract_json_key_token(text, cursor, manual);
    }

    let before = &text[..cursor];
    let after = &text[cursor..];
    let (open_q, close_q) = driver_ident_quote(driver);
    let backslash_escape = driver.uses_backslash_escapes();

    let mut chars = before.char_indices().peekable();
    let mut single_start: Option<usize> = None;
    let mut in_line_comment = false;
    let mut in_block_comment = false;
    let mut in_double_string = false;
    let mut in_ident_quote: Option<(char, usize)> = None;

    while let Some((idx, ch)) = chars.next() {
        if in_line_comment {
            if ch == '\n' {
                in_line_comment = false;
            }
            continue;
        }
        if in_block_comment {
            if ch == '*' && chars.peek().is_some_and(|&(_, next)| next == '/') {
                chars.next();
                in_block_comment = false;
            }
            continue;
        }
        if single_start.is_some() {
            if backslash_escape && ch == '\\' {
                chars.next();
            } else if ch == '\'' {
                if chars.peek().is_some_and(|&(_, next)| next == '\'') {
                    chars.next();
                } else {
                    single_start = None;
                }
            }
            continue;
        }
        if in_double_string {
            if backslash_escape && ch == '\\' {
                chars.next();
            } else if ch == '"' {
                if chars.peek().is_some_and(|&(_, next)| next == '"') {
                    chars.next();
                } else {
                    in_double_string = false;
                }
            }
            continue;
        }
        if let Some((oq, _)) = in_ident_quote {
            let expected_close = if oq == '[' { ']' } else { oq };
            if ch == expected_close {
                if chars
                    .peek()
                    .is_some_and(|&(_, next)| next == expected_close)
                {
                    chars.next();
                } else {
                    in_ident_quote = None;
                }
            }
            continue;
        }

        if ch == '-' && chars.peek().is_some_and(|&(_, next)| next == '-') {
            chars.next();
            in_line_comment = true;
            continue;
        }
        if ch == '/' && chars.peek().is_some_and(|&(_, next)| next == '*') {
            chars.next();
            in_block_comment = true;
            continue;
        }
        if ch == '\'' {
            single_start = Some(idx);
            continue;
        }
        if ch == open_q {
            in_ident_quote = Some((open_q, idx));
            continue;
        }
        if ch == '"' && open_q != '"' {
            in_double_string = true;
            continue;
        }
    }

    if in_double_string || in_line_comment || in_block_comment {
        return None;
    }

    if let Some(q_start) = single_start {
        let before_q = &before[..q_start];
        let target = parse_json_arrow_context(before_q, columns, driver)
            .or_else(|| parse_json_fn_arg_context(before_q, columns))?;
        let raw_prefix = &before[q_start + 1..];
        let replace_end = if after.starts_with('\'') {
            cursor + 1
        } else {
            cursor
        };
        return Some(WhereTokenContext {
            replace_range: q_start..replace_end,
            prefix: raw_prefix.to_string(),
            leading_quote: Some('\''),
            is_json_key: false,
            prefer_json_cols: false,
            json_target: Some(target),
        });
    }

    if let Some((oq, quote_start)) = in_ident_quote {
        let prefix = before[quote_start + oq.len_utf8()..].to_string();
        let replace_end = if after.starts_with(close_q) {
            cursor + close_q.len_utf8()
        } else {
            cursor
        };
        return Some(WhereTokenContext {
            replace_range: quote_start..replace_end,
            prefix,
            leading_quote: Some(oq),
            is_json_key: false,
            prefer_json_cols: false,
            json_target: None,
        });
    }

    if !json_cols.is_empty() {
        if let Some(dot_ctx) = parse_dot_json_shorthand(before, cursor, columns, json_cols) {
            return Some(dot_ctx);
        }
    }

    let token_start = before
        .char_indices()
        .rev()
        .take_while(|&(_, c)| c.is_alphanumeric() || c == '_')
        .last()
        .map(|(idx, _)| idx)
        .unwrap_or(cursor);
    let prefix = &before[token_start..];

    let prefer_json_cols = enclosing_fn_call(&before[..token_start])
        .is_some_and(|(fn_name, args)| args.len() == 1 && is_json_first_arg_fn(&fn_name.to_ascii_uppercase()));

    if prefix.is_empty() {
        return manual.then_some(WhereTokenContext {
            replace_range: cursor..cursor,
            prefix: String::new(),
            leading_quote: None,
            is_json_key: false,
            prefer_json_cols,
            json_target: None,
        });
    }

    if !manual && prefix.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }

    Some(WhereTokenContext {
        replace_range: token_start..cursor,
        prefix: prefix.to_string(),
        leading_quote: None,
        is_json_key: false,
        prefer_json_cols,
        json_target: None,
    })
}

fn safe_match_range(name: &str, start: usize, end: usize) -> Option<Range<usize>> {
    (start < end && end <= name.len() && name.is_char_boundary(start) && name.is_char_boundary(end))
        .then_some(start..end)
}

fn match_name(name: &str, prefix_lower: &str) -> Option<(u8, Option<Range<usize>>)> {
    if prefix_lower.is_empty() {
        return Some((0, None));
    }
    let name_lower = name.to_lowercase();
    let same_len = name_lower.len() == name.len();

    if name_lower == prefix_lower {
        return Some((0, Some(0..name.len())));
    }
    if name_lower.starts_with(prefix_lower) {
        let range = same_len
            .then(|| safe_match_range(name, 0, prefix_lower.len()))
            .flatten();
        return Some((1, range));
    }

    // Segment prefix match: after `_` / `-` / `.` / `[` / `(` or camelCase boundary
    let mut prev_ch: Option<char> = None;
    for (byte_idx, ch) in name.char_indices() {
        let is_boundary = byte_idx > 0
            && (matches!(prev_ch, Some('_' | '-' | '.' | ' ' | '[' | '('))
                || (ch.is_ascii_uppercase()
                    && prev_ch.is_some_and(|p| p.is_ascii_lowercase())));
        if is_boundary && name[byte_idx..].to_lowercase().starts_with(prefix_lower) {
            let range = same_len
                .then(|| safe_match_range(name, byte_idx, byte_idx + prefix_lower.len()))
                .flatten();
            return Some((2, range));
        }
        prev_ch = Some(ch);
    }

    if let Some(pos) = name_lower.find(prefix_lower) {
        let range = same_len
            .then(|| safe_match_range(name, pos, pos + prefix_lower.len()))
            .flatten();
        return Some((3, range));
    }

    None
}

fn expand_dot_json_access(col_name: &str, hint: &JsonFieldHint, driver: DbDriver) -> String {
    let qcol = format_where_completion(col_name, driver, None, false);
    let jpath = format_sql_json_path(&hint.steps);
    let backslash_escape = driver.uses_backslash_escapes();

    if driver == DbDriver::Mysql {
        let jq = format_single_quoted_literal(&jpath, backslash_escape);
        if hint.value_type == "string" {
            format!("JSON_UNQUOTE(JSON_EXTRACT({qcol}, {jq}))")
        } else {
            format!("JSON_EXTRACT({qcol}, {jq})")
        }
    } else if driver == DbDriver::Mariadb {
        let jq = format_single_quoted_literal(&jpath, backslash_escape);
        if matches!(hint.value_type, "object" | "array") {
            format!("JSON_QUERY({qcol}, {jq})")
        } else {
            format!("JSON_VALUE({qcol}, {jq})")
        }
    } else if driver.is_postgres() {
        if let [JsonPathStep::Key(k)] = hint.steps.as_slice() {
            format!("{qcol}->>{}", format_single_quoted_literal(k, false))
        } else {
            let braced = format_postgres_braced_path(&hint.steps);
            format!("{qcol} #>> {}", format_single_quoted_literal(&braced, false))
        }
    } else if driver == DbDriver::Sqlite {
        let jq = format_single_quoted_literal(&jpath, false);
        format!("json_extract({qcol}, {jq})")
    } else if driver == DbDriver::Clickhouse {
        let args = format_clickhouse_path_args(&hint.steps, backslash_escape);
        let fn_name = match hint.value_type {
            "string" => "JSONExtractString",
            "number" => "JSONExtractFloat",
            "boolean" => "JSONExtractBool",
            _ => "JSONExtractRaw",
        };
        format!("{fn_name}({qcol}, {args})")
    } else if driver == DbDriver::Sqlserver {
        let jq = format_single_quoted_literal(&jpath, false);
        if matches!(hint.value_type, "object" | "array") {
            format!("JSON_QUERY({qcol}, {jq})")
        } else {
            format!("JSON_VALUE({qcol}, {jq})")
        }
    } else {
        let jq = format_single_quoted_literal(&jpath, backslash_escape);
        format!("JSON_VALUE({qcol}, {jq})")
    }
}

fn format_clickhouse_path_args(steps: &[JsonPathStep], backslash_escape: bool) -> String {
    steps
        .iter()
        .map(|s| match s {
            JsonPathStep::Key(k) => format_single_quoted_literal(k, backslash_escape),
            JsonPathStep::Index(i) => (i + 1).to_string(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn steps_match_chain(steps: &[JsonPathStep], chain: &[String]) -> Option<usize> {
    if steps.len() <= chain.len() {
        return None;
    }
    for (idx, seg) in chain.iter().enumerate() {
        let matched = match &steps[idx] {
            JsonPathStep::Key(k) => k == seg,
            JsonPathStep::Index(n) => n.to_string() == *seg,
        };
        if !matched {
            return None;
        }
    }
    Some(chain.len())
}

fn build_json_path_completions(
    ctx: WhereTokenContext,
    target: JsonTargetContext,
    json_fields: &HashMap<String, Vec<JsonFieldHint>>,
    driver: DbDriver,
) -> Option<(WhereTokenContext, Vec<WhereCompletionItem>)> {
    let hints = json_fields.get(&target.column.name)?;
    if hints.is_empty() {
        return None;
    }

    let backslash_escape = driver.uses_backslash_escapes();
    let raw_prefix = ctx.prefix.trim();
    let match_prefix = match &target.mode {
        JsonQuoteMode::SqlJsonPath if !target.dot_shorthand => {
            raw_prefix.trim_start_matches('$').trim_start_matches('.').to_lowercase()
        }
        JsonQuoteMode::PostgresBraced => raw_prefix
            .trim_start_matches('{')
            .replace(',', ".")
            .to_lowercase(),
        _ => raw_prefix.to_lowercase(),
    };

    let mut ranked: Vec<(u8, usize, WhereCompletionItem)> = Vec::new();
    let mut seen_labels = HashSet::new();

    for (orig_idx, hint) in hints.iter().enumerate() {
        match &target.mode {
            JsonQuoteMode::SqlJsonPath => {
                let Some((tier, mr)) = match_name(&hint.display_path, &match_prefix) else {
                    continue;
                };
                if target.dot_shorthand {
                    let insert_text = expand_dot_json_access(&target.column.name, hint, driver);
                    let label = format!("{}.{}", target.column.name, hint.display_path);
                    let col_prefix_len = target.column.name.len() + 1;
                    let match_range = mr.map(|r| (r.start + col_prefix_len)..(r.end + col_prefix_len));
                    let cursor_offset = insert_text.len();
                    ranked.push((
                        tier,
                        orig_idx,
                        WhereCompletionItem {
                            kind: WhereCompletionKind::JsonPath,
                            label,
                            doc: Some(insert_text.clone()),
                            insert_text,
                            cursor_offset,
                            auto_retrigger: false,
                            detail: hint.value_type.to_string(),
                            column: None,
                            match_range,
                        },
                    ));
                } else {
                    let sql_path = format_sql_json_path(&hint.steps);
                    let insert_text = format_single_quoted_literal(&sql_path, backslash_escape);
                    let match_range = mr.and_then(|r| {
                        safe_match_range(&sql_path, r.start + 2, r.end + 2)
                    });
                    let cursor_offset = insert_text.len();
                    ranked.push((
                        tier,
                        orig_idx,
                        WhereCompletionItem {
                            kind: WhereCompletionKind::JsonPath,
                            label: sql_path,
                            insert_text,
                            cursor_offset,
                            auto_retrigger: false,
                            detail: hint.value_type.to_string(),
                            doc: Some(target.column.name.clone()),
                            column: None,
                            match_range,
                        },
                    ));
                }
            }
            JsonQuoteMode::PostgresBraced => {
                let Some((tier, mr)) = match_name(&hint.display_path, &match_prefix) else {
                    continue;
                };
                let braced = format_postgres_braced_path(&hint.steps);
                let insert_text = format_single_quoted_literal(&braced, false);
                let cursor_offset = insert_text.len();
                ranked.push((
                    tier,
                    orig_idx,
                    WhereCompletionItem {
                        kind: WhereCompletionKind::JsonPath,
                        label: braced,
                        insert_text,
                        cursor_offset,
                        auto_retrigger: false,
                        detail: hint.value_type.to_string(),
                        doc: Some(target.column.name.clone()),
                        column: None,
                        match_range: mr.and(None),
                    },
                ));
            }
            JsonQuoteMode::PostgresArrow { chain } => {
                let Some(depth) = steps_match_chain(&hint.steps, chain) else {
                    continue;
                };
                if hint.steps.len() != depth + 1 {
                    continue;
                }
                let JsonPathStep::Key(k) = &hint.steps[depth] else {
                    continue;
                };
                if !seen_labels.insert(k.clone()) {
                    continue;
                }
                let Some((tier, mr)) = match_name(k, &match_prefix) else {
                    continue;
                };
                let insert_text = format_single_quoted_literal(k, false);
                let cursor_offset = insert_text.len();
                ranked.push((
                    tier,
                    orig_idx,
                    WhereCompletionItem {
                        kind: WhereCompletionKind::JsonPath,
                        label: k.clone(),
                        insert_text,
                        cursor_offset,
                        auto_retrigger: false,
                        detail: hint.value_type.to_string(),
                        doc: Some(target.column.name.clone()),
                        column: None,
                        match_range: mr,
                    },
                ));
            }
            JsonQuoteMode::MultiArgLiteral { chain } => {
                let Some(depth) = steps_match_chain(&hint.steps, chain) else {
                    continue;
                };
                let rest = &hint.steps[depth..];
                let rel_label = format_display_path(rest);
                if !seen_labels.insert(rel_label.clone()) {
                    continue;
                }
                let Some((tier, mr)) = match_name(&rel_label, &match_prefix) else {
                    continue;
                };
                let insert_text = rest
                    .iter()
                    .map(|s| match s {
                        JsonPathStep::Key(k) => format_single_quoted_literal(k, backslash_escape),
                        JsonPathStep::Index(i) => {
                            if driver == DbDriver::Clickhouse {
                                (i + 1).to_string()
                            } else {
                                format_single_quoted_literal(&i.to_string(), false)
                            }
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let cursor_offset = insert_text.len();
                ranked.push((
                    tier,
                    orig_idx,
                    WhereCompletionItem {
                        kind: WhereCompletionKind::JsonPath,
                        label: rel_label,
                        insert_text,
                        cursor_offset,
                        auto_retrigger: false,
                        detail: hint.value_type.to_string(),
                        doc: Some(target.column.name.clone()),
                        column: None,
                        match_range: mr,
                    },
                ));
            }
        }
    }

    if ranked.is_empty() {
        return None;
    }

    ranked.sort_by_key(|(tier, orig_idx, _)| (*tier, *orig_idx));
    let items: Vec<WhereCompletionItem> = ranked.into_iter().map(|(_, _, item)| item).collect();
    Some((ctx, items))
}

pub fn build_where_completions(
    text: &str,
    cursor_byte: usize,
    columns: &[ColumnDef],
    driver: DbDriver,
    manual: bool,
) -> Option<(WhereTokenContext, Vec<WhereCompletionItem>)> {
    let empty_json = HashMap::new();
    build_where_completions_with_json(text, cursor_byte, columns, &empty_json, driver, manual)
}

pub fn build_where_completions_with_json(
    text: &str,
    cursor_byte: usize,
    columns: &[ColumnDef],
    json_fields: &HashMap<String, Vec<JsonFieldHint>>,
    driver: DbDriver,
    manual: bool,
) -> Option<(WhereTokenContext, Vec<WhereCompletionItem>)> {
    if columns.is_empty() {
        return None;
    }
    let json_cols = json_column_names(columns, json_fields);
    let mut ctx = extract_where_context(text, cursor_byte, columns, &json_cols, driver, manual)?;

    if !manual
        && !ctx.is_json_key
        && ctx.leading_quote.is_none()
        && ctx.json_target.is_none()
        && is_suppressed_sql_literal(&ctx.prefix, columns)
    {
        return None;
    }

    if let Some(target) = ctx.json_target.take() {
        return build_json_path_completions(ctx, target, json_fields, driver);
    }

    let prefix_lower = ctx.prefix.to_lowercase();
    let json_col_count = json_cols.len();
    let sole_json_col: Option<String> = if json_col_count == 1 {
        columns
            .iter()
            .find(|c| json_cols.contains(&c.name.to_ascii_lowercase()))
            .map(|c| format_where_completion(&c.name, driver, None, false))
    } else {
        None
    };

    // Sort key: (match_tier, kind_priority, json_boost, orig_idx)
    let mut ranked: Vec<(u8, u8, u8, usize, WhereCompletionItem)> = Vec::new();

    for (orig_idx, col) in columns.iter().enumerate() {
        let Some((tier, match_range)) = match_name(&col.name, &prefix_lower) else {
            continue;
        };
        let insert_text =
            format_where_completion(&col.name, driver, ctx.leading_quote, ctx.is_json_key);
        let cursor_offset = insert_text.len();
        let is_json_col = json_cols.contains(&col.name.to_ascii_lowercase());
        let json_boost = if ctx.prefer_json_cols && !is_json_col {
            1
        } else {
            0
        };
        ranked.push((
            tier,
            0,
            json_boost,
            orig_idx,
            WhereCompletionItem {
                kind: WhereCompletionKind::Column,
                label: col.name.clone(),
                insert_text,
                cursor_offset,
                auto_retrigger: false,
                detail: col.data_type.clone(),
                doc: col
                    .comment
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                column: Some(col.clone()),
                match_range,
            },
        ));
    }

    let include_functions =
        !driver.uses_json() && !ctx.is_json_key && ctx.leading_quote.is_none();
    if include_functions {
        for (fn_idx, spec) in driver_functions(driver).into_iter().enumerate() {
            let match_result = match_name(spec.name, &prefix_lower).or_else(|| {
                if !prefix_lower.is_empty() && spec.label != spec.name {
                    match_name(spec.label, &prefix_lower)
                } else {
                    None
                }
            });
            let Some((tier, name_mr)) = match_result else {
                continue;
            };
            let match_range = name_mr.and_then(|r| safe_match_range(spec.label, r.start, r.end));
            let (insert_text, cursor_offset, auto_retrigger) =
                expand_fn_template(spec, sole_json_col.as_deref());
            ranked.push((
                tier,
                1,
                0,
                fn_idx,
                WhereCompletionItem {
                    kind: WhereCompletionKind::Function,
                    label: spec.label.to_string(),
                    insert_text,
                    cursor_offset,
                    auto_retrigger,
                    detail: spec.category.to_string(),
                    doc: Some(fn_doc(spec).to_string()),
                    column: None,
                    match_range,
                },
            ));
        }
    }

    if ranked.is_empty() {
        return None;
    }

    ranked.sort_by_key(|(tier, kind_prio, json_boost, orig_idx, _)| {
        (*tier, *kind_prio, *json_boost, *orig_idx)
    });
    let items: Vec<WhereCompletionItem> = ranked.into_iter().map(|(_, _, _, _, item)| item).collect();

    if !manual
        && items.len() == 1
        && ctx.leading_quote.is_none()
        && !ctx.is_json_key
        && items[0].kind == WhereCompletionKind::Column
        && items[0].label.eq_ignore_ascii_case(&ctx.prefix)
    {
        return None;
    }

    Some((ctx, items))
}
