use crate::doc_common::{ensure_read_only_sql, require_driver_uri};
use crate::*;
use velodb_core::i18n::tr;
use velodb_core::tf;
use std::collections::BTreeMap;
use std::time::Instant;
use tiberius::{AuthMethod, Client, ColumnData, Config, EncryptionLevel, Row};
use tokio::net::TcpStream;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

type TdsClient = Client<Compat<TcpStream>>;

const TDS_IDLE_TTL: std::time::Duration = std::time::Duration::from_secs(45);

/// Native pure-Rust TDS adapter for Microsoft SQL Server with lightweight connection reuse.
pub struct SqlServerAdapter {
    config: ConnectionConfig,
    tds_config: Config,
    idle_clients: tokio::sync::Mutex<Vec<(TdsClient, Instant)>>,
}

impl SqlServerAdapter {
    pub fn new(config: ConnectionConfig) -> AdapterResult<Self> {
        let raw_uri = require_driver_uri(&config)?;
        let parsed = url::Url::parse(raw_uri).map_err(|e| {
            AdapterError::InvalidConfig(tf!(
                "无效 SQL Server URI: {e}",
                "Invalid SQL Server URI: {e}"
            ))
        })?;
        let host = parsed.host_str().ok_or_else(|| {
            AdapterError::InvalidConfig(
                tr(
                    "SQL Server URI 缺少主机地址",
                    "SQL Server URI is missing a host",
                )
                .into(),
            )
        })?;
        let port = parsed.port().unwrap_or(1433);

        let mut tds = Config::new();
        tds.host(host);
        tds.port(port);
        if !config.database.is_empty() {
            tds.database(&config.database);
        }
        if !config.username.is_empty() {
            tds.authentication(AuthMethod::sql_server(&config.username, &config.password));
        }

        let mut encrypt = EncryptionLevel::NotSupported;
        let mut trust_cert = true;
        for (k, v) in parsed.query_pairs() {
            match k.to_ascii_lowercase().as_str() {
                "encrypt" => {
                    if v.eq_ignore_ascii_case("true")
                        || v.eq_ignore_ascii_case("mandatory")
                        || v.eq_ignore_ascii_case("require")
                    {
                        encrypt = EncryptionLevel::Required;
                    } else if v.eq_ignore_ascii_case("strict") {
                        encrypt = EncryptionLevel::On;
                    }
                }
                "trustservercertificate" | "trust_server_certificate" => {
                    trust_cert = !v.eq_ignore_ascii_case("false") && v != "0";
                }
                _ => {}
            }
        }
        tds.encryption(encrypt);
        if trust_cert {
            tds.trust_cert();
        }

        Ok(Self {
            config,
            tds_config: tds,
            idle_clients: tokio::sync::Mutex::new(Vec::new()),
        })
    }

    async fn connect_fresh(&self) -> AdapterResult<TdsClient> {
        let tcp = TcpStream::connect(self.tds_config.get_addr())
            .await
            .map_err(|e| {
                AdapterError::Connection(tf!(
                    "连接 SQL Server 失败: {e}",
                    "Failed to connect to SQL Server: {e}"
                ))
            })?;
        let _ = tcp.set_nodelay(true);
        Client::connect(self.tds_config.clone(), tcp.compat_write())
            .await
            .map_err(|e| {
                AdapterError::Connection(tf!(
                    "SQL Server 握手/认证失败: {e}",
                    "SQL Server handshake/authentication failed: {e}"
                ))
            })
    }

    async fn connect(&self) -> AdapterResult<TdsClient> {
        let now = Instant::now();
        {
            let mut pool = self.idle_clients.lock().await;
            pool.retain(|(_, ts)| now.duration_since(*ts) < TDS_IDLE_TTL);
            if let Some((client, _)) = pool.pop() {
                return Ok(client);
            }
        }
        self.connect_fresh().await
    }

    async fn release(&self, client: TdsClient) {
        let now = Instant::now();
        let mut pool = self.idle_clients.lock().await;
        pool.retain(|(_, ts)| now.duration_since(*ts) < TDS_IDLE_TTL);
        if pool.len() < 4 {
            pool.push((client, now));
        }
    }
}

fn quote_mssql_ident(ident: &str) -> String {
    format!("[{}]", ident.replace(']', "]]"))
}

fn format_tds_cell(data: ColumnData<'_>) -> Option<String> {
    match data {
        ColumnData::U8(v) => v.map(|x| x.to_string()),
        ColumnData::I16(v) => v.map(|x| x.to_string()),
        ColumnData::I32(v) => v.map(|x| x.to_string()),
        ColumnData::I64(v) => v.map(|x| x.to_string()),
        ColumnData::F32(v) => v.map(|x| x.to_string()),
        ColumnData::F64(v) => v.map(|x| x.to_string()),
        ColumnData::Bit(v) => v.map(|x| x.to_string()),
        ColumnData::String(v) => v.map(|x| x.into_owned()),
        ColumnData::Guid(v) => v.map(|x| x.to_string()),
        ColumnData::Binary(v) => v.map(|x| format!("0x{}", hex::encode(x))),
        ColumnData::Numeric(v) => v.map(|x| x.to_string()),
        ColumnData::Xml(v) => v.map(|x| x.to_string()),
        ColumnData::DateTime(v) => v.map(|x| format!("{x:?}")),
        ColumnData::SmallDateTime(v) => v.map(|x| format!("{x:?}")),
        ColumnData::Time(v) => v.map(|x| format!("{x:?}")),
        ColumnData::Date(v) => v.map(|x| format!("{x:?}")),
        ColumnData::DateTime2(v) => v.map(|x| format!("{x:?}")),
        ColumnData::DateTimeOffset(v) => v.map(|x| format!("{x:?}")),
    }
}

fn row_to_cells(row: Row) -> Vec<Option<String>> {
    row.into_iter().map(format_tds_cell).collect()
}

#[async_trait]
impl DatabaseAdapter for SqlServerAdapter {
    fn driver(&self) -> DbDriver {
        DbDriver::Sqlserver
    }

    fn config(&self) -> &ConnectionConfig {
        &self.config
    }

    async fn test_connection(&self) -> AdapterResult<ConnectionTestInfo> {
        let start = Instant::now();
        let mut client = self.connect().await?;
        let row = client
            .simple_query("SELECT @@VERSION")
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?
            .into_row()
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        let rtt_ms = start.elapsed().as_millis() as u64;
        self.release(client).await;
        let full = row
            .and_then(|r| r.get::<&str, _>(0).map(ToOwned::to_owned))
            .unwrap_or_else(|| "Microsoft SQL Server".to_string());
        let short = full.lines().next().unwrap_or(&full).trim().to_string();
        Ok(ConnectionTestInfo {
            server_version: short,
            rtt_ms,
        })
    }

    async fn list_databases(&self) -> AdapterResult<Vec<String>> {
        let mut client = self.connect().await?;
        let rows = client
            .simple_query("SELECT name FROM sys.databases ORDER BY name")
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?
            .into_first_result()
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        self.release(client).await;
        let mut dbs: Vec<String> = rows
            .into_iter()
            .filter_map(|r| r.get::<&str, _>(0).map(ToOwned::to_owned))
            .collect();
        if !self.config.database.is_empty() {
            if let Some(pos) = dbs.iter().position(|d| d == &self.config.database) {
                let active = dbs.remove(pos);
                dbs.insert(0, active);
            }
        }
        Ok(dbs)
    }

    async fn list_schemas(&self) -> AdapterResult<Vec<String>> {
        let mut client = self.connect().await?;
        let rows = client
            .simple_query(
                "SELECT name FROM sys.schemas \
                 WHERE name NOT IN ('sys', 'INFORMATION_SCHEMA', 'guest') \
                   AND name NOT LIKE 'db_%' \
                 ORDER BY CASE WHEN name = 'dbo' THEN 0 ELSE 1 END, name",
            )
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?
            .into_first_result()
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        self.release(client).await;
        let schemas: Vec<String> = rows
            .into_iter()
            .filter_map(|r| r.get::<&str, _>(0).map(ToOwned::to_owned))
            .collect();
        Ok(if schemas.is_empty() {
            vec!["dbo".to_string()]
        } else {
            schemas
        })
    }

    async fn list_schema_objects(&self, schema: &str) -> AdapterResult<SchemaObjects> {
        let schemas = self.list_schemas().await?;
        let active_schema = if schema.is_empty() {
            schemas.first().map(String::as_str).unwrap_or("dbo")
        } else {
            schema
        };
        let mut client = self.connect().await?;
        let rows = client
            .query(
                "SELECT TABLE_NAME, TABLE_TYPE \
                 FROM INFORMATION_SCHEMA.TABLES \
                 WHERE TABLE_SCHEMA = @P1 \
                 ORDER BY TABLE_NAME",
                &[&active_schema],
            )
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?
            .into_first_result()
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        self.release(client).await;

        let mut tables = Vec::new();
        let mut views = Vec::new();
        for r in rows {
            let name = r.get::<&str, _>(0).unwrap_or_default().to_string();
            let ttype = r.get::<&str, _>(1).unwrap_or_default();
            if ttype.eq_ignore_ascii_case("VIEW") {
                views.push(SchemaObject {
                    object_type: SchemaObjectType::View,
                    name,
                    meta: "视图".to_string(),
                    schema: active_schema.to_string(),
                });
            } else {
                tables.push(SchemaObject {
                    object_type: SchemaObjectType::Table,
                    name,
                    meta: "表".to_string(),
                    schema: active_schema.to_string(),
                });
            }
        }
        let mut groups = BTreeMap::new();
        if !tables.is_empty() {
            groups.insert("数据表".to_string(), tables);
        }
        if !views.is_empty() {
            groups.insert("视图".to_string(), views);
        }
        Ok(SchemaObjects { schemas, groups })
    }

    async fn get_table_structure(&self, schema: &str, table: &str) -> AdapterResult<TableStructure> {
        let schema = if schema.is_empty() { "dbo" } else { schema };
        let mut client = self.connect().await?;
        let col_rows = client
            .query(
                "SELECT c.COLUMN_NAME, c.DATA_TYPE, c.IS_NULLABLE, c.COLUMN_DEFAULT, \
                        CASE WHEN EXISTS ( \
                            SELECT 1 FROM INFORMATION_SCHEMA.TABLE_CONSTRAINTS tc \
                            JOIN INFORMATION_SCHEMA.KEY_COLUMN_USAGE kcu \
                              ON tc.CONSTRAINT_NAME = kcu.CONSTRAINT_NAME \
                             AND tc.TABLE_SCHEMA = kcu.TABLE_SCHEMA \
                            WHERE tc.CONSTRAINT_TYPE = 'PRIMARY KEY' \
                              AND tc.TABLE_SCHEMA = c.TABLE_SCHEMA \
                              AND tc.TABLE_NAME = c.TABLE_NAME \
                              AND kcu.COLUMN_NAME = c.COLUMN_NAME \
                        ) THEN 1 ELSE 0 END AS IS_PK \
                 FROM INFORMATION_SCHEMA.COLUMNS c \
                 WHERE c.TABLE_SCHEMA = @P1 AND c.TABLE_NAME = @P2 \
                 ORDER BY c.ORDINAL_POSITION",
                &[&schema, &table],
            )
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?
            .into_first_result()
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        self.release(client).await;

        let columns: Vec<ColumnDef> = col_rows
            .into_iter()
            .map(|r| {
                let name = r.get::<&str, _>(0).unwrap_or_default().to_string();
                let data_type = r.get::<&str, _>(1).unwrap_or("nvarchar").to_string();
                let nullable = r.get::<&str, _>(2).unwrap_or("YES").eq_ignore_ascii_case("YES");
                let default_expr = r.get::<&str, _>(3).map(ToOwned::to_owned);
                let is_pk = r.get::<i32, _>(4).unwrap_or(0) != 0;
                ColumnDef {
                    name,
                    data_type,
                    is_pk,
                    is_auto_increment: false,
                    fk_table: None,
                    fk_column: None,
                    nullable,
                    default_expr,
                    comment: None,
                    enum_values: Vec::new(),
                }
            })
            .collect();

        let col_lines: Vec<String> = columns
            .iter()
            .map(|c| {
                let mut line = format!("  {} {}", quote_mssql_ident(&c.name), c.data_type);
                if !c.nullable {
                    line.push_str(" NOT NULL");
                }
                if let Some(def) = &c.default_expr {
                    line.push_str(&format!(" DEFAULT {def}"));
                }
                line
            })
            .collect();
        let ddl = format!(
            "CREATE TABLE {}.{} (\n{}\n);",
            quote_mssql_ident(schema),
            quote_mssql_ident(table),
            col_lines.join(",\n")
        );

        Ok(TableStructure {
            schema: schema.to_string(),
            table: table.to_string(),
            columns: columns.into(),
            indexes: Vec::new(),
            constraints: Vec::new(),
            ddl,
        })
    }

    async fn query_table_page(
        &self,
        query: &TableDataQuery,
        columns: &[ColumnDef],
    ) -> AdapterResult<TablePage> {
        let start = Instant::now();
        let schema = if query.schema.is_empty() {
            "dbo"
        } else {
            &query.schema
        };
        let projection = if columns.is_empty() {
            "*".to_string()
        } else {
            columns
                .iter()
                .map(|c| quote_mssql_ident(&c.name))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut sql = format!(
            "SELECT {projection} FROM {}.{}",
            quote_mssql_ident(schema),
            quote_mssql_ident(&query.table)
        );
        if let Some(w) = query
            .where_clause
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            sql.push_str(" WHERE ");
            sql.push_str(w);
        }
        let order_terms = build_stable_order_terms(
            DbDriver::Sqlserver,
            query.sort_col.as_deref(),
            query.sort_asc,
            columns,
            &[],
        );
        let order_by = if order_terms.is_empty() {
            "(SELECT NULL)".to_string()
        } else {
            order_terms.join(", ")
        };
        let fetch = query.limit.saturating_add(1);
        sql.push_str(&format!(
            " ORDER BY {order_by} OFFSET {} ROWS FETCH NEXT {fetch} ROWS ONLY",
            query.offset
        ));

        let mut client = self.connect().await?;
        let raw_rows = client
            .simple_query(&sql)
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?
            .into_first_result()
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;

        let mut rows: RowStore = raw_rows.into_iter().map(row_to_cells).collect();
        let has_more = rows.len() > query.limit;
        rows.truncate(query.limit);
        let where_empty = query
            .where_clause
            .as_deref()
            .unwrap_or("")
            .trim()
            .is_empty();
        let mut client_healthy = true;
        let total_estimate = if !has_more {
            (query.offset + rows.len()) as i64
        } else if where_empty {
            match client
                .query(
                    "SELECT CAST(COALESCE(SUM(p.rows), 0) AS BIGINT) \
                     FROM sys.partitions p \
                     JOIN sys.tables t ON p.object_id = t.object_id \
                     JOIN sys.schemas s ON t.schema_id = s.schema_id \
                     WHERE s.name = @P1 AND t.name = @P2 AND p.index_id IN (0, 1)",
                    &[&schema, &query.table],
                )
                .await
            {
                Ok(stream) => match stream.into_row().await {
                    Ok(row_opt) => row_opt
                        .and_then(|r| r.get::<i64, _>(0))
                        .filter(|&n| n > 0)
                        .unwrap_or(0),
                    Err(_) => {
                        client_healthy = false;
                        0
                    }
                },
                Err(_) => {
                    client_healthy = false;
                    0
                }
            }
        } else {
            0
        };
        if client_healthy {
            self.release(client).await;
        }
        Ok(TablePage {
            rows,
            has_more,
            total_estimate,
            elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
        })
    }

    async fn execute_sql(
        &self,
        sql: &str,
        read_only_override: bool,
    ) -> AdapterResult<QueryResult> {
        let start = Instant::now();
        ensure_read_only_sql(
            sql,
            read_only_override || self.config.read_only,
            velodb_core::SqlReadDialect::Sqlserver,
        )?;
        // User SQL can alter session state (USE / BEGIN TRAN / SET ROWCOUNT / #temp),
        // so execute on a dedicated fresh connection and do not return it to the shared pool.
        let mut client = self.connect_fresh().await?;
        let stream = client
            .simple_query(sql.trim())
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        let results = stream
            .into_results()
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        if let Some(first) = results.into_iter().next() {
            let (columns, column_types) = if let Some(row) = first.first() {
                (
                    row.columns().iter().map(|c| c.name().to_string()).collect(),
                    row.columns()
                        .iter()
                        .map(|c| format!("{:?}", c.column_type()))
                        .collect(),
                )
            } else {
                (Vec::new(), Vec::new())
            };
            let rows: RowStore = first.into_iter().map(row_to_cells).collect();
            let count = rows.len() as u64;
            Ok(QueryResult {
                columns,
                column_types,
                rows,
                affected_rows: count,
                elapsed_ms,
                message: tf!(
                    "✓ 返回 {count} 行 ({elapsed_ms:.1} ms)",
                    "✓ Returned {count} rows ({elapsed_ms:.1} ms)"
                ),
            })
        } else {
            Ok(QueryResult {
                columns: Vec::new(),
                column_types: Vec::new(),
                rows: RowStore::new(),
                affected_rows: 0,
                elapsed_ms,
                message: tf!(
                    "✓ 执行成功 ({elapsed_ms:.1} ms)",
                    "✓ Executed ({elapsed_ms:.1} ms)"
                ),
            })
        }
    }

    async fn explain_sql(&self, _: &str) -> AdapterResult<ExplainPlan> {
        Err(AdapterError::Query(
            tr(
                "SQL Server 暂未提供图形化执行计划",
                "Visual execution plans are not yet available for SQL Server",
            )
            .into(),
        ))
    }

    async fn commit_staged_changes(&self, _: &[StagedChange]) -> AdapterResult<u64> {
        Err(AdapterError::Query(
            tr(
                "SQL Server 网格暂为只读",
                "SQL Server data grid is currently read-only",
            )
            .into(),
        ))
    }

    async fn get_server_metrics(&self) -> AdapterResult<ServerMetrics> {
        Err(AdapterError::Query(
            tr(
                "SQL Server 暂未提供会话监控",
                "Session monitoring is not yet available for SQL Server",
            )
            .into(),
        ))
    }

    async fn cancel_session(&self, _: i32, _: bool) -> AdapterResult<bool> {
        Err(AdapterError::Query(
            tr(
                "SQL Server 暂未提供会话管理",
                "Session management is not yet available for SQL Server",
            )
            .into(),
        ))
    }

    async fn switch_database(&self, database: &str) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
        crate::switch_database_via_factory(self, database)
    }
}
