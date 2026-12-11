use velodeck_core::tf;
use anyhow::{bail, Result};
use plist::{Dictionary, Value};

pub(super) fn text<'a>(fields: &'a Dictionary, key: &str) -> &'a str {
    fields
        .get(key)
        .and_then(Value::as_string)
        .unwrap_or_default()
}

pub(super) fn enabled(fields: &Dictionary, key: &str) -> bool {
    fields.get(key).is_some_and(|value| {
        value.as_boolean() == Some(true)
            || value.as_signed_integer().is_some_and(|i| i != 0)
            || value
                .as_string()
                .is_some_and(|s| s.eq_ignore_ascii_case("true") || s == "1")
    })
}

pub(super) fn scalar(fields: &Dictionary, key: &str) -> Result<String> {
    match fields.get(key) {
        None => Ok(String::new()),
        Some(Value::Integer(value)) => Ok(value.to_string()),
        Some(Value::String(value)) => Ok(value.to_owned()),
        _ => bail!(tf!("{key} 设置格式无效", "Invalid format for setting {key}")),
    }
}
