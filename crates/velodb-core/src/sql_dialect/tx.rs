use super::strip_sql_leading_comments;

/// High-level SQL transaction control statement kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxStatementKind {
    Begin,
    Commit,
    Rollback,
}

/// Classifies standalone `BEGIN` / `START TRANSACTION` / `COMMIT` / `ROLLBACK` statements
/// after stripping leading SQL comments and trailing semicolons.
pub fn classify_tx_statement(sql: &str) -> Option<TxStatementKind> {
    let stripped = strip_sql_leading_comments(sql)
        .trim()
        .trim_end_matches(';')
        .trim();
    if stripped.is_empty() {
        return None;
    }
    let words: Vec<String> = stripped
        .split_whitespace()
        .take(3)
        .map(|w| w.to_ascii_uppercase())
        .collect();
    match words.as_slice() {
        [first, ..] if first == "BEGIN" => {
            if words.get(1).is_some_and(|w| w == "ATOMIC" || w == "END") {
                None
            } else {
                Some(TxStatementKind::Begin)
            }
        }
        [first, second, ..] if first == "START" && second == "TRANSACTION" => {
            Some(TxStatementKind::Begin)
        }
        [first, ..] if first == "COMMIT" || first == "END" => {
            if first == "END"
                && words.len() > 1
                && words[1] != "TRANSACTION"
                && words[1] != "WORK"
            {
                None
            } else {
                Some(TxStatementKind::Commit)
            }
        }
        [first, ..] if first == "ROLLBACK" => {
            // `ROLLBACK TO SAVEPOINT ...` keeps the transaction open.
            if words.get(1).is_some_and(|w| w == "TO") {
                None
            } else {
                Some(TxStatementKind::Rollback)
            }
        }
        _ => None,
    }
}
