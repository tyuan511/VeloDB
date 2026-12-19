pub use velodb_core::{classify_tx_statement, TxStatementKind};

/// Parses a 1-based `(line, optional_col)` location hint from common database error messages.
/// Handles PostgreSQL (`LINE 3:`), MySQL (`at line 2`), and generic (`line 4, col 12`).
pub fn parse_sql_error_location(message: &str) -> Option<(usize, Option<usize>)> {
    let lower = message.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i + 4 < bytes.len() {
        if &bytes[i..i + 4] == b"line"
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && bytes
                .get(i + 4)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b':')
        {
            let mut j = i + 4;
            while j < bytes.len() && (bytes[j].is_ascii_whitespace() || bytes[j] == b':') {
                j += 1;
            }
            let num_start = j;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > num_start {
                if let Ok(line) = lower[num_start..j].parse::<usize>() {
                    if line > 0 {
                        let col = parse_optional_col(&lower[j..]);
                        return Some((line, col));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn parse_optional_col(rest: &str) -> Option<usize> {
    let trimmed = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',' || c == ':');
    let after_kw = if let Some(s) = trimmed.strip_prefix("column") {
        s
    } else if let Some(s) = trimmed.strip_prefix("col") {
        s
    } else if let Some(s) = trimmed.strip_prefix("character") {
        s
    } else if let Some(s) = trimmed.strip_prefix("position") {
        s
    } else {
        return None;
    };
    let s = after_kw.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ':');
    let num_end = s
        .bytes()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if num_end == 0 {
        return None;
    }
    s[..num_end].parse::<usize>().ok().filter(|&n| n > 0)
}

/// Formats a live elapsed duration for running SQL queries (e.g. `0.4s`, `12.3s`, `1m 04s`).
pub fn format_elapsed_live(secs: f64) -> String {
    let s = secs.max(0.0);
    if s < 60.0 {
        format!("{s:.1}s")
    } else {
        let total = s.floor() as u64;
        let mins = total / 60;
        let rem = total % 60;
        format!("{mins}m {rem:02}s")
    }
}

/// Parses a numeric cell value for Quick Chart plotting (handles whitespace and thousands commas).
pub fn parse_chart_number(raw: &str) -> Option<f64> {
    let cleaned = raw.trim().replace(',', "");
    if cleaned.is_empty() {
        return None;
    }
    let v = cleaned.parse::<f64>().ok()?;
    v.is_finite().then_some(v)
}

/// Picks sensible default `(x_col, y_col)` indices for Quick Chart based on column types and sample rows.
pub fn default_chart_columns(
    columns: &[String],
    col_types: &[String],
    sample_rows: &[Vec<Option<String>>],
) -> (Option<usize>, Option<usize>) {
    if columns.is_empty() {
        return (None, None);
    }
    let mut is_numeric = vec![false; columns.len()];
    for (ci, ty) in columns.iter().enumerate().map(|(i, _)| {
        (i, col_types.get(i).map(String::as_str).unwrap_or(""))
    }) {
        let lower = ty.to_ascii_lowercase();
        let type_numeric = lower.contains("int")
            || lower.contains("numeric")
            || lower.contains("decimal")
            || lower.contains("float")
            || lower.contains("double")
            || lower.contains("real")
            || lower.contains("money");
        if type_numeric {
            is_numeric[ci] = true;
            continue;
        }
        let mut seen = 0usize;
        let mut numeric_hits = 0usize;
        for row in sample_rows.iter().take(25) {
            if let Some(Some(val)) = row.get(ci) {
                if !val.trim().is_empty() {
                    seen += 1;
                    if parse_chart_number(val).is_some() {
                        numeric_hits += 1;
                    }
                }
            }
        }
        if seen > 0 && numeric_hits * 5 >= seen * 4 {
            is_numeric[ci] = true;
        }
    }

    let x_col = is_numeric
        .iter()
        .position(|&num| !num)
        .or(Some(0));
    let y_col = is_numeric
        .iter()
        .enumerate()
        .find(|&(idx, &num)| num && Some(idx) != x_col)
        .map(|(idx, _)| idx)
        .or_else(|| is_numeric.iter().position(|&num| num));
    (x_col, y_col)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_postgres_mysql_and_generic_error_locations() {
        assert_eq!(
            parse_sql_error_location("ERROR: syntax error at or near \"FROM\"\nLINE 3: FROM users"),
            Some((3, None))
        );
        assert_eq!(
            parse_sql_error_location("You have an error in your SQL syntax near 'foo' at line 2"),
            Some((2, None))
        );
        assert_eq!(
            parse_sql_error_location("syntax error at line 4, col 12"),
            Some((4, Some(12)))
        );
        assert_eq!(
            parse_sql_error_location("line 7: character 19: bad token"),
            Some((7, Some(19)))
        );
        assert_eq!(parse_sql_error_location("connection refused"), None);
    }

    #[test]
    fn classifies_tx_control_statements() {
        assert_eq!(classify_tx_statement("BEGIN;"), Some(TxStatementKind::Begin));
        assert_eq!(
            classify_tx_statement("/* note */\nSTART TRANSACTION;"),
            Some(TxStatementKind::Begin)
        );
        assert_eq!(classify_tx_statement("-- hi\nCOMMIT"), Some(TxStatementKind::Commit));
        assert_eq!(classify_tx_statement("ROLLBACK;"), Some(TxStatementKind::Rollback));
        assert_eq!(classify_tx_statement("ROLLBACK TO SAVEPOINT sp1"), None);
        assert_eq!(classify_tx_statement("SELECT 1"), None);
    }

    #[test]
    fn picks_chart_columns_and_formats_elapsed() {
        assert_eq!(format_elapsed_live(0.34), "0.3s");
        assert_eq!(format_elapsed_live(12.78), "12.8s");
        assert_eq!(format_elapsed_live(64.2), "1m 04s");

        let cols = vec!["day".to_string(), "orders".to_string(), "revenue".to_string()];
        let types = vec!["text".to_string(), "int8".to_string(), "numeric".to_string()];
        assert_eq!(default_chart_columns(&cols, &types, &[]), (Some(0), Some(1)));

        let cols_no_types = vec!["status".to_string(), "cnt".to_string()];
        let rows = vec![
            vec![Some("paid".to_string()), Some("1,240".to_string())],
            vec![Some("open".to_string()), Some("320".to_string())],
        ];
        assert_eq!(default_chart_columns(&cols_no_types, &[], &rows), (Some(0), Some(1)));
        assert_eq!(parse_chart_number("1,240.5"), Some(1240.5));
        assert_eq!(parse_chart_number("NaN"), None);
    }
}
