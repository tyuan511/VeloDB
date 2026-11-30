use super::*;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

const WORKER: &str = concat!(
    include_str!("drivers/common.py"),
    "\n",
    include_str!("drivers/sql.py"),
    "\n",
    include_str!("drivers/documents.py"),
    "\n",
    include_str!("drivers/worker.py")
);

struct Worker {
    _child: Child,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
    // uv reports dependency resolution and Python startup failures on stderr.
    diagnostics: std::fs::File,
}

fn runtime() -> PathBuf {
    let installed = std::env::current_exe()
        .ok()
        .and_then(|p| Some(p.parent()?.parent()?.join("Helpers/uv")));
    let user = dirs::home_dir().map(|p| p.join(".local/bin/uv"));
    [
        installed,
        user,
        Some("/opt/homebrew/bin/uv".into()),
        Some("/usr/local/bin/uv".into()),
    ]
    .into_iter()
    .flatten()
    .find(|p| p.is_file())
    .unwrap_or_else(|| "uv".into())
}

impl Worker {
    fn start(driver: DbDriver) -> AdapterResult<Self> {
        let mut cmd = Command::new(runtime());
        cmd.args([
            "run",
            "--quiet",
            "--isolated",
            "--no-project",
            "--no-config",
            "--python",
            "3.12",
        ]);
        if !driver.uses_json() {
            cmd.args([
                "--with",
                "SQLAlchemy>=2.0.45,<2.1",
                "--with",
                "sqlglot==30.35.0",
            ]);
        }
        for package in driver.profile().packages {
            cmd.arg("--with").arg(package);
        }
        let diagnostics =
            tempfile::tempfile().map_err(|e| AdapterError::Connection(e.to_string()))?;
        let stderr = diagnostics
            .try_clone()
            .map_err(|e| AdapterError::Connection(e.to_string()))?;
        let mut child = cmd
            .args(["python", "-I", "-u", "-c", WORKER])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                AdapterError::Connection(format!("无法启动驱动环境 uv（源码运行请先安装 uv）：{e}"))
            })?;
        Ok(Self {
            input: child.stdin.take().unwrap(),
            output: BufReader::new(child.stdout.take().unwrap()).lines(),
            _child: child,
            diagnostics,
        })
    }

    async fn exchange(&mut self, req: &Value) -> std::io::Result<Value> {
        let mut msg = serde_json::to_vec(req)?;
        msg.push(b'\n');
        self.input.write_all(&msg).await?;
        let line = self.output.next_line().await?.ok_or_else(|| {
            use std::io::{Read, Seek, SeekFrom};
            let size = self.diagnostics.metadata().map(|s| s.len()).unwrap_or(0);
            let _ = self
                .diagnostics
                .seek(SeekFrom::Start(size.saturating_sub(1600)));
            let mut tail = String::new();
            let _ = self.diagnostics.read_to_string(&mut tail);
            std::io::Error::other(format!("驱动进程已退出。{tail}"))
        })?;
        Ok(serde_json::from_str(&line)?)
    }
}

pub struct ManagedAdapter {
    config: ConnectionConfig,
    worker: Mutex<Option<Worker>>,
}

impl ManagedAdapter {
    pub fn new(config: ConnectionConfig) -> AdapterResult<Self> {
        if config.driver.is_file_based() {
            if !config
                .file_path
                .as_deref()
                .is_some_and(|p| std::path::Path::new(p).is_absolute())
            {
                return Err(AdapterError::InvalidConfig("请选择数据库文件".into()));
            }
        } else {
            let uri = config
                .driver_uri
                .as_deref()
                .ok_or_else(|| AdapterError::InvalidConfig("请输入连接 URI".into()))?;
            if ConnectionConfig::from_uri(uri)?.driver != config.driver {
                return Err(AdapterError::InvalidConfig("URI 与数据库类型不匹配".into()));
            }
        }
        Ok(Self {
            config,
            worker: Mutex::new(None),
        })
    }

    async fn call<T: DeserializeOwned>(&self, op: &str, args: Value) -> AdapterResult<T> {
        let mut slot = self.worker.lock().await;
        // Taking ownership means a cancelled request drops the entire stream.
        // Its reply can never be mistaken for the next caller's reply.
        let mut worker = match slot.take() {
            Some(w) => w,
            None => Worker::start(self.config.driver)?,
        };
        let req = json!({"driver":self.config.driver, "uri":self.config.driver_uri, "file":self.config.file_path,
            "database":self.config.database, "read_only": self.config.read_only, "op":op, "args":args});
        let reply = tokio::time::timeout(Duration::from_secs(240), worker.exchange(&req))
            .await
            .map_err(|_| AdapterError::Connection("驱动启动或查询超时".into()))?
            .map_err(|e| AdapterError::Connection(e.to_string()))?;
        *slot = Some(worker);
        if let Some(e) = reply.get("error").and_then(Value::as_str) {
            return Err(AdapterError::Query(e.to_owned()));
        }
        serde_json::from_value(reply["result"].clone())
            .map_err(|e| AdapterError::Query(e.to_string()))
    }
}

#[async_trait]
impl DatabaseAdapter for ManagedAdapter {
    fn driver(&self) -> DbDriver {
        self.config.driver
    }
    fn config(&self) -> &ConnectionConfig {
        &self.config
    }
    async fn test_connection(&self) -> AdapterResult<ConnectionTestInfo> {
        let start = std::time::Instant::now();
        let server_version = self.call("test", Value::Null).await?;
        Ok(ConnectionTestInfo {
            server_version,
            rtt_ms: start.elapsed().as_millis() as u64,
        })
    }
    async fn list_databases(&self) -> AdapterResult<Vec<String>> {
        self.call("databases", Value::Null).await
    }
    async fn list_schemas(&self) -> AdapterResult<Vec<String>> {
        self.call("schemas", Value::Null).await
    }
    async fn list_schema_objects(&self, schema: &str) -> AdapterResult<SchemaObjects> {
        self.call("objects", json!({"schema":schema})).await
    }
    async fn get_table_structure(
        &self,
        schema: &str,
        table: &str,
    ) -> AdapterResult<TableStructure> {
        self.call("structure", json!({"schema":schema, "table":table}))
            .await
    }
    async fn query_table_page(
        &self,
        q: &TableDataQuery,
        _: &[ColumnDef],
    ) -> AdapterResult<TablePage> {
        self.call("page", json!(q)).await
    }
    async fn execute_sql(&self, sql: &str, read_only: bool) -> AdapterResult<QueryResult> {
        self.call(
            "query",
            json!({"text":sql,"locked": read_only || self.config.read_only}),
        )
        .await
    }
    async fn explain_sql(&self, sql: &str) -> AdapterResult<ExplainPlan> {
        self.call("explain", json!({"text":sql})).await
    }
    async fn commit_staged_changes(&self, _: &[StagedChange]) -> AdapterResult<u64> {
        Err(AdapterError::Query("此驱动的网格为只读".into()))
    }
    async fn get_server_metrics(&self) -> AdapterResult<ServerMetrics> {
        Err(AdapterError::Query("此驱动未提供会话监控".into()))
    }
    async fn cancel_session(&self, _: i32, _: bool) -> AdapterResult<bool> {
        Err(AdapterError::Query("此驱动未提供会话管理".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_examples_open_the_expected_adapter_and_survive_storage() {
        for driver in DbDriver::ALL {
            let config = ConnectionConfig::from_uri(driver.uri_placeholder()).unwrap();
            assert_eq!(config.driver, driver);
            let restored = serde_json::from_value(serde_json::to_value(config).unwrap()).unwrap();
            assert_eq!(create_adapter(restored).unwrap().driver(), driver);
            assert!(CATEGORIES.contains(&driver.profile().category));
        }
        assert!(DbDriver::Sqlserver.matches_search("Azure SQL"));
        assert!(DbDriver::Duckdb.matches_search("文件 分析"));
        assert!(DbDriver::Mongodb.matches_search("ATLAS"));
        assert!(!DbDriver::Mongodb.matches_search("键值"));
    }

    #[tokio::test]
    #[ignore = "requires VELODB_TEST_DRIVER_CASES containing seeded local services"]
    async fn live_driver_catalog_pages_and_queries() {
        let cases: Vec<Value> =
            serde_json::from_str(&std::env::var("VELODB_TEST_DRIVER_CASES").unwrap()).unwrap();
        for case in cases {
            let uri = case["uri"].as_str().unwrap();
            let cfg = ConnectionConfig::from_uri(uri).unwrap();
            let driver = cfg.driver;
            eprintln!("Testing {}", driver.display_name());
            let adapter = create_adapter(cfg).unwrap();
            adapter.test_connection().await.unwrap();
            assert!(!adapter.list_databases().await.unwrap().is_empty());
            let schema = adapter.list_schemas().await.unwrap().remove(0);
            let table = case["table"].as_str().unwrap();
            assert!(adapter
                .list_schema_objects(&schema)
                .await
                .unwrap()
                .groups
                .values()
                .flatten()
                .any(|o| o.name == table));
            let structure = adapter.get_table_structure(&schema, table).await.unwrap();
            assert!(!structure.columns.is_empty());
            let mut query = TableDataQuery {
                schema,
                table: table.into(),
                where_clause: None,
                sort_col: None,
                sort_asc: true,
                limit: 1,
                offset: 0,
            };
            let first = adapter
                .query_table_page(&query, &structure.columns)
                .await
                .unwrap();
            assert_eq!(first.rows.len(), 1);
            assert!(first.has_more);
            query.offset = 1;
            let second = adapter
                .query_table_page(&query, &structure.columns)
                .await
                .unwrap();
            assert_eq!(second.rows.len(), 1);
            let text = case["query"].as_str().unwrap();
            let result = adapter.execute_sql(text, true).await.unwrap();
            assert!(!result.rows.is_empty());
            assert!(adapter
                .execute_sql("DROP TABLE catalogqa", true)
                .await
                .is_err());
            if driver.supports_explain() {
                assert!(!adapter.explain_sql(text).await.unwrap().nodes.is_empty());
            }
        }
    }
}
