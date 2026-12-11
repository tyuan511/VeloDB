use std::sync::Arc;
use velodeck_core::ColumnDef;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportDataFormat {
    Csv,
    Tsv,
    Json,
    Xlsx,
}

#[derive(Clone, Debug)]
pub struct ImportColumnMapping {
    pub source_name: String,
    pub target_col: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InferredImportColumn {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub is_pk: bool,
}

pub struct ParsedImportData {
    pub format: ImportDataFormat,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemaDiffKind {
    Added,
    Removed,
    Changed,
}

#[derive(Clone, Debug)]
pub struct SchemaDiffItem {
    pub kind: SchemaDiffKind,
    pub category: &'static str,
    pub name: String,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DbTableDiffStatus {
    Added,
    Removed,
    Changed,
    Unchanged,
}

#[derive(Clone, Debug)]
pub struct DatabaseDiffTableEntry {
    pub schema: String,
    pub table: String,
    pub status: DbTableDiffStatus,
    pub items: Vec<SchemaDiffItem>,
    pub migration_sql: String,
    pub checked: bool,
}

#[derive(Clone, Debug)]
pub struct ErNode {
    pub schema: String,
    pub table: String,
    pub columns: Arc<[ColumnDef]>,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug)]
pub struct ErEdge {
    pub from_idx: usize,
    pub from_col: String,
    pub from_col_idx: usize,
    pub to_idx: usize,
    pub to_col: String,
    pub to_col_idx: usize,
    pub inferred: bool,
}

#[derive(Clone, Debug)]
pub struct ErRoutedEdge {
    pub edge_idx: usize,
    pub points: Vec<(f32, f32)>,
    pub from_out_dir: f32,
    pub to_out_dir: f32,
    pub inferred: bool,
}
