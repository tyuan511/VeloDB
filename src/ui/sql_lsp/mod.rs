use crate::adapter::{ColumnDef, DatabaseAdapter, DbDriver, SchemaObject, SchemaObjectType};
use crate::i18n::{schema_object_meta_label, tr};
use crate::tf;
use crate::ui::sidebar::search_match_rank;
use anyhow::Result;
use gpui::{App, Task, Window};
use gpui_component::input::{CompletionProvider, HoverProvider, Rope};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, Documentation,
    Hover, HoverContents, MarkupContent, MarkupKind,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

// Database identifiers cannot contain NUL. Separators allow a single substring
// search across a group while preventing matches from crossing object boundaries.
pub(super) struct ObjectNameIndex {
    text: String,
    ends: Vec<usize>,
}

impl ObjectNameIndex {
    fn new(objects: &[SchemaObject]) -> Self {
        let capacity = 1 + objects.iter().map(|obj| obj.name.len() + 1).sum::<usize>();
        let mut text = String::with_capacity(capacity);
        let mut ends = Vec::with_capacity(objects.len());
        text.push('\0');
        for obj in objects {
            if obj.name.is_ascii() {
                let start = text.len();
                text.push_str(&obj.name);
                text[start..].make_ascii_lowercase();
            } else {
                text.push_str(&obj.name.to_lowercase());
            }
            text.push('\0');
            ends.push(text.len());
        }
        Self { text, ends }
    }

    fn matching<'a>(&'a self, needle: &'a str) -> impl Iterator<Item = usize> + 'a {
        let mut start = 1;
        std::iter::from_fn(move || {
            let pos = start + self.text[start..].find(needle)?;
            let row = self.ends.partition_point(|&end| end <= pos);
            start = self.ends[row];
            Some(row)
        })
    }

    fn exact(&self, delimited: &str) -> Option<usize> {
        let start = self.text.find(delimited)? + 1;
        Some(self.ends.partition_point(|&end| end <= start))
    }
}

#[derive(Default)]
pub struct SqlLspCatalog {
    pub driver: Option<DbDriver>,
    pub current_db: String,
    pub current_schema: String,
    pub databases: Vec<String>,
    pub schemas: Vec<String>,
    objects: Arc<BTreeMap<String, Vec<SchemaObject>>>,
    object_names: Arc<OnceLock<Vec<ObjectNameIndex>>>,
    pub columns_by_table: HashMap<String, Arc<[ColumnDef]>>,
    pub columns_by_schema_table: HashMap<(String, String), Arc<[ColumnDef]>>,
    pub adapter: Option<Arc<dyn DatabaseAdapter>>,
    pub rt: Option<tokio::runtime::Handle>,
    pub generation: u64,
}

impl SqlLspCatalog {
    pub fn update_schema_objects(
        &mut self,
        driver: DbDriver,
        current_db: String,
        current_schema: String,
        databases: Vec<String>,
        schemas: Vec<String>,
        groups: Arc<BTreeMap<String, Vec<SchemaObject>>>,
    ) {
        self.driver = Some(driver);
        self.current_db = current_db;
        self.current_schema = current_schema;
        self.databases = databases;
        self.schemas = schemas;
        if !Arc::ptr_eq(&self.objects, &groups) {
            self.objects = groups;
            self.object_names = Arc::default();
        }
    }

    fn build_object_index(groups: &BTreeMap<String, Vec<SchemaObject>>) -> Vec<ObjectNameIndex> {
        groups
            .values()
            .map(|group| ObjectNameIndex::new(group))
            .collect()
    }

    pub(super) fn indexed_groups(&self) -> impl Iterator<Item = (&[SchemaObject], &ObjectNameIndex)> {
        let names = self
            .object_names
            .get_or_init(|| Self::build_object_index(&self.objects));
        self.objects.values().map(Vec::as_slice).zip(names)
    }

    #[cfg(test)]
    fn matching_objects<'a>(
        &'a self,
        prefix: &'a str,
    ) -> Box<dyn Iterator<Item = &'a SchemaObject> + 'a> {
        if prefix.is_empty() {
            return Box::new(self.objects.values().flatten());
        }
        Box::new(
            self.indexed_groups()
                .flat_map(move |(objects, names)| names.matching(prefix).map(|row| &objects[row])),
        )
    }

    fn object_named(&self, lower: &str) -> Option<&SchemaObject> {
        let delimited = format!("\0{lower}\0");
        self.indexed_groups()
            .find_map(|(objects, names)| names.exact(&delimited).map(|row| &objects[row]))
    }

    pub fn update_table_columns(&mut self, table: &str, columns: Arc<[ColumnDef]>) {
        const MAX_CACHED_TABLES: usize = 256;
        let tbl_lower = table.to_lowercase();
        if self.columns_by_table.len() >= MAX_CACHED_TABLES
            && !self.columns_by_table.contains_key(&tbl_lower)
        {
            self.columns_by_table.clear();
            self.columns_by_schema_table.clear();
        }
        let sch_lower = self.current_schema.to_lowercase();
        if !sch_lower.is_empty() {
            self.columns_by_schema_table
                .insert((sch_lower, tbl_lower.clone()), Arc::clone(&columns));
        }
        self.columns_by_table.insert(tbl_lower, columns);
    }

    pub fn update_schema_table_columns(
        &mut self,
        schema: &str,
        table: &str,
        columns: Arc<[ColumnDef]>,
    ) {
        const MAX_CACHED_TABLES: usize = 256;
        let sch_lower = schema.to_lowercase();
        let tbl_lower = table.to_lowercase();
        let key = (sch_lower.clone(), tbl_lower.clone());
        if self.columns_by_schema_table.len() >= MAX_CACHED_TABLES
            && !self.columns_by_schema_table.contains_key(&key)
        {
            self.columns_by_table.clear();
            self.columns_by_schema_table.clear();
        }
        self.columns_by_schema_table
            .insert(key, Arc::clone(&columns));
        if sch_lower.is_empty()
            || self.current_schema.is_empty()
            || sch_lower == self.current_schema.to_lowercase()
            || !self.columns_by_table.contains_key(&tbl_lower)
        {
            self.columns_by_table.insert(tbl_lower, columns);
        }
    }

    pub fn set_runtime_adapter(
        &mut self,
        adapter: Option<Arc<dyn DatabaseAdapter>>,
        rt: Option<tokio::runtime::Handle>,
        generation: u64,
    ) {
        self.adapter = adapter;
        self.rt = rt;
        self.generation = generation;
    }

    fn columns_for(&self, table_lower: &str) -> Option<&Arc<[ColumnDef]>> {
        let sch = self.current_schema.to_lowercase();
        if !sch.is_empty() {
            if let Some(cols) = self
                .columns_by_schema_table
                .get(&(sch, table_lower.to_string()))
            {
                return Some(cols);
            }
        }
        self.columns_by_table.get(table_lower)
    }

    /// Identifies tables referenced in SQL that exist in `schema_objects` but have not yet
    /// been populated in `columns_by_table`, returning `(schema, table_name)` pairs.
    pub fn missing_tables_for_names(&self, names: &[String]) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for name in names {
            let lower = name.to_lowercase();
            if lower.is_empty() || self.columns_for(&lower).is_some() || !seen.insert(lower.clone())
            {
                continue;
            }
            if let Some(obj) = self.object_named(&lower) {
                if matches!(
                    obj.object_type,
                    SchemaObjectType::Table | SchemaObjectType::View
                ) {
                    out.push((obj.schema.clone(), obj.name.clone()));
                    if out.len() >= 4 {
                        break;
                    }
                }
            }
        }
        out
    }
}


impl SqlLspCatalog {
    pub(crate) fn bench_complete_count(
        &self,
        qualifier: Option<String>,
        prefix: &str,
        full_sql: &str,
        sql_before_cursor: &str,
    ) -> usize {
        match self.complete_with_context(qualifier, prefix, full_sql, sql_before_cursor) {
            CompletionResponse::Array(items) => items.len(),
            CompletionResponse::List(list) => list.items.len(),
        }
    }

    /// Matching objects ordered by precision (exact -> prefix -> substring -> fuzzy),
    /// so completions surface exact table names first; capped at `limit`.
    pub(super) fn ranked_matching_objects(&self, prefix: &str, limit: usize) -> Vec<&SchemaObject> {
        if prefix.is_empty() {
            return self.objects.values().flatten().take(limit).collect();
        }
        let mut hits: Vec<(u8, &SchemaObject)> = self
            .indexed_groups()
            .flat_map(move |(objects, names)| names.matching(prefix).map(move |row| &objects[row]))
            .map(|obj| (search_match_rank(&obj.schema, &obj.name, prefix), obj))
            .collect();
        hits.sort_by_key(|(rank, _)| *rank);
        hits.into_iter().map(|(_, obj)| obj).take(limit).collect()
    }

    /// Columns of one table matching `prefix`, ordered by precision.
    pub(super) fn ranked_columns<'a>(
        columns: &'a [ColumnDef],
        prefix: &str,
    ) -> Vec<&'a ColumnDef> {
        let mut hits: Vec<(u8, &ColumnDef)> = columns
            .iter()
            .filter(|col| prefix.is_empty() || col.name.to_lowercase().contains(prefix))
            .map(|col| (search_match_rank("", &col.name, prefix), col))
            .collect();
        if !prefix.is_empty() {
            hits.sort_by_key(|(rank, _)| *rank);
        }
        hits.into_iter().map(|(_, col)| col).collect()
    }

    pub(super) fn complete_with_context(
        &self,
        qualifier: Option<String>,
        prefix: &str,
        full_sql: &str,
        sql_before_cursor: &str,
    ) -> CompletionResponse {
        let prefix_owned;
        let prefix = if prefix.chars().any(|c| c.is_uppercase()) {
            prefix_owned = prefix.to_lowercase();
            prefix_owned.as_str()
        } else {
            prefix
        };
        let mut items: Vec<CompletionItem> = Vec::new();
        let (aliases, referenced_tables) = extract_sql_aliases(full_sql);
        let clause = detect_sql_clause(sql_before_cursor, prefix);

        if let Some(qual) = qualifier {
            let resolved_table = aliases.get(&qual).cloned().unwrap_or_else(|| qual.clone());
            // 1. Table or alias-qualified column completion: `table_name.` or `u.`
            if let Some(cols) = self.columns_for(&resolved_table) {
                for col in Self::ranked_columns(cols, prefix).into_iter().take(40 - items.len()) {
                    let pk_mark = if col.is_pk { " · PK" } else { "" };
                    let fk_mark = if let Some(ref ft) = col.fk_table {
                        format!(" · FK → {ft}")
                    } else {
                        String::new()
                    };
                    items.push(CompletionItem {
                        label: col.name.clone(),
                        kind: Some(CompletionItemKind::FIELD),
                        detail: Some(format!(
                            "{resolved_table}.{} ({}{pk_mark}{fk_mark})",
                            col.name, col.data_type
                        )),
                        documentation: col
                            .comment
                            .as_ref()
                            .map(|c| Documentation::String(c.clone())),
                        ..Default::default()
                    });
                }
            }
            // 2. Database/Schema-qualified table completion: `db_name.`
            if qual == self.current_db.to_lowercase()
                || qual == self.current_schema.to_lowercase()
                || self.databases.iter().any(|d| d.to_lowercase() == qual)
                || self.schemas.iter().any(|s| s.to_lowercase() == qual)
            {
                for obj in self
                    .ranked_matching_objects(prefix, 40usize.saturating_sub(items.len()))
                    .into_iter()
                {
                    items.push(CompletionItem {
                        label: obj.name.clone(),
                        kind: Some(CompletionItemKind::STRUCT),
                        detail: Some(format!(
                        "{} · {}",
                        obj.schema,
                        schema_object_meta_label(&obj.meta)
                    )),
                        ..Default::default()
                    });
                }
            }
        } else {
            let mut seen_cols = std::collections::HashSet::new();
            let push_referenced_cols = |items: &mut Vec<CompletionItem>,
                                        seen: &mut std::collections::HashSet<(String, String)>| {
                for tbl in &referenced_tables {
                    if items.len() >= 40 {
                        break;
                    }
                    if let Some(cols) = self.columns_for(tbl) {
                        for col in
                            Self::ranked_columns(cols, prefix).into_iter().take(40 - items.len())
                        {
                            if seen.insert((tbl.clone(), col.name.clone())) {
                                let pk = if col.is_pk { " · PK" } else { "" };
                                items.push(CompletionItem {
                                    label: col.name.clone(),
                                    kind: Some(CompletionItemKind::FIELD),
                                    detail: Some(format!("{tbl} ({}{pk})", col.data_type)),
                                    ..Default::default()
                                });
                            }
                        }
                    }
                }
            };

            let push_matching_objects = |items: &mut Vec<CompletionItem>| {
                for obj in self
                    .ranked_matching_objects(prefix, 40usize.saturating_sub(items.len()))
                    .into_iter()
                {
                    let kind = match obj.object_type {
                        crate::adapter::SchemaObjectType::Function => CompletionItemKind::FUNCTION,
                        crate::adapter::SchemaObjectType::View
                        | crate::adapter::SchemaObjectType::MaterializedView => {
                            CompletionItemKind::INTERFACE
                        }
                        _ => CompletionItemKind::STRUCT,
                    };
                    items.push(CompletionItem {
                        label: obj.name.clone(),
                        kind: Some(kind),
                        detail: Some(format!(
                            "{} · {}",
                            obj.schema,
                            schema_object_meta_label(&obj.meta)
                        )),
                        ..Default::default()
                    });
                }
            };

            let push_matching_databases = |items: &mut Vec<CompletionItem>| {
                let mut db_hits: Vec<(u8, &String)> = self
                    .databases
                    .iter()
                    .filter(|db| !prefix.is_empty() && db.to_lowercase().contains(prefix))
                    .map(|db| (search_match_rank("", db, prefix), db))
                    .collect();
                db_hits.sort_by_key(|(rank, _)| *rank);
                for db in db_hits
                    .into_iter()
                    .map(|(_, db)| db)
                    .take(40usize.saturating_sub(items.len()))
                {
                    items.push(CompletionItem {
                        label: db.clone(),
                        kind: Some(CompletionItemKind::MODULE),
                        detail: Some("Database".to_string()),
                        ..Default::default()
                    });
                }
            };

            let push_keywords = |items: &mut Vec<CompletionItem>| {
                for &kw in SQL_KEYWORDS {
                    if items.len() >= 40 {
                        break;
                    }
                    if prefix.is_empty() || kw.to_lowercase().starts_with(prefix) {
                        items.push(CompletionItem {
                            label: kw.to_string(),
                            kind: Some(CompletionItemKind::KEYWORD),
                            detail: Some("SQL Keyword".to_string()),
                            ..Default::default()
                        });
                    }
                }
            };

            let push_functions = |items: &mut Vec<CompletionItem>| {
                for &(func, doc) in SQL_FUNCTIONS {
                    if items.len() >= 40 {
                        break;
                    }
                    if prefix.is_empty() || func.to_lowercase().starts_with(prefix) {
                        items.push(CompletionItem {
                            label: func.to_string(),
                            kind: Some(CompletionItemKind::FUNCTION),
                            detail: Some(doc.to_string()),
                            ..Default::default()
                        });
                    }
                }
            };

            match clause {
                SqlClauseContext::ExpectTable => {
                    push_matching_objects(&mut items);
                    push_matching_databases(&mut items);
                }
                SqlClauseContext::AfterTable | SqlClauseContext::StatementStart => {
                    push_keywords(&mut items);
                }
                SqlClauseContext::ExpectAlias => {}
                SqlClauseContext::OnClause => {
                    // Smart FK join suggestions right after `ON`
                    if referenced_tables.len() >= 2 {
                        let alias_for = |tbl: &str| -> String {
                            aliases
                                .iter()
                                .find_map(|(a, t)| (t == tbl).then(|| a.clone()))
                                .unwrap_or_else(|| tbl.to_string())
                        };
                        'fk: for tbl in &referenced_tables {
                            if let Some(cols) = self.columns_for(tbl) {
                                for col in cols.iter() {
                                    if items.len() >= 40 {
                                        break 'fk;
                                    }
                                    if let Some(ref fk_tbl) = col.fk_table {
                                        let fk_lower = fk_tbl.to_ascii_lowercase();
                                        if referenced_tables.contains(&fk_lower) {
                                            let fk_col = col.fk_column.as_deref().unwrap_or("id");
                                            let expr = format!(
                                                "{}.{} = {}.{}",
                                                alias_for(tbl),
                                                col.name,
                                                alias_for(&fk_lower),
                                                fk_col
                                            );
                                            if prefix.is_empty()
                                                || expr.to_ascii_lowercase().contains(prefix)
                                            {
                                                items.push(CompletionItem {
                                                    label: expr,
                                                    kind: Some(CompletionItemKind::SNIPPET),
                                                    detail: Some(
                                                        tr("外键推荐连接条件", "FK join condition")
                                                            .to_string(),
                                                    ),
                                                    ..Default::default()
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    push_referenced_cols(&mut items, &mut seen_cols);
                    push_keywords(&mut items);
                    push_functions(&mut items);
                }
                SqlClauseContext::ColumnExpr => {
                    push_referenced_cols(&mut items, &mut seen_cols);
                    push_keywords(&mut items);
                    push_functions(&mut items);
                    if referenced_tables.is_empty() {
                        for (tbl, cols) in &self.columns_by_table {
                            if items.len() >= 40 {
                                break;
                            }
                            for col in
                                Self::ranked_columns(cols, prefix).into_iter().take(40 - items.len())
                            {
                                if seen_cols.insert((tbl.clone(), col.name.clone())) {
                                    items.push(CompletionItem {
                                        label: col.name.clone(),
                                        kind: Some(CompletionItemKind::FIELD),
                                        detail: Some(format!("{tbl} ({})", col.data_type)),
                                        ..Default::default()
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        CompletionResponse::Array(items)
    }
}


impl SqlLspCatalog {
    pub(super) fn hover_word(&self, lower: &str) -> Option<Hover> {
        // Check if hovering over a table/view/function
        if let Some(obj) = self.object_named(lower) {
            let schema = &obj.schema;
            let name = &obj.name;
            let meta = schema_object_meta_label(&obj.meta);
            let mut md = tf!(
                "### `{schema}.{name}`\n\n- **信息**: {meta}",
                "### `{schema}.{name}`\n\n- **Info**: {meta}"
            );
            if let Some(cols) = self.columns_for(lower) {
                md.push_str(tr("\n\n**字段:**\n", "\n\n**Columns:**\n"));
                for c in cols.iter().take(12) {
                    let pk = if c.is_pk { " *(PK)*" } else { "" };
                    md.push_str(&format!("- `{}`: `{}`{pk}\n", c.name, c.data_type));
                }
                if cols.len() > 12 {
                    let total = cols.len();
                    md.push_str(&tf!("- *...共 {total} 个字段*", "- *...{total} columns total*"));
                }
            }
            return Some(Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value: md,
                }),
                range: None,
            });
        }

        // Check if hovering over a cached column
        for (tbl, cols) in &self.columns_by_table {
            if let Some(col) = cols.iter().find(|c| c.name.to_lowercase() == lower) {
                let col_name = &col.name;
                let data_type = &col.data_type;
                let nullable = if col.nullable { "YES" } else { "NO" };
                let mut md = tf!(
                    "### `{tbl}.{col_name}`\n\n- **类型**: `{data_type}`\n- **可空**: {nullable}",
                    "### `{tbl}.{col_name}`\n\n- **Type**: `{data_type}`\n- **Nullable**: {nullable}"
                );
                if col.is_pk {
                    md.push_str(tr(
                        "\n- **主键**: PRIMARY KEY",
                        "\n- **Primary Key**: PRIMARY KEY",
                    ));
                }
                if let Some(ref ft) = col.fk_table {
                    let fk_col = col.fk_column.as_deref().unwrap_or("");
                    md.push_str(&tf!(
                        "\n- **外键**: → `{ft}.{fk_col}`",
                        "\n- **Foreign Key**: → `{ft}.{fk_col}`"
                    ));
                }
                if let Some(ref cmt) = col.comment {
                    md.push_str(&tf!("\n- **注释**: {cmt}", "\n- **Comment**: {cmt}"));
                }
                return Some(Hover {
                    contents: HoverContents::Markup(MarkupContent {
                        kind: MarkupKind::Markdown,
                        value: md,
                    }),
                    range: None,
                });
            }
        }

        None
    }
}


mod clause;
mod provider;
#[allow(unused_imports)]
use clause::*;
pub use provider::SqlLspProvider;

#[cfg(test)]
mod tests;
