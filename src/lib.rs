pub mod adapter {
    pub use velodeck_core::catalog::*;
    pub use velodeck_core::row_store::*;
    pub use velodeck_core::sql_dialect::*;
    pub use velodeck_core::types::*;
    pub use velodeck_core::{config_dir, escape_markdown_cell, is_bench_mode};
    pub use velodeck_drivers::{create_adapter, create_adapter_async, sqlite, ssh_tunnel};

    pub mod postgres {
        pub use velodeck_core::sql_dialect::{
            format_sql, generate_staged_sql, is_explainable_read_only_sql,
        };
        pub use velodeck_core::{export_rows, export_rows_for_driver};
        pub use velodeck_drivers::postgres::*;
    }

    pub mod mysql {
        pub use velodeck_core::sql_dialect::generate_mysql_staged_sql;
        pub use velodeck_drivers::mysql::*;
    }

    pub mod redis {
        pub use velodeck_core::sql_dialect::parse_redis_cli_commands;
        pub use velodeck_drivers::redis::*;
    }
}

pub use velodeck_config as config;
pub use velodeck_core::crash;
pub use velodeck_core::i18n;
pub use velodeck_core::tf;
pub use velodeck_mcp as mcp;
pub use velodeck_ssh as ssh;
pub use velodeck_files as files;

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
