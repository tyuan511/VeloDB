use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TimestampPreview {
    pub(super) utc: String,
    pub(super) local: String,
    pub(super) relative: String,
    pub(super) unix_secs: i64,
    pub(super) is_unix_millis: bool,
    pub(super) is_unix_secs: bool,
}

pub(super) fn is_datetime_col_type(col_type: &str) -> bool {
    let lower = col_type.trim().to_ascii_lowercase();
    lower.contains("timestamp") || lower.contains("datetime") || lower == "date"
}

fn format_relative_time(target: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let diff = now.signed_duration_since(target);
    let secs = diff.num_seconds();
    let abs = secs.unsigned_abs();
    if is_en() {
        if abs < 5 {
            return "just now".into();
        }
        let (n, unit) = if abs < 60 {
            (abs, "s")
        } else if abs < 3600 {
            (abs / 60, "m")
        } else if abs < 86_400 {
            (abs / 3600, "h")
        } else if abs < 86_400 * 30 {
            (abs / 86_400, "d")
        } else if abs < 86_400 * 365 {
            (abs / (86_400 * 30), "mo")
        } else {
            (abs / (86_400 * 365), "y")
        };
        return if secs >= 0 {
            format!("{n}{unit} ago")
        } else {
            format!("in {n}{unit}")
        };
    }
    let suffix = if secs >= 0 { "前" } else { "后" };
    if abs < 5 {
        "刚刚".into()
    } else if abs < 60 {
        format!("{abs} 秒{suffix}")
    } else if abs < 3600 {
        format!("{} 分钟{suffix}", abs / 60)
    } else if abs < 86_400 {
        format!("{} 小时{suffix}", abs / 3600)
    } else if abs < 86_400 * 30 {
        format!("{} 天{suffix}", abs / 86_400)
    } else if abs < 86_400 * 365 {
        format!("{} 个月{suffix}", abs / (86_400 * 30))
    } else {
        format!("{} 年{suffix}", abs / (86_400 * 365))
    }
}

pub(super) fn parse_timestamp_preview_at(
    col_type: &str,
    raw: &str,
    now: DateTime<Utc>,
) -> Option<TimestampPreview> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Unix seconds (10 digits, 1970-01-02..2100-01-01) or millis (13 digits)
    if trimmed.bytes().all(|b| b.is_ascii_digit()) {
        if trimmed.len() == 10 {
            let secs: i64 = trimmed.parse().ok()?;
            if (86_400..=4_102_444_800).contains(&secs) {
                let dt = Utc.timestamp_opt(secs, 0).single()?;
                let local = dt.with_timezone(&Local);
                return Some(TimestampPreview {
                    utc: dt.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
                    local: local.format("%Y-%m-%d %H:%M:%S %:z").to_string(),
                    relative: format_relative_time(dt, now),
                    unix_secs: secs,
                    is_unix_millis: false,
                    is_unix_secs: true,
                });
            }
        } else if trimmed.len() == 13 {
            let ms: i64 = trimmed.parse().ok()?;
            let secs = ms / 1000;
            if (86_400..=4_102_444_800).contains(&secs) {
                let dt = Utc.timestamp_millis_opt(ms).single()?;
                let local = dt.with_timezone(&Local);
                return Some(TimestampPreview {
                    utc: dt.format("%Y-%m-%d %H:%M:%S%.3f UTC").to_string(),
                    local: local.format("%Y-%m-%d %H:%M:%S%.3f %:z").to_string(),
                    relative: format_relative_time(dt, now),
                    unix_secs: secs,
                    is_unix_millis: true,
                    is_unix_secs: false,
                });
            }
        }
        return None;
    }

    // 2. RFC 3339 / ISO-8601 with timezone offset or Z
    if let Ok(fixed) = DateTime::parse_from_rfc3339(trimmed) {
        let dt = fixed.with_timezone(&Utc);
        let local = dt.with_timezone(&Local);
        return Some(TimestampPreview {
            utc: dt.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
            local: local.format("%Y-%m-%d %H:%M:%S %:z").to_string(),
            relative: format_relative_time(dt, now),
            unix_secs: dt.timestamp(),
            is_unix_millis: false,
            is_unix_secs: false,
        });
    }

    // 3. Database formatted timestamps with offset (e.g. `2026-12-04 13:53:27+08:00` or `+08`)
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f%:z",
        "%Y-%m-%d %H:%M:%S%:z",
        "%Y-%m-%d %H:%M:%S%.f%#z",
        "%Y-%m-%d %H:%M:%S%#z",
        "%Y-%m-%dT%H:%M:%S%.f%:z",
        "%Y-%m-%dT%H:%M:%S%:z",
    ] {
        if let Ok(fixed) = DateTime::parse_from_str(trimmed, fmt) {
            let dt = fixed.with_timezone(&Utc);
            let local = dt.with_timezone(&Local);
            return Some(TimestampPreview {
                utc: dt.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
                local: local.format("%Y-%m-%d %H:%M:%S %:z").to_string(),
                relative: format_relative_time(dt, now),
                unix_secs: dt.timestamp(),
                is_unix_millis: false,
                is_unix_secs: false,
            });
        }
    }

    // 4. Naive datetime strings (assumed UTC for display conversion if datetime column or full timestamp)
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(trimmed, fmt) {
            let dt = Utc.from_utc_datetime(&naive);
            let local = dt.with_timezone(&Local);
            return Some(TimestampPreview {
                utc: dt.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
                local: local.format("%Y-%m-%d %H:%M:%S %:z").to_string(),
                relative: format_relative_time(dt, now),
                unix_secs: dt.timestamp(),
                is_unix_millis: false,
                is_unix_secs: false,
            });
        }
    }

    let _ = is_datetime_col_type(col_type);
    None
}

pub(super) fn format_now_for_cell(col_type: &str, preview: Option<&TimestampPreview>) -> String {
    let now = Utc::now();
    if let Some(p) = preview {
        if p.is_unix_millis {
            return now.timestamp_millis().to_string();
        }
        if p.is_unix_secs {
            return now.timestamp().to_string();
        }
    }
    let lower = col_type.trim().to_ascii_lowercase();
    if lower == "date" {
        Local::now().format("%Y-%m-%d").to_string()
    } else if lower.contains("timestamptz") || lower.contains("with time zone") {
        now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    } else {
        Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
    }
}

pub(super) fn is_json_col_type(col_type: &str) -> bool {
    let dt = col_type.trim();
    dt.eq_ignore_ascii_case("json") || dt.eq_ignore_ascii_case("jsonb")
}

pub(super) fn is_compact_scalar_col_type(col_type: &str) -> bool {
    let base = col_type
        .trim()
        .split(['(', ' '])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        base.as_str(),
        "tinyint"
            | "smallint"
            | "mediumint"
            | "int"
            | "integer"
            | "bigint"
            | "int2"
            | "int4"
            | "int8"
            | "float"
            | "float4"
            | "float8"
            | "double"
            | "real"
            | "decimal"
            | "numeric"
            | "number"
            | "money"
            | "smallmoney"
            | "serial"
            | "bigserial"
            | "smallserial"
            | "bit"
            | "bool"
            | "boolean"
            | "date"
            | "time"
            | "timetz"
            | "datetime"
            | "datetime2"
            | "smalldatetime"
            | "datetimeoffset"
            | "timestamp"
            | "timestamptz"
            | "year"
            | "interval"
            | "uuid"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct InspectorToolbarCapabilities {
    pub(super) show_json_controls: bool,
    pub(super) show_wrap_toggle: bool,
}

pub(super) fn inspector_toolbar_capabilities(
    col_type: &str,
    content: &InspectorContentState,
) -> InspectorToolbarCapabilities {
    let show_json_controls = is_json_col_type(col_type)
        || matches!(
            content,
            InspectorContentState::ValidJson { .. } | InspectorContentState::InvalidJson { .. }
        );
    let is_short_single_line = match content {
        InspectorContentState::Null => true,
        InspectorContentState::PlainText { chars, lines } => *lines <= 1 && *chars <= 64,
        InspectorContentState::ValidJson { .. } | InspectorContentState::InvalidJson { .. } => {
            false
        }
    };
    let show_wrap_toggle =
        show_json_controls || !(is_compact_scalar_col_type(col_type) && is_short_single_line);
    InspectorToolbarCapabilities {
        show_json_controls,
        show_wrap_toggle,
    }
}

#[derive(Debug)]
pub(super) enum InspectorContentState {
    Null,
    ValidJson {
        value: Rc<Value>,
        summary: String,
        byte_len: usize,
    },
    InvalidJson {
        line: usize,
        col: usize,
        message: String,
        byte_len: usize,
    },
    PlainText {
        chars: usize,
        lines: usize,
    },
}

fn json_value_summary(val: &serde_json::Value) -> String {
    match val {
        serde_json::Value::Object(map) => format!("Object · {} keys", map.len()),
        serde_json::Value::Array(arr) => format!("Array · {} items", arr.len()),
        serde_json::Value::String(s) => format!("String · {} chars", s.chars().count()),
        serde_json::Value::Number(_) => "Number".to_string(),
        serde_json::Value::Bool(_) => "Boolean".to_string(),
        serde_json::Value::Null => "null".to_string(),
    }
}

pub(super) fn analyze_inspector_content(raw: &str, is_json_col: bool) -> InspectorContentState {
    if (is_json_col || looks_like_json(raw)) && !raw.trim().is_empty() {
        match serde_json::from_str::<serde_json::Value>(raw) {
            Ok(value) => InspectorContentState::ValidJson {
                summary: json_value_summary(&value),
                value: Rc::new(value),
                byte_len: raw.len(),
            },
            Err(err) => InspectorContentState::InvalidJson {
                line: err.line(),
                col: err.column(),
                message: err.to_string(),
                byte_len: raw.len(),
            },
        }
    } else {
        InspectorContentState::PlainText {
            chars: raw.chars().count(),
            lines: raw.lines().count().max(1),
        }
    }
}

pub(super) fn format_byte_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    }
}

pub(super) struct InspectorSnapshot {
    pub(super) text: Rope,
    pub(super) json_column: bool,
    pub(super) is_null: bool,
    pub(super) content: InspectorContentState,
    pub(super) modified: RefCell<Option<(Option<Box<str>>, bool)>>,
}

#[derive(Default)]
pub(in crate::ui) struct InspectorCache(pub(super) RefCell<Option<Rc<InspectorSnapshot>>>);

impl InspectorCache {
    pub(super) fn snapshot(&self, text: &Rope, json_column: bool, is_null: bool) -> Rc<InspectorSnapshot> {
        let mut cache = self.0.borrow_mut();
        if let Some(s) = cache.as_ref() {
            if ropey::extra::esoterica::ropes_are_instances(&s.text, text)
                && s.json_column == json_column
                && s.is_null == is_null
            {
                return Rc::clone(s);
            }
        }
        let content = if is_null {
            InspectorContentState::Null
        } else {
            analyze_inspector_content(&text.to_string(), json_column)
        };
        let snapshot = Rc::new(InspectorSnapshot {
            text: text.clone(),
            json_column,
            is_null,
            content,
            modified: Default::default(),
        });
        *cache = Some(Rc::clone(&snapshot));
        snapshot
    }
}

impl InspectorSnapshot {
    pub(super) fn is_modified(&self, original: Option<&str>) -> bool {
        let mut memo = self.modified.borrow_mut();
        if let Some((previous, modified)) = memo.as_ref() {
            if previous.as_deref() == original {
                return *modified;
            }
        }
        let modified = match original {
            None => !self.is_null,
            Some(_) if self.is_null => true,
            Some(s) if self.text == s => false,
            Some(s) => match &self.content {
                InspectorContentState::ValidJson { value, .. }
                    if value.is_object() || value.is_array() =>
                {
                    serde_json::from_str::<Value>(s).ok().as_ref() != Some(value.as_ref())
                }
                _ => true,
            },
        };
        *memo = Some((original.map(Box::from), modified));
        modified
    }
}

pub(super) struct JsonTreeRow {
    pub(super) path: String,
    pub(super) depth: usize,
    pub(super) key: Option<String>,
    pub(super) collapsed: bool,
}

pub(super) struct TreeLayout {
    pub(super) source: Weak<Value>,
    pub(super) rows: Vec<JsonTreeRow>,
    pub(super) truncated: bool,
}

#[derive(Default)]
pub(in crate::ui) struct InspectorTree {
    collapsed_by_default: bool,
    toggled: HashSet<String>,
    pub(super) layout: RefCell<Option<Rc<TreeLayout>>>,
    pub(super) scroll: gpui::UniformListScrollHandle,
}

impl InspectorTree {
    pub(in crate::ui) fn reset(&mut self, collapsed: bool) {
        self.collapsed_by_default = collapsed;
        self.toggled.clear();
        self.layout.get_mut().take();
        self.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
    }

    pub(super) fn toggle(&mut self, path: &str) {
        if !self.toggled.remove(path) {
            self.toggled.insert(path.to_owned());
        }
        self.layout.get_mut().take();
    }

    pub(super) fn rows(&self, value: &Rc<Value>) -> Rc<TreeLayout> {
        let source = Rc::downgrade(value);
        let mut cached = self.layout.borrow_mut();
        if let Some(layout) = cached.as_ref() {
            if layout.source.ptr_eq(&source) {
                return Rc::clone(layout);
            }
        }
        let mut layout = TreeLayout {
            source,
            rows: Vec::new(),
            truncated: false,
        };
        self.visit(value, String::new(), 0, None, &mut layout);
        let layout = Rc::new(layout);
        *cached = Some(Rc::clone(&layout));
        layout
    }

    fn visit(
        &self,
        value: &Value,
        path: String,
        depth: usize,
        key: Option<String>,
        layout: &mut TreeLayout,
    ) {
        if layout.rows.len() == 800 {
            layout.truncated = true;
            return;
        }
        let collapsed =
            (!path.is_empty() && self.collapsed_by_default) ^ self.toggled.contains(&path);
        layout.rows.push(JsonTreeRow {
            path: path.clone(),
            depth,
            key,
            collapsed,
        });
        if collapsed {
            return;
        }
        match value {
            Value::Object(map) => {
                for (key, child) in map {
                    let token = key.replace('~', "~0").replace('/', "~1");
                    self.visit(
                        child,
                        format!("{path}/{token}"),
                        depth + 1,
                        Some(key.clone()),
                        layout,
                    );
                    if layout.truncated {
                        break;
                    }
                }
            }
            Value::Array(array) => {
                for (i, child) in array.iter().enumerate() {
                    self.visit(
                        child,
                        format!("{path}/{i}"),
                        depth + 1,
                        Some(format!("[{i}]")),
                        layout,
                    );
                    if layout.truncated {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
}

pub(super) fn node_copy_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        _ => serde_json::to_string_pretty(value).expect("JSON values can be serialized"),
    }
}

