use crate::catalog::DbDriver;
use serde::{Deserialize, Serialize};
use std::backtrace::Backtrace;
use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const MAX_RECENT_QUERIES: usize = 5;
const MAX_SQL_PREVIEW_CHARS: usize = 500;
const MAX_SUMMARY_CHARS: usize = 160;
const MAX_CRASH_LOG_BYTES: usize = 256 * 1024;
const CRASH_LOG_FILE: &str = "crash.log";
const CRASH_PENDING_FILE: &str = "crash.pending.json";

static CRASH_CONTEXT: OnceLock<Mutex<CrashContext>> = OnceLock::new();
static HOOK_INSTALLED: OnceLock<()> = OnceLock::new();

#[derive(Debug, Clone)]
struct RecentQuery {
    timestamp: String,
    driver: Option<&'static str>,
    sql: String,
}

#[derive(Default)]
struct CrashContext {
    is_gui: bool,
    active_driver: Option<&'static str>,
    recent_queries: VecDeque<RecentQuery>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CrashPending {
    pub timestamp: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashNotice {
    pub timestamp: String,
    pub summary: String,
    pub log_path: PathBuf,
}

fn context_lock() -> &'static Mutex<CrashContext> {
    CRASH_CONTEXT.get_or_init(|| Mutex::new(CrashContext::default()))
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    let mut chars = trimmed.chars();
    let mut out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

fn sanitize_single_line(text: &str, max_chars: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&collapsed, max_chars)
}

pub fn crash_log_path() -> PathBuf {
    crate::config_dir().join(CRASH_LOG_FILE)
}

fn crash_pending_path_in(dir: &Path) -> PathBuf {
    dir.join(CRASH_PENDING_FILE)
}

pub fn record_driver(driver: DbDriver) {
    if let Ok(mut ctx) = context_lock().lock() {
        ctx.active_driver = Some(driver.display_name());
    }
}

pub fn clear_driver() {
    if let Ok(mut ctx) = context_lock().lock() {
        ctx.active_driver = None;
    }
}

pub fn record_sql(driver: Option<DbDriver>, sql: &str) {
    let preview = sanitize_single_line(sql, MAX_SQL_PREVIEW_CHARS);
    if preview.is_empty() {
        return;
    }
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    if let Ok(mut ctx) = context_lock().lock() {
        let driver_name = driver.map(DbDriver::display_name).or(ctx.active_driver);
        if ctx.recent_queries.len() >= MAX_RECENT_QUERIES {
            ctx.recent_queries.pop_front();
        }
        ctx.recent_queries.push_back(RecentQuery {
            timestamp: ts,
            driver: driver_name,
            sql: preview,
        });
    }
}

fn extract_panic_message(info: &PanicHookInfo<'_>) -> String {
    if let Some(s) = info.payload().downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = info.payload().downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic payload".to_string()
    }
}

fn format_report(
    timestamp: &str,
    thread_name: &str,
    location: &str,
    message: &str,
    active_driver: Option<&str>,
    recent_queries: &[RecentQuery],
    backtrace: &str,
) -> String {
    let mut out = String::new();
    out.push_str("=== VeloDeck Crash Report ===\n");
    out.push_str(&format!("Timestamp: {timestamp}\n"));
    out.push_str(&format!(
        "Version:   {} ({}/{})\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    out.push_str(&format!("Thread:    {thread_name}\n"));
    out.push_str(&format!("Location:  {location}\n"));
    out.push_str(&format!("Driver:    {}\n", active_driver.unwrap_or("none")));
    out.push_str(&format!("Panic:     {message}\n"));
    if recent_queries.is_empty() {
        out.push_str("RecentSQL: none\n");
    } else {
        out.push_str("RecentSQL:\n");
        for (idx, q) in recent_queries.iter().enumerate() {
            let drv = q.driver.unwrap_or("unknown");
            out.push_str(&format!(
                "  [{}] {} ({}) {}\n",
                idx + 1,
                q.timestamp,
                drv,
                q.sql
            ));
        }
    }
    out.push_str("Backtrace:\n");
    out.push_str(backtrace.trim_end());
    out.push_str("\n\n");
    out
}

fn write_report_to_dir(
    dir: &Path,
    report: &str,
    pending: Option<&CrashPending>,
) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let log_path = dir.join(CRASH_LOG_FILE);

    // Keep the tail if an existing crash log already exceeds the size budget.
    if let Ok(existing) = fs::read(&log_path) {
        if existing.len().saturating_add(report.len()) > MAX_CRASH_LOG_BYTES {
            let keep_target = MAX_CRASH_LOG_BYTES / 2;
            let tail_start = existing.len().saturating_sub(keep_target);
            let tail_str = String::from_utf8_lossy(&existing[tail_start..]);
            let aligned = match tail_str
                .find("=== VeloDeck Crash Report ===")
                .or_else(|| tail_str.find("=== VeloDB Crash Report ==="))
            {
                Some(idx) => &tail_str[idx..],
                None => tail_str.as_ref(),
            };
            let mut trimmed = String::with_capacity(aligned.len() + report.len() + 64);
            if !aligned.is_empty() {
                trimmed.push_str(aligned);
                if !trimmed.ends_with('\n') {
                    trimmed.push('\n');
                }
            }
            trimmed.push_str(report);
            fs::write(&log_path, trimmed.as_bytes())?;
        } else {
            let mut file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log_path)?;
            file.write_all(report.as_bytes())?;
        }
    } else {
        fs::write(&log_path, report.as_bytes())?;
    }

    if let Some(pending) = pending {
        if let Ok(json) = serde_json::to_string(pending) {
            let _ = fs::write(crash_pending_path_in(dir), json);
        }
    }
    Ok(log_path)
}

fn take_pending_notice_in(dir: &Path) -> Option<CrashNotice> {
    let pending_path = crash_pending_path_in(dir);
    let raw = fs::read_to_string(&pending_path).ok()?;
    let _ = fs::remove_file(&pending_path);
    let parsed: CrashPending = serde_json::from_str(&raw).ok()?;
    Some(CrashNotice {
        timestamp: parsed.timestamp,
        summary: parsed.summary,
        log_path: dir.join(CRASH_LOG_FILE),
    })
}

pub fn take_pending_crash_notice() -> Option<CrashNotice> {
    let dir = crate::config_dir();
    take_pending_notice_in(&dir)
}

pub fn open_crash_log(path: &Path) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}

pub fn install_panic_hook(gui_process: bool) {
    if let Ok(mut ctx) = context_lock().lock() {
        ctx.is_gui = gui_process;
    }
    HOOK_INSTALLED.get_or_init(|| {
        std::panic::set_hook(Box::new(|info| {
            let backtrace = Backtrace::force_capture();
            let timestamp = chrono::Local::now().to_rfc3339();
            let thread = std::thread::current();
            let thread_name = thread.name().unwrap_or("unnamed");
            let location = info
                .location()
                .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()))
                .unwrap_or_else(|| "unknown".to_string());
            let message = extract_panic_message(info);

            // Never block in a panic hook: a thread might have panicked while holding CRASH_CONTEXT.
            let (is_gui, active_driver, recent_queries) = match context_lock().try_lock() {
                Ok(guard) => (
                    guard.is_gui,
                    guard.active_driver,
                    guard.recent_queries.iter().cloned().collect::<Vec<_>>(),
                ),
                Err(_) => (false, None, Vec::new()),
            };

            let report = format_report(
                &timestamp,
                thread_name,
                &location,
                &message,
                active_driver,
                &recent_queries,
                &backtrace.to_string(),
            );

            let pending = is_gui.then(|| CrashPending {
                timestamp: timestamp.clone(),
                summary: sanitize_single_line(
                    &format!("{message} ({location})"),
                    MAX_SUMMARY_CHARS,
                ),
            });

            let dir = crate::config_dir();
            let log_path = write_report_to_dir(&dir, &report, pending.as_ref())
                .unwrap_or_else(|_| dir.join(CRASH_LOG_FILE));

            eprintln!(
                "VeloDeck panicked at {location}: {message}\nDiagnostic report saved to {}",
                log_path.display()
            );
        }));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_report_with_driver_sql_and_truncation() {
        let long_sql = format!("SELECT {} FROM users", "col, ".repeat(150));
        let truncated = sanitize_single_line(&long_sql, MAX_SQL_PREVIEW_CHARS);
        assert!(truncated.chars().count() <= MAX_SQL_PREVIEW_CHARS + 1);
        assert!(truncated.ends_with('…'));

        let queries = vec![RecentQuery {
            timestamp: "2026-12-04 23:20:00".to_string(),
            driver: Some("PostgreSQL"),
            sql: truncated.clone(),
        }];
        let report = format_report(
            "2026-12-04T23:20:01+08:00",
            "main",
            "src/ui/data_grid.rs:42:5",
            "index out of bounds",
            Some("PostgreSQL"),
            &queries,
            "   0: foo::bar",
        );
        assert!(report.contains("=== VeloDeck Crash Report ==="));
        assert!(report.contains(env!("CARGO_PKG_VERSION")));
        assert!(report.contains("Driver:    PostgreSQL"));
        assert!(report.contains("Location:  src/ui/data_grid.rs:42:5"));
        assert!(report.contains("Panic:     index out of bounds"));
        assert!(report.contains(&truncated));
        assert!(report.contains("0: foo::bar"));
    }

    #[test]
    fn crash_log_writes_rotates_and_consumes_pending_once() {
        let dir = tempfile::tempdir().unwrap();
        let pending = CrashPending {
            timestamp: "2026-12-04T23:20:01+08:00".to_string(),
            summary: "boom (src/main.rs:10:1)".to_string(),
        };
        let big_bt = "frame\n".repeat(40_000);
        let r1 = format_report(
            "t1",
            "main",
            "src/a.rs:1:1",
            "first",
            Some("SQLite"),
            &[],
            &big_bt,
        );
        let path = write_report_to_dir(dir.path(), &r1, Some(&pending)).unwrap();
        assert!(path.exists());

        let notice = take_pending_notice_in(dir.path()).unwrap();
        assert_eq!(notice.summary, "boom (src/main.rs:10:1)");
        assert_eq!(notice.log_path, path);
        // Second startup must not re-notify for the same crash.
        assert!(take_pending_notice_in(dir.path()).is_none());

        // Subsequent crash trims oversized history instead of growing unboundedly.
        let r2 = format_report(
            "t2",
            "main",
            "src/b.rs:2:2",
            "second",
            Some("MySQL"),
            &[],
            "0: second_bt",
        );
        write_report_to_dir(dir.path(), &r2, None).unwrap();
        let content = fs::read_to_string(&path).unwrap();
        assert!(content.contains("Panic:     second"));
        assert!(content.len() <= MAX_CRASH_LOG_BYTES);
    }
}
