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

fn format_tds_column_type(ct: tiberius::ColumnType) -> String {
    use tiberius::ColumnType;
    match ct {
        ColumnType::Bit | ColumnType::Bitn => "bit".into(),
        ColumnType::Int1 => "tinyint".into(),
        ColumnType::Int2 => "smallint".into(),
        ColumnType::Int4 => "int".into(),
        ColumnType::Int8 => "bigint".into(),
        ColumnType::Intn => "int".into(),
        ColumnType::Float4 => "real".into(),
        ColumnType::Float8 | ColumnType::Floatn => "float".into(),
        ColumnType::Decimaln => "decimal".into(),
        ColumnType::Numericn => "numeric".into(),
        ColumnType::Money | ColumnType::Money4 => "money".into(),
        ColumnType::Guid => "uniqueidentifier".into(),
        ColumnType::BigVarChar | ColumnType::BigChar | ColumnType::Text => "varchar".into(),
        ColumnType::NVarchar | ColumnType::NChar | ColumnType::NText => "nvarchar".into(),
        ColumnType::BigVarBin | ColumnType::BigBinary | ColumnType::Image => "varbinary".into(),
        ColumnType::Datetime | ColumnType::Datetime4 | ColumnType::Datetimen => "datetime".into(),
        ColumnType::Daten => "date".into(),
        ColumnType::Timen => "time".into(),
        ColumnType::Datetime2 => "datetime2".into(),
        ColumnType::DatetimeOffsetn => "datetimeoffset".into(),
        ColumnType::Xml => "xml".into(),
        _ => "sql_variant".into(),
    }
}

fn format_bytes_human(bytes: i64) -> String {
    let b = bytes.max(0) as f64;
    if b >= 1_073_741_824.0 {
        format!("{:.2} GB", b / 1_073_741_824.0)
    } else if b >= 1_048_576.0 {
        format!("{:.1} MB", b / 1_048_576.0)
    } else if b >= 1024.0 {
        format!("{:.1} KB", b / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn extract_xml_attr(tag: &str, attr: &str) -> Option<String> {
    let needle = format!(r#"{attr}=""#);
    let start = tag.find(&needle)? + needle.len();
    let rest = &tag[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// Parses SQL Server `SHOWPLAN_XML` output into a structured `ExplainPlan` tree.
pub fn parse_mssql_showplan_xml(xml: &str) -> ExplainPlan {
    let mut nodes = Vec::new();
    let mut warnings = 0usize;
    let mut total_cost = 0.0f64;

    // Track nesting depth of `<RelOp ...>` tags.
    let mut depth = 0usize;
    let bytes = xml.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let Some(rel_end) = xml[i..].find('>') else {
                break;
            };
            let tag = &xml[i..=i + rel_end];
            if tag.starts_with("<RelOp ") || tag == "<RelOp>" {
                let phys_op = extract_xml_attr(tag, "PhysicalOp")
                    .unwrap_or_else(|| "Operator".to_string());
                let log_op = extract_xml_attr(tag, "LogicalOp").unwrap_or_default();
                let est_rows = extract_xml_attr(tag, "EstimateRows")
                    .unwrap_or_else(|| "0".to_string());
                let subtree_cost = extract_xml_attr(tag, "EstimatedTotalSubtreeCost")
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(0.0);
                if depth == 0 && subtree_cost > total_cost {
                    total_cost = subtree_cost;
                }
                let is_warn = phys_op.contains("Table Scan")
                    || phys_op.contains("Clustered Index Scan")
                    || phys_op.contains("Sort");
                if is_warn {
                    warnings += 1;
                }
                let detail = if !log_op.is_empty() && log_op != phys_op {
                    format!("{log_op} · est cost {subtree_cost:.4}")
                } else {
                    format!("est cost {subtree_cost:.4}")
                };
                nodes.push(ExplainNode {
                    depth,
                    operation: phys_op,
                    detail,
                    actual_rows: format!("~{est_rows}"),
                    time_pct: 0.0,
                    time_ms: format!("cost {subtree_cost:.4}"),
                    is_warn,
                });
                if !tag.ends_with("/>") {
                    depth += 1;
                }
            } else if tag.starts_with("</RelOp>") {
                depth = depth.saturating_sub(1);
            }
            i += rel_end + 1;
            continue;
        }
        i += 1;
    }

    if total_cost > 0.0 {
        for n in &mut nodes {
            if let Some(c) = n
                .time_ms
                .strip_prefix("cost ")
                .and_then(|s| s.parse::<f64>().ok())
            {
                n.time_pct = ((c / total_cost) * 100.0).clamp(0.0, 100.0);
            }
        }
    }

    if nodes.is_empty() {
        nodes.push(ExplainNode {
            depth: 0,
            operation: "SQL Server Showplan".to_string(),
            detail: tr("请查看原始 XML 执行计划", "Inspect raw XML execution plan").to_string(),
            actual_rows: "-".to_string(),
            time_pct: 100.0,
            time_ms: "-".to_string(),
            is_warn: false,
        });
    }

    ExplainPlan {
        total_time_ms: total_cost,
        planning_time_ms: 0.0,
        shared_hit_blocks: 0,
        warnings,
        nodes,
        raw_json: xml.to_string(),
    }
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
                        .map(|c| format_tds_column_type(c.column_type()))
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

    async fn explain_sql(&self, sql: &str) -> AdapterResult<ExplainPlan> {
        ensure_read_only_sql(sql, true, velodb_core::SqlReadDialect::Sqlserver)?;
        let body = strip_explain_prefix(sql);
        if body.is_empty() {
            return Err(AdapterError::Query(
                tr("请输入要分析的 SQL 查询", "Enter a SQL query to explain").into(),
            ));
        }
        let mut client = self.connect_fresh().await?;
        client
            .simple_query("SET SHOWPLAN_XML ON")
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?
            .into_results()
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        let xml = {
            let stream = client
                .simple_query(body)
                .await
                .map_err(|e| AdapterError::Query(e.to_string()))?;
            let rows = stream
                .into_first_result()
                .await
                .map_err(|e| AdapterError::Query(e.to_string()))?;
            rows.into_iter()
                .find_map(|r| row_to_cells(r).into_iter().next().flatten())
                .unwrap_or_default()
        };
        let _ = client.simple_query("SET SHOWPLAN_XML OFF").await;
        Ok(parse_mssql_showplan_xml(&xml))
    }

    async fn commit_staged_changes(&self, changes: &[StagedChange]) -> AdapterResult<u64> {
        if self.config.read_only {
            return Err(AdapterError::ReadOnlyViolation);
        }
        if changes.is_empty() {
            return Ok(0);
        }
        let mut client = self.connect_fresh().await?;
        client
            .simple_query("BEGIN TRANSACTION")
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?
            .into_results()
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;

        let mut total_affected = 0u64;
        for ch in changes {
            let stmt = velodb_core::sql_dialect::staged_statement_for_driver(
                DbDriver::Sqlserver,
                ch,
            );
            match client.execute(stmt.as_str(), &[]).await {
                Ok(res) => {
                    total_affected += res.total();
                }
                Err(e) => {
                    let _ = client.simple_query("ROLLBACK TRANSACTION").await;
                    return Err(AdapterError::Query(tf!(
                        "SQL Server 事务提交失败并已回滚: {e}",
                        "SQL Server transaction failed and rolled back: {e}"
                    )));
                }
            }
        }
        client
            .simple_query("COMMIT TRANSACTION")
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?
            .into_results()
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        Ok(total_affected)
    }

    async fn get_server_metrics(&self) -> AdapterResult<ServerMetrics> {
        let mut client = self.connect().await?;
        let sess_rows = client
            .simple_query(
                "SELECT TOP 50 \
                    CAST(s.session_id AS INT) AS pid, \
                    COALESCE(s.login_name, '') AS username, \
                    COALESCE(r.status, s.status, 'sleeping') AS state, \
                    CAST(COALESCE(r.total_elapsed_time, 0) AS BIGINT) AS elapsed_ms, \
                    COALESCE(SUBSTRING(t.text, 1, 500), '') AS query_text \
                 FROM sys.dm_exec_sessions s \
                 LEFT JOIN sys.dm_exec_requests r ON s.session_id = r.session_id \
                 OUTER APPLY sys.dm_exec_sql_text(r.sql_handle) t \
                 WHERE s.is_user_process = 1 \
                 ORDER BY CASE WHEN r.session_id IS NOT NULL THEN 0 ELSE 1 END, elapsed_ms DESC",
            )
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?
            .into_first_result()
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;

        let mut sessions = Vec::new();
        let mut active_count = 0i64;
        let mut idle_count = 0i64;
        let mut waiting_count = 0i64;
        for r in sess_rows {
            let pid = r.get::<i32, _>(0).unwrap_or(0);
            let username = r.get::<&str, _>(1).unwrap_or("").to_string();
            let state = r.get::<&str, _>(2).unwrap_or("sleeping").to_string();
            let elapsed_ms = r.get::<i64, _>(3).unwrap_or(0);
            let query = r.get::<&str, _>(4).unwrap_or("").trim().to_string();
            let state_lower = state.to_ascii_lowercase();
            if state_lower.contains("suspended") || state_lower.contains("wait") {
                waiting_count += 1;
            } else if state_lower == "running" || state_lower == "runnable" || !query.is_empty() {
                active_count += 1;
            } else {
                idle_count += 1;
            }
            let duration = if elapsed_ms >= 1000 {
                format!("{:.1}s", elapsed_ms as f64 / 1000.0)
            } else if elapsed_ms > 0 {
                format!("{elapsed_ms}ms")
            } else {
                "-".to_string()
            };
            sessions.push(SessionInfo {
                pid,
                username,
                state,
                duration,
                query,
            });
        }

        let mut client_healthy = true;
        let cache_hit_ratio = match client
            .simple_query(
                "SELECT \
                    CAST(a.cntr_value AS FLOAT) * 100.0 / NULLIF(CAST(b.cntr_value AS FLOAT), 0) \
                 FROM sys.dm_os_performance_counters a \
                 JOIN sys.dm_os_performance_counters b \
                   ON a.object_name = b.object_name \
                 WHERE a.counter_name = 'Buffer cache hit ratio' \
                   AND b.counter_name = 'Buffer cache hit ratio base'",
            )
            .await
        {
            Ok(stream) => match stream.into_row().await {
                Ok(row) => row.and_then(|r| r.get::<f64, _>(0)).unwrap_or(0.0),
                Err(_) => {
                    client_healthy = false;
                    0.0
                }
            },
            Err(_) => {
                client_healthy = false;
                0.0
            }
        };

        let mut top_tables = Vec::new();
        let mut total_data_bytes = 0i64;
        let mut total_index_bytes = 0i64;
        if client_healthy {
            match client
                .simple_query(
                    "SELECT TOP 20 \
                        s.name AS schema_name, \
                        t.name AS table_name, \
                        CAST(SUM(a.total_pages) * 8192 AS BIGINT) AS total_bytes, \
                        CAST(SUM(CASE WHEN p.index_id IN (0, 1) THEN a.used_pages ELSE 0 END) * 8192 AS BIGINT) AS data_bytes, \
                        CAST(SUM(CASE WHEN p.index_id > 1 THEN a.used_pages ELSE 0 END) * 8192 AS BIGINT) AS idx_bytes \
                     FROM sys.tables t \
                     JOIN sys.schemas s ON t.schema_id = s.schema_id \
                     JOIN sys.partitions p ON t.object_id = p.object_id \
                     JOIN sys.allocation_units a ON p.partition_id = a.container_id \
                     GROUP BY s.name, t.name \
                     ORDER BY total_bytes DESC",
                )
                .await
            {
                Ok(stream) => match stream.into_first_result().await {
                    Ok(rows) => {
                        for r in rows {
                            let schema = r.get::<&str, _>(0).unwrap_or("dbo").to_string();
                            let name = r.get::<&str, _>(1).unwrap_or("").to_string();
                            let total_b = r.get::<i64, _>(2).unwrap_or(0);
                            let data_b = r.get::<i64, _>(3).unwrap_or(0);
                            let idx_b = r.get::<i64, _>(4).unwrap_or(0);
                            total_data_bytes += data_b;
                            total_index_bytes += idx_b;
                            top_tables.push(TableStorageInfo {
                                schema,
                                name,
                                total_size: format_bytes_human(total_b),
                                data_size: format_bytes_human(data_b),
                                index_size: format_bytes_human(idx_b),
                            });
                        }
                    }
                    Err(_) => client_healthy = false,
                },
                Err(_) => client_healthy = false,
            }
        }
        if client_healthy {
            self.release(client).await;
        }

        let active_connections = (active_count + idle_count + waiting_count).max(sessions.len() as i64);
        Ok(ServerMetrics {
            active_connections,
            max_connections: 32767,
            active_count,
            idle_count,
            waiting_count,
            cache_hit_ratio,
            db_size: format_bytes_human(total_data_bytes + total_index_bytes),
            data_size: format_bytes_human(total_data_bytes),
            index_size: format_bytes_human(total_index_bytes),
            tps: 0,
            avg_latency_ms: 0.0,
            sessions,
            top_tables,
        })
    }

    async fn cancel_session(&self, pid: i32, terminate: bool) -> AdapterResult<bool> {
        if self.config.read_only {
            return Err(AdapterError::ReadOnlyViolation);
        }
        if !terminate {
            return Err(AdapterError::Query(
                tr(
                    "SQL Server 不支持单独取消查询，请使用「终止会话 (KILL)」",
                    "SQL Server does not support query-only cancellation; use Terminate Session (KILL) instead",
                )
                .into(),
            ));
        }
        if pid <= 50 {
            return Err(AdapterError::Query(
                tr("禁止终止 SQL Server 系统会话 (SPID ≤ 50)", "Refusing to kill SQL Server system session (SPID ≤ 50)").into(),
            ));
        }
        let mut client = self.connect_fresh().await?;
        client
            .simple_query(format!("KILL {pid}"))
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?
            .into_results()
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        Ok(true)
    }

    async fn switch_database(&self, database: &str) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
        crate::switch_database_via_factory(self, database)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mssql_showplan_xml_and_maps_standard_column_types() {
        let xml = r#"<ShowPlanXML><BatchSequence><Batch><Statements><StmtSimple><QueryPlan>
            <RelOp PhysicalOp="Sort" LogicalOp="Sort" EstimateRows="500" EstimatedTotalSubtreeCost="1.25">
                <Sort><RelOp PhysicalOp="Clustered Index Scan" LogicalOp="Clustered Index Scan" EstimateRows="500" EstimatedTotalSubtreeCost="0.50" /></Sort>
            </RelOp>
        </QueryPlan></StmtSimple></Statements></Batch></BatchSequence></ShowPlanXML>"#;
        let plan = parse_mssql_showplan_xml(xml);
        assert_eq!(plan.nodes.len(), 2);
        assert_eq!(plan.nodes[0].operation, "Sort");
        assert_eq!(plan.nodes[0].depth, 0);
        assert!(plan.nodes[0].is_warn);
        assert_eq!(plan.nodes[1].operation, "Clustered Index Scan");
        assert_eq!(plan.nodes[1].depth, 1);
        assert_eq!(plan.warnings, 2);
        assert!((plan.nodes[1].time_pct - 40.0).abs() < 0.1);

        assert_eq!(format_tds_column_type(tiberius::ColumnType::Int4), "int");
        assert_eq!(format_tds_column_type(tiberius::ColumnType::NVarchar), "nvarchar");
        assert_eq!(format_tds_column_type(tiberius::ColumnType::Guid), "uniqueidentifier");
    }
}
