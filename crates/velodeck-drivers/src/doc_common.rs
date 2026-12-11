use crate::*;
use velodeck_core::i18n::tr;
use velodeck_core::tf;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Shared helpers for document/key-value/search/graph/wide-column native adapters
/// and read-only SQL checks.
pub(crate) fn json_document_structure(schema: &str, table: &str) -> TableStructure {
    TableStructure {
        schema: schema.to_string(),
        table: table.to_string(),
        columns: vec![ColumnDef {
            name: "document".to_string(),
            data_type: "JSON".to_string(),
            is_pk: false,
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable: true,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        }]
        .into(),
        indexes: Vec::new(),
        constraints: Vec::new(),
        ddl: String::new(),
    }
}

pub(crate) fn single_group_objects(
    schema: &str,
    group_label: &str,
    names: Vec<(String, String)>,
) -> SchemaObjects {
    let mut groups = BTreeMap::new();
    let items: Vec<SchemaObject> = names
        .into_iter()
        .map(|(name, meta)| SchemaObject {
            object_type: SchemaObjectType::Table,
            name,
            meta,
            schema: schema.to_string(),
        })
        .collect();
    if !items.is_empty() {
        groups.insert(group_label.to_string(), items);
    }
    SchemaObjects {
        schemas: vec![schema.to_string()],
        groups,
    }
}

pub(crate) struct DocQuerySpec {
    pub collection: String,
    pub filter: Map<String, Value>,
    pub limit: usize,
    pub offset: usize,
    pub sort_col: Option<String>,
    pub sort_asc: bool,
}

pub(crate) fn parse_doc_query_spec(text: &str) -> AdapterResult<DocQuerySpec> {
    let spec: Value = serde_json::from_str(text)
        .map_err(|e| AdapterError::Query(tf!("JSON 解析失败：{e}", "Failed to parse JSON: {e}")))?;
    let obj = spec.as_object().ok_or_else(|| {
        AdapterError::Query(
            tr(
                r#"需要 JSON 对象，例如 {"collection":"items","limit":100}"#,
                r#"JSON object required, e.g. {"collection":"items","limit":100}"#,
            )
            .to_string(),
        )
    })?;
    const ALLOWED: &[&str] = &[
        "collection",
        "filter",
        "limit",
        "offset",
        "sort",
        "descending",
    ];
    for key in obj.keys() {
        if !ALLOWED.contains(&key.as_str()) {
            return Err(AdapterError::Query(
                tr(
                    "查询可用字段为 collection、filter、limit、offset、sort、descending",
                    "Allowed query fields: collection, filter, limit, offset, sort, descending",
                )
                .to_string(),
            ));
        }
    }
    let collection = obj
        .get("collection")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            AdapterError::Query(tr("缺少 collection 字段", "Missing 'collection' field").to_string())
        })?
        .to_string();
    let filter = match obj.get("filter") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(map)) => map.clone(),
        Some(_) => {
            return Err(AdapterError::Query(
                tr("filter 字段需要 JSON 对象", "'filter' field must be a JSON object").to_string(),
            ))
        }
    };
    let limit = obj
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(100)
        .clamp(1, 5000) as usize;
    let offset = obj.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let sort_col = obj
        .get("sort")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    if sort_col.as_deref() == Some("document") {
        return Err(AdapterError::Query(
            tr(
                "请在 JSON 查询中指定具体排序字段",
                "Please specify a concrete sort field in the JSON query",
            )
            .to_string(),
        ));
    }
    let sort_asc = !obj
        .get("descending")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Ok(DocQuerySpec {
        collection,
        filter,
        limit,
        offset,
        sort_col,
        sort_asc,
    })
}

pub(crate) fn parse_where_json(where_clause: Option<&str>) -> AdapterResult<Map<String, Value>> {
    let Some(raw) = where_clause.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(Map::new());
    };
    let val: Value = serde_json::from_str(raw).map_err(|e| {
        AdapterError::Query(tf!(
            "筛选条件需要 JSON 对象：{e}",
            "Filter must be a JSON object: {e}"
        ))
    })?;
    val.as_object().cloned().ok_or_else(|| {
        AdapterError::Query(
            tr("筛选条件需要 JSON 对象", "Filter must be a JSON object").to_string(),
        )
    })
}

pub(crate) fn build_doc_page(
    mut docs: Vec<String>,
    limit: usize,
    offset: usize,
    elapsed_ms: f64,
) -> TablePage {
    let has_more = docs.len() > limit;
    docs.truncate(limit);
    let total_estimate = if has_more {
        0
    } else {
        (offset + docs.len()) as i64
    };
    let mut rows = RowStore::with_capacity(docs.len(), 1, docs.iter().map(String::len).sum());
    for d in docs {
        rows.push_row_iter([Some(d)]);
    }
    TablePage {
        rows,
        has_more,
        total_estimate,
        elapsed_ms,
    }
}

pub(crate) fn build_doc_query_result(docs: Vec<String>, elapsed_ms: f64) -> QueryResult {
    let count = docs.len() as u64;
    let mut rows = RowStore::with_capacity(docs.len(), 1, docs.iter().map(String::len).sum());
    for d in docs {
        rows.push_row_iter([Some(d)]);
    }
    QueryResult {
        columns: vec!["document".to_string()],
        column_types: vec!["JSON".to_string()],
        rows,
        affected_rows: count,
        elapsed_ms,
        message: tf!(
            "✓ 返回 {count} 条记录 ({elapsed_ms:.1} ms)",
            "✓ Returned {count} records ({elapsed_ms:.1} ms)"
        ),
    }
}

/// Checks whether a SQL query is read-only. Blocks writes/DDL when `read_only` is true.
pub(crate) fn ensure_read_only_sql(sql: &str, read_only: bool) -> AdapterResult<()> {
    if !read_only {
        return Ok(());
    }
    let stripped = strip_leading_sql_comments(sql);
    let first_word = stripped
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    let allowed = matches!(
        first_word.as_str(),
        "SELECT" | "WITH" | "SHOW" | "DESCRIBE" | "DESC" | "EXPLAIN" | "VALUES" | "TABLE"
    );
    if !allowed {
        return Err(AdapterError::ReadOnlyViolation);
    }
    // Also reject multi-statement batches in read-only mode.
    if has_multiple_statements(stripped) {
        return Err(AdapterError::ReadOnlyViolation);
    }
    Ok(())
}

pub(crate) fn is_select_like_sql(sql: &str) -> bool {
    let stripped = strip_leading_sql_comments(sql);
    let first_word = stripped
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    matches!(
        first_word.as_str(),
        "SELECT" | "WITH" | "SHOW" | "DESCRIBE" | "DESC" | "EXPLAIN" | "VALUES" | "TABLE" | "EXISTS"
    )
}

fn strip_leading_sql_comments(mut sql: &str) -> &str {
    loop {
        sql = sql.trim_start();
        if let Some(rest) = sql.strip_prefix("--") {
            sql = rest.split_once('\n').map_or("", |(_, tail)| tail);
        } else if let Some(rest) = sql.strip_prefix("/*") {
            sql = rest.split_once("*/").map_or("", |(_, tail)| tail);
        } else {
            return sql;
        }
    }
}

fn has_multiple_statements(sql: &str) -> bool {
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = sql.chars().peekable();
    let mut found_semi = false;
    while let Some(c) = chars.next() {
        if found_semi {
            if !c.is_whitespace() {
                return true;
            }
            continue;
        }
        match c {
            '\'' if !in_double => {
                if in_single && chars.peek() == Some(&'\'') {
                    chars.next();
                } else {
                    in_single = !in_single;
                }
            }
            '"' if !in_single => {
                if in_double && chars.peek() == Some(&'"') {
                    chars.next();
                } else {
                    in_double = !in_double;
                }
            }
            ';' if !in_single && !in_double => {
                found_semi = true;
            }
            _ => {}
        }
    }
    false
}

pub(crate) fn json_value_to_cell(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::Array(_) | Value::Object(_) => Some(v.to_string()),
    }
}

pub(crate) fn require_driver_uri(config: &ConnectionConfig) -> AdapterResult<&str> {
    config
        .driver_uri
        .as_deref()
        .filter(|u| !u.trim().is_empty())
        .ok_or_else(|| {
            AdapterError::InvalidConfig(
                tr("请输入连接 URI", "Please enter a connection URI").into(),
            )
        })
}
