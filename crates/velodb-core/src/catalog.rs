use serde::{Deserialize, Serialize};

pub struct DriverProfile {
    pub name: &'static str,
    pub category: &'static str,
    pub aliases: &'static str,
    pub uri_example: &'static str,
    pub port: u16,
    pub database: &'static str,
    pub user: &'static str,
}

pub const CATEGORIES: &[&str] = &[
    "关系型",
    "嵌入式",
    "分析与数仓",
    "文档",
    "键值",
    "搜索",
    "图数据库",
    "宽列",
];

fn category_english_name(category: &'static str) -> &'static str {
    match category {
        "关系型" => "Relational",
        "嵌入式" => "Embedded",
        "分析与数仓" => "Analytics & OLAP",
        "文档" => "Document",
        "键值" => "Key-Value",
        "搜索" => "Search",
        "图数据库" => "Graph",
        "宽列" => "Wide-Column",
        other => other,
    }
}

pub fn category_display_name(category: &'static str) -> &'static str {
    crate::i18n::tr(category, category_english_name(category))
}

macro_rules! drivers {
    ($($id:ident => ($name:literal, $category:literal, $aliases:literal, $example:literal, $port:literal, $db:literal, $user:literal)),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum DbDriver { $($id),+ }

        impl DbDriver {
            pub const ALL: [Self; [$(Self::$id),+].len()] = [$(Self::$id),+];

            pub fn profile(self) -> &'static DriverProfile {
                match self { $(Self::$id => &DriverProfile { name: $name, category: $category,
                    aliases: $aliases, uri_example: $example, port: $port,
                    database: $db, user: $user }),+ }
            }
        }
    };
}

drivers! {
    Postgres => ("PostgreSQL", "关系型", "pg postgres postgresql", "postgresql://user@localhost:5432/postgres", 5432, "postgres", "postgres"),
    Mysql => ("MySQL", "关系型", "mysql", "mysql://root@localhost:3306/shop", 3306, "", "root"),
    Sqlite => ("SQLite", "嵌入式", "sqlite3 file local 文件 本地", "sqlite:///path/to/app.db", 0, "main", ""),
    Mariadb => ("MariaDB", "关系型", "maria mysql", "mariadb://root@localhost:3306/shop", 3306, "", "root"),
    Supabase => ("Supabase", "关系型", "postgres postgresql supabase", "supabase://postgres@db.project.supabase.co:5432/postgres?sslmode=require", 5432, "postgres", "postgres"),
    Cockroachdb => ("CockroachDB", "关系型", "cockroach crdb", "cockroachdb://user@localhost:26257/defaultdb?sslmode=require", 26257, "defaultdb", "root"),
    Sqlserver => ("Microsoft SQL Server", "关系型", "mssql sqlserver azure sql t-sql", "mssql://sa:password@localhost:1433/master", 1433, "master", "sa"),
    Clickhouse => ("ClickHouse", "分析与数仓", "clickhouse olap ch", "clickhouse://default@localhost:8123/default", 8123, "default", "default"),
    Mongodb => ("MongoDB", "文档", "mongo bson atlas mongodb+srv", "mongodb://localhost:27017/test", 27017, "test", ""),
    Redis => ("Redis", "键值", "redis cache 缓存", "redis://localhost:6379/0", 6379, "0", "default"),
    Valkey => ("Valkey", "键值", "redis valkey cache 缓存", "valkey://localhost:6379/0", 6379, "0", "default"),
    Elasticsearch => ("Elasticsearch", "搜索", "elastic es lucene", "elasticsearch+https://user:password@localhost:9200", 9200, "default", ""),
    Opensearch => ("OpenSearch", "搜索", "aws open search lucene", "opensearch+https://user:password@localhost:9200", 9200, "default", ""),
    Neo4j => ("Neo4j", "图数据库", "bolt cypher graph", "neo4j://neo4j:password@localhost:7687/neo4j", 7687, "neo4j", "neo4j"),
    Cassandra => ("Apache Cassandra", "宽列", "cql cassandra scylla", "cassandra://user:password@localhost:9042/system", 9042, "system", ""),
}

impl DbDriver {
    pub fn display_name(self) -> &'static str {
        self.profile().name
    }
    pub fn default_port(self) -> u16 {
        self.profile().port
    }
    pub fn default_db(self) -> &'static str {
        self.profile().database
    }
    pub fn default_user(self) -> &'static str {
        self.profile().user
    }
    pub fn uri_placeholder(self) -> &'static str {
        self.profile().uri_example
    }
    pub fn is_supported(&self) -> bool {
        true
    }
    pub fn allows_new_connections(self) -> bool {
        true
    }
    pub fn check_connection_availability(
        self,
        _existing_driver: Option<Self>,
    ) -> crate::AdapterResult<()> {
        Ok(())
    }
    pub fn is_file_based(self) -> bool {
        matches!(self, Self::Sqlite)
    }
    pub fn is_mysql_family(self) -> bool {
        matches!(self, Self::Mysql | Self::Mariadb)
    }
    pub fn uses_backslash_escapes(self) -> bool {
        self.is_mysql_family() || self == Self::Clickhouse
    }
    pub fn is_postgres(self) -> bool {
        matches!(self, Self::Postgres | Self::Supabase | Self::Cockroachdb)
    }
    /// Drivers configured primarily via connection URI rather than host/port fields.
    pub fn uses_uri_form(self) -> bool {
        matches!(
            self,
            Self::Sqlserver
                | Self::Clickhouse
                | Self::Mongodb
                | Self::Redis
                | Self::Valkey
                | Self::Elasticsearch
                | Self::Opensearch
                | Self::Neo4j
                | Self::Cassandra
        )
    }
    /// Drivers that support staged row mutations (UPDATE/INSERT/DELETE) in the data grid.
    pub fn supports_grid_edit(self) -> bool {
        self.is_postgres() || self.is_mysql_family() || matches!(self, Self::Sqlite | Self::Sqlserver)
    }
    pub fn uses_json(self) -> bool {
        matches!(
            self,
            Self::Mongodb
                | Self::Redis
                | Self::Valkey
                | Self::Elasticsearch
                | Self::Opensearch
                | Self::Neo4j
                | Self::Cassandra
        )
    }
    pub fn supports_ddl(self) -> bool {
        self.supports_grid_edit() || matches!(self, Self::Clickhouse | Self::Sqlserver)
    }
    pub fn supports_explain(self) -> bool {
        !self.uses_json()
    }
    /// Drivers that support dedicated pinned SQL sessions with manual transactions.
    pub fn supports_manual_tx(self) -> bool {
        self.is_postgres() || self.is_mysql_family()
    }
    pub fn can_switch_database(self) -> bool {
        self.is_postgres()
            || self.is_mysql_family()
            || matches!(
                self,
                Self::Sqlserver
                    | Self::Clickhouse
                    | Self::Mongodb
                    | Self::Cassandra
                    | Self::Redis
                    | Self::Valkey
            )
    }
    pub fn supports_monitor(self) -> bool {
        matches!(
            self,
            Self::Postgres
                | Self::Supabase
                | Self::Mysql
                | Self::Mariadb
                | Self::Sqlserver
                | Self::Clickhouse
                | Self::Redis
                | Self::Valkey
        )
    }
    pub fn matches_search(self, search: &str) -> bool {
        let p = self.profile();
        let cat_en = category_english_name(p.category);
        let text = format!("{} {} {} {}", p.name, p.category, cat_en, p.aliases).to_lowercase();
        search
            .split_whitespace()
            .all(|word| text.contains(&word.to_lowercase()))
    }

    pub fn quote_ident(self, ident: &str) -> String {
        match self {
            Self::Mysql | Self::Mariadb | Self::Clickhouse => crate::sql_dialect::mysql_quote_ident(ident),
            Self::Sqlserver => format!("[{}]", ident.replace(']', "]]")),
            _ => crate::sql_dialect::postgres_quote_ident(ident),
        }
    }
    pub fn sql_literal(self, value: &Option<String>) -> String {
        if self.uses_backslash_escapes() {
            crate::sql_dialect::mysql_sql_literal(value)
        } else {
            crate::sql_dialect::postgres_sql_literal(value)
        }
    }
}
