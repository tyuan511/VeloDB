use crate::*;
use futures_util::TryStreamExt;
use std::time::Instant;
use tokio_postgres::types::{FromSql, FromSqlOwned, Kind, ToSql, Type};
use tokio_postgres::{Column, Row};

pub(super) fn query_error(error: tokio_postgres::Error) -> AdapterError {
    let message = match error.as_db_error() {
        Some(db) => format!("[{}] {db}", db.code().code()),
        None => error.to_string(),
    };
    AdapterError::Query(message)
}

pub(super) async fn query_rows(client: &tokio_postgres::Client, sql: &str, start: Instant) -> AdapterResult<QueryResult> {
    let statement = client.prepare(sql).await.map_err(query_error)?;
    let columns = statement.columns().iter().map(|c| c.name().to_owned()).collect();
    let column_types = statement
        .columns()
        .iter()
        .map(|c| c.type_().name().to_owned())
        .collect();
    let decoders = column_decoders(statement.columns());
    let mut rows = RowStore::with_capacity(64, decoders.len(), 4096);
    let stream = client
        .query_raw(&statement, std::iter::empty::<&(dyn ToSql + Sync)>())
        .await
        .map_err(query_error)?;
    let mut stream = std::pin::pin!(stream);
    while let Some(row) = stream.try_next().await.map_err(query_error)? {
        rows.push_row(pg_row_values(&row, &decoders));
    }
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
    let count = rows.len() as u64;
    Ok(QueryResult {
        columns,
        column_types,
        rows,
        affected_rows: count,
        elapsed_ms,
        message: format!("✓ Query returned {count} rows in {elapsed_ms:.1} ms."),
    })
}

fn format_bytea(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(2 + 2 * bytes.len());
    text.push_str("\\x");
    for &byte in bytes {
        text.push(HEX[(byte >> 4) as usize] as char);
        text.push(HEX[(byte & 0xf) as usize] as char);
    }
    text
}

type CellDecoder = fn(&Row, usize) -> Option<String>;

fn display_cell<T: FromSqlOwned + std::fmt::Display>(row: &Row, index: usize) -> Option<String> {
    row.try_get::<_, Option<T>>(index)
        .ok()
        .flatten()
        .map(|v| v.to_string())
}

// PostgreSQL sends an enum's UTF-8 label in binary results as well.
struct EnumLabel(String);

impl<'a> FromSql<'a> for EnumLabel {
    fn accepts(ty: &Type) -> bool {
        matches!(ty.kind(), Kind::Enum(_))
    }

    fn from_sql(_: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn std::error::Error + Sync + Send>> {
        Ok(Self(std::str::from_utf8(raw)?.to_owned()))
    }
}

/// Zero-parse PostgreSQL JSON/JSONB decoder: reads raw UTF-8 directly instead of
/// deserializing into a full `serde_json::Value` DOM tree and re-serializing it.
struct RawJson(String);

impl<'a> FromSql<'a> for RawJson {
    fn accepts(ty: &Type) -> bool {
        matches!(*ty, Type::JSON | Type::JSONB)
    }

    fn from_sql(
        ty: &Type,
        raw: &'a [u8],
    ) -> Result<Self, Box<dyn std::error::Error + Sync + Send>> {
        let bytes = if *ty == Type::JSONB {
            if raw.first() != Some(&1) {
                return Err("unsupported JSONB format version".into());
            }
            &raw[1..]
        } else {
            raw
        };
        Ok(Self(std::str::from_utf8(bytes)?.to_owned()))
    }
}

fn cell_decoder(ty: &Type) -> CellDecoder {
    match *ty {
        Type::BOOL => display_cell::<bool>,
        Type::INT2 => display_cell::<i16>,
        Type::INT4 => display_cell::<i32>,
        Type::INT8 => display_cell::<i64>,
        Type::OID => display_cell::<u32>,
        Type::FLOAT4 => display_cell::<f32>,
        Type::FLOAT8 => display_cell::<f64>,
        Type::UUID => display_cell::<uuid::Uuid>,
        Type::JSON | Type::JSONB => |r, i| r.try_get::<_, Option<RawJson>>(i).ok().flatten().map(|v| v.0),
        Type::DATE => display_cell::<chrono::NaiveDate>,
        Type::TIMESTAMPTZ => |r, i| {
            r.try_get::<_, Option<chrono::DateTime<chrono::Utc>>>(i)
                .ok()
                .flatten()
                .map(|v| v.format("%Y-%m-%d %H:%M:%S+00").to_string())
        },
        Type::TIMESTAMP => |r, i| {
            r.try_get::<_, Option<chrono::NaiveDateTime>>(i)
                .ok()
                .flatten()
                .map(|v| v.format("%Y-%m-%d %H:%M:%S").to_string())
        },
        Type::BYTEA => |r, i| {
            r.try_get::<_, Option<&[u8]>>(i)
                .ok()
                .flatten()
                .map(format_bytea)
        },
        _ if <String as FromSql>::accepts(ty) => |r, i| r.try_get::<_, Option<String>>(i).ok().flatten(),
        _ if EnumLabel::accepts(ty) => |r, i| {
            r.try_get::<_, Option<EnumLabel>>(i)
                .ok()
                .flatten()
                .map(|v| v.0)
        },
        _ if <Vec<String> as FromSql>::accepts(ty) => |r, i| {
            r.try_get::<_, Option<Vec<String>>>(i)
                .ok()
                .flatten()
                .map(|v| format!("{{{}}}", v.join(",")))
        },
        _ => |_, _| None,
    }
}

pub(super) fn column_decoders(columns: &[Column]) -> Vec<CellDecoder> {
    columns.iter().map(|c| cell_decoder(c.type_())).collect()
}

pub(super) fn pg_row_values(row: &Row, decoders: &[CellDecoder]) -> Vec<Option<String>> {
    decoders
        .iter()
        .enumerate()
        .map(|(i, decode)| decode(row, i))
        .collect()
}

pub(super) fn format_compact_count(n: f64) -> String {
    if n < 0.0 {
        return "0".to_string();
    }
    if n >= 1_000_000.0 {
        format!("{:.1}M", n / 1_000_000.0)
    } else if n >= 1_000.0 {
        format!("{:.1}k", n / 1_000.0)
    } else {
        format!("{}", n as i64)
    }
}

pub(super) fn parse_explain_node(
    node: &serde_json::Value,
    depth: usize,
    total_time: f64,
    out: &mut Vec<ExplainNode>,
    warnings: &mut usize,
) {
    let op = node
        .get("Node Type")
        .and_then(|v| v.as_str())
        .unwrap_or("Node")
        .to_string();
    let rel = node.get("Relation Name").and_then(|v| v.as_str());
    let index_name = node.get("Index Name").and_then(|v| v.as_str());
    let actual_rows = node.get("Actual Rows").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let actual_total_ms = node
        .get("Actual Total Time")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let pct = if total_time > 0.0 {
        ((actual_total_ms / total_time) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };

    let is_warn = op == "Seq Scan" && actual_rows >= 1000.0;
    if is_warn {
        *warnings += 1;
    }

    let mut detail_parts = Vec::new();
    if let Some(r) = rel {
        detail_parts.push(format!("on {r}"));
    }
    if let Some(idx) = index_name {
        detail_parts.push(format!("using {idx}"));
    }
    if let Some(cond) = node.get("Filter").and_then(|v| v.as_str()) {
        detail_parts.push(format!("Filter: {cond}"));
    }
    if is_warn {
        if let Some(r) = rel {
            detail_parts.push(format!("(Suggest index on {r})"));
        }
    }

    out.push(ExplainNode {
        depth,
        operation: op,
        detail: detail_parts.join(" "),
        actual_rows: format!("{}", actual_rows as i64),
        time_pct: pct,
        time_ms: format!("{actual_total_ms:.2} ms"),
        is_warn,
    });

    if let Some(plans) = node.get("Plans").and_then(|v| v.as_array()) {
        for child in plans {
            parse_explain_node(child, depth + 1, total_time, out, warnings);
        }
    }
}
