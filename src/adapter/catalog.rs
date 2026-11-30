use serde::{Deserialize, Serialize};

pub(crate) struct DriverProfile {
    pub name: &'static str,
    pub category: &'static str,
    pub aliases: &'static str,
    pub uri_example: &'static str,
    pub port: u16,
    pub database: &'static str,
    pub user: &'static str,
    pub packages: &'static [&'static str],
}

pub(crate) const CATEGORIES: &[&str] = &[
    "关系型",
    "嵌入式",
    "分析与数仓",
    "文档",
    "键值",
    "搜索",
    "图数据库",
    "宽列",
];

macro_rules! drivers {
    ($($id:ident => ($name:literal, $category:literal, $aliases:literal, $example:literal, $port:literal, $db:literal, $user:literal, [$($package:literal),*])),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum DbDriver { $($id),+ }

        impl DbDriver {
            pub const ALL: [Self; [$(Self::$id),+].len()] = [$(Self::$id),+];

            pub(crate) fn profile(self) -> &'static DriverProfile {
                match self { $(Self::$id => &DriverProfile { name: $name, category: $category,
                    aliases: $aliases, uri_example: $example, port: $port,
                    database: $db, user: $user, packages: &[$($package),*] }),+ }
            }
        }
    };
}

drivers! {
    Postgres => ("PostgreSQL", "关系型", "pg postgres postgresql", "postgresql://user@localhost:5432/postgres", 5432, "postgres", "postgres", []),
    Mysql => ("MySQL", "关系型", "mysql", "mysql://root@localhost:3306/shop", 3306, "", "root", []),
    Sqlite => ("SQLite", "嵌入式", "sqlite3 文件 本地", "sqlite:///path/to/app.db", 0, "main", "", []),
    Mariadb => ("MariaDB", "关系型", "maria mysql", "mariadb://root@localhost:3306/shop", 3306, "", "root", []),
    Supabase => ("Supabase", "关系型", "postgres postgresql supabase", "supabase://postgres@db.project.supabase.co:5432/postgres?sslmode=require", 5432, "postgres", "postgres", []),
    Sqlserver => ("Microsoft SQL Server", "关系型", "mssql sqlserver azure sql t-sql", "mssql://user:password@localhost:1433/master", 1433, "master", "", ["pymssql==2.4.6"]),
    Oracle => ("Oracle Database", "关系型", "oracle oracledb plsql", "oracle://user:password@localhost:1521/?service_name=FREEPDB1", 1521, "default", "", ["oracledb==26.2.0"]),
    Cockroachdb => ("CockroachDB", "关系型", "cockroach crdb", "cockroachdb://user@localhost:26257/defaultdb?sslmode=require", 26257, "defaultdb", "", ["sqlalchemy-cockroachdb==2.0.4","psycopg2-binary==2.9.13"]),
    Duckdb => ("DuckDB", "嵌入式", "分析 olap 本地 文件", "duckdb:///path/to/analytics.duckdb", 0, "main", "", ["duckdb==2.0.1","duckdb-engine==0.17.0"]),
    Clickhouse => ("ClickHouse", "分析与数仓", "clickhouse olap ch", "clickhouse://default@localhost:8123/default", 8123, "default", "default", ["clickhouse-connect==1.13.0"]),
    Bigquery => ("Google BigQuery", "分析与数仓", "big query gcp google cloud", "bigquery://project-id/dataset", 443, "default", "", ["sqlalchemy-bigquery==1.18.0"]),
    Snowflake => ("Snowflake", "分析与数仓", "snowflake warehouse", "snowflake://user:password@account/database/schema?warehouse=COMPUTE_WH", 443, "default", "", ["snowflake-sqlalchemy==2.1.0"]),
    Databricks => ("Databricks SQL", "分析与数仓", "spark lakehouse databricks", "databricks://token:access-token@workspace.cloud.databricks.com?http_path=/sql/1.0/warehouses/id&catalog=main&schema=default", 443, "main", "", ["databricks-sqlalchemy==2.0.10"]),
    Redshift => ("Amazon Redshift", "分析与数仓", "aws redshift", "redshift://user:password@cluster.redshift.amazonaws.com:5439/dev", 5439, "dev", "", ["sqlalchemy-redshift==1.0.0","psycopg2-binary==2.9.13"]),
    Mongodb => ("MongoDB", "文档", "mongo bson atlas mongodb+srv", "mongodb://localhost:27017/test", 27017, "test", "", ["pymongo==4.20.2","dnspython==2.9.2"]),
    Firestore => ("Cloud Firestore", "文档", "firebase google gcp", "firestore://project-id/(default)", 443, "(default)", "", ["google-cloud-firestore==2.34.1"]),
    Cosmosdb => ("Azure Cosmos DB", "文档", "azure cosmos nosql", "cosmosdb://account.documents.azure.com/database", 443, "default", "", ["azure-cosmos==4.17.1","azure-identity>=1.20,<2"]),
    Redis => ("Redis", "键值", "redis cache 缓存", "redis://localhost:6379/0", 6379, "0", "default", ["redis==8.2.0"]),
    Valkey => ("Valkey", "键值", "redis valkey cache 缓存", "valkey://localhost:6379/0", 6379, "0", "default", ["redis==8.2.0"]),
    Dynamodb => ("Amazon DynamoDB", "键值", "aws dynamo document", "dynamodb://us-east-1", 443, "default", "", ["boto3==1.44.14"]),
    Elasticsearch => ("Elasticsearch", "搜索", "elastic es lucene", "elasticsearch+https://user:password@localhost:9200", 9200, "default", "", ["requests==2.34.2"]),
    Opensearch => ("OpenSearch", "搜索", "aws open search lucene", "opensearch+https://user:password@localhost:9200", 9200, "default", "", ["requests==2.34.2"]),
    Neo4j => ("Neo4j", "图数据库", "bolt cypher graph", "neo4j://neo4j:password@localhost:7687/neo4j", 7687, "neo4j", "", ["neo4j==6.4.1"]),
    Cassandra => ("Apache Cassandra", "宽列", "cql cassandra scylla", "cassandra://user:password@localhost:9042/keyspace", 9042, "system", "", ["cassandra-driver==3.30.1"]),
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
    pub(crate) fn allows_new_connections(self) -> bool {
        !matches!(
            self,
            Self::Bigquery | Self::Cosmosdb | Self::Redshift | Self::Databricks
        )
    }
    pub(crate) fn check_connection_availability(
        self,
        existing_driver: Option<Self>,
    ) -> super::AdapterResult<()> {
        // Saved connections can keep their current driver when edited.
        if self.allows_new_connections() || existing_driver == Some(self) {
            return Ok(());
        }
        Err(super::AdapterError::NewConnectionUnavailable(self.display_name()))
    }
    pub fn is_file_based(self) -> bool {
        matches!(self, Self::Sqlite | Self::Duckdb)
    }
    pub fn is_mysql_family(self) -> bool {
        matches!(self, Self::Mysql | Self::Mariadb)
    }
    pub fn is_postgres(self) -> bool {
        matches!(self, Self::Postgres | Self::Supabase)
    }
    pub fn uses_worker(self) -> bool {
        !self.profile().packages.is_empty()
    }
    pub fn uses_json(self) -> bool {
        matches!(
            self,
            Self::Mongodb
                | Self::Firestore
                | Self::Cosmosdb
                | Self::Redis
                | Self::Valkey
                | Self::Dynamodb
                | Self::Elasticsearch
                | Self::Opensearch
                | Self::Neo4j
                | Self::Cassandra
        )
    }
    pub fn supports_ddl(self) -> bool {
        !self.uses_worker() || matches!(self, Self::Duckdb | Self::Clickhouse)
    }

    pub fn supports_explain(self) -> bool {
        !self.uses_json() && !matches!(self, Self::Sqlserver | Self::Bigquery | Self::Oracle)
    }
    pub fn can_switch_database(self) -> bool {
        self.is_postgres()
            || self.is_mysql_family()
            || matches!(
                self,
                Self::Mongodb | Self::Cassandra | Self::Redis | Self::Valkey
            )
    }
    pub fn supports_monitor(self) -> bool {
        self.is_postgres() || self.is_mysql_family()
    }
    pub fn matches_search(self, search: &str) -> bool {
        let p = self.profile();
        let text = format!("{} {} {}", p.name, p.category, p.aliases).to_lowercase();
        search
            .split_whitespace()
            .all(|word| text.contains(&word.to_lowercase()))
    }

    pub fn quote_ident(self, ident: &str) -> String {
        match self {
            Self::Mysql | Self::Mariadb | Self::Clickhouse | Self::Databricks | Self::Bigquery => {
                super::mysql::quote_ident(ident)
            }
            Self::Sqlserver => format!("[{}]", ident.replace(']', "]]")),
            _ => super::postgres::quote_ident(ident),
        }
    }
    pub fn sql_literal(self, value: &Option<String>) -> String {
        if self.is_mysql_family() {
            super::mysql::sql_literal(value)
        } else {
            super::postgres::sql_literal(value)
        }
    }
}
