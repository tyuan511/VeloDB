use crate::adapter::{ColumnDef, DatabaseAdapter, DbDriver, SchemaObject, SchemaObjectType};
use crate::i18n::{schema_object_meta_label, tr};
use crate::tf;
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
struct ObjectNameIndex {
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

    fn indexed_groups(&self) -> impl Iterator<Item = (&[SchemaObject], &ObjectNameIndex)> {
        let names = self
            .object_names
            .get_or_init(|| Self::build_object_index(&self.objects));
        self.objects.values().map(Vec::as_slice).zip(names)
    }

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

pub struct SqlLspProvider {
    pub catalog: Arc<RwLock<SqlLspCatalog>>,
    in_flight: Arc<Mutex<HashSet<String>>>,
}

impl SqlLspProvider {
    pub fn new(catalog: Arc<RwLock<SqlLspCatalog>>) -> Self {
        Self {
            catalog,
            in_flight: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    fn lookup_with_lazy_tables<T: Send + 'static>(
        &self,
        needs_index: bool,
        candidate_tables: Vec<String>,
        stale: T,
        cx: &App,
        query: impl FnOnce(&SqlLspCatalog) -> T + Send + 'static,
    ) -> Task<Result<T>> {
        let (needs_build, groups, index, missing, adapter, rt, generation) = {
            let cat = self.catalog.read().unwrap_or_else(|e| e.into_inner());
            let needs_build =
                needs_index && !cat.objects.is_empty() && cat.object_names.get().is_none();
            let missing = if !candidate_tables.is_empty()
                && !cat.objects.is_empty()
                && cat.adapter.is_some()
                && cat.rt.is_some()
            {
                if needs_build {
                    // Find without blocking on building index yet; background executor will build it
                    Vec::new()
                } else {
                    cat.missing_tables_for_names(&candidate_tables)
                }
            } else {
                Vec::new()
            };
            (
                needs_build,
                Arc::clone(&cat.objects),
                Arc::clone(&cat.object_names),
                missing,
                cat.adapter.clone(),
                cat.rt.clone(),
                cat.generation,
            )
        };

        if !needs_build && missing.is_empty() {
            let cat = self.catalog.read().unwrap_or_else(|e| e.into_inner());
            return Task::ready(Ok(query(&cat)));
        }

        let catalog = Arc::clone(&self.catalog);
        let in_flight = Arc::clone(&self.in_flight);
        cx.background_executor().spawn(async move {
            if needs_build {
                index.get_or_init(|| SqlLspCatalog::build_object_index(&groups));
            }

            let to_fetch: Vec<(String, String)> = if !missing.is_empty() {
                missing
            } else if !candidate_tables.is_empty() {
                let cat = catalog.read().unwrap_or_else(|e| e.into_inner());
                cat.missing_tables_for_names(&candidate_tables)
            } else {
                Vec::new()
            };

            if !to_fetch.is_empty() {
                if let (Some(adapter), Some(rt)) = (adapter, rt) {
                    let mut claimed = Vec::new();
                    {
                        let mut guard = in_flight.lock().unwrap_or_else(|e| e.into_inner());
                        for (sch, tbl) in to_fetch {
                            let key = format!(
                                "{generation}:{}.{}",
                                sch.to_lowercase(),
                                tbl.to_lowercase()
                            );
                            if guard.insert(key.clone()) {
                                claimed.push((key, sch, tbl));
                            }
                        }
                    }

                    if !claimed.is_empty() {
                        let catalog_bg = Arc::clone(&catalog);
                        let in_flight_bg = Arc::clone(&in_flight);
                        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                        rt.spawn(async move {
                            let mut join_set = tokio::task::JoinSet::new();
                            for (key, sch, tbl) in claimed {
                                let adp = Arc::clone(&adapter);
                                join_set.spawn(async move {
                                    let res = adp.get_table_structure(&sch, &tbl).await;
                                    (key, sch, tbl, res)
                                });
                            }
                            while let Some(joined) = join_set.join_next().await {
                                if let Ok((key, sch, tbl, res)) = joined {
                                    if let Ok(st) = res {
                                        if let Ok(mut cat) = catalog_bg.write() {
                                            if cat.generation == generation {
                                                cat.update_schema_table_columns(
                                                    &sch,
                                                    &tbl,
                                                    st.columns,
                                                );
                                            }
                                        }
                                    }
                                    if let Ok(mut guard) = in_flight_bg.lock() {
                                        guard.remove(&key);
                                    }
                                }
                            }
                            let _ = tx.send(());
                        });

                        // Wait briefly so first completion/hover returns fresh cold-table columns directly
                        // without stalling the editor on slow remote databases.
                        let _ = rt
                            .spawn(async move {
                                let _ = tokio::time::timeout(
                                    std::time::Duration::from_millis(800),
                                    rx,
                                )
                                .await;
                            })
                            .await;
                    }
                }
            }

            let cat = catalog.read().unwrap_or_else(|e| e.into_inner());
            if !needs_build || Arc::ptr_eq(&cat.object_names, &index) {
                Ok(query(&cat))
            } else {
                Ok(stale)
            }
        })
    }
}

const SQL_KEYWORDS: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "AND",
    "OR",
    "NOT",
    "IN",
    "IS NULL",
    "IS NOT NULL",
    "LIKE",
    "BETWEEN",
    "JOIN",
    "LEFT JOIN",
    "RIGHT JOIN",
    "INNER JOIN",
    "OUTER JOIN",
    "ON",
    "AS",
    "DISTINCT",
    "GROUP BY",
    "HAVING",
    "ORDER BY",
    "ASC",
    "DESC",
    "LIMIT",
    "OFFSET",
    "UNION",
    "UNION ALL",
    "INSERT INTO",
    "VALUES",
    "UPDATE",
    "SET",
    "DELETE FROM",
    "CREATE TABLE",
    "ALTER TABLE",
    "DROP TABLE",
    "EXPLAIN",
    "SHOW TABLES",
    "SHOW DATABASES",
    "DESCRIBE",
    "CASE",
    "WHEN",
    "THEN",
    "ELSE",
    "END",
    "WITH",
    "EXISTS",
];

const SQL_FUNCTIONS: &[(&str, &str)] = &[
    ("COUNT(*)", "Aggregate row count"),
    ("SUM()", "Aggregate sum"),
    ("AVG()", "Aggregate average"),
    ("MIN()", "Aggregate minimum"),
    ("MAX()", "Aggregate maximum"),
    ("COALESCE()", "Return first non-NULL expression"),
    ("IFNULL()", "MySQL: return fallback when NULL"),
    ("CONCAT()", "Concatenate strings"),
    ("SUBSTRING()", "Extract substring"),
    ("LOWER()", "Convert to lowercase"),
    ("UPPER()", "Convert to uppercase"),
    ("TRIM()", "Strip leading/trailing whitespace"),
    ("NOW()", "Current timestamp"),
    ("DATABASE()", "Current MySQL database name"),
    ("CURRENT_SCHEMA()", "Current PostgreSQL schema name"),
    ("JSON_EXTRACT()", "Extract value from JSON"),
];

fn extract_prefix_and_qualifier(text: &Rope, offset: usize) -> (Option<String>, String) {
    let end = text.floor_char_boundary(offset.min(text.len()));
    let len = text
        .bytes_at(end)
        .reversed()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(*b, b'_' | b'.' | b'`' | b'"'))
        .count();
    let token = text.slice(end - len..end).to_string();
    if let Some(dot_pos) = token.rfind('.') {
        let qualifier = token[..dot_pos]
            .trim_matches(|c| c == '`' || c == '"')
            .to_lowercase();
        let prefix = token[dot_pos + 1..]
            .trim_matches(|c| c == '`' || c == '"')
            .to_lowercase();
        (Some(qualifier), prefix)
    } else {
        let prefix = token.trim_matches(|c| c == '`' || c == '"').to_lowercase();
        (None, prefix)
    }
}

fn word_at_offset(text: &Rope, offset: usize) -> Option<String> {
    if offset > text.len() || !text.is_char_boundary(offset) {
        return None;
    }
    let is_ident = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
    let before = text
        .bytes_at(offset)
        .reversed()
        .take_while(is_ident)
        .count();
    let after = text.bytes_at(offset).take_while(is_ident).count();
    (before + after > 0).then(|| text.slice(offset - before..offset + after).to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SqlClauseContext {
    FromOrJoin,
    OnClause,
    ColumnExpr,
    Other,
}

fn strip_ident_quotes(s: &str) -> String {
    s.trim_matches(|c| matches!(c, '`' | '"' | '[' | ']'))
        .to_ascii_lowercase()
}

fn is_clause_stopper(word_upper: &str) -> bool {
    matches!(
        word_upper,
        "WHERE"
            | "ON"
            | "SET"
            | "JOIN"
            | "INNER"
            | "LEFT"
            | "RIGHT"
            | "FULL"
            | "OUTER"
            | "CROSS"
            | "ORDER"
            | "GROUP"
            | "HAVING"
            | "LIMIT"
            | "OFFSET"
            | "UNION"
            | "EXCEPT"
            | "INTERSECT"
            | "VALUES"
            | "SELECT"
            | "FROM"
            | "AND"
            | "OR"
            | "USING"
            | "WINDOW"
            | "RETURNING"
    )
}

/// Extracts `(alias_to_table, referenced_tables)` from a SQL query.
fn extract_sql_aliases(sql: &str) -> (HashMap<String, String>, Vec<String>) {
    let mut aliases = HashMap::new();
    let mut tables = Vec::new();
    let tokens: Vec<String> = sql
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | ';'))
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect();
    let mut i = 0;
    while i < tokens.len() {
        let upper = tokens[i].to_ascii_uppercase();
        if matches!(upper.as_str(), "FROM" | "JOIN" | "UPDATE" | "INTO") {
            if let Some(raw_tbl) = tokens.get(i + 1) {
                let tbl_upper = raw_tbl.to_ascii_uppercase();
                if !is_clause_stopper(&tbl_upper) {
                    let tbl = raw_tbl
                        .rsplit('.')
                        .next()
                        .map(strip_ident_quotes)
                        .unwrap_or_default();
                    if !tbl.is_empty() {
                        if !tables.contains(&tbl) {
                            tables.push(tbl.clone());
                        }
                        // Check for optional `[AS] alias`
                        let mut next_idx = i + 2;
                        if tokens
                            .get(next_idx)
                            .is_some_and(|t| t.eq_ignore_ascii_case("AS"))
                        {
                            next_idx += 1;
                        }
                        if let Some(cand) = tokens.get(next_idx) {
                            let cand_upper = cand.to_ascii_uppercase();
                            if !is_clause_stopper(&cand_upper)
                                && cand
                                    .chars()
                                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '`' | '"'))
                            {
                                let alias = strip_ident_quotes(cand);
                                if !alias.is_empty() && alias != tbl {
                                    aliases.insert(alias, tbl.clone());
                                }
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
    (aliases, tables)
}

fn detect_sql_clause(sql_before_cursor: &str) -> SqlClauseContext {
    for tok in sql_before_cursor
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .rev()
        .filter(|t| !t.is_empty())
    {
        match tok.to_ascii_uppercase().as_str() {
            "FROM" | "JOIN" | "INTO" | "UPDATE" => return SqlClauseContext::FromOrJoin,
            "ON" => return SqlClauseContext::OnClause,
            "SELECT" | "WHERE" | "HAVING" | "SET" | "BY" => return SqlClauseContext::ColumnExpr,
            _ => {}
        }
    }
    SqlClauseContext::Other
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

    fn complete_with_context(
        &self,
        qualifier: Option<String>,
        prefix: &str,
        full_sql: &str,
        sql_before_cursor: &str,
    ) -> CompletionResponse {
        let mut items: Vec<CompletionItem> = Vec::new();
        let (aliases, referenced_tables) = extract_sql_aliases(full_sql);
        let clause = detect_sql_clause(sql_before_cursor);

        if let Some(qual) = qualifier {
            let resolved_table = aliases.get(&qual).cloned().unwrap_or_else(|| qual.clone());
            // 1. Table or alias-qualified column completion: `table_name.` or `u.`
            if let Some(cols) = self.columns_for(&resolved_table) {
                for col in cols.iter() {
                    if items.len() == 40 {
                        break;
                    }
                    if prefix.is_empty() || col.name.to_lowercase().contains(prefix) {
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
            }
            // 2. Database/Schema-qualified table completion: `db_name.`
            if qual == self.current_db.to_lowercase()
                || qual == self.current_schema.to_lowercase()
                || self.databases.iter().any(|d| d.to_lowercase() == qual)
                || self.schemas.iter().any(|s| s.to_lowercase() == qual)
            {
                for obj in self.matching_objects(prefix).take(40 - items.len()) {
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
                        for col in cols.iter() {
                            if items.len() >= 40 {
                                break;
                            }
                            if (prefix.is_empty() || col.name.to_lowercase().contains(prefix))
                                && seen.insert((tbl.clone(), col.name.clone()))
                            {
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

            // 0. Smart FK join suggestions right after `ON`
            if clause == SqlClauseContext::OnClause && referenced_tables.len() >= 2 {
                let alias_for = |tbl: &str| -> String {
                    aliases
                        .iter()
                        .find_map(|(a, t)| (t == tbl).then(|| a.clone()))
                        .unwrap_or_else(|| tbl.to_string())
                };
                for tbl in &referenced_tables {
                    if let Some(cols) = self.columns_for(tbl) {
                        for col in cols.iter() {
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

            // In SELECT / WHERE / ORDER BY, prioritize columns of referenced tables FIRST
            if matches!(clause, SqlClauseContext::ColumnExpr | SqlClauseContext::OnClause) {
                push_referenced_cols(&mut items, &mut seen_cols);
            }

            // 1. Tables / Views / Functions in current DB/Schema
            for obj in self.matching_objects(prefix).take(40usize.saturating_sub(items.len())) {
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

            // 2. Remaining cached columns from referenced/opened tables
            push_referenced_cols(&mut items, &mut seen_cols);
            for (tbl, cols) in &self.columns_by_table {
                if items.len() >= 40 {
                    break;
                }
                for col in cols.iter() {
                    if items.len() >= 40 {
                        break;
                    }
                    if (prefix.is_empty() || col.name.to_lowercase().contains(prefix))
                        && seen_cols.insert((tbl.clone(), col.name.clone()))
                    {
                        items.push(CompletionItem {
                            label: col.name.clone(),
                            kind: Some(CompletionItemKind::FIELD),
                            detail: Some(format!("{tbl} ({})", col.data_type)),
                            ..Default::default()
                        });
                    }
                }
            }

            // 3. Databases / Schemas
            for db in &self.databases {
                if items.len() == 40 {
                    break;
                }
                if !prefix.is_empty() && db.to_lowercase().contains(prefix) {
                    items.push(CompletionItem {
                        label: db.clone(),
                        kind: Some(CompletionItemKind::MODULE),
                        detail: Some("Database".to_string()),
                        ..Default::default()
                    });
                }
            }

            // 4. SQL Keywords
            for &kw in SQL_KEYWORDS {
                if items.len() == 40 {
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

            // 5. SQL Functions
            for &(func, doc) in SQL_FUNCTIONS {
                if items.len() == 40 {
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
        }

        CompletionResponse::Array(items)
    }
}

impl CompletionProvider for SqlLspProvider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _trigger: CompletionContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let (qualifier, prefix) = extract_prefix_and_qualifier(text, offset);
        let full_sql = text.to_string();
        let end = full_sql.floor_char_boundary(offset.min(full_sql.len()));
        let should_run = qualifier.is_some()
            || !prefix.is_empty()
            || detect_sql_clause(&full_sql[..end]) == SqlClauseContext::OnClause;
        if !should_run {
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        }
        let (aliases, mut candidate_tables) = extract_sql_aliases(&full_sql);
        if let Some(ref qual) = qualifier {
            let resolved = aliases.get(qual).cloned().unwrap_or_else(|| qual.clone());
            if !candidate_tables.contains(&resolved) {
                candidate_tables.push(resolved);
            }
        }
        self.lookup_with_lazy_tables(
            true,
            candidate_tables,
            CompletionResponse::Array(Vec::new()),
            cx,
            move |cat| cat.complete_with_context(qualifier, &prefix, &full_sql, &full_sql[..end]),
        )
    }

    fn is_completion_trigger(&self, _offset: usize, new_text: &str, _cx: &mut App) -> bool {
        new_text == "."
            || new_text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !new_text.is_empty()
    }
}

impl SqlLspCatalog {
    fn hover_word(&self, lower: &str) -> Option<Hover> {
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

impl HoverProvider for SqlLspProvider {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<Hover>>> {
        let Some(word) = word_at_offset(text, offset) else {
            return Task::ready(Ok(None));
        };
        let lower = word.to_lowercase();
        let full_sql = text.to_string();
        let (aliases, mut candidate_tables) = extract_sql_aliases(&full_sql);
        let resolved = aliases.get(&lower).cloned().unwrap_or_else(|| lower.clone());
        if !candidate_tables.contains(&resolved) {
            candidate_tables.push(resolved);
        }
        self.lookup_with_lazy_tables(true, candidate_tables, None, cx, move |cat| {
            cat.hover_word(&lower)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_search_preserves_catalog_order_and_refreshes_with_the_schema() {
        let group = |names: &[&str]| {
            Arc::new(BTreeMap::from([(
                "tables".into(),
                names
                    .iter()
                    .map(|&name| SchemaObject {
                        name: name.into(),
                        schema: "public".into(),
                        object_type: crate::adapter::SchemaObjectType::Table,
                        meta: String::new(),
                    })
                    .collect(),
            )]))
        };
        let mut cat = SqlLspCatalog::default();
        let update = |cat: &mut SqlLspCatalog, names: &[&str]| {
            cat.update_schema_objects(
                DbDriver::Postgres,
                "db".into(),
                "public".into(),
                vec![],
                vec![],
                group(names),
            );
        };
        update(&mut cat, &["FooFoo", "Bar", "Key", "FOO", "İx"]);
        assert_eq!(cat.matching_objects("").count(), 5);
        assert!(cat.object_names.get().is_none());
        let names = cat
            .matching_objects("oo")
            .map(|o| o.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["FooFoo", "FOO"]);
        assert!(cat.matching_objects("ob").next().is_none());
        assert_eq!(cat.object_named("foo").unwrap().name, "FOO");
        assert_eq!(cat.object_named("key").unwrap().name, "Key");
        assert_eq!(cat.object_named("i\u{307}x").unwrap().name, "İx");
        update(&mut cat, &["Replacement"]);
        assert!(cat.object_named("foo").is_none());
        assert_eq!(
            cat.matching_objects("place").next().unwrap().name,
            "Replacement"
        );
    }

    #[test]
    fn completion_and_hover_read_the_identifier_at_a_byte_offset() {
        let text = Rope::from("查询：`Orders`.ID 后缀");
        let end = "查询：`Orders`.ID".len();
        assert_eq!(
            extract_prefix_and_qualifier(&text, end),
            (Some("orders".into()), "id".into())
        );
        assert_eq!(word_at_offset(&text, end - 1).as_deref(), Some("ID"));
        assert_eq!(word_at_offset(&text, 1), None);
    }

    #[test]
    fn resolves_table_aliases_and_suggests_fk_join_on_conditions() {
        let mut cat = SqlLspCatalog::default();
        cat.update_table_columns(
            "users",
            vec![crate::adapter::ColumnDef {
                name: "id".into(),
                data_type: "int8".into(),
                is_pk: true,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: false,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            }]
            .into(),
        );
        cat.update_table_columns(
            "orders",
            vec![crate::adapter::ColumnDef {
                name: "user_id".into(),
                data_type: "int8".into(),
                is_pk: false,
                is_auto_increment: false,
                fk_table: Some("users".into()),
                fk_column: Some("id".into()),
                nullable: false,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            }]
            .into(),
        );
        let sql = "SELECT u. FROM users u JOIN orders o ON ";
        let CompletionResponse::Array(alias_items) =
            cat.complete_with_context(Some("u".into()), "", sql, "SELECT u.")
        else {
            panic!("expected array");
        };
        assert!(alias_items.iter().any(|i| i.label == "id"));

        let CompletionResponse::Array(on_items) =
            cat.complete_with_context(None, "", sql, sql)
        else {
            panic!("expected array");
        };
        assert!(on_items
            .iter()
            .any(|i| i.label == "o.user_id = u.id"));
    }

    #[test]
    fn missing_tables_detects_cold_tables_and_respects_cache() {
        let mut cat = SqlLspCatalog::default();
        let groups = Arc::new(BTreeMap::from([(
            "tables".into(),
            vec![
                SchemaObject {
                    name: "users".into(),
                    schema: "public".into(),
                    object_type: SchemaObjectType::Table,
                    meta: String::new(),
                },
                SchemaObject {
                    name: "orders".into(),
                    schema: "public".into(),
                    object_type: SchemaObjectType::Table,
                    meta: String::new(),
                },
            ],
        )]));
        cat.update_schema_objects(
            DbDriver::Postgres,
            "app".into(),
            "public".into(),
            vec![],
            vec![],
            groups,
        );
        let missing = cat.missing_tables_for_names(&["users".into(), "orders".into()]);
        assert_eq!(
            missing,
            vec![
                ("public".to_string(), "users".to_string()),
                ("public".to_string(), "orders".to_string())
            ]
        );
        cat.update_schema_table_columns("public", "users", Arc::from([]));
        let missing_after = cat.missing_tables_for_names(&["users".into(), "orders".into()]);
        assert_eq!(missing_after, vec![("public".to_string(), "orders".to_string())]);
    }
}
