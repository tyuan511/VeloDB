use std::borrow::Cow;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Language {
    ZhCn = 0,
    En = 1,
}

impl Language {
    #[inline]
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::En,
            _ => Self::ZhCn,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::En => "en",
        }
    }

    pub fn native_name(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::En => "English",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguagePreference {
    System,
    ZhCn,
    En,
}

impl LanguagePreference {
    pub fn from_setting(value: &str) -> Self {
        let normalized = value.trim().to_ascii_lowercase();
        if normalized.starts_with("zh") {
            Self::ZhCn
        } else if normalized.starts_with("en") {
            Self::En
        } else {
            Self::System
        }
    }

    pub fn as_setting(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::ZhCn => "zh-CN",
            Self::En => "en",
        }
    }

    pub fn resolve(self) -> Language {
        match self {
            Self::System => detect_system_language(),
            Self::ZhCn => Language::ZhCn,
            Self::En => Language::En,
        }
    }
}

static CURRENT_LANGUAGE: AtomicU8 = AtomicU8::new(Language::ZhCn as u8);

#[cfg(test)]
thread_local! {
    static TEST_LANGUAGE_OVERRIDE: std::cell::Cell<Option<Language>> =
        const { std::cell::Cell::new(None) };
}

pub fn parse_locale_tag(locale: &str) -> Language {
    let lower = locale.trim().to_ascii_lowercase();
    if lower.starts_with("zh") {
        Language::ZhCn
    } else {
        Language::En
    }
}

pub fn detect_system_language() -> Language {
    if let Ok(env_lang) = std::env::var("VELODB_LANG") {
        if !env_lang.trim().is_empty() {
            return parse_locale_tag(&env_lang);
        }
    }
    if let Some(locale) = sys_locale::get_locale() {
        return parse_locale_tag(&locale);
    }
    Language::En
}

pub fn init(setting: &str) -> Language {
    set_preference(setting)
}

pub fn set_preference(setting: &str) -> Language {
    let resolved = LanguagePreference::from_setting(setting).resolve();
    set_language(resolved);
    resolved
}

pub fn set_language(lang: Language) {
    CURRENT_LANGUAGE.store(lang as u8, Ordering::Relaxed);
}

#[inline]
pub fn current() -> Language {
    #[cfg(test)]
    if let Some(lang) = TEST_LANGUAGE_OVERRIDE.with(|cell| cell.get()) {
        return lang;
    }
    Language::from_u8(CURRENT_LANGUAGE.load(Ordering::Relaxed))
}

#[inline]
pub fn is_en() -> bool {
    current() == Language::En
}

#[inline]
pub fn is_zh() -> bool {
    current() == Language::ZhCn
}

/// Returns the static localized string for the active language.
#[inline]
pub fn tr(zh: &'static str, en: &'static str) -> &'static str {
    match current() {
        Language::ZhCn => zh,
        Language::En => en,
    }
}

/// Compile-time checked bilingual `format!` macro.
/// Evaluates only the active language branch at runtime while type-checking both templates.
#[macro_export]
macro_rules! tf {
    ($zh:literal, $en:literal $(, $($arg:tt)*)?) => {
        if $crate::i18n::is_en() {
            format!($en $(, $($arg)*)?)
        } else {
            format!($zh $(, $($arg)*)?)
        }
    };
}

/// Translates canonical schema object group keys stored in `SchemaObjects.groups`
/// so cached schemas update immediately when switching language.
pub fn schema_group_label(group: &str) -> Cow<'_, str> {
    if !is_en() {
        return Cow::Borrowed(group);
    }
    match group {
        "数据表" => Cow::Borrowed("Tables"),
        "视图" => Cow::Borrowed("Views"),
        "视图与函数" => Cow::Borrowed("Views & Functions"),
        "物化视图" => Cow::Borrowed("Materialized Views"),
        "函数与过程" => Cow::Borrowed("Functions & Procedures"),
        "类型与扩展" => Cow::Borrowed("Types & Extensions"),
        "集合" => Cow::Borrowed("Collections"),
        "键空间" => Cow::Borrowed("Keyspace"),
        "图节点标签" | "节点标签" => Cow::Borrowed("Node Labels"),
        "索引" => Cow::Borrowed("Indexes"),
        "函数" => Cow::Borrowed("Functions"),
        "存储过程" => Cow::Borrowed("Procedures"),
        "触发器" => Cow::Borrowed("Triggers"),
        "序列" => Cow::Borrowed("Sequences"),
        _ => Cow::Borrowed(group),
    }
}

fn translate_meta_part(part: &str) -> Cow<'_, str> {
    match part {
        "视图" => Cow::Borrowed("View"),
        "物化视图" => Cow::Borrowed("Materialized View"),
        "集合" => Cow::Borrowed("Collection"),
        "函数" => Cow::Borrowed("Function"),
        "数据表" | "表" => Cow::Borrowed("Table"),
        "宽列表" => Cow::Borrowed("Wide-Column"),
        "标签" => Cow::Borrowed("Label"),
        "序列" => Cow::Borrowed("Sequence"),
        "枚举" => Cow::Borrowed("Enum"),
        "索引" => Cow::Borrowed("Index"),
        _ => {
            if let Some(count) = part.strip_suffix(" 文档") {
                Cow::Owned(format!("{count} docs"))
            } else if let Some(count) = part.strip_suffix(" 键") {
                Cow::Owned(format!("{count} keys"))
            } else if let Some(count) = part.strip_suffix(" 节点") {
                Cow::Owned(format!("{count} nodes"))
            } else if let Some(count) = part.strip_suffix(" 行") {
                Cow::Owned(format!("{count} rows"))
            } else if let Some(count) = part.strip_suffix(" 列") {
                Cow::Owned(format!("{count} cols"))
            } else {
                Cow::Borrowed(part)
            }
        }
    }
}

/// Translates canonical object metadata badges produced by adapters
/// (e.g. `"视图"`, `"12 文档"`, `"~150 行 · 12 KB"`, `"MergeTree · 42 行"`).
pub fn schema_object_meta_label(meta: &str) -> Cow<'_, str> {
    if !is_en() {
        return Cow::Borrowed(meta);
    }
    if meta.contains(" · ") {
        let parts: Vec<Cow<'_, str>> = meta.split(" · ").map(translate_meta_part).collect();
        if parts.iter().any(|p| matches!(p, Cow::Owned(_)))
            || parts
                .iter()
                .zip(meta.split(" · "))
                .any(|(a, b)| a.as_ref() != b)
        {
            let joined = parts
                .iter()
                .map(|p| p.as_ref())
                .collect::<Vec<_>>()
                .join(" · ");
            return Cow::Owned(joined);
        }
        return Cow::Borrowed(meta);
    }
    translate_meta_part(meta)
}

/// Translates standard connection environment labels (`"本地"`, `"生产"`, `"预发"`, `"测试"`, `"自定义"`)
/// for display when they match built-in defaults, preserving any user-customized label.
pub fn display_env_label(label: &str) -> &str {
    if !is_en() {
        return label;
    }
    match label {
        "本地" => "Local",
        "生产" => "Prod",
        "预发" => "Staging",
        "测试" => "Test",
        "开发" => "Dev",
        "自定义" => "Custom",
        "数据分析" => "Analytics",
        _ => label,
    }
}

#[cfg(test)]
pub fn with_language<R>(lang: Language, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<Language>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_LANGUAGE_OVERRIDE.with(|cell| cell.set(self.0));
        }
    }
    let prev = TEST_LANGUAGE_OVERRIDE.with(|cell| cell.replace(Some(lang)));
    let _guard = Reset(prev);
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_language_preferences_and_locale_tags() {
        assert_eq!(LanguagePreference::from_setting("system"), LanguagePreference::System);
        assert_eq!(LanguagePreference::from_setting("zh-CN"), LanguagePreference::ZhCn);
        assert_eq!(LanguagePreference::from_setting("zh_TW"), LanguagePreference::ZhCn);
        assert_eq!(LanguagePreference::from_setting("en"), LanguagePreference::En);
        assert_eq!(LanguagePreference::from_setting("en-US"), LanguagePreference::En);
        assert_eq!(LanguagePreference::from_setting("unknown"), LanguagePreference::System);

        assert_eq!(parse_locale_tag("zh-Hans-CN"), Language::ZhCn);
        assert_eq!(parse_locale_tag("zh_CN"), Language::ZhCn);
        assert_eq!(parse_locale_tag("en-US"), Language::En);
        assert_eq!(parse_locale_tag("ja-JP"), Language::En);
    }

    #[test]
    fn tr_and_tf_switch_cleanly_per_thread() {
        with_language(Language::ZhCn, || {
            assert_eq!(tr("设置", "Settings"), "设置");
            let n = 42;
            assert_eq!(tf!("共 {n} 行", "{n} rows"), "共 42 行");
            assert_eq!(schema_group_label("数据表"), "数据表");
            assert_eq!(schema_object_meta_label("12 文档"), "12 文档");
        });

        with_language(Language::En, || {
            assert_eq!(tr("设置", "Settings"), "Settings");
            let n = 42;
            assert_eq!(tf!("共 {n} 行", "{n} rows"), "42 rows");
            assert_eq!(tf!("共 {} 行", "{} rows", n + 1), "43 rows");
            assert_eq!(schema_group_label("数据表"), "Tables");
            assert_eq!(schema_group_label("视图与函数"), "Views & Functions");
            assert_eq!(schema_group_label("函数与过程"), "Functions & Procedures");
            assert_eq!(schema_group_label("类型与扩展"), "Types & Extensions");
            assert_eq!(schema_group_label("索引"), "Indexes");
            assert_eq!(schema_object_meta_label("12 文档"), "12 docs");
            assert_eq!(schema_object_meta_label("25 键"), "25 keys");
            assert_eq!(schema_object_meta_label("物化视图"), "Materialized View");
            assert_eq!(
                schema_object_meta_label("120 文档 · 4.2 MB"),
                "120 docs · 4.2 MB"
            );
            assert_eq!(
                schema_object_meta_label("MergeTree · 1,024 行"),
                "MergeTree · 1,024 rows"
            );
            assert_eq!(display_env_label("本地"), "Local");
            assert_eq!(display_env_label("生产"), "Prod");
            assert_eq!(display_env_label("MyCustomTag"), "MyCustomTag");
            assert_eq!(
                crate::adapter::category_display_name("关系型"),
                "Relational"
            );
            assert_eq!(
                crate::ui::state::SettingsCategory::General.title(),
                "General & Appearance"
            );
        });
    }

    #[test]
    fn app_settings_language_defaults_to_system_and_exports_toml() {
        let legacy: crate::config::AppSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.language, "system");
        assert!(legacy.to_toml_string().contains("language = \"system\""));

        let mut custom = legacy;
        custom.language = "en".to_string();
        let json = serde_json::to_string(&custom).unwrap();
        let roundtrip: crate::config::AppSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(roundtrip.language, "en");
        assert!(roundtrip.to_toml_string().contains("language = \"en\""));
    }
}
