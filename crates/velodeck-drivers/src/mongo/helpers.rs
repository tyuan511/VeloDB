use super::*;

pub(super) fn infer_bson_type(val: &Value) -> &'static str {
    match val {
        Value::Null => "Null",
        Value::Bool(_) => "Boolean",
        Value::Number(_) => "Number",
        Value::String(_) => "String",
        Value::Array(_) => "Array",
        Value::Object(map) => {
            if map.contains_key("$oid") {
                "ObjectId"
            } else if map.contains_key("$date") {
                "Date"
            } else if map.contains_key("$numberDecimal") || map.contains_key("$numberLong") {
                "Number"
            } else {
                "JSON"
            }
        }
    }
}

pub(super) fn format_mongo_cell(val: &Value) -> Option<String> {
    match val {
        Value::Null => None,
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) => Some(s.clone()),
        Value::Object(map) => {
            if let Some(oid) = map.get("$oid").and_then(Value::as_str) {
                return Some(oid.to_string());
            }
            if let Some(date) = map.get("$date") {
                if let Some(s) = date.as_str() {
                    return Some(s.to_string());
                }
                if let Some(ms) = date
                    .get("$numberLong")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<i64>().ok())
                {
                    if let Some(dt) = chrono::DateTime::from_timestamp_millis(ms) {
                        return Some(dt.to_rfc3339());
                    }
                }
            }
            if let Some(dec) = map
                .get("$numberDecimal")
                .or_else(|| map.get("$numberLong"))
                .and_then(Value::as_str)
            {
                return Some(dec.to_string());
            }
            Some(serde_json::to_string(val).unwrap_or_else(|_| val.to_string()))
        }
        Value::Array(_) => Some(serde_json::to_string(val).unwrap_or_else(|_| val.to_string())),
    }
}

pub(super) fn infer_mongo_columns_values(docs: &[Value]) -> Vec<(String, String)> {
    let mut field_order: Vec<String> = Vec::new();
    let mut field_types: std::collections::HashMap<String, &'static str> =
        std::collections::HashMap::new();
    for val in docs {
        if let Some(map) = val.as_object() {
            for (k, v) in map {
                if !field_types.contains_key(k) {
                    field_order.push(k.clone());
                    field_types.insert(k.clone(), infer_bson_type(v));
                } else if field_types.get(k.as_str()).copied() == Some("Null") && !v.is_null() {
                    field_types.insert(k.clone(), infer_bson_type(v));
                }
            }
        }
    }
    // Always put `_id` first
    if let Some(pos) = field_order.iter().position(|f| f == "_id") {
        let id_col = field_order.remove(pos);
        field_order.insert(0, id_col);
    }
    field_order
        .into_iter()
        .map(|name| {
            let data_type = field_types
                .get(name.as_str())
                .copied()
                .unwrap_or("String")
                .to_string();
            (name, data_type)
        })
        .collect()
}

pub(super) fn project_mongo_values<'a>(
    docs: &[Value],
    col_names: impl Iterator<Item = &'a str> + Clone,
) -> RowStore {
    let mut store = RowStore::with_capacity(docs.len(), 8, docs.len().saturating_mul(64));
    for val in docs {
        let map = val.as_object();
        store.push_row_iter(
            col_names
                .clone()
                .map(|col_name| map.and_then(|m| m.get(col_name)).and_then(format_mongo_cell)),
        );
    }
    store
}

pub(super) fn build_mongo_query_result_values(docs: &[Value], elapsed_ms: f64) -> QueryResult {
    let inferred = infer_mongo_columns_values(docs);
    if inferred.is_empty() {
        let raw_docs = docs
            .iter()
            .map(|v| serde_json::to_string(v).unwrap_or_else(|_| v.to_string()))
            .collect();
        return crate::doc_common::build_doc_query_result(raw_docs, elapsed_ms);
    }
    let columns: Vec<String> = inferred.iter().map(|(n, _)| n.clone()).collect();
    let column_types: Vec<String> = inferred.into_iter().map(|(_, t)| t).collect();
    let rows = project_mongo_values(docs, columns.iter().map(String::as_str));
    let count = rows.len() as u64;
    QueryResult {
        columns,
        column_types,
        rows,
        affected_rows: count,
        elapsed_ms,
        message: tf!(
            "✓ 返回 {count} 条记录 ({elapsed_ms:.1} ms)",
            "✓ Returned {count} records ({elapsed_ms:.1} ms)"
        ),
    }
}

#[cfg(test)]
pub(super) fn build_mongo_query_result(docs: &[String], elapsed_ms: f64) -> QueryResult {
    let parsed: Vec<Value> = docs
        .iter()
        .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
        .collect();
    build_mongo_query_result_values(&parsed, elapsed_ms)
}

pub(super) fn parse_mongo_id_bson(raw: &Value) -> Bson {
    match raw {
        Value::String(s) => {
            if let Ok(oid) = mongodb::bson::oid::ObjectId::parse_str(s.trim()) {
                Bson::ObjectId(oid)
            } else {
                Bson::String(s.clone())
            }
        }
        Value::Object(map) => {
            if let Some(oid_str) = map.get("$oid").and_then(Value::as_str) {
                if let Ok(oid) = mongodb::bson::oid::ObjectId::parse_str(oid_str.trim()) {
                    return Bson::ObjectId(oid);
                }
            }
            mongodb::bson::to_bson(raw).unwrap_or(Bson::Null)
        }
        other => mongodb::bson::to_bson(other).unwrap_or(Bson::Null),
    }
}
