use crate::adapter::TableDataQuery;
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::code_editor::{
    new_code_editor_state, render_code_editor_box, sync_json_editor, CodeEditorBoxOptions,
    CodeEditorOptions,
};
use crate::ui::icons::hgi;
use crate::ui::kit::{alert_banner, labeled_input};
use crate::ui::modals::dialog_button;
use crate::ui::sidebar::search_match_rank;
use crate::ui::state::{ActiveModal, RedisKeyItem, RedisKeyModalState, TableTabState};
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, Context, Focusable, Hsla, InteractiveElement,
    ParentElement, Styled, UniformListScrollHandle, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

fn redis_type_requires_json(key_type: &str) -> bool {
    matches!(key_type, "hash" | "list" | "set" | "zset")
}

pub(super) fn build_redis_save_commands(
    key: &str,
    key_type: &str,
    raw_value: &str,
    ttl_secs: Option<i64>,
    keep_ttl_if_empty: bool,
) -> Result<Vec<Vec<Value>>, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err(tr("键名不能为空", "Key name cannot be empty").into());
    }
    let mut cmds = Vec::new();
    match key_type {
        "string" => {
            if keep_ttl_if_empty && ttl_secs.is_none() {
                cmds.push(vec![
                    json!("SET"),
                    json!(key),
                    json!(raw_value),
                    json!("KEEPTTL"),
                ]);
            } else {
                cmds.push(vec![json!("SET"), json!(key), json!(raw_value)]);
            }
        }
        "hash" => {
            let parsed: Value = serde_json::from_str(raw_value.trim()).map_err(|e| {
                tf!(
                    "Hash 值需要 JSON 对象，如 {{\"field\":\"val\"}}：{e}",
                    "Hash value must be a JSON object, e.g. {{\"field\":\"val\"}}: {e}"
                )
            })?;
            let Value::Object(map) = parsed else {
                return Err(tr("Hash 值必须为 JSON 对象", "Hash value must be a JSON object").into());
            };
            if map.is_empty() {
                return Err(tr("Hash 至少需要一个字段", "Hash requires at least one field").into());
            }
            cmds.push(vec![json!("DEL"), json!(key)]);
            let mut argv = vec![json!("HSET"), json!(key)];
            for (k, v) in map {
                let val_str = match v {
                    Value::String(s) => s,
                    Value::Null => String::new(),
                    other => other.to_string(),
                };
                argv.push(json!(k));
                argv.push(json!(val_str));
            }
            cmds.push(argv);
        }
        "list" | "set" => {
            let parsed: Value = serde_json::from_str(raw_value.trim()).map_err(|e| {
                tf!(
                    "列表/集合需要 JSON 数组，如 [\"a\",\"b\"]：{e}",
                    "List/Set value must be a JSON array, e.g. [\"a\",\"b\"]: {e}"
                )
            })?;
            let Value::Array(items) = parsed else {
                return Err(
                    tr(
                        "列表/集合值必须为 JSON 数组",
                        "List/Set value must be a JSON array",
                    )
                    .into(),
                );
            };
            if items.is_empty() {
                return Err(tr("至少需要一个元素", "At least one element is required").into());
            }
            cmds.push(vec![json!("DEL"), json!(key)]);
            let op = if key_type == "list" { "RPUSH" } else { "SADD" };
            let mut argv = vec![json!(op), json!(key)];
            for item in items {
                let s = match item {
                    Value::String(s) => s,
                    Value::Null => String::new(),
                    other => other.to_string(),
                };
                argv.push(json!(s));
            }
            cmds.push(argv);
        }
        "zset" => {
            let parsed: Value = serde_json::from_str(raw_value.trim()).map_err(|e| {
                tf!(
                    "ZSet 需要二维数组 [[\"member\", score], ...]：{e}",
                    "ZSet value must be a 2D array [[\"member\", score], ...]: {e}"
                )
            })?;
            let Value::Array(items) = parsed else {
                return Err(tr("ZSet 值必须为 JSON 数组", "ZSet value must be a JSON array").into());
            };
            if items.is_empty() {
                return Err(tr("ZSet 至少需要一个成员", "ZSet requires at least one member").into());
            }
            cmds.push(vec![json!("DEL"), json!(key)]);
            let mut argv = vec![json!("ZADD"), json!(key)];
            for item in items {
                let Value::Array(pair) = item else {
                    return Err(
                        tr(
                            "ZSet 每项必须是 [\"member\", score]",
                            "Each ZSet entry must be [\"member\", score]",
                        )
                        .into(),
                    );
                };
                if pair.len() != 2 {
                    return Err(
                        tr(
                            "ZSet 每项必须是 [\"member\", score]",
                            "Each ZSet entry must be [\"member\", score]",
                        )
                        .into(),
                    );
                }
                let member = match &pair[0] {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                let score = pair[1]
                    .as_f64()
                    .or_else(|| pair[1].as_str().and_then(|s| s.parse::<f64>().ok()))
                    .ok_or_else(|| {
                        let raw_score = &pair[1];
                        tf!("ZSet 分数无效：{raw_score:?}", "Invalid ZSet score: {raw_score:?}")
                    })?;
                argv.push(json!(score));
                argv.push(json!(member));
            }
            cmds.push(argv);
        }
        other => {
            return Err(tf!(
                "暂不支持编辑 {other} 类型的键",
                "Editing keys of type '{other}' is not supported"
            ));
        }
    }

    if let Some(ttl) = ttl_secs {
        if ttl > 0 {
            cmds.push(vec![json!("EXPIRE"), json!(key), json!(ttl)]);
        } else {
            cmds.push(vec![json!("PERSIST"), json!(key)]);
        }
    }
    Ok(cmds)
}

fn format_loaded_redis_value(key_type: &str, raw_json_result: &str) -> String {
    let Ok(val) = serde_json::from_str::<Value>(raw_json_result) else {
        return raw_json_result.to_string();
    };
    match key_type {
        "string" => match val {
            Value::String(s) => s,
            Value::Null => String::new(),
            other => other.to_string(),
        },
        "hash" => {
            if let Value::Array(items) = val {
                let mut map = serde_json::Map::new();
                // HGETALL in RESP2/3 may come as flat [k, v, ...] or [[k, v], ...]
                if items.first().is_some_and(Value::is_array) {
                    for pair in items {
                        if let Value::Array(kv) = pair {
                            if kv.len() >= 2 {
                                let k = kv[0].as_str().map(str::to_string).unwrap_or_else(|| kv[0].to_string());
                                map.insert(k, kv[1].clone());
                            }
                        }
                    }
                } else {
                    for chunk in items.chunks(2) {
                        if chunk.len() == 2 {
                            let k = chunk[0]
                                .as_str()
                                .map(str::to_string)
                                .unwrap_or_else(|| chunk[0].to_string());
                            map.insert(k, chunk[1].clone());
                        }
                    }
                }
                return serde_json::to_string_pretty(&Value::Object(map))
                    .unwrap_or_else(|_| "{}".into());
            }
            serde_json::to_string_pretty(&val).unwrap_or_else(|_| raw_json_result.to_string())
        }
        "zset" => {
            if let Value::Array(items) = val {
                let pairs: Vec<Value> = if items.first().is_some_and(Value::is_array) {
                    items
                } else {
                    items
                        .chunks(2)
                        .filter(|c| c.len() == 2)
                        .map(|c| {
                            let score = c[1]
                                .as_str()
                                .and_then(|s| s.parse::<f64>().ok())
                                .map(|n| json!(n))
                                .unwrap_or_else(|| c[1].clone());
                            json!([c[0], score])
                        })
                        .collect()
                };
                return serde_json::to_string_pretty(&Value::Array(pairs))
                    .unwrap_or_else(|_| "[]".into());
            }
            serde_json::to_string_pretty(&val).unwrap_or_else(|_| raw_json_result.to_string())
        }
        _ => serde_json::to_string_pretty(&val).unwrap_or_else(|_| raw_json_result.to_string()),
    }
}


mod browser_ops;
mod detail;
mod helpers;
mod modal;
mod sidebar;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
use helpers::*;
