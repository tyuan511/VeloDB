#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum TokenKind {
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
    pub fn style_name(self) -> &'static str {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub start: u32,
    pub end: u32,
    pub kind: TokenKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LexFoldRange {
    pub start_line: u32,
    pub end_line: u32,
}

impl LexFoldRange {
    #[inline]
    pub fn new(start_line: u32, end_line: u32) -> Self {
        Self {
            start_line,
            end_line,
        }
    }
}

#[inline]
pub(super) fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

#[inline]
pub(super) fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

pub(super) fn push_tok(tokens: &mut Vec<Token>, start: usize, end: usize, kind: TokenKind) {
    if start < end {
        tokens.push(Token {
            start: start as u32,
            end: end as u32,
            kind,
        });
    }
}

pub(super) fn dedup_folds(folds: &mut Vec<LexFoldRange>) {
    folds.sort_by_key(|r| (r.start_line, std::cmp::Reverse(r.end_line)));
    // Keep at most one fold range per start_line (outermost wins).
    folds.dedup_by_key(|r| r.start_line);
}

mod json_lex;
mod significant;
mod sql_lex;
pub use json_lex::tokenize_json;
pub use significant::{scan_significant, scan_significant_with_tokens, Sig};
pub use sql_lex::tokenize_sql;
