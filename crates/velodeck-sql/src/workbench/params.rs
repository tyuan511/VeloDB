use super::*;

pub fn extract_sql_parameters(
    statements: &[String],
    backslash_escapes: bool,
) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for sql in statements {
        for (_, _, token, name) in scan_sql_parameter_spans(sql, backslash_escapes) {
            if seen.insert(token.clone()) {
                found.push((token, name));
            }
        }
    }
    found
}

pub(super) fn scan_sql_parameter_spans(
    sql: &str,
    backslash_escapes: bool,
) -> Vec<(usize, usize, String, String)> {
    let bytes = sql.as_bytes();
    let mut spans = Vec::new();
    // Each entry tracks whether the current `[` opened a subscript/slice (e.g. `arr[:n]`)
    // rather than an array literal (e.g. `ARRAY[:a, :b]` or `IN [:a, :b]`).
    let mut bracket_is_slice: Vec<bool> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        // Line comment --
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // MySQL/MariaDB `# ...` line comment
        if backslash_escapes && b == b'#' {
            i += 1;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comment /* ... */
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            let mut depth = 1usize;
            while i < bytes.len() && depth > 0 {
                if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // Quoted literals/identifiers (including PostgreSQL E'...' backslash escapes)
        if matches!(b, b'\'' | b'"' | b'`') {
            let quote = b;
            let is_pg_escape_str = quote == b'\''
                && i > 0
                && matches!(bytes[i - 1], b'E' | b'e')
                && (i == 1 || !(bytes[i - 2].is_ascii_alphanumeric() || bytes[i - 2] == b'_'));
            let allow_backslash = quote == b'\'' && (backslash_escapes || is_pg_escape_str);
            i += 1;
            while i < bytes.len() {
                if allow_backslash && bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                    continue;
                }
                if bytes[i] == quote {
                    if bytes.get(i + 1) == Some(&quote) {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        // Distinguish PostgreSQL array subscripts (`arr[:n]`, `arr[1 : m]`) from array literals
        // (`ARRAY[:a, :b]`, ClickHouse `IN [:a, :b]`).
        if b == b'[' {
            let is_slice = if i > 0 && (bytes[i - 1] == b')' || bytes[i - 1] == b']') {
                true
            } else if i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_') {
                let mut ws = i;
                while ws > 0 && (bytes[ws - 1].is_ascii_alphanumeric() || bytes[ws - 1] == b'_') {
                    ws -= 1;
                }
                !&sql[ws..i].eq_ignore_ascii_case("ARRAY")
            } else {
                false
            };
            bracket_is_slice.push(is_slice);
            i += 1;
            continue;
        }
        if b == b']' {
            bracket_is_slice.pop();
            i += 1;
            continue;
        }
        // PostgreSQL dollar-quoted string ($tag$...$tag$) vs positional $1
        if b == b'$' {
            if let Some((after_tag, tag)) = parse_dollar_tag(bytes, i) {
                i = after_tag;
                let mut closed = false;
                while i + tag.len() <= bytes.len() {
                    if &bytes[i..i + tag.len()] == tag.as_slice() {
                        i += tag.len();
                        closed = true;
                        break;
                    }
                    i += 1;
                }
                if !closed {
                    i = bytes.len();
                }
                continue;
            }
            let prev_is_ident = i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            if !prev_is_ident {
                let mut j = i + 1;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j > i + 1 && !bytes.get(j).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
                {
                    let token = sql[i..j].to_string();
                    spans.push((i, j, token.clone(), token));
                    i = j;
                    continue;
                }
            }
            i += 1;
            continue;
        }
        // Mustache parameter {{name}} (normalize inner whitespace so `{{ status }}` and `{{status}}` share one key)
        if b == b'{' && bytes.get(i + 1) == Some(&b'{') {
            if let Some(rel_end) = sql[i + 2..].find("}}") {
                let inner = sql[i + 2..i + 2 + rel_end].trim();
                if !inner.is_empty()
                    && inner
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'.')
                {
                    let end = i + 2 + rel_end + 2;
                    let canonical_token = format!("{{{{{inner}}}}}");
                    spans.push((i, end, canonical_token, inner.to_string()));
                    i = end;
                    continue;
                }
            }
            i += 2;
            continue;
        }
        // Named colon parameter :name (excluding PostgreSQL ::cast, array slices arr[:n], and time literals like 12:30)
        if b == b':' {
            if bytes.get(i + 1) == Some(&b':') {
                i += 2;
                continue;
            }
            if bracket_is_slice.last().copied().unwrap_or(false) {
                i += 1;
                continue;
            }
            let prev_blocks = i > 0
                && (bytes[i - 1].is_ascii_alphanumeric()
                    || bytes[i - 1] == b'_'
                    || bytes[i - 1] == b':');
            if !prev_blocks
                && bytes
                    .get(i + 1)
                    .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
            {
                let mut j = i + 2;
                while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                    j += 1;
                }
                let token = sql[i..j].to_string();
                let name = sql[i + 1..j].to_string();
                spans.push((i, j, token, name));
                i = j;
                continue;
            }
            i += 1;
            continue;
        }
        i += 1;
    }
    spans
}

fn format_sql_param_value(raw: &str, as_raw: bool, driver: velodeck_core::DbDriver) -> String {
    if as_raw {
        let trimmed = raw.trim();
        return if trimmed.is_empty() {
            "NULL".to_string()
        } else {
            trimmed.to_string()
        };
    }
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("null") {
        return "NULL".to_string();
    }
    // Preserve leading-zero numeric codes and `+`-prefixed strings (phone/country codes) as strings.
    let is_plain_decimal = |s: &str| -> bool {
        let unsigned = s.strip_prefix('-').unwrap_or(s);
        if unsigned.is_empty() {
            return false;
        }
        let mut parts = unsigned.split('.');
        let int_part = parts.next().unwrap_or("");
        let frac_part = parts.next();
        if parts.next().is_some() || int_part.is_empty() {
            return false;
        }
        if !int_part.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        if int_part.len() > 1 && int_part.starts_with('0') {
            return false;
        }
        if let Some(frac) = frac_part {
            if frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
                return false;
            }
        }
        true
    };
    if is_plain_decimal(trimmed) {
        return trimmed.to_string();
    }
    driver.sql_literal(&Some(raw.to_string()))
}

pub fn substitute_sql_parameters(
    statements: &[String],
    bindings: &[(String, String, bool)],
    driver: velodeck_core::DbDriver,
    backslash_escapes: bool,
) -> Vec<String> {
    let map: std::collections::HashMap<&str, (&str, bool)> = bindings
        .iter()
        .map(|(tok, val, raw)| (tok.as_str(), (val.as_str(), *raw)))
        .collect();
    statements
        .iter()
        .map(|sql| {
            let spans = scan_sql_parameter_spans(sql, backslash_escapes);
            if spans.is_empty() {
                return sql.clone();
            }
            let mut out = String::with_capacity(sql.len() + 32);
            let mut last = 0usize;
            for (start, end, token, _) in spans {
                out.push_str(&sql[last..start]);
                if let Some(&(val, as_raw)) = map.get(token.as_str()) {
                    out.push_str(&format_sql_param_value(val, as_raw, driver));
                } else {
                    out.push_str(&sql[start..end]);
                }
                last = end;
            }
            out.push_str(&sql[last..]);
            out
        })
        .collect()
}

enum SqlSortKey<'a> {
    Int(i128, &'a str),
    Float(f64, &'a str),
    Text { raw: &'a str, lower: Cow<'a, str> },
}

impl<'a> SqlSortKey<'a> {
    fn parse(raw: &'a str) -> Self {
        let trimmed = raw.trim();
        if let Ok(n) = trimmed.parse::<i128>() {
            return Self::Int(n, raw);
        }
        if let Ok(f) = trimmed.parse::<f64>() {
            if f.is_finite() {
                return Self::Float(f, raw);
            }
        }
        let lower = if raw.bytes().all(|b| b.is_ascii() && !b.is_ascii_uppercase()) {
            Cow::Borrowed(raw)
        } else if raw.is_ascii() {
            Cow::Owned(raw.to_ascii_lowercase())
        } else {
            // Preserve the previous per-character ordering (unlike str::to_lowercase,
            // this does not apply the contextual final-sigma rule).
            Cow::Owned(raw.chars().flat_map(char::to_lowercase).collect())
        };
        Self::Text { raw, lower }
    }

    fn cmp_total(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        match (self, other) {
            (Self::Int(a, ra), Self::Int(b, rb)) => a.cmp(b).then_with(|| ra.cmp(rb)),
            (Self::Float(a, ra), Self::Float(b, rb)) => a.total_cmp(b).then_with(|| ra.cmp(rb)),
            (Self::Int(a, ra), Self::Float(b, rb)) => {
                // Compare exact integer against finite float without rounding the integer.
                let ord = if *b >= 170141183460469231731687303715884105728.0 {
                    Ordering::Less
                } else if *b < -170141183460469231731687303715884105728.0 {
                    Ordering::Greater
                } else {
                    let b_trunc = b.trunc() as i128;
                    match a.cmp(&b_trunc) {
                        Ordering::Equal => {
                            let frac = b.fract();
                            if frac > 0.0 {
                                Ordering::Less
                            } else if frac < 0.0 {
                                Ordering::Greater
                            } else {
                                Ordering::Equal
                            }
                        }
                        non_eq => non_eq,
                    }
                };
                ord.then_with(|| ra.cmp(rb))
            }
            (Self::Float(_, _), Self::Int(_, _)) => other.cmp_total(self).reverse(),
            (Self::Int(_, _) | Self::Float(_, _), Self::Text { .. }) => Ordering::Less,
            (Self::Text { .. }, Self::Int(_, _) | Self::Float(_, _)) => Ordering::Greater,
            (Self::Text { raw: ra, lower: la }, Self::Text { raw: rb, lower: lb }) => {
                la.cmp(lb).then_with(|| ra.cmp(rb))
            }
        }
    }
}

pub fn compute_sql_result_row_order(
    rows: &velodeck_core::RowStore,
    sort_col: Option<usize>,
    sort_asc: bool,
    search_query: &str,
) -> Vec<usize> {
    let mut indices: Vec<usize> = if let Some(needle) = velodeck_core::GridSearchNeedle::new(search_query) {
        rows.iter()
            .enumerate()
            .filter_map(|(ri, row)| row.iter().any(|cell| needle.matches(cell)).then_some(ri))
            .collect()
    } else {
        (0..rows.len()).collect()
    };
    if let Some(ci) = sort_col {
        // Precompute numeric and lowercase text keys once, not once per comparison.
        let keys: Vec<Option<SqlSortKey<'_>>> = rows
            .iter()
            .map(|r| r.cell(ci).map(SqlSortKey::parse))
            .collect();
        // The stable sort preserves the original row order for equal keys in both directions.
        indices.sort_by(|&a, &b| match (&keys[a], &keys[b]) {
            (None, None) => std::cmp::Ordering::Equal,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (Some(_), None) => std::cmp::Ordering::Less,
            (Some(ka), Some(kb)) => {
                let ord = ka.cmp_total(kb);
                if sort_asc {
                    ord
                } else {
                    ord.reverse()
                }
            }
        });
    }
    indices
}

