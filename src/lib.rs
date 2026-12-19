// GPUI render helpers and adapter entry points thread window/context values through positional
// parameters; the two signature lints below would add indirection without clarifying anything.
#![allow(clippy::type_complexity, clippy::too_many_arguments)]

pub mod adapter {
    pub use velodb_core::catalog::*;
    pub use velodb_core::row_store::*;
    pub use velodb_core::sql_dialect::*;
    pub use velodb_core::types::*;
    pub use velodb_core::{config_dir, escape_markdown_cell, is_bench_mode};
    pub use velodb_drivers::{create_adapter, create_adapter_async, sqlite, ssh_tunnel};

    pub mod postgres {
        pub use velodb_core::sql_dialect::{
            format_sql, generate_staged_sql, is_explainable_read_only_sql,
        };
        pub use velodb_core::{export_rows, export_rows_for_driver};
        pub use velodb_drivers::postgres::*;
    }

    pub mod mysql {
        pub use velodb_core::sql_dialect::generate_mysql_staged_sql;
        pub use velodb_drivers::mysql::*;
    }

    pub mod redis {
        pub use velodb_core::sql_dialect::parse_redis_cli_commands;
        pub use velodb_drivers::redis::*;
    }
}

pub use velodb_config as config;
pub use velodb_core::crash;
pub use velodb_core::i18n;
pub use velodb_core::tf;
pub use velodb_mcp as mcp;

pub mod bench;
pub mod ui;
mod updater;

#[cfg(test)]
mod tests {
    #[test]
    fn resolves_driver_and_settings_titles_in_english() {
        let prev = crate::i18n::current();
        crate::i18n::set_language(crate::i18n::Language::En);
        let cat = crate::adapter::category_display_name("关系型");
        let title = crate::ui::state::SettingsCategory::General.title();
        crate::i18n::set_language(prev);
        assert_eq!(cat, "Relational");
        assert_eq!(title, "General & Appearance");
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
