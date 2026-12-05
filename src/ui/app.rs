use crate::adapter::{
    create_adapter_async, AdapterError, ConnectionConfig, DbDriver, ExportFormat, SchemaObjects,
    SshTunnelConfig, SslMode, StagedChange, StagedChangeKind, TableDataQuery, TablePage,
    TableStructure,
};
use crate::config::sync::{
    load_sync_config, merge_connections, merge_favorites, merge_snippets, pull_snapshot,
    push_snapshot, save_sync_config, test_sync_connection, SyncConfig, SyncSnapshot,
};
use crate::config::{
    append_execution_log, append_execution_logs, clear_execution_logs, load_connection_groups,
    load_connections, load_execution_logs, load_favorites, load_recent_quick_connections,
    load_settings, load_snippets, load_sql_drafts_for, normalize_connection_groups,
    now_execution_timestamp, save_connection_groups, save_connections, save_favorites,
    save_recent_quick_connections, save_settings, save_snippets, save_sql_drafts_for,
    sync_recent_quick_connections_on_save, upsert_recent_quick_connection, ExecutionLogEntry,
    ExecutionLogSource, SqlDraftTab,
};
use crate::i18n::{display_env_label, tr};
use crate::tf;
use crate::ui::state::{
    ActiveModal, AppData, ContextMenuState, DrawerTab, ExecutionLogConnFilter,
    ExecutionLogSourceFilter, HeaderContextMenu, InspectorViewMode, LauncherGroupFilter,
    LauncherViewMode, NewConnForm, SettingsCategory, SidebarContextMenu, SqlResultTab, SqlTabState,
    StructTab, TabContextMenu, TabItem, TabKind, TableDangerAction, TableRead, TableSubview,
    TableTabState,
};
use crate::ui::code_editor::{build_code_editor_state, new_code_editor_state, CodeEditorOptions};
use crate::ui::icons::hgi;
use crate::ui::sidebar::{build_sidebar_tooltip, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::sql_lsp::{SqlLspCatalog, SqlLspProvider};
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    deferred, div, prelude::*, px, AnyElement, App, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, KeyDownEvent, MouseButton, MouseMoveEvent, ParentElement, Render, Styled,
    Window,
};
use gpui_component::input::{EditorState, InputEvent, InputState};
use gpui_component::{
    ActiveTheme as _, Theme as ComponentTheme, ThemeMode as ComponentThemeMode, TitleBar,
};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::{Arc, OnceLock, RwLock};
use tokio::runtime::Handle as TokioHandle;

pub(crate) fn installed_font_names(cx: &App) -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(|| cx.text_system().all_font_names())
}

fn apply_settings_to_component_theme(
    settings: &crate::config::AppSettings,
    window: &Window,
    cx: &mut App,
    blink: Option<gpui_base::input::CursorBlink>,
) {
    let is_dark = match settings.theme.as_str() {
        "dark" => true,
        "light" => false,
        _ => matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        ),
    };
    let target_mode = if is_dark {
        ComponentThemeMode::Dark
    } else {
        ComponentThemeMode::Light
    };
    if cx.theme().mode != target_mode {
        ComponentTheme::change(target_mode, None, cx);
    }
    let installed = installed_font_names(cx);
    let ui_font: gpui::SharedString = settings.resolve_ui_font_family(installed).into();
    let mono_font: gpui::SharedString = settings.resolve_mono_font_family(installed).into();
    let fs = px(settings.effective_font_size());
    let editor_fs = px(settings.effective_editor_font_size());
    ComponentTheme::update(cx, |ct| {
        ct.font_family = ui_font;
        ct.mono_font_family = mono_font;
        ct.font_size = fs;
        ct.mono_font_size = editor_fs;
        if let Some(blink) = blink {
            ct.cursor_blink = blink;
        }
    });
    if let Some(blink) = blink {
        gpui_base::Theme::global_mut(cx).cursor_blink = blink;
    }
}

// Animate in a separate view so each frame only invalidates the progress bar.
pub(super) struct ConnectionProgressBar {
    height: f32,
}

impl Render for ConnectionProgressBar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui::AnimationExt as _;
        let accent = cx.theme().accent;
        let track = with_alpha(accent, 0.18);
        let h = px(self.height);
        div()
            .id("connection-progress")
            .w_full()
            .h(h)
            .rounded_full()
            .bg(track)
            .relative()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .w(gpui::relative(0.36))
                    .rounded_full()
                    .bg(accent)
                    .with_animation(
                        "connection-progress-slide",
                        gpui::Animation::new(std::time::Duration::from_millis(1100)).repeat(),
                        |this, delta| {
                            let eased = gpui::ease_in_out(delta);
                            this.left(gpui::relative(-0.36 + eased * 1.36))
                        },
                    ),
            )
    }
}

// Animate in a separate view so each frame only invalidates the spinner.
pub(super) struct LoadingSpinner {
    size: gpui::Pixels,
}

impl Render for LoadingSpinner {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_component::Sizable as _;
        gpui_component::spinner::Spinner::new()
            .with_size(self.size)
            .color(cx.theme().accent)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ConnectionLoadKind {
    Connect,
    SwitchDatabase { target_db: String },
    SwitchSchema { target_schema: String },
    RefreshMetadata,
    TestConnection,
}

impl ConnectionLoadKind {
    pub(super) fn is_sidebar_inline(&self) -> bool {
        matches!(
            self,
            Self::SwitchDatabase { .. }
                | Self::SwitchSchema { .. }
                | Self::RefreshMetadata
        )
    }
}

pub(super) struct ConnectionLoad {
    pub(super) kind: ConnectionLoadKind,
    pub(super) label: String,
    pub(super) bar: Entity<ConnectionProgressBar>,
    pub(super) spinner: Entity<LoadingSpinner>,
    task: tokio::task::AbortHandle,
}

impl Drop for ConnectionLoad {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Clone)]
pub(super) struct ExecutionLogContext {
    pub conn_id: Option<String>,
    pub conn_name: Option<String>,
    pub driver: Option<String>,
    pub database: Option<String>,
}

impl ExecutionLogContext {
    pub(super) fn build_entry(
        &self,
        source: ExecutionLogSource,
        sql: impl Into<Arc<str>>,
        elapsed_ms: f64,
        row_count: Option<usize>,
        affected_rows: Option<u64>,
        error_message: Option<String>,
    ) -> ExecutionLogEntry {
        ExecutionLogEntry {
            timestamp: now_execution_timestamp(),
            elapsed_ms: format!("{elapsed_ms:.1} ms"),
            sql: sql.into(),
            source,
            conn_id: self.conn_id.clone(),
            conn_name: self.conn_name.clone(),
            driver: self.driver.clone(),
            database: self.database.clone(),
            affected_rows,
            row_count,
            is_error: error_message.is_some(),
            error_message,
        }
    }
}

enum TableContent {
    Structure(TableStructure),
    Page(TablePage),
}

pub fn open_workspace_window(
    cx: &mut App,
    rt: TokioHandle,
    initial_conn: Option<ConnectionConfig>,
) -> anyhow::Result<gpui::WindowHandle<gpui_component::Root>> {
    let existing = cx.windows().len();
    let offset = px((existing % 6) as f32 * 28.0);
    let mut bounds = gpui::Bounds::centered(None, gpui::size(px(1440.0), px(900.0)), cx);
    bounds.origin.x += offset;
    bounds.origin.y += offset;
    let title = initial_conn
        .as_ref()
        .map(|c| format!("VeloDB — {}", c.name))
        .unwrap_or_else(|| "VeloDB".to_string());
    let options = gpui::WindowOptions {
        window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
        window_min_size: Some(gpui::size(px(900.0), px(620.0))),
        titlebar: Some(gpui::TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: Some(gpui::point(px(12.0), px(14.0))),
        }),
        app_owns_titlebar_drag: true,
        window_background: gpui::WindowBackgroundAppearance::Blurred,
        focus: true,
        show: true,
        ..Default::default()
    };

    crate::bench::record_startup_stage("window_open_begin");
    let handle = cx.open_window(options, move |window, cx| {
        crate::bench::record_startup_stage("native_window_ready");
        let app_view = cx.new(|cx| {
            let mut app = VeloDbApp::new(rt, window, cx);
            crate::bench::record_startup_stage("workspace_view_ready");
            if let Some(cfg) = initial_conn {
                app.connect_with_config(cfg, cx);
            }
            app
        });
        if let Some(bench) = crate::bench::bench_config() {
            install_bench_driver(bench, app_view.clone(), window, cx);
        }
        cx.new(|cx| gpui_component::Root::new(app_view, window, cx))
    })?;

    crate::bench::record_startup_stage("workspace_drawn");
    cx.activate(true);
    crate::bench::record_startup_stage("workspace_activated");
    Ok(handle)
}

fn install_bench_driver(
    bench: &'static crate::bench::BenchConfig,
    app_view: Entity<VeloDbApp>,
    window: &Window,
    cx: &App,
) {
    match bench.mode {
        crate::bench::BenchMode::Startup => {
            let window_create_ms = crate::bench::elapsed_since_start_ms();
            let runtime_init_ms = crate::bench::runtime_init_ms();
            window.on_next_frame(move |_window, cx| {
                let first_frame_ms = crate::bench::elapsed_since_start_ms();
                crate::bench::emit_bench_json(&serde_json::json!({
                    "mode": "startup",
                    "runtime_init_ms": runtime_init_ms,
                    "window_create_ms": window_create_ms,
                    "first_frame_ms": first_frame_ms,
                    "startup_stages_ms": crate::bench::startup_stages(),
                }));
                cx.quit();
            });
        }
        crate::bench::BenchMode::Idle => {
            window.on_next_frame(move |_window, _cx| {
                println!("VELODB_BENCH_READY");
                let _ = std::io::Write::flush(&mut std::io::stdout());
            });
        }
        crate::bench::BenchMode::GridScroll => {
            window
                .spawn(cx, async move |cx| {
                    let total_start = std::time::Instant::now();
                    // Phase 1: Wait for database connection
                    let connect_start = std::time::Instant::now();
                    loop {
                        if total_start.elapsed().as_secs() > 30 {
                            crate::bench::emit_bench_json(&serde_json::json!({
                                "mode": "grid_scroll",
                                "error": "timed out waiting for SQLite connection",
                            }));
                            let _ = cx.update(|_, cx| cx.quit());
                            return;
                        }
                        let connected = cx
                            .update(|_, cx| {
                                let app = app_view.read(cx);
                                app.data.is_connected && app.data.adapter.is_some()
                            })
                            .unwrap_or(false);
                        if connected {
                            break;
                        }
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(10))
                            .await;
                    }
                    let connect_ms = connect_start.elapsed().as_secs_f64() * 1000.0;

                    // Phase 2: Open target table & load benchmark page
                    let load_start = std::time::Instant::now();
                    let _ = cx.update(|window, cx| {
                        app_view.update(cx, |app, cx| {
                            app.open_table_tab("main", &bench.table, None, window, cx);
                            if let Some(ts) =
                                app.active_tab_mut().and_then(|t| t.table_state.as_mut())
                            {
                                if ts.limit != bench.limit {
                                    ts.limit = bench.limit;
                                    app.query_active_table(cx);
                                }
                            }
                        });
                    });

                    let (query_elapsed_ms, rows_loaded, col_count, row_store_heap_bytes) = loop {
                        if total_start.elapsed().as_secs() > 45 {
                            crate::bench::emit_bench_json(&serde_json::json!({
                                "mode": "grid_scroll",
                                "error": "timed out waiting for table page load",
                            }));
                            let _ = cx.update(|_, cx| cx.quit());
                            return;
                        }
                        let polled = cx
                            .update(|_, cx| {
                                let app = app_view.read(cx);
                                app.active_tab()
                                    .and_then(|t| t.table_state.as_ref())
                                    .map(|ts| {
                                        if let Some(err) = ts.load_error() {
                                            Err(err.clone())
                                        } else if ts.page_loaded && !ts.is_loading() {
                                            Ok(Some((
                                                ts.elapsed_ms,
                                                ts.rows.len(),
                                                ts.columns.len(),
                                                ts.rows.estimated_heap_bytes(),
                                            )))
                                        } else {
                                            Ok(None)
                                        }
                                    })
                            })
                            .ok()
                            .flatten();
                        match polled {
                            Some(Err(err)) => {
                                crate::bench::emit_bench_json(&serde_json::json!({
                                    "mode": "grid_scroll",
                                    "error": err,
                                }));
                                let _ = cx.update(|_, cx| cx.quit());
                                return;
                            }
                            Some(Ok(Some(info))) => break info,
                            _ => {
                                cx.background_executor()
                                    .timer(std::time::Duration::from_millis(10))
                                    .await;
                            }
                        }
                    };
                    let table_load_ms = load_start.elapsed().as_secs_f64() * 1000.0;
                    println!("VELODB_BENCH_PHASE:LOADED");
                    let _ = std::io::Write::flush(&mut std::io::stdout());

                    // Phase 3: Warmup layout, uniform_list bounds & glyph cache
                    for _ in 0..8 {
                        let _ = cx.update(|window, cx| {
                            app_view.update(cx, |app, cx| app.notify_workspace(cx));
                            let arena_clear = window.draw(cx);
                            arena_clear.clear(cx);
                        });
                    }

                    // Phase 4: Drive virtual scroll across frames & measure GPUI draw cost
                    println!("VELODB_BENCH_PHASE:SCROLL_START");
                    let _ = std::io::Write::flush(&mut std::io::stdout());
                    let total_steps = bench.scroll_steps.max(1);
                    let max_row = rows_loaded.saturating_sub(1);
                    let mut frame_ms = Vec::with_capacity(total_steps);

                    for cur in 0..total_steps {
                        let target_row = if max_row == 0 {
                            0
                        } else {
                            let phase_len = (total_steps / 3).max(1);
                            if cur < phase_len {
                                (cur * (max_row / 2)) / phase_len
                            } else if cur < phase_len * 2 {
                                match cur % 4 {
                                    0 => max_row,
                                    1 => max_row / 3,
                                    2 => (max_row * 3) / 4,
                                    _ => 0,
                                }
                            } else {
                                let k = cur - phase_len * 2;
                                max_row.saturating_sub(
                                    (k * max_row) / (total_steps - phase_len * 2).max(1),
                                )
                            }
                        };
                        let dt_ms = cx
                            .update(|window, cx| {
                                let frame_start = std::time::Instant::now();
                                app_view.update(cx, |app, cx| {
                                    if let Some(ts) = app
                                        .active_tab_mut()
                                        .and_then(|t| t.table_state.as_mut())
                                    {
                                        ts.vertical_scroll
                                            .scroll_to_item(target_row, gpui::ScrollStrategy::Top);
                                        let h_offset = ((cur % 16) as f32) * 32.0;
                                        let y = ts.horizontal_scroll.offset().y;
                                        ts.horizontal_scroll
                                            .set_offset(gpui::point(px(-h_offset), y));
                                    }
                                    app.notify_workspace(cx);
                                });
                                let arena_clear = window.draw(cx);
                                arena_clear.clear(cx);
                                frame_start.elapsed().as_secs_f64() * 1000.0
                            })
                            .unwrap_or(0.0);
                        frame_ms.push(dt_ms);
                        if cur % 15 == 0 {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(1))
                                .await;
                        }
                    }

                    let mut sorted = frame_ms.clone();
                    sorted.sort_by(|a, b| a.total_cmp(b));
                    let n = sorted.len().max(1);
                    let sum: f64 = sorted.iter().sum();
                    let mean_ms = sum / n as f64;
                    let p50_ms = sorted[n / 2];
                    let p95_ms = sorted[((n - 1) * 95) / 100];
                    let p99_ms = sorted[((n - 1) * 99) / 100];
                    let max_ms = *sorted.last().unwrap_or(&0.0);
                    let avg_fps = if mean_ms > 0.0 { 1000.0 / mean_ms } else { 0.0 };
                    let over_8_33ms = sorted.iter().filter(|&&v| v > 8.333).count();
                    let over_16_67ms = sorted.iter().filter(|&&v| v > 16.667).count();
                    crate::bench::emit_bench_json(&serde_json::json!({
                        "mode": "grid_scroll",
                        "table": bench.table,
                        "limit": bench.limit,
                        "rows_loaded": rows_loaded,
                        "col_count": col_count,
                        "row_store_heap_bytes": row_store_heap_bytes,
                        "connect_ms": connect_ms,
                        "table_load_ms": table_load_ms,
                        "query_elapsed_ms": query_elapsed_ms,
                        "frames": sorted.len(),
                        "mean_frame_ms": mean_ms,
                        "p50_frame_ms": p50_ms,
                        "p95_frame_ms": p95_ms,
                        "p99_frame_ms": p99_ms,
                        "max_frame_ms": max_ms,
                        "avg_fps": avg_fps,
                        "frames_over_8_33ms": over_8_33ms,
                        "frames_over_16_67ms": over_16_67ms,
                    }));
                    let _ = cx.update(|_, cx| cx.quit());
                })
                .detach();
        }
    }
}

/// Lazily allocated New/Edit Connection modal inputs — created only while
/// ActiveModal::NewConnection is open and dropped when the modal closes.
pub struct NewConnInputs {
    pub driver_search: Entity<InputState>,
    pub uri: Entity<InputState>,
    pub name: Entity<InputState>,
    pub group: Entity<InputState>,
    pub tag: Entity<InputState>,
    pub host: Entity<InputState>,
    pub port: Entity<InputState>,
    pub path: Entity<InputState>,
    pub db: Entity<InputState>,
    pub user: Entity<InputState>,
    pub pass: Entity<InputState>,
    pub ssh_host: Entity<InputState>,
    pub ssh_port: Entity<InputState>,
    pub ssh_user: Entity<InputState>,
    pub ssh_key: Entity<InputState>,
    pub ssh_secret: Entity<InputState>,
}

impl NewConnInputs {
    pub fn any_focused(&self, window: &Window, cx: &App) -> bool {
        self.driver_search.focus_handle(cx).is_focused(window)
            || self.uri.focus_handle(cx).is_focused(window)
            || self.name.focus_handle(cx).is_focused(window)
            || self.group.focus_handle(cx).is_focused(window)
            || self.tag.focus_handle(cx).is_focused(window)
            || self.host.focus_handle(cx).is_focused(window)
            || self.port.focus_handle(cx).is_focused(window)
            || self.path.focus_handle(cx).is_focused(window)
            || self.db.focus_handle(cx).is_focused(window)
            || self.user.focus_handle(cx).is_focused(window)
            || self.pass.focus_handle(cx).is_focused(window)
            || self.ssh_host.focus_handle(cx).is_focused(window)
            || self.ssh_port.focus_handle(cx).is_focused(window)
            || self.ssh_user.focus_handle(cx).is_focused(window)
            || self.ssh_key.focus_handle(cx).is_focused(window)
            || self.ssh_secret.focus_handle(cx).is_focused(window)
    }
}

/// Lazily allocated Cloud Sync (S3 / WebDAV) settings inputs — created only while
/// the Settings -> Sync pane is open and dropped immediately when Settings closes.
pub struct SyncSettingsInputs {
    pub s3_endpoint: Entity<InputState>,
    pub s3_region: Entity<InputState>,
    pub s3_bucket: Entity<InputState>,
    pub s3_key: Entity<InputState>,
    pub s3_ak: Entity<InputState>,
    pub s3_sk: Entity<InputState>,
    pub s3_token: Entity<InputState>,
    pub dav_endpoint: Entity<InputState>,
    pub dav_user: Entity<InputState>,
    pub dav_pass: Entity<InputState>,
    pub dav_path: Entity<InputState>,
}

impl SyncSettingsInputs {
    pub fn any_focused(&self, window: &Window, cx: &App) -> bool {
        self.s3_endpoint.focus_handle(cx).is_focused(window)
            || self.s3_region.focus_handle(cx).is_focused(window)
            || self.s3_bucket.focus_handle(cx).is_focused(window)
            || self.s3_key.focus_handle(cx).is_focused(window)
            || self.s3_ak.focus_handle(cx).is_focused(window)
            || self.s3_sk.focus_handle(cx).is_focused(window)
            || self.s3_token.focus_handle(cx).is_focused(window)
            || self.dav_endpoint.focus_handle(cx).is_focused(window)
            || self.dav_user.focus_handle(cx).is_focused(window)
            || self.dav_pass.focus_handle(cx).is_focused(window)
            || self.dav_path.focus_handle(cx).is_focused(window)
    }
}

/// Isolated GPUI child view for the left database object sidebar.
/// Wrapped via `Entity::cached(...)` so sidebar filtering/scrolling/expanding
/// splices in place without rebuilding the workspace, inspector, or chrome.
pub(super) struct SidebarView {
    app: gpui::WeakEntity<VeloDbApp>,
}

impl Render for SidebarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.app
            .update(cx, |app, app_cx| {
                let t = app.theme(window);
                div()
                    .size_full()
                    .flex()
                    .child(app.render_sidebar(&t, app_cx))
                    .into_any_element()
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}

/// Isolated GPUI child view for the active tab body (Data Grid, SQL Workbench,
/// Monitor, ER Diagram, or Redis detail). Wrapped via `Entity::cached(...)` so
/// 120Hz ER pan/zoom/hover, column/split resizing, and in-grid search splice
/// in place without rebuilding the sidebar, inspector, titlebar, or statusbar.
pub(super) struct WorkspacePaneView {
    app: gpui::WeakEntity<VeloDbApp>,
}

impl Render for WorkspacePaneView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.app
            .update(cx, |app, app_cx| {
                let t = app.theme(window);
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .min_h_0()
                    .child(app.render_active_tab_body(&t, app_cx))
                    .into_any_element()
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}

/// Isolated GPUI child view for the right-side Cell / Row Inspector drawer.
/// Wrapped via `Entity::cached(...)` so JSON tree toggles, editor typing, and
/// row-form search never re-render the main grid or sidebar.
pub(super) struct InspectorView {
    app: gpui::WeakEntity<VeloDbApp>,
}

impl Render for InspectorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.app
            .update(cx, |app, app_cx| {
                let t = app.theme(window);
                app.render_inspector(&t, window, app_cx)
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}

/// Isolated GPUI child view for active modal overlays.
/// Wrapped via `Entity::cached(...)` so typing in Command Palette, Settings,
/// New Connection, Global Search, or DB Dump never rebuilds the workspace behind it.
pub(super) struct ModalOverlayView {
    app: gpui::WeakEntity<VeloDbApp>,
}

impl Render for ModalOverlayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.app
            .update(cx, |app, app_cx| {
                let t = app.theme(window);
                app.render_active_modal(&t, window, app_cx)
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}

pub struct VeloDbApp {
    pub(super) sidebar_view: Entity<SidebarView>,
    pub(super) workspace_view: Entity<WorkspacePaneView>,
    pub(super) inspector_view: Entity<InspectorView>,
    pub(super) modal_view: Entity<ModalOverlayView>,
    pub(super) connection_import: super::connection_import::ImportDialog,
    pub(super) create_table_state: Option<super::state::CreateTableModalState>,
    pub(super) alter_structure_state: Option<super::state::AlterStructureModalState>,
    pub(super) redis_key_state: Option<super::state::RedisKeyModalState>,
    pub(super) mongo_doc_state: Option<super::state::MongoDocModalState>,
    pub(super) schema_diff_state: Option<super::state::SchemaDiffState>,
    pub(super) global_search_state: Option<super::state::GlobalSearchState>,
    pub(super) db_dump_state: Option<super::state::DbDumpState>,
    pub(super) er_diagram_state: Option<super::state::ErDiagramState>,
    pub(super) sql_param_state: Option<super::state::SqlParamModalState>,
    pub(super) last_sql_param_values: std::collections::HashMap<String, String>,
    pub(super) recently_closed_tabs: Vec<super::state::ClosedTabSnapshot>,
    pub(super) redis_browser: super::state::RedisBrowserState,
    pub(super) export_task: Option<tokio::task::AbortHandle>,
    pub(super) recent_drivers: crate::config::recent_drivers::RecentDrivers,
    pub(super) update_state: super::updates::UpdateState,
    pub(super) crash_notice: Option<crate::crash::CrashNotice>,
    pub(super) mcp_page: super::mcp_settings::McpPage,
    pub(super) window_cx: gpui::AsyncWindowContext,
    pub(super) sidebar_tree: Option<Rc<super::sidebar::SidebarTree>>,
    pub(super) sidebar_scroll: gpui::UniformListScrollHandle,
    pub(super) pending_connection: Option<ConnectionLoad>,
    toast_timer: Option<gpui::Task<()>>,
    monitor_timer: Option<gpui::Task<()>>,
    monitor_refresh_in_flight: bool,
    monitor_req_id: u64,
    pub(super) session_generation: u64,
    pub rt: TokioHandle,
    pub focus_handle: FocusHandle,
    pub data: AppData,
    pub sql_lsp_catalog: Arc<RwLock<SqlLspCatalog>>,

    // Native GPUI input states
    pub quick_uri_input: Entity<InputState>,
    pub launcher_search_input: Entity<InputState>,
    pub group_name_input: Entity<InputState>,
    pub sidebar_filter_input: Entity<InputState>,
    pub where_input: Entity<InputState>,
    pub(super) where_autocomplete: super::where_autocomplete::WhereAutocompleteState,
    pub inspector_editor_input: Option<Entity<EditorState>>,
    pub row_form_search_input: Entity<InputState>,
    pub row_form_edit_input: Entity<InputState>,
    pub(super) inspector_cache: super::inspector::InspectorCache,
    pub(super) inspector_tree: super::inspector::InspectorTree,
    pub cmd_search_input: Entity<InputState>,
    pub snippet_name_input: Entity<InputState>,
    pub snippet_search_input: Entity<InputState>,
    pub sql_result_search_input: Entity<InputState>,
    pub inline_cell_input: Entity<InputState>,
    pub rename_table_input: Entity<InputState>,
    pub create_db_input: Entity<InputState>,
    pub db_search_input: Entity<InputState>,
    pub schema_search_input: Entity<InputState>,
    pub columns_search_input: Entity<InputState>,
    pub exec_log_search_input: Entity<InputState>,
    pub grid_search_input: Entity<InputState>,
    pub page_jump_input: Entity<InputState>,
    pub import_new_table_input: Entity<InputState>,
    pub font_search_input: Entity<InputState>,

    // New connection form inputs (lazily created when New/Edit Connection modal opens)
    pub nc_inputs: Option<NewConnInputs>,

    // Cloud Sync (S3 / WebDAV) settings inputs (lazily created when Settings -> Sync opens)
    pub sync_inputs: Option<SyncSettingsInputs>,
    pub(super) last_rendered_language: crate::i18n::Language,
}

impl Focusable for VeloDbApp {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingForeignKey {
    pub child_schema: String,
    pub child_table: String,
    pub child_col: String,
    pub parent_col: String,
}

impl VeloDbApp {
    pub fn new(rt: TokioHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = load_settings();
        let active_language = crate::i18n::init(&settings.language);
        let connections = load_connections();
        let recent_quick_connections = load_recent_quick_connections();
        let connection_groups = load_connection_groups(&connections);
        let launcher_view = LauncherViewMode::from_setting(&settings.launcher_view_mode);
        let snippets = load_snippets();
        let favorites = load_favorites();
        let sync_config = load_sync_config();
        crate::bench::record_startup_stage("workspace_config_ready");

        let quick_uri_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "粘贴数据库连接 URI，如 postgresql://user:pass@host:5432/db",
                "Paste database URI, e.g. postgresql://user:pass@host:5432/db",
            ))
        });
        let launcher_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "搜索连接名称、地址、标签或数据库类型...",
                "Search connections by name, host, tag, or driver...",
            ))
        });
        let group_name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "输入分组名称（例如：生产业务、数据仓库、本地开发）",
                "Enter group name (e.g. Production, Analytics, Local Dev)",
            ))
        });
        let sidebar_filter_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr("搜索表、集合或键名...", "Search tables, collections, or keys..."))
        });
        let where_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("输入筛选条件…", "Enter filter condition…"))
        });
        let sql_lsp_catalog = Arc::new(RwLock::new(SqlLspCatalog::default()));
        let cmd_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "搜索表名、打开监控、切换连接或执行命令...",
                "Search tables, open monitor, switch connections, or run commands...",
            ))
        });
        let snippet_name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "输入片段名称（例如：月活用户统计）",
                "Enter snippet name (e.g. Monthly Active Users)",
            ))
        });
        let snippet_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr("搜索代码片段名称或 SQL…", "Search snippets by name or SQL…"))
        });
        cx.subscribe(&snippet_search_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.notify_modal(cx);
            }
        })
        .detach();
        let sql_result_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("筛选结果…", "Filter results…"))
        });
        cx.subscribe(&sql_result_search_input, |this, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                let q = input.read(cx).value().to_string();
                if let Some(ss) = this.active_tab_mut().and_then(|t| t.sql_state.as_mut()) {
                    ss.result_search_query = q;
                    ss.vertical_scroll
                        .scroll_to_item(0, gpui::ScrollStrategy::Top);
                }
                this.notify_workspace(cx);
            }
        })
        .detach();
        let inline_cell_input = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(&inline_cell_input, window, |this, input, ev: &InputEvent, window, cx| {
            match ev {
                InputEvent::PressEnter { .. } => {
                    this.commit_inline_cell_edit(window, cx);
                }
                InputEvent::Blur => {
                    if !input.focus_handle(cx).is_focused(window) {
                        this.commit_inline_cell_edit_inner(false, window, cx);
                    }
                }
                _ => {}
            }
        })
        .detach();
        let rename_table_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("输入新的表名...", "Enter new table name..."))
        });
        let create_db_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("例如 analytics", "e.g. analytics"))
        });
        let db_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("搜索数据库…", "Search databases…"))
        });
        let schema_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("搜索 Schema…", "Search schemas…"))
        });
        let columns_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("搜索列名或类型…", "Search columns or types…"))
        });
        let exec_log_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "搜索 SQL、连接、数据库或错误信息…",
                "Search SQL, connection, database, or error…",
            ))
        });
        let row_form_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("搜索字段名或值…", "Search field name or value…"))
        });
        let row_form_edit_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr("输入字段值，回车暂存", "Enter value, press Enter to stage"))
        });
        let grid_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr("在当前结果中查找…", "Find in current results…"))
        });
        let page_jump_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("页码", "Page")));
        let import_new_table_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "输入新表名，例如 imported_orders",
                "Enter new table name, e.g. imported_orders",
            ))
        });
        let font_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr("搜索已安装字体…", "Search installed fonts…"))
        });
        cx.subscribe(&font_search_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.notify_modal(cx);
            }
        })
        .detach();
        cx.subscribe(&import_new_table_input, |this, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.data.import_state.new_table_name = input.read(cx).value().to_string();
                this.notify_modal(cx);
            }
        })
        .detach();
        cx.subscribe_in(&grid_search_input, window, |this, input, ev: &InputEvent, _, cx| {
            match ev {
                InputEvent::Change => {
                    let q = input.read(cx).value().to_string();
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        ts.grid_search_query = q;
                        ts.grid_search_match_idx = 0;
                    }
                    this.notify_workspace(cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.jump_grid_search_match(true, cx);
                }
                _ => {}
            }
        })
        .detach();
        cx.subscribe_in(&page_jump_input, window, |this, input, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                let raw = input.read(cx).value().to_string();
                this.commit_page_jump(&raw, window, cx);
            }
        })
        .detach();
        cx.subscribe_in(&db_search_input, window, |this, input, ev: &InputEvent, _, cx| {
            match ev {
                InputEvent::Change => this.notify_sidebar(cx),
                InputEvent::PressEnter { .. } if this.data.db_dropdown_open => {
                    let q = input.read(cx).value().to_string();
                    if let Some(target) = this
                        .data
                        .databases
                        .iter()
                        .find(|db| super::sidebar::matches_search_query("", db, &q))
                        .cloned()
                    {
                        this.switch_database(target, cx);
                    }
                }
                _ => {}
            }
        })
        .detach();
        cx.subscribe_in(
            &schema_search_input,
            window,
            |this, input, ev: &InputEvent, _, cx| match ev {
                InputEvent::Change => this.notify_sidebar(cx),
                InputEvent::PressEnter { .. } if this.data.schema_dropdown_open => {
                    let q = input.read(cx).value().to_string();
                    if let Some(target) = this
                        .data
                        .schemas
                        .iter()
                        .find(|sch| super::sidebar::matches_search_query("", sch, &q))
                        .cloned()
                    {
                        this.refresh_schema(target, cx);
                    }
                }
                _ => {}
            },
        )
        .detach();
        cx.subscribe(&columns_search_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.notify_modal(cx);
            }
        })
        .detach();
        cx.subscribe(&exec_log_search_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.notify_modal(cx);
            }
        })
        .detach();
        cx.subscribe(&row_form_search_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.notify_inspector(cx);
            }
        })
        .detach();
        cx.subscribe_in(&row_form_edit_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.commit_row_form_edit(window, cx);
            }
        })
        .detach();

        // Subscribe to filter, WHERE and command palette inputs
        cx.subscribe_in(
            &launcher_search_input,
            window,
            |this, input, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.data.launcher_search = input.read(cx).value().to_string();
                    cx.notify();
                }
            },
        )
        .detach();

        cx.subscribe_in(
            &group_name_input,
            window,
            |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::PressEnter { .. })
                    && matches!(this.data.active_modal, ActiveModal::ManageGroup { .. })
                {
                    this.submit_group_modal(cx);
                }
            },
        )
        .detach();

        cx.subscribe_in(
            &quick_uri_input,
            window,
            |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::PressEnter { .. })
                    && (this.data.active_modal == ActiveModal::QuickUriConnect
                        || !this.data.is_connected)
                {
                    this.connect_quick_uri(cx);
                }
            },
        )
        .detach();

        cx.subscribe_in(
            &sidebar_filter_input,
            window,
            |this, input, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => {
                    this.data.sidebar_filter = input.read(cx).value().to_string();
                    this.notify_sidebar(cx);
                }
                InputEvent::PressEnter { .. } => {
                    if matches!(this.active_driver(), DbDriver::Redis | DbDriver::Valkey) {
                        let q = input.read(cx).value().to_string();
                        this.apply_redis_scan_pattern(&q, window, cx);
                    } else {
                        this.open_first_filtered_object(window, cx);
                    }
                }
                _ => {}
            },
        )
        .detach();

        cx.subscribe_in(
            &rename_table_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. })
                    && matches!(this.data.active_modal, ActiveModal::RenameTable { .. })
                {
                    this.confirm_rename_table(window, cx);
                }
            },
        )
        .detach();

        cx.subscribe_in(
            &create_db_input,
            window,
            |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => {
                    if matches!(
                        this.data.active_modal,
                        ActiveModal::CreateDatabase | ActiveModal::CreateMongoCollection
                    ) {
                        this.notify_modal(cx);
                    }
                }
                InputEvent::PressEnter { .. } => {
                    if matches!(this.data.active_modal, ActiveModal::CreateDatabase) {
                        this.confirm_create_database(window, cx);
                    } else if matches!(this.data.active_modal, ActiveModal::CreateMongoCollection) {
                        this.confirm_create_mongo_collection(window, cx);
                    }
                }
                _ => {}
            },
        )
        .detach();

        cx.subscribe_in(&where_input, window, |this, input, ev: &InputEvent, window, cx| {
            match ev {
                InputEvent::Change => {
                    let val = input.read(cx).value().to_string();
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        ts.where_clause = val;
                    }
                    if this.where_autocomplete.suppress_next_change {
                        this.where_autocomplete.suppress_next_change = false;
                    } else if input.focus_handle(cx).is_focused(window) {
                        this.refresh_where_autocomplete(false, cx);
                    } else {
                        this.where_autocomplete.close();
                    }
                    this.notify_workspace(cx);
                }
                InputEvent::Blur => {
                    this.close_where_autocomplete(cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.where_autocomplete.close();
                    this.apply_table_filter(input.read(cx).value().to_string(), cx);
                }
                _ => {}
            }
        })
        .detach();

        cx.subscribe_in(&cmd_search_input, window, |this, input, ev: &InputEvent, window, cx| {
            match ev {
                InputEvent::Change => {
                    this.data.cmd_query = input.read(cx).value().to_string();
                    this.data.cmd_selected_idx = 0;
                    this.notify_modal(cx);
                }
                InputEvent::PressEnter { .. } => {
                    if this.data.active_modal == ActiveModal::CommandPalette {
                        this.execute_selected_cmd(window, cx);
                    }
                }
                _ => {}
            }
        })
        .detach();

        cx.observe_window_appearance(window, |this, window, cx| {
            this.sync_component_theme(window, cx);
            cx.notify();
        })
        .detach();

        crate::bench::record_startup_stage("workspace_inputs_ready");
        let blink = gpui_base::input::CursorBlink::default()
            .with_idle_timeout(std::time::Duration::from_secs(10));
        apply_settings_to_component_theme(&settings, window, cx, Some(blink));
        crate::bench::record_startup_stage("workspace_theme_ready");

        let data = AppData {
            is_connected: false,
            connections,
            recent_quick_connections,
            connection_groups,
            launcher_filter: LauncherGroupFilter::All,
            launcher_driver_filter: None,
            launcher_search: String::new(),
            launcher_view,
            launcher_collapsed_groups: HashSet::new(),
            active_conn: None,
            adapter: None,
            server_version: "PostgreSQL".to_string(),
            rtt_ms: 0,
            sidebar_open: true,
            sidebar_resizing: false,
            inspector_resizing: false,
            sql_split_resizing: None,
            col_resizing: None,
            current_db: "postgres".to_string(),
            databases: vec!["postgres".to_string()],
            db_dropdown_open: false,
            current_schema: "public".to_string(),
            schemas: vec!["public".to_string()],
            schema_dropdown_open: false,
            schema_objects: Arc::default(),
            collapsed_groups: HashSet::new(),
            favorites,
            sidebar_filter: String::new(),
            sidebar_favorites_only: false,
            tabs: Vec::new(),
            active_tab_id: String::new(),
            staged_changes: Vec::new(),
            staged_nav_idx: 0,
            drawer_open: false,
            drawer_tab: DrawerTab::Cell,
            inspector_view_mode: InspectorViewMode::Editor,
            inspector_soft_wrap: true,
            inspector_is_null: false,
            row_form_only_modified: false,
            row_form_hide_null: false,
            row_form_editing_col: None,
            monitor_metrics: None,
            monitor_refresh_secs: None,
            monitor_hide_idle: false,
            monitor_armed_terminate_pid: None,
            settings,
            settings_cat: SettingsCategory::General,
            sync_status_msg: sync_config.last_sync_status.clone(),
            sync_config,
            sync_busy: false,
            snippets,
            // The log dialog already reloads from disk when opened. Don't read or
            // migrate potentially large history files on the launch path.
            execution_logs: Vec::new(),
            exec_log_conn_filter: ExecutionLogConnFilter::All,
            exec_log_source_filter: ExecutionLogSourceFilter::All,
            exec_log_only_errors: false,
            exec_log_expanded_idx: None,
            active_modal: ActiveModal::None,
            pending_dangerous_sql: None,
            open_dropdown: None,
            cmd_query: String::new(),
            cmd_selected_idx: 0,
            export_fmt: ExportFormat::Csv,
            export_state: Default::default(),
            import_state: Default::default(),
            new_conn: NewConnForm::default(),
            ctx_menu: ContextMenuState {
                open: false,
                x: 0.0,
                y: 0.0,
                row_idx: 0,
                col_idx: 0,
                is_sql: false,
            },
            header_ctx_menu: HeaderContextMenu::default(),
            sidebar_ctx_menu: SidebarContextMenu::default(),
            tab_ctx_menu: TabContextMenu::default(),
            toast: None,
        };

        let mcp_page = super::mcp_settings::McpPage::new();
        let weak_app = cx.entity().downgrade();
        let sidebar_view = cx.new(|_| SidebarView {
            app: weak_app.clone(),
        });
        let workspace_view = cx.new(|_| WorkspacePaneView {
            app: weak_app.clone(),
        });
        let inspector_view = cx.new(|_| InspectorView {
            app: weak_app.clone(),
        });
        let modal_view = cx.new(|_| ModalOverlayView { app: weak_app });

        let app = Self {
            sidebar_view,
            workspace_view,
            inspector_view,
            modal_view,
            connection_import: Default::default(),
            create_table_state: None,
            alter_structure_state: None,
            redis_key_state: None,
            mongo_doc_state: None,
            schema_diff_state: None,
            global_search_state: None,
            db_dump_state: None,
            er_diagram_state: None,
            sql_param_state: None,
            last_sql_param_values: std::collections::HashMap::new(),
            recently_closed_tabs: Vec::new(),
            redis_browser: super::state::RedisBrowserState {
                tree_mode: true,
                string_pretty_json: true,
                ..Default::default()
            },
            export_task: None,
            recent_drivers: crate::config::recent_drivers::RecentDrivers::load(),
            update_state: Default::default(),
            crash_notice: crate::crash::take_pending_crash_notice(),
            rt,
            window_cx: window.to_async(cx),
            sidebar_tree: None,
            sidebar_scroll: gpui::UniformListScrollHandle::new(),
            pending_connection: None,
            mcp_page,
            toast_timer: None,
            monitor_timer: None,
            monitor_refresh_in_flight: false,
            monitor_req_id: 0,
            session_generation: 0,
            focus_handle: cx.focus_handle(),
            data,
            sql_lsp_catalog,
            quick_uri_input,
            launcher_search_input,
            group_name_input,
            sidebar_filter_input,
            where_input,
            where_autocomplete: Default::default(),
            inspector_editor_input: None,
            row_form_search_input,
            row_form_edit_input,
            inspector_cache: Default::default(),
            inspector_tree: Default::default(),
            cmd_search_input,
            snippet_name_input,
            snippet_search_input,
            sql_result_search_input,
            inline_cell_input,
            rename_table_input,
            create_db_input,
            db_search_input,
            schema_search_input,
            columns_search_input,
            exec_log_search_input,
            grid_search_input,
            page_jump_input,
            import_new_table_input,
            font_search_input,
            nc_inputs: None,
            sync_inputs: None,
            last_rendered_language: active_language,
        };
        let mut app = app;
        app.focus_handle.focus(window, cx);
        cx.on_focus_lost(window, |app, window, cx| app.focus_handle.focus(window, cx))
            .detach();
        if app.data.settings.auto_check_updates {
            app.check_updates(cx);
        }
        if app.data.sync_config.enabled
            && app.data.sync_config.auto_sync_on_startup
            && app.data.sync_config.is_configured()
        {
            app.pull_sync_now(true, cx);
        }
        app
    }

    #[inline]
    pub fn notify_sidebar(&self, cx: &mut Context<Self>) {
        self.sidebar_view.update(cx, |_, cx| cx.notify());
    }

    #[inline]
    pub fn notify_workspace(&self, cx: &mut Context<Self>) {
        self.workspace_view.update(cx, |_, cx| cx.notify());
    }

    #[inline]
    pub fn notify_inspector(&self, cx: &mut Context<Self>) {
        self.inspector_view.update(cx, |_, cx| cx.notify());
    }

    #[inline]
    pub fn notify_modal(&self, cx: &mut Context<Self>) {
        self.modal_view.update(cx, |_, cx| cx.notify());
    }

    pub fn notify_all_views(&self, cx: &mut Context<Self>) {
        self.notify_sidebar(cx);
        self.notify_workspace(cx);
        self.notify_inspector(cx);
        self.notify_modal(cx);
        cx.notify();
    }

    pub fn refresh_localized_placeholders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::i18n::tr;
        let set_ph = |input: &Entity<InputState>, ph: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            input.update(cx, |s, cx| s.set_placeholder(ph, window, cx));
        };
        set_ph(
            &self.quick_uri_input,
            tr(
                "粘贴数据库连接 URI，如 postgresql://user:pass@host:5432/db",
                "Paste database URI, e.g. postgresql://user:pass@host:5432/db",
            ),
            window,
            cx,
        );
        set_ph(
            &self.launcher_search_input,
            tr(
                "搜索连接名称、地址、标签或数据库类型...",
                "Search connections by name, host, tag, or driver...",
            ),
            window,
            cx,
        );
        set_ph(
            &self.group_name_input,
            tr(
                "输入分组名称（例如：生产业务、数据仓库、本地开发）",
                "Enter group name (e.g. Production, Analytics, Local Dev)",
            ),
            window,
            cx,
        );
        set_ph(
            &self.sidebar_filter_input,
            tr("搜索表、集合或键名...", "Search tables, collections, or keys..."),
            window,
            cx,
        );
        set_ph(
            &self.where_input,
            tr("输入筛选条件…", "Enter filter condition…"),
            window,
            cx,
        );
        set_ph(
            &self.cmd_search_input,
            tr(
                "搜索表名、打开监控、切换连接或执行命令...",
                "Search tables, open monitor, switch connections, or run commands...",
            ),
            window,
            cx,
        );
        set_ph(
            &self.snippet_name_input,
            tr(
                "输入片段名称（例如：月活用户统计）",
                "Enter snippet name (e.g. Monthly Active Users)",
            ),
            window,
            cx,
        );
        set_ph(
            &self.snippet_search_input,
            tr("搜索代码片段名称或 SQL…", "Search snippets by name or SQL…"),
            window,
            cx,
        );
        set_ph(
            &self.sql_result_search_input,
            tr("筛选结果…", "Filter results…"),
            window,
            cx,
        );
        set_ph(
            &self.rename_table_input,
            tr("输入新的表名...", "Enter new table name..."),
            window,
            cx,
        );
        set_ph(
            &self.create_db_input,
            tr("例如 analytics", "e.g. analytics"),
            window,
            cx,
        );
        set_ph(
            &self.db_search_input,
            tr("搜索数据库…", "Search databases…"),
            window,
            cx,
        );
        set_ph(
            &self.schema_search_input,
            tr("搜索 Schema…", "Search schemas…"),
            window,
            cx,
        );
        set_ph(
            &self.columns_search_input,
            tr("搜索列名或类型…", "Search columns or types…"),
            window,
            cx,
        );
        set_ph(
            &self.exec_log_search_input,
            tr(
                "搜索 SQL、连接、数据库或错误信息…",
                "Search SQL, connection, database, or error…",
            ),
            window,
            cx,
        );
        set_ph(
            &self.row_form_search_input,
            tr("搜索字段名或值…", "Search field name or value…"),
            window,
            cx,
        );
        set_ph(
            &self.row_form_edit_input,
            tr("输入字段值，回车暂存", "Enter value, press Enter to stage"),
            window,
            cx,
        );
        set_ph(
            &self.grid_search_input,
            tr("在当前结果中查找…", "Find in current results…"),
            window,
            cx,
        );
        set_ph(&self.page_jump_input, tr("页码", "Page"), window, cx);
        set_ph(
            &self.import_new_table_input,
            tr(
                "输入新表名，例如 imported_orders",
                "Enter new table name, e.g. imported_orders",
            ),
            window,
            cx,
        );
        set_ph(
            &self.font_search_input,
            tr("搜索已安装字体…", "Search installed fonts…"),
            window,
            cx,
        );
        if let Some(st) = &self.db_dump_state {
            st.table_search_input.update(cx, |s, cx| {
                s.set_placeholder(tr("搜索要导出的表…", "Search tables to export…"), window, cx);
            });
        }
        if let Some(st) = &self.er_diagram_state {
            st.search_input.update(cx, |s, cx| {
                s.set_placeholder(tr("输入表名筛选…", "Filter tables…"), window, cx);
            });
        }
        if let Some(st) = &self.schema_diff_state {
            st.search_input.update(cx, |s, cx| {
                s.set_placeholder(tr("搜索…", "Search…"), window, cx);
            });
        }
        if let Some(st) = &self.global_search_state {
            st.query_input.update(cx, |s, cx| {
                s.set_placeholder(
                    tr(
                        "输入要跨表查找的值（如订单号、邮箱、ID）…",
                        "Enter value to search across tables (e.g. order ID, email)…",
                    ),
                    window,
                    cx,
                );
            });
            st.table_filter_input.update(cx, |s, cx| {
                s.set_placeholder(
                    tr(
                        "表名范围过滤（留空扫描当前库全部表）…",
                        "Filter table names (leave blank to scan all tables)…",
                    ),
                    window,
                    cx,
                );
            });
        }
        if let Some(st) = &self.sync_inputs {
            st.s3_endpoint.update(cx, |s, cx| {
                s.set_placeholder(
                    tr(
                        "https://s3.amazonaws.com 或 http://127.0.0.1:9000",
                        "https://s3.amazonaws.com or http://127.0.0.1:9000",
                    ),
                    window,
                    cx,
                );
            });
            st.s3_region.update(cx, |s, cx| {
                s.set_placeholder(tr("us-east-1 或 auto", "us-east-1 or auto"), window, cx);
            });
            st.s3_token.update(cx, |s, cx| {
                s.set_placeholder(
                    tr("可选（临时 STS 凭证）", "Optional (temporary STS token)"),
                    window,
                    cx,
                );
            });
            st.dav_endpoint.update(cx, |s, cx| {
                s.set_placeholder(
                    tr(
                        "https://dav.jianguoyun.com/dav/ 或 Nextcloud WebDAV 地址",
                        "https://dav.example.com/dav/ or Nextcloud WebDAV URL",
                    ),
                    window,
                    cx,
                );
            });
            st.dav_user.update(cx, |s, cx| {
                s.set_placeholder(tr("用户名 / 邮箱", "Username / Email"), window, cx);
            });
            st.dav_pass.update(cx, |s, cx| {
                s.set_placeholder(tr("密码 / 应用专用密码", "Password / App Password"), window, cx);
            });
        }
    }

    pub fn apply_language_preference(
        &mut self,
        pref: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.settings.language = pref.to_string();
        let resolved = crate::i18n::set_preference(pref);
        self.last_rendered_language = resolved;
        self.sidebar_tree = None;
        save_settings(&self.data.settings);
        self.maybe_auto_push_sync(cx);
        super::menus::refresh_menus(cx);
        self.refresh_localized_placeholders(window, cx);
        self.notify_all_views(cx);
        cx.refresh_windows();
    }

    pub fn sync_component_theme(&self, window: &Window, cx: &mut App) {
        apply_settings_to_component_theme(&self.data.settings, window, cx, None);
    }

    pub fn theme(&self, window: &Window) -> VeloTheme {
        let is_dark = match self.data.settings.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => matches!(
                window.appearance(),
                gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
            ),
        };
        let conn_color = if self.data.is_connected {
            self.data.active_conn.as_ref().map(|c| c.color.as_str())
        } else {
            None
        };
        VeloTheme::from_mode(
            is_dark,
            self.data.settings.vibrancy,
            conn_color,
            self.data.settings.effective_font_size(),
        )
    }

    pub fn show_toast(&mut self, msg: impl Into<String>, cx: &mut Context<Self>) {
        self.data.toast = Some(msg.into());
        cx.notify();
        self.toast_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(2400))
                .await;
            let _ = this.update(cx, |app, cx| {
                app.data.toast = None;
                cx.notify();
            });
        }));
    }

    pub fn active_tab(&self) -> Option<&TabItem> {
        self.data.tabs.iter().find(|t| t.id == self.data.active_tab_id)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut TabItem> {
        self.data.tabs.iter_mut().find(|t| t.id == self.data.active_tab_id)
    }

    pub fn active_sql_editor(&self) -> Option<&Entity<EditorState>> {
        self.active_tab()?.sql_state.as_ref().map(|tab| &tab.editor)
    }

    pub fn active_ddl_editor(&self) -> Option<&Entity<EditorState>> {
        self.active_tab()?
            .table_state
            .as_ref()?
            .ddl_editor
            .as_ref()
    }

    pub fn sync_all_editor_line_numbers(&self, window: &mut Window, cx: &mut Context<Self>) {
        let show_lines = self.data.settings.show_line_numbers;
        for sql in self.data.tabs.iter().filter_map(|tab| tab.sql_state.as_ref()) {
            sql.editor
                .update(cx, |ed, cx| ed.set_line_number(show_lines, window, cx));
        }
        for ts in self.data.tabs.iter().filter_map(|tab| tab.table_state.as_ref()) {
            if let Some(ed) = ts.ddl_editor.as_ref() {
                ed.update(cx, |ed, cx| ed.set_line_number(show_lines, window, cx));
            }
        }
        if let Some(ed) = self.inspector_editor_input.as_ref() {
            ed.update(cx, |ed, cx| ed.set_line_number(show_lines, window, cx));
        }
        if let Some(ed) = self.redis_browser.value_editor.as_ref() {
            ed.update(cx, |ed, cx| ed.set_line_number(show_lines, window, cx));
        }
        if let Some(st) = self.redis_key_state.as_ref() {
            st.value_input
                .update(cx, |ed, cx| ed.set_line_number(show_lines, window, cx));
        }
        if let Some(st) = self.mongo_doc_state.as_ref() {
            st.editor
                .update(cx, |ed, cx| ed.set_line_number(show_lines, window, cx));
        }
    }

    pub fn is_any_text_input_focused(&self, window: &Window, cx: &App) -> bool {
        self.quick_uri_input.focus_handle(cx).is_focused(window)
            || self.sidebar_filter_input.focus_handle(cx).is_focused(window)
            || self.where_input.focus_handle(cx).is_focused(window)
            || self.active_sql_editor().is_some_and(|editor| editor.focus_handle(cx).is_focused(window))
            || self.active_ddl_editor().is_some_and(|editor| editor.focus_handle(cx).is_focused(window))
            || self
                .inspector_editor_input
                .as_ref()
                .is_some_and(|ed| ed.focus_handle(cx).is_focused(window))
            || self
                .redis_browser
                .value_editor
                .as_ref()
                .is_some_and(|ed| ed.focus_handle(cx).is_focused(window))
            || self
                .global_search_state
                .as_ref()
                .is_some_and(|st| {
                    st.query_input.focus_handle(cx).is_focused(window)
                        || st.table_filter_input.focus_handle(cx).is_focused(window)
                })
            || self
                .schema_diff_state
                .as_ref()
                .is_some_and(|st| st.search_input.focus_handle(cx).is_focused(window))
            || self
                .db_dump_state
                .as_ref()
                .is_some_and(|st| st.table_search_input.focus_handle(cx).is_focused(window))
            || self
                .er_diagram_state
                .as_ref()
                .is_some_and(|st| st.search_input.focus_handle(cx).is_focused(window))
            || self.active_tab().and_then(|t| t.table_state.as_ref()).is_some_and(|ts| {
                ts.filter_conditions
                    .iter()
                    .any(|c| c.value_input.focus_handle(cx).is_focused(window))
            })
            || self
                .redis_browser
                .ttl_input
                .as_ref()
                .is_some_and(|inp| inp.focus_handle(cx).is_focused(window))
            || self
                .redis_browser
                .rename_input
                .as_ref()
                .is_some_and(|inp| inp.focus_handle(cx).is_focused(window))
            || self.redis_key_state.as_ref().is_some_and(|st| {
                st.value_input.focus_handle(cx).is_focused(window)
                    || st.key_input.focus_handle(cx).is_focused(window)
                    || st.ttl_input.focus_handle(cx).is_focused(window)
            })
            || self.cmd_search_input.focus_handle(cx).is_focused(window)
            || self.snippet_name_input.focus_handle(cx).is_focused(window)
            || self.snippet_search_input.focus_handle(cx).is_focused(window)
            || self.sql_result_search_input.focus_handle(cx).is_focused(window)
            || self.sql_param_state.as_ref().is_some_and(|st| {
                st.fields
                    .iter()
                    .any(|f| f.input.focus_handle(cx).is_focused(window))
            })
            || self.inline_cell_input.focus_handle(cx).is_focused(window)
            || self.rename_table_input.focus_handle(cx).is_focused(window)
            || self.create_db_input.focus_handle(cx).is_focused(window)
            || self.db_search_input.focus_handle(cx).is_focused(window)
            || self.schema_search_input.focus_handle(cx).is_focused(window)
            || self.columns_search_input.focus_handle(cx).is_focused(window)
            || self.exec_log_search_input.focus_handle(cx).is_focused(window)
            || self.row_form_search_input.focus_handle(cx).is_focused(window)
            || self.row_form_edit_input.focus_handle(cx).is_focused(window)
            || self.grid_search_input.focus_handle(cx).is_focused(window)
            || self.page_jump_input.focus_handle(cx).is_focused(window)
            || self.import_new_table_input.focus_handle(cx).is_focused(window)
            || self
                .nc_inputs
                .as_ref()
                .is_some_and(|ni| ni.any_focused(window, cx))
            || self
                .sync_inputs
                .as_ref()
                .is_some_and(|si| si.any_focused(window, cx))
            || self.create_table_state.as_ref().is_some_and(|st| {
                st.table_input.focus_handle(cx).is_focused(window)
                    || st.columns.iter().any(|c| {
                        c.name_input.focus_handle(cx).is_focused(window)
                            || c.type_input.focus_handle(cx).is_focused(window)
                            || c.default_input.focus_handle(cx).is_focused(window)
                    })
            })
            || self.alter_structure_state.as_ref().is_some_and(|st| {
                st.col_name_input.focus_handle(cx).is_focused(window)
                    || st.col_type_input.focus_handle(cx).is_focused(window)
                    || st.col_default_input.focus_handle(cx).is_focused(window)
                    || st.idx_name_input.focus_handle(cx).is_focused(window)
                    || st.idx_cols_input.focus_handle(cx).is_focused(window)
            })
            || self.redis_key_state.as_ref().is_some_and(|st| {
                st.key_input.focus_handle(cx).is_focused(window)
                    || st.ttl_input.focus_handle(cx).is_focused(window)
                    || st.value_input.focus_handle(cx).is_focused(window)
            })
            || self
                .mongo_doc_state
                .as_ref()
                .is_some_and(|st| st.editor.focus_handle(cx).is_focused(window))
            || self
                .global_search_state
                .as_ref()
                .is_some_and(|st| {
                    st.query_input.focus_handle(cx).is_focused(window)
                        || st.table_filter_input.focus_handle(cx).is_focused(window)
                })
            || self
                .schema_diff_state
                .as_ref()
                .is_some_and(|st| st.search_input.focus_handle(cx).is_focused(window))
            || self
                .db_dump_state
                .as_ref()
                .is_some_and(|st| st.table_search_input.focus_handle(cx).is_focused(window))
            || self
                .er_diagram_state
                .as_ref()
                .is_some_and(|st| st.search_input.focus_handle(cx).is_focused(window))
            || self.active_tab().and_then(|t| t.table_state.as_ref()).is_some_and(|ts| {
                ts.filter_conditions
                    .iter()
                    .any(|c| c.value_input.focus_handle(cx).is_focused(window))
            })
            || self
                .redis_browser
                .ttl_input
                .as_ref()
                .is_some_and(|i| i.focus_handle(cx).is_focused(window))
            || self
                .redis_browser
                .value_editor
                .as_ref()
                .is_some_and(|e| e.focus_handle(cx).is_focused(window))
    }

    pub fn save_active_tab_inputs(&mut self, cx: &App) {
        if self.active_tab().is_some_and(|tab| tab.kind == TabKind::Table) {
            let filter = self.where_input.read(cx).text().to_string();
            if let Some(ts) = self.active_tab_mut().and_then(|tab| tab.table_state.as_mut()) {
                ts.where_clause = filter;
                // Cancel transient inline edit/page-jump state so shared `inline_cell_input`
                // can never leak edits across table tabs.
                ts.editing_cell = None;
                ts.page_jump_open = false;
            }
        }
    }

    pub fn sync_inputs_for_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.where_autocomplete.close();
        if let Some(ss) = self.active_tab().and_then(|tab| tab.sql_state.as_ref()) {
            let editor = ss.editor.clone();
            let result_search = ss.result_search_query.clone();
            self.sql_result_search_input
                .update(cx, |s, cx| s.set_value(result_search, window, cx));
            editor.focus_handle(cx).focus(window, cx);
        } else if let Some(ts) = self.active_tab().and_then(|tab| tab.table_state.as_ref()) {
            let filter = ts.where_clause.clone();
            let search = ts.grid_search_query.clone();
            self.where_input.update(cx, |s, cx| s.set_value(filter, window, cx));
            self.grid_search_input
                .update(cx, |s, cx| s.set_value(search, window, cx));
        }
        self.sync_inspector_for_active_cell(window, cx);
    }

    pub fn activate_tab(&mut self, tab_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.active_tab_id == tab_id {
            return;
        }
        self.save_active_tab_inputs(cx);
        self.data.active_tab_id = tab_id;
        self.sync_inputs_for_active_tab(window, cx);
        cx.notify();
    }

    pub fn reorder_tab(&mut self, from_id: &str, to_index: usize, cx: &mut Context<Self>) {
        let Some(from_idx) = self.data.tabs.iter().position(|t| t.id == from_id) else {
            return;
        };
        if self.data.tabs.len() <= 1 {
            return;
        }
        let target_idx = to_index.min(self.data.tabs.len() - 1);
        if from_idx == target_idx {
            return;
        }
        let tab = self.data.tabs.remove(from_idx);
        self.data.tabs.insert(target_idx, tab);
        cx.notify();
    }

    pub(super) fn sync_after_tab_close(&mut self) {
        let live_ids: std::collections::HashSet<&str> =
            self.data.tabs.iter().map(|t| t.id.as_str()).collect();
        self.data
            .staged_changes
            .retain(|c| live_ids.contains(c.tab_id.as_str()));
        if !self.data.tabs.iter().any(|t| t.kind == TabKind::Monitor) {
            self.monitor_timer = None;
            self.monitor_refresh_in_flight = false;
            self.data.monitor_refresh_secs = None;
            self.data.monitor_armed_terminate_pid = None;
        }
    }

    pub(super) fn purge_closed_table_tabs(&mut self, schema: &str, table: &str) {
        self.recently_closed_tabs.retain(|snap| {
            !matches!(
                snap,
                super::state::ClosedTabSnapshot::Table {
                    schema: s,
                    table: t,
                    ..
                } if t == table && (schema.is_empty() || s == schema)
            )
        });
    }

    pub fn close_tab(&mut self, tab_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tab_inner(tab_id, true, window, cx);
    }

    fn close_tab_inner(
        &mut self,
        tab_id: &str,
        record_history: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pos) = self.data.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let was_active = self.data.active_tab_id == tab_id;
        if !was_active {
            self.save_active_tab_inputs(cx);
        }
        let removed = self.data.tabs.remove(pos);
        if record_history {
            self.record_closed_tab(&removed, cx);
        }
        if removed.kind == TabKind::ErDiagram {
            self.er_diagram_state = None;
        }
        self.sync_after_tab_close();
        if was_active {
            let next_id = if self.data.tabs.is_empty() {
                String::new()
            } else {
                let next_idx = pos.min(self.data.tabs.len() - 1);
                self.data.tabs[next_idx].id.clone()
            };
            self.data.active_tab_id = next_id;
            self.sync_inputs_for_active_tab(window, cx);
        }
        self.persist_sql_drafts(cx);
        cx.notify();
    }

    pub fn close_other_tabs(&mut self, keep_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.save_active_tab_inputs(cx);
        self.data.tabs.retain(|t| t.id == keep_id);
        if !self.data.tabs.iter().any(|t| t.kind == TabKind::ErDiagram) {
            self.er_diagram_state = None;
        }
        self.sync_after_tab_close();
        self.data.active_tab_id = self
            .data
            .tabs
            .first()
            .map(|t| t.id.clone())
            .unwrap_or_default();
        self.sync_inputs_for_active_tab(window, cx);
        self.persist_sql_drafts(cx);
        cx.notify();
    }

    pub fn close_tabs_to_right(
        &mut self,
        pivot_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pos) = self.data.tabs.iter().position(|t| t.id == pivot_id) else {
            return;
        };
        self.save_active_tab_inputs(cx);
        self.data.tabs.truncate(pos + 1);
        if !self.data.tabs.iter().any(|t| t.kind == TabKind::ErDiagram) {
            self.er_diagram_state = None;
        }
        self.sync_after_tab_close();
        if !self.data.tabs.iter().any(|t| t.id == self.data.active_tab_id) {
            self.data.active_tab_id = self
                .data
                .tabs
                .last()
                .map(|t| t.id.clone())
                .unwrap_or_default();
            self.sync_inputs_for_active_tab(window, cx);
        }
        self.persist_sql_drafts(cx);
        cx.notify();
    }

    fn record_closed_tab(&mut self, tab: &TabItem, cx: &Context<Self>) {
        let snap = match tab.kind {
            TabKind::Table => tab.table_state.as_ref().map(|ts| {
                super::state::ClosedTabSnapshot::Table {
                    schema: ts.schema.clone(),
                    table: ts.table.clone(),
                    where_clause: ts.applied_where_clause.clone(),
                    subview: ts.subview,
                }
            }),
            TabKind::Sql => tab.sql_state.as_ref().map(|ss| {
                super::state::ClosedTabSnapshot::Sql {
                    title: tab.title.clone(),
                    sql: ss.editor.read(cx).text().to_string(),
                    file_path: ss.file_path.clone(),
                }
            }),
            TabKind::Monitor => Some(super::state::ClosedTabSnapshot::Monitor),
            TabKind::ErDiagram => Some(super::state::ClosedTabSnapshot::ErDiagram),
        };
        if let Some(s) = snap {
            self.recently_closed_tabs.push(s);
            if self.recently_closed_tabs.len() > 15 {
                let overflow = self.recently_closed_tabs.len() - 15;
                self.recently_closed_tabs.drain(0..overflow);
            }
        }
    }

    pub fn reopen_last_closed_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snap) = self.recently_closed_tabs.pop() else {
            self.show_toast(tr("没有最近关闭的标签页", "No recently closed tabs"), cx);
            return;
        };
        match snap {
            super::state::ClosedTabSnapshot::Table {
                schema,
                table,
                where_clause,
                subview,
            } => {
                let wf = (!where_clause.trim().is_empty()).then_some(where_clause);
                self.open_table_tab_with_target_inner(
                    &schema,
                    &table,
                    wf,
                    subview,
                    StructTab::Columns,
                    true,
                    window,
                    cx,
                );
            }
            super::state::ClosedTabSnapshot::Sql {
                title,
                sql,
                file_path,
            } => {
                self.add_sql_tab_inner(Some(title), sql, file_path, window, cx);
            }
            super::state::ClosedTabSnapshot::Monitor => {
                self.open_monitor_tab(cx);
            }
            super::state::ClosedTabSnapshot::ErDiagram => {
                self.open_er_diagram_tab(window, cx);
            }
        }
        self.show_toast(tr("已重新打开关闭的标签页", "Reopened closed tab"), cx);
    }

    pub fn switch_tab_by_index(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.tabs.is_empty() {
            return;
        }
        let target = idx.min(self.data.tabs.len() - 1);
        let id = self.data.tabs[target].id.clone();
        self.activate_tab(id, window, cx);
    }

    pub fn cycle_tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.data.tabs.len();
        if len <= 1 {
            return;
        }
        let cur = self
            .data
            .tabs
            .iter()
            .position(|t| t.id == self.data.active_tab_id)
            .unwrap_or(0);
        let next = if forward {
            (cur + 1) % len
        } else {
            (cur + len - 1) % len
        };
        let id = self.data.tabs[next].id.clone();
        self.activate_tab(id, window, cx);
    }

    pub fn close_all_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.tabs.clear();
        self.data.active_tab_id.clear();
        self.er_diagram_state = None;
        self.sync_after_tab_close();
        self.persist_sql_drafts(cx);
        self.sync_inputs_for_active_tab(window, cx);
        cx.notify();
    }

    pub fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.active_modal = ActiveModal::CommandPalette;
        self.data.cmd_query.clear();
        self.data.cmd_selected_idx = 0;
        self.cmd_search_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.cmd_search_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn favorite_key(&self, schema: &str, name: &str) -> String {
        let conn_id = self
            .data
            .active_conn
            .as_ref()
            .map(|c| c.id.as_str())
            .unwrap_or("");
        format!("{conn_id}::{}::{schema}::{name}", self.data.current_db)
    }

    pub fn is_favorite(&self, schema: &str, name: &str) -> bool {
        self.data
            .favorites
            .contains(&self.favorite_key(schema, name))
    }

    pub fn current_schema_favorites(&self) -> HashSet<(String, String)> {
        let mut out = HashSet::new();
        for objects in self.data.schema_objects.values() {
            for obj in objects {
                if self.is_favorite(&obj.schema, &obj.name) {
                    out.insert((obj.schema.clone(), obj.name.clone()));
                }
            }
        }
        out
    }

    pub fn toggle_favorite(&mut self, schema: &str, name: &str, cx: &mut Context<Self>) {
        let key = self.favorite_key(schema, name);
        let added = if self.data.favorites.contains(&key) {
            self.data.favorites.remove(&key);
            false
        } else {
            self.data.favorites.insert(key);
            true
        };
        save_favorites(&self.data.favorites);
        self.maybe_auto_push_sync(cx);
        self.sidebar_tree = None;
        if added {
            self.show_toast(tf!("已收藏 {name}", "Favorited {name}"), cx);
        } else {
            self.show_toast(tf!("已取消收藏 {name}", "Removed {name} from favorites"), cx);
        }
        cx.notify();
    }

    pub fn active_driver(&self) -> DbDriver {
        self.data
            .active_conn
            .as_ref()
            .map(|c| c.driver)
            .unwrap_or(DbDriver::Postgres)
    }

    pub fn qualified_table_sql(&self, schema: &str, name: &str) -> String {
        build_qualified_table_sql(self.active_driver(), schema, name)
    }

    pub fn open_table_select_sql(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let qualified = self.qualified_table_sql(schema, table);
        let limit = self.data.settings.default_limit.max(1);
        let sql = match self.active_driver() {
            d if d.uses_json() => serde_json::to_string_pretty(&serde_json::json!({"collection":table,"limit":limit})).unwrap(),
            DbDriver::Sqlserver => format!("SELECT TOP ({limit}) * FROM {qualified};"),
            _ => format!("SELECT *\nFROM {qualified}\nLIMIT {limit};"),
        };
        self.add_sql_tab_with_sql(sql, window, cx);
        self.run_active_sql(window, cx);
    }

    pub fn open_table_count_sql(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let qualified = self.qualified_table_sql(schema, table);
        let sql = format!("SELECT COUNT(*) AS total_rows\nFROM {qualified};");
        self.add_sql_tab_with_sql(sql, window, cx);
        self.run_active_sql(window, cx);
    }

    pub fn copy_table_ddl(&mut self, schema: &str, table: &str, cx: &mut Context<Self>) {
        if let Some(ddl) = self
            .data
            .tabs
            .iter()
            .filter_map(|t| t.table_state.as_ref())
            .find(|ts| ts.schema == schema && ts.table == table)
            .and_then(|ts| ts.structure.as_ref())
            .map(|st| crate::ui::structure_view::format_ddl(&st.ddl, self.data.settings.tab_size))
        {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(ddl));
            self.show_toast(tf!("已复制 {table} 的 DDL", "Copied DDL for {table}"), cx);
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let sch = schema.to_string();
        let tbl = table.to_string();
        let tab_size = self.data.settings.tab_size;
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.get_table_structure(&sch, &tbl).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                match res {
                    Ok(Ok(st)) => {
                        let ddl = crate::ui::structure_view::format_ddl(&st.ddl, tab_size);
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(ddl));
                        app.show_toast(tf!("已复制 {} 的 DDL", "Copied DDL for {}", st.table), cx);
                    }
                    Ok(Err(e)) => app.show_toast(tf!("获取 DDL 失败: {e}", "Failed to get DDL: {e}"), cx),
                    Err(e) => app.show_toast(tf!("获取 DDL 失败: {e}", "Failed to get DDL: {e}"), cx),
                }
            });
        })
        .detach();
    }

    pub fn open_table_export(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table_tab_with_subview(schema, table, None, TableSubview::Data, window, cx);
        self.open_export_modal(crate::ui::state::ExportTarget::Table, cx);
    }

    pub fn open_table_import(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table_tab_with_subview(schema, table, None, TableSubview::Data, window, cx);
        self.open_import_modal(cx);
    }

    pub fn open_table_clone_sql(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sql = build_clone_table_sql(self.active_driver(), schema, table);
        self.add_sql_tab_with_sql(sql, window, cx);
        self.show_toast(
            tr(
                "已生成克隆表 SQL，请修改目标表名后运行",
                "Clone table SQL generated — update the target table name and run",
            ),
            cx,
        );
    }

    pub fn open_table_dml_template(
        &mut self,
        schema: &str,
        table: &str,
        kind: super::state::DmlTemplateKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let driver = self.active_driver();
        if let Some(cols) = self
            .data
            .tabs
            .iter()
            .filter_map(|t| t.table_state.as_ref())
            .find(|ts| ts.schema == schema && ts.table == table && !ts.columns.is_empty())
            .map(|ts| ts.columns.to_vec())
        {
            let sql = build_dml_template_sql(driver, schema, table, &cols, kind);
            self.add_sql_tab_with_sql(sql, window, cx);
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let sch = schema.to_string();
        let tbl = table.to_string();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res = rt
                    .spawn({
                        let sch = sch.clone();
                        let tbl = tbl.clone();
                        async move { adapter.get_table_structure(&sch, &tbl).await }
                    })
                    .await;
                let _ = this.update_in(cx, |app, window, cx| {
                    if app.session_generation != session {
                        return;
                    }
                    let cols = match res {
                        Ok(Ok(s)) => s.columns.to_vec(),
                        Ok(Err(e)) => {
                            app.show_toast(
                                tf!(
                                    "读取表结构失败，已使用占位列模板：{e}",
                                    "Failed to read table structure, using placeholder template: {e}"
                                ),
                                cx,
                            );
                            Vec::new()
                        }
                        Err(e) => {
                            app.show_toast(
                                tf!(
                                    "读取表结构失败，已使用占位列模板：{e}",
                                    "Failed to read table structure, using placeholder template: {e}"
                                ),
                                cx,
                            );
                            Vec::new()
                        }
                    };
                    let sql = build_dml_template_sql(driver, &sch, &tbl, &cols, kind);
                    app.add_sql_tab_with_sql(sql, window, cx);
                });
            })
            .detach();
    }

    pub fn open_create_database_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr("当前连接为只读模式，无法新建数据库", "Connection is read-only; cannot create database"),
                cx,
            );
            return;
        }
        let driver = self.active_driver();
        if !driver.supports_ddl() || !driver.can_switch_database() {
            self.show_toast(
                tr("当前数据库不支持新建库", "Creating databases is not supported for this driver"),
                cx,
            );
            return;
        }
        self.data.db_dropdown_open = false;
        self.create_db_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.data.active_modal = ActiveModal::CreateDatabase;
        self.create_db_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn confirm_create_database(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let db_name = self.create_db_input.read(cx).value().trim().to_string();
        if db_name.is_empty() {
            self.show_toast(tr("请输入数据库名称", "Please enter a database name"), cx);
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr("当前连接为只读模式，已阻止新建数据库", "Blocked in read-only mode"),
                cx,
            );
            return;
        }
        let driver = self.active_driver();
        let sql = format!("CREATE DATABASE {};", driver.quote_ident(&db_name));
        self.data.active_modal = ActiveModal::None;
        self.focus_handle.focus(window, cx);
        cx.notify();

        let log_ctx = self.execution_log_context();
        let sql_log = sql.clone();
        let started = std::time::Instant::now();
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.execute_sql(&sql, false).await })
                .await;
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                match res {
                    Ok(Ok(qres)) => {
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::DatabaseAdmin,
                            sql_log,
                            elapsed_ms,
                            None,
                            Some(qres.affected_rows),
                            None,
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        if !app.data.databases.iter().any(|d| d == &db_name) {
                            app.data.databases.push(db_name.clone());
                        }
                        app.switch_database(db_name.clone(), cx);
                        app.show_toast(
                            tf!("已创建并切换到数据库 {db_name}", "Created and switched to database {db_name}"),
                            cx,
                        );
                    }
                    Ok(Err(e)) => {
                        let msg = e.to_string();
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::DatabaseAdmin,
                            sql_log,
                            elapsed_ms,
                            None,
                            None,
                            Some(msg.clone()),
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        app.show_toast(
                            tf!("新建数据库失败: {msg}", "Failed to create database: {msg}"),
                            cx,
                        );
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::DatabaseAdmin,
                            sql_log,
                            elapsed_ms,
                            None,
                            None,
                            Some(msg.clone()),
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        app.show_toast(
                            tf!("新建数据库失败: {msg}", "Failed to create database: {msg}"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_rename_table_modal(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr("当前连接为只读模式，无法重命名表", "Connection is read-only; cannot rename table"),
                cx,
            );
            return;
        }
        self.rename_table_input
            .update(cx, |s, cx| s.set_value(table.to_string(), window, cx));
        self.data.active_modal = ActiveModal::RenameTable {
            schema: schema.to_string(),
            table: table.to_string(),
        };
        self.rename_table_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn confirm_rename_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ActiveModal::RenameTable { schema, table } = self.data.active_modal.clone() else {
            return;
        };
        let new_name = self.rename_table_input.read(cx).value().trim().to_string();
        if new_name.is_empty() {
            self.show_toast(tr("请输入新的表名", "Please enter a new table name"), cx);
            return;
        }
        if new_name == table {
            self.data.active_modal = ActiveModal::None;
            cx.notify();
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let read_only = self.data.active_conn.as_ref().is_some_and(|c| c.read_only);
        if read_only {
            self.show_toast(
                tr("当前连接为只读模式，已阻止重命名操作", "Rename blocked in read-only mode"),
                cx,
            );
            return;
        }
        let sql = build_rename_table_sql(self.active_driver(), &schema, &table, &new_name);
        self.data.active_modal = ActiveModal::None;
        self.focus_handle.focus(window, cx);
        cx.notify();

        let log_ctx = self.execution_log_context();
        let started = std::time::Instant::now();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let sql_run = sql.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.execute_sql(&sql_run, false).await })
                .await;
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                match res {
                    Ok(Ok(qres)) => {
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::DatabaseAdmin,
                            sql,
                            elapsed_ms,
                            None,
                            Some(qres.affected_rows),
                            None,
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        let old_key = app.favorite_key(&schema, &table);
                        if app.data.favorites.remove(&old_key) {
                            let new_key = app.favorite_key(&schema, &new_name);
                            app.data.favorites.insert(new_key);
                            save_favorites(&app.data.favorites);
                        }
                        for tab in &mut app.data.tabs {
                            if let Some(ts) = tab.table_state.as_mut() {
                                if ts.schema == schema && ts.table == table {
                                    ts.table = new_name.clone();
                                    tab.title = new_name.clone();
                                }
                            }
                        }
                        let cur_schema = app.data.current_schema.clone();
                        app.refresh_schema(cur_schema, cx);
                        app.show_toast(
                            tf!("已将表 {table} 重命名为 {new_name}", "Renamed table {table} to {new_name}"),
                            cx,
                        );
                    }
                    Ok(Err(e)) => {
                        let msg = e.to_string();
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::DatabaseAdmin,
                            sql,
                            elapsed_ms,
                            None,
                            None,
                            Some(msg.clone()),
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        app.show_toast(tf!("重命名失败: {msg}", "Rename failed: {msg}"), cx);
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::DatabaseAdmin,
                            sql,
                            elapsed_ms,
                            None,
                            None,
                            Some(msg.clone()),
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        app.show_toast(tf!("重命名失败: {msg}", "Rename failed: {msg}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_table_danger_modal(
        &mut self,
        action: TableDangerAction,
        schema: &str,
        table: &str,
        cx: &mut Context<Self>,
    ) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr(
                    "当前连接为只读模式，无法执行写/DDL 操作",
                    "Connection is read-only; write/DDL operations are disabled",
                ),
                cx,
            );
            return;
        }
        self.data.active_modal = ActiveModal::ConfirmTableAction {
            action,
            schema: schema.to_string(),
            table: table.to_string(),
        };
        cx.notify();
    }

    pub fn execute_table_danger_action(
        &mut self,
        action: TableDangerAction,
        schema: String,
        table: String,
        cx: &mut Context<Self>,
    ) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr("当前连接为只读模式，已阻止该操作", "Operation blocked in read-only mode"),
                cx,
            );
            return;
        }
        let sql = build_danger_table_sql(self.active_driver(), action, &schema, &table);
        self.data.active_modal = ActiveModal::None;
        cx.notify();

        let log_ctx = self.execution_log_context();
        let sql_log = sql.clone();
        let started = std::time::Instant::now();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res = rt
                    .spawn(async move { adapter.execute_sql(&sql, false).await })
                    .await;
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                let _ = this.update_in(cx, |app, window, cx| {
                    if app.session_generation != session {
                        return;
                    }
                    match res {
                        Ok(Ok(qres)) => {
                            let entry = log_ctx.build_entry(
                                ExecutionLogSource::DatabaseAdmin,
                                sql_log,
                                elapsed_ms,
                                None,
                                Some(qres.affected_rows),
                                None,
                            );
                            app.data.execution_logs = append_execution_log(entry);
                            match action {
                                TableDangerAction::Truncate => {
                                    let is_active_table = app
                                        .active_tab()
                                        .and_then(|t| t.table_state.as_ref())
                                        .is_some_and(|ts| ts.schema == schema && ts.table == table);
                                    if is_active_table {
                                        app.query_active_table(cx);
                                    }
                                    app.show_toast(tf!("已清空表 {table}", "Truncated table {table}"), cx);
                                }
                                TableDangerAction::Drop => {
                                    let key = app.favorite_key(&schema, &table);
                                    if app.data.favorites.remove(&key) {
                                        save_favorites(&app.data.favorites);
                                    }
                                    let tab_ids: Vec<String> = app
                                        .data
                                        .tabs
                                        .iter()
                                        .filter(|t| {
                                            t.table_state.as_ref().is_some_and(|ts| {
                                                ts.schema == schema && ts.table == table
                                            })
                                        })
                                        .map(|t| t.id.clone())
                                        .collect();
                                    for tid in tab_ids {
                                        app.close_tab_inner(&tid, false, window, cx);
                                    }
                                    app.purge_closed_table_tabs(&schema, &table);
                                    let cur_schema = app.data.current_schema.clone();
                                    app.refresh_schema(cur_schema, cx);
                                    app.show_toast(tf!("已删除表 {table}", "Dropped table {table}"), cx);
                                }
                            }
                        }
                        Ok(Err(e)) => {
                            let msg = e.to_string();
                            let entry = log_ctx.build_entry(
                                ExecutionLogSource::DatabaseAdmin,
                                sql_log,
                                elapsed_ms,
                                None,
                                None,
                                Some(msg.clone()),
                            );
                            app.data.execution_logs = append_execution_log(entry);
                            app.show_toast(tf!("执行失败: {msg}", "Execution failed: {msg}"), cx);
                        }
                        Err(e) => {
                            let msg = e.to_string();
                            let entry = log_ctx.build_entry(
                                ExecutionLogSource::DatabaseAdmin,
                                sql_log,
                                elapsed_ms,
                                None,
                                None,
                                Some(msg.clone()),
                            );
                            app.data.execution_logs = append_execution_log(entry);
                            app.show_toast(tf!("执行失败: {msg}", "Execution failed: {msg}"), cx);
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.data.sidebar_open = !self.data.sidebar_open;
        cx.notify();
    }

    pub(super) fn close_inspector(&mut self) {
        self.data.drawer_open = false;
        self.inspector_editor_input = None;
        self.inspector_cache = super::inspector::InspectorCache::default();
        self.inspector_tree.reset(false);
    }

    pub(super) fn toggle_inspector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.drawer_open {
            self.close_inspector();
        } else {
            self.data.drawer_open = true;
            self.sync_inspector_for_active_cell(window, cx);
        }
        cx.notify();
    }

    pub fn focus_sidebar_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.sidebar_open = true;
        self.sidebar_filter_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn open_first_filtered_object(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((schema, name)) = self.first_matching_openable_object() {
            self.open_table_tab(&schema, &name, None, window, cx);
            self.focus_handle.focus(window, cx);
        }
    }

    pub fn copy_active_cell(&mut self, cx: &mut Context<Self>) {
        let val = match self.active_tab() {
            Some(tab) if tab.kind == TabKind::Table => tab.table_state.as_ref().and_then(|ts| {
                ts.rows
                    .get(ts.selected_row)
                    .and_then(|r| r.get(ts.selected_col_idx))
                    .map(|v| v.as_deref().unwrap_or("NULL").to_string())
            }),
            Some(tab) if tab.kind == TabKind::Sql => tab.sql_state.as_ref().and_then(|ss| {
                let r = ss.selected_row?;
                let c = ss.selected_col_idx?;
                ss.active_result()
                    .and_then(|res| res.rows.get(r))
                    .and_then(|row| row.get(c))
                    .map(|v| v.as_deref().unwrap_or("NULL").to_string())
            }),
            _ => None,
        };
        if let Some(v) = val {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(v));
            self.show_toast(tr("已复制单元格值", "Copied cell value"), cx);
        }
    }

    pub fn move_grid_selection(
        &mut self,
        dr: isize,
        dc: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use super::data_grid::{column_width, reveal_grid_cell, ROW_NUMBER_WIDTH};
        let active_kind = self.active_tab().map(|t| t.kind);
        let mut changed = false;
        match active_kind {
            Some(TabKind::Table) => {
                if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                    if ts.subview != TableSubview::Data {
                        return;
                    }
                    let displayed_rows = super::data_grid::compute_displayed_table_rows(ts);
                    let visible_cols: Vec<usize> = ts
                        .columns
                        .iter()
                        .enumerate()
                        .filter(|(_, c)| !ts.hidden_cols.contains(&c.name))
                        .map(|(i, _)| i)
                        .collect();
                    if !displayed_rows.is_empty() && !visible_cols.is_empty() {
                        let cur_vis_r = displayed_rows
                            .iter()
                            .position(|&ri| ri == ts.selected_row)
                            .unwrap_or(0);
                        let new_vis_r = (cur_vis_r as isize + dr)
                            .clamp(0, (displayed_rows.len() - 1) as isize)
                            as usize;
                        let new_r = displayed_rows[new_vis_r];
                        let cur_vis = visible_cols
                            .iter()
                            .position(|&ci| ci == ts.selected_col_idx)
                            .unwrap_or(0);
                        let new_vis = (cur_vis as isize + dc)
                            .clamp(0, (visible_cols.len() - 1) as isize)
                            as usize;
                        let new_c = visible_cols[new_vis];
                        if new_r != ts.selected_row || new_c != ts.selected_col_idx {
                            let left = visible_cols[..new_vis]
                                .iter()
                                .fold(ROW_NUMBER_WIDTH, |x, &i| x + column_width(ts, &ts.columns[i]));
                            reveal_grid_cell(
                                &ts.vertical_scroll,
                                &ts.horizontal_scroll,
                                new_vis_r,
                                left,
                                column_width(ts, &ts.columns[new_c]),
                            );
                            ts.selected_row = new_r;
                            ts.selected_col_idx = new_c;
                            ts.editing_cell = None;
                            changed = true;
                        }
                    }
                }
            }
            Some(TabKind::Sql) => {
                if let Some(ss) = self.active_tab_mut().and_then(|t| t.sql_state.as_mut()) {
                    if ss.result_tab != SqlResultTab::Result {
                        return;
                    }
                    if let Some(res) = ss.active_result() {
                        let displayed_rows = super::sql_workbench::compute_sql_result_row_order(
                            &res.rows,
                            ss.sort_col_idx,
                            ss.sort_asc,
                            &ss.result_search_query,
                        );
                        if !displayed_rows.is_empty() && !res.columns.is_empty() {
                            let cur_vis_r = ss
                                .selected_row
                                .and_then(|sel| displayed_rows.iter().position(|&ri| ri == sel))
                                .unwrap_or(0);
                            let cur_c = ss.selected_col_idx.unwrap_or(0);
                            let new_vis_r = (cur_vis_r as isize + dr)
                                .clamp(0, (displayed_rows.len() - 1) as isize)
                                as usize;
                            let new_r = displayed_rows[new_vis_r];
                            let new_c = (cur_c as isize + dc)
                                .clamp(0, (res.columns.len() - 1) as isize)
                                as usize;
                            if ss.selected_row != Some(new_r) || ss.selected_col_idx != Some(new_c) {
                                let left = (0..new_c).fold(ROW_NUMBER_WIDTH, |x, i| {
                                    x + ss.column_width_for(i, res)
                                });
                                reveal_grid_cell(
                                    &ss.vertical_scroll,
                                    &ss.horizontal_scroll,
                                    new_vis_r,
                                    left,
                                    ss.column_width_for(new_c, res),
                                );
                                ss.selected_row = Some(new_r);
                                ss.selected_col_idx = Some(new_c);
                                ss.refresh_col_summary();
                                changed = true;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        if changed {
            self.sync_inspector_for_active_cell(window, cx);
            cx.notify();
        }
    }

    fn load_connection<T: Send + 'static>(
        &mut self,
        kind: ConnectionLoadKind,
        label: String,
        work: impl std::future::Future<Output = crate::adapter::AdapterResult<T>> + Send + 'static,
        on_success: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        // The newest navigation owns the progress indicator and the workspace.
        // Dropping the previous handle also cancels its outstanding catalog reads.
        self.pending_connection.take();
        let task = self.rt.spawn(work);
        let id = task.id();
        let bar_height = if kind.is_sidebar_inline() { 2.5 } else { 4.0 };
        let bar = cx.new(|_| ConnectionProgressBar {
            height: bar_height,
        });
        let spinner = cx.new(|_| LoadingSpinner { size: px(12.0) });
        self.pending_connection = Some(ConnectionLoad {
            kind,
            label,
            bar,
            spinner,
            task: task.abort_handle(),
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                let Some(load) = app.pending_connection.take_if(|load| load.task.id() == id) else {
                    return;
                };
                match result {
                    Ok(Ok(value)) => on_success(app, value, cx),
                    Ok(Err(e)) => app.show_toast(
                        tf!("{}失败：{e}", "{} failed: {e}", load.label),
                        cx,
                    ),
                    Err(e) => app.show_toast(
                        tf!("{}失败：{e}", "{} failed: {e}", load.label),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_new_window(
        &mut self,
        initial_conn: Option<ConnectionConfig>,
        cx: &mut Context<Self>,
    ) {
        let rt = self.rt.clone();
        cx.defer(move |cx| {
            if let Err(err) = open_workspace_window(cx, rt, initial_conn) {
                eprintln!("Failed to open new VeloDB window: {err}");
            }
        });
    }

    pub fn connect_with_config(&mut self, cfg: ConnectionConfig, cx: &mut Context<Self>) {
        self.open_database(cfg, false, cx);
    }

    fn open_database(&mut self, cfg: ConnectionConfig, switching: bool, cx: &mut Context<Self>) {
        crate::crash::record_driver(cfg.driver);
        if !self.data.staged_changes.is_empty() {
            self.show_toast(
                tr(
                    "请先提交或丢弃当前连接的暂存修改",
                    "Commit or discard staged changes before switching",
                ),
                cx,
            );
            return;
        }
        let (kind, label) = if switching {
            (
                ConnectionLoadKind::SwitchDatabase {
                    target_db: cfg.database.clone(),
                },
                tf!("切换数据库 {}", "Switching to database {}", cfg.database),
            )
        } else {
            (
                ConnectionLoadKind::Connect,
                tf!("连接 {}", "Connecting to {}", cfg.name),
            )
        };
        let existing_adapter = if switching {
            self.data.adapter.clone()
        } else {
            None
        };
        let cfg_name_for_title = cfg.name.clone();
        let work = async move {
            let adapter = if let Some(existing) = existing_adapter {
                existing.switch_database(&cfg.database).await?
            } else {
                create_adapter_async(cfg).await?
            };
            let info = if switching {
                None
            } else {
                Some(adapter.test_connection().await?)
            };
            let has_selected_db = !adapter.config().database.trim().is_empty();
            // Run database listing and initial schema object listing concurrently to
            // cut connection wall-clock latency by ~40-50%.
            let fetch_dbs = !switching && (!adapter.driver().is_mysql_family() || !has_selected_db);
            let dbs_fut = async {
                if fetch_dbs {
                    adapter.list_databases().await.unwrap_or_default()
                } else {
                    Vec::new()
                }
            };
            let objects_fut = async {
                if has_selected_db {
                    let schema = if adapter.driver().is_mysql_family() {
                        adapter.config().database.as_str()
                    } else {
                        ""
                    };
                    adapter.list_schema_objects(schema).await
                } else {
                    Ok(SchemaObjects {
                        schemas: Vec::new(),
                        groups: Default::default(),
                    })
                }
            };
            let (databases, objects_res) = tokio::join!(dbs_fut, objects_fut);
            let objects = objects_res?;
            Ok((adapter, info, databases, objects))
        };
        self.load_connection(
            kind,
            label,
            work,
            move |app, (adapter, info, databases, objects), cx| {
                if !app.data.staged_changes.is_empty() {
                    app.show_toast(
                        tr(
                            "请先提交或丢弃当前连接的暂存修改",
                            "Commit or discard staged changes before switching",
                        ),
                        cx,
                    );
                    return;
                }
                app.session_generation += 1;
                let cfg = adapter.config();
                let has_selected_db = !cfg.database.trim().is_empty();
                if cfg.driver.is_mysql_family() && has_selected_db {
                    app.data.databases = objects.schemas.clone();
                } else if !switching {
                    app.data.databases = databases;
                    if app.data.databases.is_empty() && has_selected_db {
                        app.data.databases.push(cfg.database.clone());
                    }
                }
                app.data.current_db = if has_selected_db {
                    cfg.database.clone()
                } else {
                    String::new()
                };
                let message = if let Some(info) = info {
                    app.data.rtt_ms = info.rtt_ms;
                    app.data.server_version = info.server_version;
                    tf!(
                        "已连接至 {} ({}ms)",
                        "Connected to {} ({}ms)",
                        cfg.name,
                        info.rtt_ms
                    )
                } else {
                    tf!("已切换数据库：{}", "Switched database: {}", app.data.current_db)
                };
                if !switching {
                    app.record_recent_quick_connection(cfg.clone());
                }
                if switching {
                    // Keep SQL drafts. Results and editable table views belong to the old database.
                    app.data.tabs.retain(|tab| tab.kind != TabKind::Table);
                    app.recently_closed_tabs
                        .retain(|s| !matches!(s, super::state::ClosedTabSnapshot::Table { .. }));
                    for sql in app
                        .data
                        .tabs
                        .iter_mut()
                        .filter_map(|tab| tab.sql_state.as_mut())
                    {
                        sql.results.clear();
                        sql.active_result_idx = 0;
                        sql.sort_col_idx = None;
                        sql.sort_asc = true;
                        sql.result_search_query.clear();
                        sql.pending_query = None;
                        sql.explainable_sql = None;
                        sql.explain = None;
                        sql.messages.clear();
                        sql.selected_row = None;
                        sql.selected_col_idx = None;
                        sql.col_summary_cache = None;
                        sql.is_loading = false;
                    }
                } else {
                    app.persist_sql_drafts(cx);
                    app.data.tabs.clear();
                    app.recently_closed_tabs.clear();
                    app.sql_param_state = None;
                    app.er_diagram_state = None;
                    app.schema_diff_state = None;
                    app.global_search_state = None;
                    app.db_dump_state = None;
                    app.create_table_state = None;
                    app.alter_structure_state = None;
                    app.redis_key_state = None;
                    app.mongo_doc_state = None;
                    app.data.import_state = super::state::ImportModalState::default();
                    if let Some(handle) = app.export_task.take() {
                        handle.abort();
                    }
                }
                if app.active_tab().is_none() {
                    app.data.active_tab_id.clear();
                }
                app.sql_param_state = None;
                app.monitor_timer = None;
                app.monitor_refresh_in_flight = false;
                app.data.monitor_refresh_secs = None;
                app.data.monitor_armed_terminate_pid = None;
                app.data.monitor_metrics = None;
                app.data.ctx_menu.open = false;
                app.data.header_ctx_menu.open = false;
                app.data.sidebar_ctx_menu.open = false;
                app.data.tab_ctx_menu.open = false;
                app.close_inspector();
                app.data.is_connected = true;
                app.data.active_conn = Some(cfg.clone());
                app.data.active_modal = ActiveModal::None;
                app.nc_inputs = None;
                app.sync_inputs = None;
                app.data.new_conn.editing_id = None;
                app.data.new_conn.source_recent_dsn = None;
                app.data.new_conn.return_to_manager = false;
                let schema = if !has_selected_db {
                    String::new()
                } else if cfg.driver.is_mysql_family() {
                    cfg.database.clone()
                } else {
                    objects.schemas.first().cloned().unwrap_or_default()
                };
                let connected_driver = cfg.driver;
                app.data.adapter = Some(adapter);
                app.set_schema(schema, objects, true);
                if matches!(
                    connected_driver,
                    DbDriver::Redis | DbDriver::Valkey
                ) {
                    app.redis_browser.reset_all();
                    app.load_redis_keys(cx);
                } else {
                    app.redis_browser.reset_all();
                    if !connected_driver.uses_json() {
                        app.prefetch_sql_lsp_columns(cx);
                    }
                }
                if app
                    .active_tab()
                    .is_some_and(|tab| tab.kind == TabKind::Monitor)
                {
                    app.refresh_monitor(cx);
                } else if app
                    .active_tab()
                    .is_some_and(|tab| tab.kind == TabKind::ErDiagram)
                {
                    app.refresh_er_diagram(cx);
                }
                let win_title = if app.data.current_db.is_empty() {
                    format!("VeloDB — {}", cfg_name_for_title)
                } else {
                    format!("VeloDB — {} ({})", cfg_name_for_title, app.data.current_db)
                };
                if !switching {
                    let conn_id_restore = app
                        .data
                        .active_conn
                        .as_ref()
                        .map(|c| c.id.clone())
                        .unwrap_or_default();
                    let this_weak = cx.weak_entity();
                    let _ = app.window_cx.update(|window, cx| {
                        window.set_window_title(&win_title);
                        let _ = this_weak.update(cx, |app, cx| {
                            app.restore_sql_drafts(&conn_id_restore, window, cx);
                        });
                    });
                } else {
                    let this_weak = cx.weak_entity();
                    let _ = app.window_cx.update(|window, cx| {
                        window.set_window_title(&win_title);
                        let _ = this_weak.update(cx, |app, cx| {
                            app.sql_result_search_input
                                .update(cx, |s, cx| s.set_value("", window, cx));
                        });
                    });
                }
                app.show_toast(message, cx);
            },
            cx,
        );
    }

    fn prefetch_sql_lsp_columns(&self, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let tables: Vec<(String, String)> = self
            .data
            .schema_objects
            .values()
            .flat_map(|v| v.iter())
            .filter(|o| {
                matches!(
                    o.object_type,
                    crate::adapter::SchemaObjectType::Table | crate::adapter::SchemaObjectType::View
                )
            })
            .take(25)
            .map(|o| (o.schema.clone(), o.name.clone()))
            .collect();
        if tables.is_empty() {
            return;
        }
        let lsp = self.sql_lsp_catalog.clone();
        let rt = self.rt.clone();
        let session = self.session_generation;
        cx.spawn(async move |this, cx| {
            let loaded: Vec<(String, Arc<[crate::adapter::ColumnDef]>)> = rt
                .spawn(async move {
                    let mut out = Vec::new();
                    for (sch, tbl) in tables {
                        if let Ok(st) = adapter.get_table_structure(&sch, &tbl).await {
                            out.push((tbl, st.columns));
                        }
                    }
                    out
                })
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |app, _| {
                if app.session_generation != session {
                    return;
                }
                if let Ok(mut cat) = lsp.write() {
                    for (tbl, cols) in loaded {
                        cat.update_table_columns(&tbl, cols);
                    }
                }
            });
        })
        .detach();
    }

    fn set_schema(&mut self, schema: String, objects: SchemaObjects, reset_columns: bool) {
        self.data.current_schema = schema;
        self.data.schemas = objects.schemas;
        self.sidebar_tree = None;
        self.data.schema_objects = Arc::new(objects.groups);
        self.data.db_dropdown_open = false;
        self.data.schema_dropdown_open = false;
        if let Ok(mut cat) = self.sql_lsp_catalog.write() {
            if reset_columns {
                cat.columns_by_table.clear();
                cat.columns_by_schema_table.clear();
                for table in self.data.tabs.iter().filter_map(|t| t.table_state.as_ref()) {
                    if table.schema == self.data.current_schema && table.structure.is_some() {
                        cat.update_schema_table_columns(
                            &table.schema,
                            &table.table,
                            Arc::clone(&table.columns),
                        );
                    }
                }
            }
            cat.set_runtime_adapter(
                self.data.adapter.clone(),
                Some(self.rt.clone()),
                self.session_generation,
            );
            cat.update_schema_objects(
                self.data.active_conn.as_ref().unwrap().driver,
                self.data.current_db.clone(),
                self.data.current_schema.clone(),
                self.data.databases.clone(),
                self.data.schemas.clone(),
                Arc::clone(&self.data.schema_objects),
            );
        }
    }

    pub fn disconnect(&mut self, cx: &mut Context<Self>) {
        crate::crash::clear_driver();
        self.persist_sql_drafts(cx);
        self.pending_connection.take();
        self.session_generation += 1;
        self.data.is_connected = false;
        self.data.active_conn = None;
        self.data.adapter = None;
        self.data.tabs.clear();
        self.data.active_tab_id.clear();
        self.data.staged_changes.clear();
        self.recently_closed_tabs.clear();
        self.sql_param_state = None;
        self.last_sql_param_values.clear();
        self.redis_browser.reset_all();
        self.schema_diff_state = None;
        self.global_search_state = None;
        self.db_dump_state = None;
        self.create_table_state = None;
        self.alter_structure_state = None;
        self.redis_key_state = None;
        self.mongo_doc_state = None;
        self.data.import_state = super::state::ImportModalState::default();
        if let Some(handle) = self.export_task.take() {
            handle.abort();
        }
        self.close_inspector();
        self.data.active_modal = ActiveModal::None;
        self.nc_inputs = None;
        self.sync_inputs = None;
        self.data.monitor_metrics = None;
        self.data.monitor_refresh_secs = None;
        self.data.monitor_armed_terminate_pid = None;
        self.monitor_timer = None;
        self.er_diagram_state = None;
        self.data.current_db.clear();
        self.data.databases.clear();
        self.data.current_schema.clear();
        self.data.schemas.clear();
        self.sidebar_tree = None;
        self.data.schema_objects = Arc::default();
        if let Ok(mut cat) = self.sql_lsp_catalog.write() {
            *cat = SqlLspCatalog::default();
        }
        let _ = self
            .window_cx
            .update(|window, _| window.set_window_title("VeloDB"));
        self.show_toast(tr("已断开连接", "Disconnected"), cx);
    }

    pub fn reconnect_active_connection(&mut self, cx: &mut Context<Self>) {
        let Some(mut cfg) = self.data.active_conn.clone() else {
            return;
        };
        if !self.data.current_db.is_empty() {
            cfg.database = self.data.current_db.clone();
        }
        let session = self.session_generation;
        let rt = self.rt.clone();
        self.show_toast(
            tr(
                "正在重建数据库连接与 SSH 隧道…",
                "Reconnecting database and SSH tunnel…",
            ),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let res: crate::adapter::AdapterResult<(
                Arc<dyn crate::adapter::DatabaseAdapter>,
                crate::adapter::ConnectionTestInfo,
            )> = rt
                .spawn(async move {
                    let adapter = create_adapter_async(cfg).await?;
                    let info = adapter.test_connection().await?;
                    Ok((adapter, info))
                })
                .await
                .map_err(|e| crate::adapter::AdapterError::Connection(e.to_string()))
                .and_then(|r| r);

            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session || !app.data.is_connected {
                    return;
                }
                match res {
                    Ok((adapter, info)) => {
                        app.data.adapter = Some(Arc::clone(&adapter));
                        app.data.rtt_ms = info.rtt_ms;
                        app.data.server_version = info.server_version;
                        if let Ok(mut cat) = app.sql_lsp_catalog.write() {
                            cat.set_runtime_adapter(
                                Some(Arc::clone(&adapter)),
                                Some(app.rt.clone()),
                                app.session_generation,
                            );
                        }
                        app.show_toast(
                            tf!(
                                "连接已重建 ({}ms)，所有标签页均已保留",
                                "Reconnected ({}ms); all tabs preserved",
                                info.rtt_ms
                            ),
                            cx,
                        );
                    }
                    Err(e) => {
                        app.show_toast(tf!("重新连接失败：{e}", "Reconnect failed: {e}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn switch_database(&mut self, db: String, cx: &mut Context<Self>) {
        self.data.db_dropdown_open = false;
        self.data.schema_dropdown_open = false;
        let Some(mut cfg) = self.data.active_conn.clone() else {
            return;
        };
        if cfg.database == db {
            self.pending_connection.take();
            cx.notify();
            return;
        }
        cfg.database = db;
        self.open_database(cfg, true, cx);
    }

    pub fn refresh_schema(&mut self, schema: String, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        self.data.schema_dropdown_open = false;
        self.data.db_dropdown_open = false;
        if self.data.current_db.is_empty() {
            self.load_connection(
                ConnectionLoadKind::RefreshMetadata,
                tr("刷新数据库列表", "Refreshing databases").to_string(),
                async move { adapter.list_databases().await },
                |app, databases, cx| {
                    app.data.databases = databases;
                    app.show_toast(tr("数据库列表已刷新", "Database list refreshed"), cx);
                },
                cx,
            );
            return;
        }
        let (kind, label) = if schema == self.data.current_schema {
            (
                ConnectionLoadKind::RefreshMetadata,
                tf!("刷新 {schema} 的元数据", "Refreshing metadata for {schema}"),
            )
        } else {
            (
                ConnectionLoadKind::SwitchSchema {
                    target_schema: schema.clone(),
                },
                tf!("切换 Schema 至 {schema}", "Switching schema to {schema}"),
            )
        };
        self.load_connection(
            kind,
            label,
            async move {
                let objects = adapter.list_schema_objects(&schema).await?;
                Ok((schema, objects))
            },
            |app, (schema, objects), cx| {
                let changed = app.data.current_schema != schema;
                app.set_schema(schema, objects, changed);
                app.show_toast(tr("元数据已刷新", "Metadata refreshed"), cx);
            },
            cx,
        );
    }

    pub fn open_table_tab(
        &mut self,
        schema: &str,
        table: &str,
        where_filter: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table_tab_with_subview(
            schema,
            table,
            where_filter,
            TableSubview::Data,
            window,
            cx,
        );
    }

    pub fn open_table_tab_with_subview(
        &mut self,
        schema: &str,
        table: &str,
        where_filter: Option<String>,
        subview: TableSubview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table_tab_with_target(
            schema,
            table,
            where_filter,
            subview,
            StructTab::Columns,
            window,
            cx,
        );
    }

    pub fn open_table_ddl_tab(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table_tab_with_target(
            schema,
            table,
            None,
            TableSubview::Structure,
            StructTab::Ddl,
            window,
            cx,
        );
    }

    pub fn open_table_in_new_tab(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table_tab_with_target_inner(
            schema,
            table,
            None,
            TableSubview::Data,
            StructTab::Columns,
            true,
            window,
            cx,
        );
    }

    fn open_table_tab_with_target(
        &mut self,
        schema: &str,
        table: &str,
        where_filter: Option<String>,
        subview: TableSubview,
        struct_tab: StructTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table_tab_with_target_inner(
            schema,
            table,
            where_filter,
            subview,
            struct_tab,
            false,
            window,
            cx,
        );
    }

    fn open_table_tab_with_target_inner(
        &mut self,
        schema: &str,
        table: &str,
        where_filter: Option<String>,
        subview: TableSubview,
        struct_tab: StructTab,
        force_new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_active_tab_inputs(cx);
        if !force_new {
            if let Some(existing_id) = self
                .data
                .tabs
                .iter()
                .find(|t| {
                    t.kind == TabKind::Table
                        && t.table_state
                            .as_ref()
                            .map(|ts| ts.schema == schema && ts.table == table)
                            .unwrap_or(false)
                })
                .map(|t| t.id.clone())
            {
                self.data.active_tab_id = existing_id;
                if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                    if subview == TableSubview::Structure {
                        ts.struct_tab = struct_tab;
                    }
                    if let Some(w) = where_filter {
                        ts.applied_where_clause.clone_from(&w);
                        ts.where_clause = w;
                        ts.page = 0;
                        ts.vertical_scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
                        ts.invalidate_page();
                    }
                }
                self.sync_inputs_for_active_tab(window, cx);
                self.select_table_subview(subview, window, cx);
                return;
            }
        }

        let tab_id = format!("tab-{schema}-{table}-{}", uuid::Uuid::new_v4().simple());
        let where_clause = where_filter.unwrap_or_default();
        let tab = TabItem {
            id: tab_id.clone(),
            title: table.to_string(),
            kind: TabKind::Table,
            table_state: Some(TableTabState {
                schema: schema.to_string(),
                table: table.to_string(),
                subview,
                struct_tab,
                columns: Arc::default(),
                rows: crate::adapter::RowStore::new(),
                structure: None,
                ddl_editor: None,
                ddl_formatted: true,
                ddl_needs_update: true,
                ddl_soft_wrap: false,
                pending_read: None,
                page_loaded: false,
                structure_error: None,
                total_estimate: 0,
                has_next_page: false,
                page_error: None,
                elapsed_ms: 0.0,
                applied_where_clause: where_clause.clone(),
                where_clause,
                filter_builder_open: false,
                filter_match_all: true,
                filter_conditions: Vec::new(),
                filter_dropdown: None,
                sort_col: None,
                sort_asc: true,
                limit: self.data.settings.default_limit.max(1),
                page: 0,
                hidden_cols: HashSet::new(),
                selected_row: 0,
                selected_col_idx: 0,
                checked_rows: HashSet::new(),
                added_rows: HashSet::new(),
                cancelled_added_rows: HashSet::new(),
                deleted_rows: HashSet::new(),
                editing_cell: None,
                col_widths: std::collections::HashMap::new(),
                grid_search_open: false,
                grid_search_query: String::new(),
                grid_search_filter_rows: false,
                grid_search_match_idx: 0,
                page_jump_open: false,
                vertical_scroll: gpui::UniformListScrollHandle::new(),
                horizontal_scroll: gpui::ScrollHandle::new(),
                data_revision: 0,
                render_cache: Default::default(),
            }),
            sql_state: None,
        };
        self.data.tabs.push(tab);
        self.data.active_tab_id = tab_id;
        self.sync_inputs_for_active_tab(window, cx);
        self.query_active_table(cx);
    }

    pub(super) fn apply_table_filter(&mut self, filter: String, cx: &mut Context<Self>) {
        self.where_autocomplete.close();
        if let Some(ts) = self.active_tab_mut().and_then(|tab| tab.table_state.as_mut()) {
            ts.where_clause.clone_from(&filter);
            ts.applied_where_clause = filter;
            ts.page = 0;
            ts.vertical_scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
            self.query_active_table(cx);
        }
    }

    pub(super) fn select_table_subview(
        &mut self,
        subview: TableSubview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab_size = self.data.settings.tab_size;
        let show_lines = self.data.settings.show_line_numbers;
        let uses_json = self.active_driver().uses_json();
        let Some(ts) = self
            .active_tab_mut()
            .and_then(|tab| tab.table_state.as_mut())
        else {
            return;
        };
        ts.subview = subview;
        ts.sync_ddl_editor(tab_size, show_lines, uses_json, window, cx);
        if !ts.is_loading()
            && (ts.structure.is_none()
                || ts.structure_error.is_some()
                || (subview == TableSubview::Data && !ts.page_loaded))
        {
            self.query_active_table(cx);
        }
        cx.notify();
    }

    pub fn query_active_table(&mut self, cx: &mut Context<Self>) {
        self.load_table_content(self.data.active_tab_id.clone(), false, cx);
    }

    pub fn reload_active_table(&mut self, cx: &mut Context<Self>) {
        self.load_table_content(self.data.active_tab_id.clone(), true, cx);
    }

    fn load_table_content(
        &mut self,
        tab_id: String,
        reload_structure: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let Some(ts) = self
            .data
            .tabs
            .iter_mut()
            .find(|tab| tab.id == tab_id)
            .and_then(|tab| tab.table_state.as_mut())
        else {
            return;
        };
        ts.invalidate_page();
        // The metadata request is independent of filters, sorting, and the selected subview.
        // Its completion reads the latest tab state before deciding whether to fetch rows.
        if ts.is_loading() {
            return;
        }
        let structure = reload_structure || ts.structure.is_none() || ts.structure_error.is_some();
        let task = if structure {
            ts.structure_error = None;
            let schema = ts.schema.clone();
            let table = ts.table.clone();
            self.rt.spawn(async move {
                adapter
                    .get_table_structure(&schema, &table)
                    .await
                    .map(TableContent::Structure)
            })
        } else if ts.subview == TableSubview::Data {
            let query = TableDataQuery {
                schema: ts.schema.clone(),
                table: ts.table.clone(),
                where_clause: (!ts.applied_where_clause.trim().is_empty())
                    .then(|| ts.applied_where_clause.clone()),
                sort_col: ts.sort_col.clone(),
                sort_asc: ts.sort_asc,
                limit: ts.limit,
                offset: ts.page.saturating_mul(ts.limit),
            };
            let columns = Arc::clone(&ts.columns);
            let ctx_preview = match &query.where_clause {
                Some(w) => format!("BROWSE {}.{} WHERE {}", query.schema, query.table, w),
                None => format!("BROWSE {}.{}", query.schema, query.table),
            };
            crate::crash::record_sql(Some(adapter.driver()), &ctx_preview);
            self.rt.spawn(async move {
                adapter
                    .query_table_page(&query, &columns)
                    .await
                    .map(TableContent::Page)
            })
        } else {
            cx.notify();
            return;
        };
        let id = task.id();
        ts.pending_read = Some(Rc::new(TableRead {
            task: task.abort_handle(),
            structure,
        }));
        cx.notify();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let result = task
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map_err(|e| e.to_string()));
                let _ = this.update_in(cx, |app, window, cx| {
                    let Some(ts) = app
                        .data
                        .tabs
                        .iter_mut()
                        .find(|tab| tab.id == tab_id)
                        .and_then(|tab| tab.table_state.as_mut())
                    else {
                        return;
                    };
                    if ts
                        .pending_read
                        .take_if(|read| read.task.id() == id)
                        .is_none()
                    {
                        return;
                    }
                    match result {
                        Ok(TableContent::Structure(st)) => {
                            // Old rows may have a different column order after a schema refresh.
                            let old_rows_invalid = !ts.rows.is_empty()
                                && !ts
                                    .columns
                                    .iter()
                                    .map(|c| (&c.name, &c.data_type))
                                    .eq(st.columns.iter().map(|c| (&c.name, &c.data_type)));
                            if old_rows_invalid {
                                ts.rows.clear();
                                ts.data_revision = ts.data_revision.wrapping_add(1);
                                ts.checked_rows.clear();
                                ts.editing_cell = None;
                                ts.has_next_page = false;
                            }
                            ts.columns = Arc::clone(&st.columns);
                            if ts.schema == app.data.current_schema {
                                if let Ok(mut cat) = app.sql_lsp_catalog.write() {
                                    cat.update_table_columns(&ts.table, Arc::clone(&ts.columns));
                                }
                            }
                            ts.structure = Some(Arc::new(st));
                            ts.ddl_needs_update = true;
                            let show_lines = app.data.settings.show_line_numbers;
                            let uses_json = app.data.active_conn.as_ref().is_some_and(|c| c.driver.uses_json());
                            ts.sync_ddl_editor(app.data.settings.tab_size, show_lines, uses_json, window, cx);
                            let loaded_cols = Arc::clone(&ts.columns);
                            let needs_page = ts.subview == TableSubview::Data;
                            if app.data.active_tab_id == tab_id
                                && matches!(
                                    app.data.active_modal,
                                    ActiveModal::ExportImport { is_import: true }
                                )
                                && !app.data.import_state.source_headers.is_empty()
                                && app
                                    .data
                                    .import_state
                                    .mappings
                                    .iter()
                                    .all(|m| m.target_col.is_none())
                            {
                                app.data.import_state.mappings =
                                    super::export_import::auto_map_columns(
                                        &app.data.import_state.source_headers,
                                        &loaded_cols,
                                    );
                            }
                            if old_rows_invalid && app.data.active_tab_id == tab_id {
                                app.sync_inspector_for_active_cell(window, cx);
                            }
                            if needs_page {
                                app.load_table_content(tab_id, false, cx);
                            }
                        }
                        Ok(TableContent::Page(page)) => {
                            let was_on_added = ts.added_rows.contains(&ts.selected_row);
                            ts.rows = page.rows;
                            ts.data_revision = ts.data_revision.wrapping_add(1);
                            ts.has_next_page = page.has_more;
                            ts.checked_rows.clear();
                            ts.added_rows.clear();
                            ts.cancelled_added_rows.clear();
                            ts.deleted_rows.clear();
                            ts.editing_cell = None;
                            ts.total_estimate = page.total_estimate;
                            ts.elapsed_ms = page.elapsed_ms;
                            ts.page_loaded = true;
                            let (preserved_inserts, had_non_insert_staged) =
                                super::data_grid::rebind_preserved_inserts(
                                    &tab_id,
                                    &ts.schema,
                                    &ts.table,
                                    &ts.columns,
                                    &mut ts.rows,
                                    &mut ts.added_rows,
                                    &mut app.data.staged_changes,
                                );
                            if was_on_added && preserved_inserts > 0 {
                                if let Some(&first_added) = ts.added_rows.iter().min() {
                                    ts.selected_row = first_added;
                                }
                            } else {
                                ts.selected_row =
                                    ts.selected_row.min(ts.rows.len().saturating_sub(1));
                            }
                            ts.selected_col_idx =
                                ts.selected_col_idx.min(ts.columns.len().saturating_sub(1));
                            if had_non_insert_staged && preserved_inserts > 0 {
                                app.show_toast(
                                    tf!(
                                        "已重新加载页面，未提交的修改/删除已清空（保留 {preserved_inserts} 行待提交新增）",
                                        "Page reloaded; uncommitted edits/deletes cleared ({preserved_inserts} staged inserts preserved)"
                                    ),
                                    cx,
                                );
                            } else if had_non_insert_staged {
                                app.show_toast(
                                    tr(
                                        "已重新加载页面，该标签页未提交的暂存修改已清空",
                                        "Page reloaded; uncommitted staged changes for this tab were cleared",
                                    ),
                                    cx,
                                );
                            }
                            if app.data.active_tab_id == tab_id {
                                app.sync_inspector_for_active_cell(window, cx);
                            }
                        }
                        Err(e) if structure => ts.structure_error = Some(e),
                        Err(e) => ts.page_error = Some(e),
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    pub fn persist_sql_drafts(&self, cx: &App) {
        let Some(conn_id) = self.data.active_conn.as_ref().map(|c| c.id.as_str()) else {
            return;
        };
        let drafts: Vec<SqlDraftTab> = self
            .data
            .tabs
            .iter()
            .filter_map(|tab| {
                let ss = tab.sql_state.as_ref()?;
                let sql = ss.editor.read(cx).text().to_string();
                let file_path = ss.file_path.as_ref().map(|p| p.display().to_string());
                if sql.trim().is_empty() && file_path.is_none() {
                    return None;
                }
                Some(SqlDraftTab {
                    title: tab.title.clone(),
                    sql,
                    file_path,
                })
            })
            .collect();
        save_sql_drafts_for(conn_id, &drafts);
    }

    fn restore_sql_drafts(&mut self, conn_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let drafts = load_sql_drafts_for(conn_id);
        if drafts.is_empty() {
            return;
        }
        let mut first_id = None;
        for draft in drafts {
            let path = draft.file_path.map(std::path::PathBuf::from);
            let id = self.add_sql_tab_inner(Some(draft.title), draft.sql, path, window, cx);
            if first_id.is_none() {
                first_id = Some(id);
            }
        }
        if let Some(id) = first_id {
            self.data.active_tab_id = id;
            self.sync_inputs_for_active_tab(window, cx);
            cx.notify();
        }
    }

    pub(super) fn execution_log_context(&self) -> ExecutionLogContext {
        let (conn_id, conn_name, driver) = self
            .data
            .active_conn
            .as_ref()
            .map(|c| {
                (
                    Some(c.id.clone()),
                    Some(c.name.clone()),
                    Some(c.driver.display_name().to_string()),
                )
            })
            .unwrap_or((None, None, None));
        let database = (!self.data.current_db.is_empty()).then(|| self.data.current_db.clone());
        ExecutionLogContext {
            conn_id,
            conn_name,
            driver,
            database,
        }
    }

    pub(super) fn record_execution_log(
        &mut self,
        source: ExecutionLogSource,
        sql: impl Into<Arc<str>>,
        elapsed_ms: f64,
        row_count: Option<usize>,
        affected_rows: Option<u64>,
        error_message: Option<String>,
    ) {
        let ctx = self.execution_log_context();
        let entry = ctx.build_entry(source, sql, elapsed_ms, row_count, affected_rows, error_message);
        self.data.execution_logs = append_execution_log(entry);
    }

    pub(super) fn record_execution_log_batch(&mut self, entries: Vec<ExecutionLogEntry>) {
        if !entries.is_empty() {
            self.data.execution_logs = append_execution_logs(entries);
        }
    }

    pub fn open_execution_log_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.execution_logs = load_execution_logs();
        self.data.exec_log_conn_filter = if self.data.is_connected {
            if let Some(conn) = &self.data.active_conn {
                ExecutionLogConnFilter::Connection {
                    id: Some(conn.id.clone()),
                    name: conn.name.clone(),
                }
            } else {
                ExecutionLogConnFilter::All
            }
        } else {
            ExecutionLogConnFilter::All
        };
        self.data.exec_log_source_filter = ExecutionLogSourceFilter::All;
        self.data.exec_log_expanded_idx = None;
        self.data.open_dropdown = None;
        self.data.active_modal = ActiveModal::ExecutionLog;
        self.exec_log_search_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn clear_all_execution_logs(&mut self, cx: &mut Context<Self>) {
        self.data.execution_logs = clear_execution_logs();
        self.data.exec_log_source_filter = ExecutionLogSourceFilter::All;
        self.data.exec_log_expanded_idx = None;
        self.show_toast(tr("已清空全局执行日志", "Global execution logs cleared"), cx);
        cx.notify();
    }

    pub fn add_sql_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let content = if self.active_driver().uses_json() {
            let table = self.data.schema_objects.values().flatten().next().map(|o| o.name.as_str()).unwrap_or("items");
            serde_json::to_string_pretty(&serde_json::json!({"collection": table, "limit": 100})).unwrap()
        } else { String::new() };
        self.add_sql_tab_with_sql(content, window, cx);
    }

    pub fn add_sql_tab_with_sql(
        &mut self,
        initial_sql: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_sql_tab_inner(None, initial_sql, None, window, cx);
    }

    fn add_sql_tab_inner(
        &mut self,
        title_override: Option<String>,
        initial_sql: String,
        file_path: Option<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> String {
        self.save_active_tab_inputs(cx);
        let count = self
            .data
            .tabs
            .iter()
            .filter(|t| t.kind == TabKind::Sql)
            .count()
            + 1;
        let id = format!("tab-sql-{}", uuid::Uuid::new_v4().simple());
        let json = self.active_driver().uses_json();
        let provider = Rc::new(SqlLspProvider::new(Arc::clone(&self.sql_lsp_catalog)));
        let show_lines = self.data.settings.show_line_numbers;
        let editor = cx.new(|cx| {
            let mut state = build_code_editor_state(
                CodeEditorOptions::json(show_lines)
                    .language(if json { "json" } else { "sql" })
                    .folding(json)
                    .soft_wrap(false)
                    .default_value(initial_sql),
                window,
                cx,
            );
            if !json {
                state.lsp_mut().completion_provider = Some(provider.clone());
                state.lsp_mut().hover_provider = Some(provider);
            }
            state
        });
        cx.subscribe(&editor, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Blur) {
                this.persist_sql_drafts(cx);
            }
        })
        .detach();
        self.data.tabs.push(TabItem {
            id: id.clone(),
            title: title_override.unwrap_or_else(|| format!("Query {count}")),
            kind: TabKind::Sql,
            table_state: None,
            sql_state: Some(SqlTabState {
                editor,
                result_tab: SqlResultTab::Result,
                results: Vec::new(),
                active_result_idx: 0,
                file_path,
                explainable_sql: None,
                explain: None,
                messages: vec!["Ready.".to_string()],
                show_snippets_menu: false,
                is_loading: false,
                pending_query: None,
                query_generation: 0,
                selected_row: None,
                selected_col_idx: None,
                col_summary_cache: None,
                col_widths: std::collections::HashMap::new(),
                sort_col_idx: None,
                sort_asc: true,
                result_search_query: String::new(),
                vertical_scroll: gpui::UniformListScrollHandle::new(),
                horizontal_scroll: gpui::ScrollHandle::new(),
                row_order_cache: Default::default(),
            }),
        });
        self.data.active_tab_id = id.clone();
        self.sync_inputs_for_active_tab(window, cx);
        cx.notify();
        id
    }

    pub fn set_monitor_refresh_interval(&mut self, secs: Option<u64>, cx: &mut Context<Self>) {
        self.data.monitor_refresh_secs = secs;
        self.monitor_timer = None;
        if let Some(interval) = secs {
            let session = self.session_generation;
            self.monitor_timer = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(interval))
                    .await;
                let keep_going = this
                    .update(cx, |app, cx| {
                        if app.session_generation != session
                            || !app.data.is_connected
                            || app.data.monitor_refresh_secs != Some(interval)
                        {
                            return false;
                        }
                        if app.active_tab().is_some_and(|t| t.kind == TabKind::Monitor)
                            && !app.monitor_refresh_in_flight
                        {
                            app.refresh_monitor(cx);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }));
            self.show_toast(
                tf!(
                    "已开启每 {interval} 秒自动刷新监控",
                    "Auto-refresh enabled ({interval}s)"
                ),
                cx,
            );
        } else {
            self.show_toast(tr("已切换为手动刷新监控", "Switched monitor to manual refresh"), cx);
        }
        cx.notify();
    }

    pub fn open_monitor_tab(&mut self, cx: &mut Context<Self>) {
        if !self.active_driver().supports_monitor() {
            self.show_toast(
                tr(
                    "当前数据库没有服务器会话监控",
                    "Server session monitor is not available for this driver",
                ),
                cx,
            );
            return;
        }
        if let Some(existing) = self.data.tabs.iter().find(|t| t.kind == TabKind::Monitor) {
            self.data.active_tab_id = existing.id.clone();
            self.refresh_monitor(cx);
            return;
        }
        let id = "tab-monitor".to_string();
        self.data.tabs.push(TabItem {
            id: id.clone(),
            title: "Server Monitor".to_string(),
            kind: TabKind::Monitor,
            table_state: None,
            sql_state: None,
        });
        self.data.active_tab_id = id;
        self.refresh_monitor(cx);
    }

    pub fn refresh_monitor(&mut self, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        self.monitor_refresh_in_flight = true;
        self.monitor_req_id = self.monitor_req_id.wrapping_add(1);
        let req_id = self.monitor_req_id;
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let res = rt.spawn(async move { adapter.get_server_metrics().await }).await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session || app.monitor_req_id != req_id {
                    return;
                }
                app.monitor_refresh_in_flight = false;
                match res {
                    Ok(Ok(metrics)) => {
                        if let Some(armed) = app.data.monitor_armed_terminate_pid {
                            if !metrics.sessions.iter().any(|s| s.pid == armed) {
                                app.data.monitor_armed_terminate_pid = None;
                            }
                        }
                        app.data.monitor_metrics = Some(metrics);
                    }
                    Ok(Err(e)) => app.show_toast(
                        tf!("监控刷新失败: {e}", "Failed to refresh monitor: {e}"),
                        cx,
                    ),
                    Err(e) => app.show_toast(tf!("错误: {e}", "Error: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn cancel_session(&mut self, pid: i32, terminate: bool, cx: &mut Context<Self>) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr("当前连接为只读模式，无法终止会话", "Connection is read-only; cannot terminate session"),
                cx,
            );
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.cancel_session(pid, terminate).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                match res {
                    Ok(Ok(_)) => {
                        app.show_toast(tf!("已终止会话 {pid}", "Terminated session {pid}"), cx);
                        app.refresh_monitor(cx);
                    }
                    Ok(Err(e)) => app.show_toast(tf!("终止失败: {e}", "Terminate failed: {e}"), cx),
                    Err(e) => app.show_toast(tf!("错误: {e}", "Error: {e}"), cx),
                }
            });
        })
        .detach();
    }

    pub fn select_sql_result_tab(&mut self, target: SqlResultTab, cx: &mut Context<Self>) {
        let Some(ss) = self.active_tab_mut().and_then(|tab| tab.sql_state.as_mut()) else {
            return;
        };
        ss.result_tab = target;
        if target == SqlResultTab::Explain && ss.explain.is_none() && !ss.is_loading {
            if let Some(sql) = ss.explainable_sql.clone() {
                self.request_explain(sql, cx);
            }
        }
        cx.notify();
    }

    pub fn open_snippets_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.snippet_search_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.data.active_modal = ActiveModal::SnippetsManager;
        self.snippet_search_input
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    }

    pub fn explain_active_sql(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let driver = self.active_driver();
        if !driver.supports_explain() {
            self.show_toast(
                tr(
                    "当前数据库驱动不支持 EXPLAIN 执行计划分析",
                    "EXPLAIN is not supported for this driver",
                ),
                cx,
            );
            return;
        }
        let uses_json = driver.uses_json();
        let backslash_escapes = driver.uses_backslash_escapes();
        let tab_id = self.data.active_tab_id.clone();
        let Some(ss) = self.active_tab().and_then(|tab| tab.sql_state.as_ref()) else {
            return;
        };
        if ss.is_loading {
            return;
        }
        let editor = ss.editor.clone();
        let (full_text, selection, cursor) = {
            let ed = editor.read(cx);
            (ed.text().to_string(), ed.selected_range(), ed.cursor())
        };
        // Always resolve the statement at the cursor (or selection) rather than `run_behavior == "all"`.
        let stmts = crate::ui::sql_workbench::select_sql_to_run(
            &full_text,
            selection,
            cursor,
            "statement",
            uses_json,
            backslash_escapes,
        );
        let Some(target) = stmts.into_iter().next() else {
            self.show_toast(tr("没有可分析的 SQL 语句", "No SQL statement to explain"), cx);
            return;
        };
        if !uses_json {
            let params = crate::ui::sql_workbench::extract_sql_parameters(
                std::slice::from_ref(&target),
                backslash_escapes,
            );
            if !params.is_empty() {
                self.open_sql_params_modal(tab_id, vec![target], params, true, window, cx);
                return;
            }
        }
        self.request_explain(target.trim().trim_end_matches(';').trim().into(), cx);
    }

    fn request_explain(&mut self, sql: Arc<str>, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            self.show_toast(tr("请先连接数据库", "Please connect to a database first"), cx);
            return;
        };
        let tab_id = self.data.active_tab_id.clone();
        let Some(ss) = self.active_tab_mut().and_then(|tab| tab.sql_state.as_mut()) else {
            return;
        };
        if ss.is_loading {
            return;
        }
        ss.result_tab = SqlResultTab::Explain;
        ss.is_loading = true;
        cx.notify();
        let log_ctx = self.execution_log_context();
        let sql_log = format!("EXPLAIN {sql}");
        let started = std::time::Instant::now();
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.explain_sql(&sql).await })
                .await;
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                if let Some(t) = app.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                    if let Some(ss) = t.sql_state.as_mut() {
                        ss.is_loading = false;
                    }
                }
                match res {
                    Ok(Ok(plan)) => {
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::SqlWorkbench,
                            sql_log,
                            elapsed_ms,
                            None,
                            None,
                            None,
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        if let Some(t) = app.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                            if let Some(ss) = t.sql_state.as_mut() {
                                ss.explain = Some(plan);
                            }
                        }
                        app.show_toast(tr("执行计划已生成", "Execution plan generated"), cx);
                    }
                    Ok(Err(e)) => {
                        let msg = e.to_string();
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::SqlWorkbench,
                            sql_log,
                            elapsed_ms,
                            None,
                            None,
                            Some(msg.clone()),
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        app.show_toast(tf!("EXPLAIN 失败: {msg}", "EXPLAIN failed: {msg}"), cx);
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::SqlWorkbench,
                            sql_log,
                            elapsed_ms,
                            None,
                            None,
                            Some(msg.clone()),
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        app.show_toast(tf!("错误: {msg}", "Error: {msg}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_sql_file(&mut self, cx: &mut Context<Self>) {
        let tab_id = self.data.active_tab_id.clone();
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr("打开 SQL 脚本文件", "Open SQL Script File").into()),
        });
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picker.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read_res = rt
                .spawn({
                    let path = path.clone();
                    async move { tokio::fs::read_to_string(&path).await }
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| match read_res {
                Ok(Ok(raw_content)) => {
                    let content = raw_content.trim_start_matches('\u{feff}').to_string();
                    let file_name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("script.sql")
                        .to_string();
                    if let Some(tab) = app.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                        if let Some(ss) = tab.sql_state.as_mut() {
                            ss.editor.update(cx, |ed, cx| ed.set_value(content, window, cx));
                            ss.file_path = Some(path);
                            tab.title = file_name.clone();
                            app.persist_sql_drafts(cx);
                            app.show_toast(tf!("已打开 {file_name}", "Opened {file_name}"), cx);
                            cx.notify();
                            return;
                        }
                    }
                    app.add_sql_tab_inner(Some(file_name.clone()), content, Some(path), window, cx);
                    app.persist_sql_drafts(cx);
                    app.show_toast(tf!("已打开 {file_name}", "Opened {file_name}"), cx);
                }
                Ok(Err(e)) => app.show_toast(tf!("打开文件失败：{e}", "Failed to open file: {e}"), cx),
                Err(e) => app.show_toast(tf!("打开文件失败：{e}", "Failed to open file: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn save_sql_file(&mut self, cx: &mut Context<Self>) {
        let tab_id = self.data.active_tab_id.clone();
        let (text, existing_path, fallback_name) = {
            let Some(tab) = self.active_tab() else {
                return;
            };
            let Some(ss) = tab.sql_state.as_ref() else {
                return;
            };
            let base = if tab.title.ends_with(".sql") {
                tab.title.clone()
            } else {
                format!("{}.sql", tab.title.replace(' ', "_").to_lowercase())
            };
            (
                ss.editor.read(cx).text().to_string(),
                ss.file_path.clone(),
                base,
            )
        };

        let rt = self.rt.clone();
        if let Some(path) = existing_path {
            cx.spawn(async move |this, cx| {
                let write_res = rt
                    .spawn({
                        let path = path.clone();
                        async move { tokio::fs::write(&path, text).await }
                    })
                    .await;
                let _ = this.update(cx, |app, cx| match write_res {
                    Ok(Ok(())) => {
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("script.sql");
                        app.persist_sql_drafts(cx);
                        app.show_toast(tf!("已保存到 {name}", "Saved to {name}"), cx);
                    }
                    Ok(Err(e)) => app.show_toast(tf!("保存失败：{e}", "Save failed: {e}"), cx),
                    Err(e) => app.show_toast(tf!("保存失败：{e}", "Save failed: {e}"), cx),
                });
            })
            .detach();
            return;
        }

        let start_dir = dirs::document_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let picker = cx.prompt_for_new_path(&start_dir, Some(&fallback_name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(dest))) = picker.await else {
                return;
            };
            let write_res = rt
                .spawn({
                    let dest = dest.clone();
                    async move { tokio::fs::write(&dest, text).await }
                })
                .await;
            let _ = this.update(cx, |app, cx| match write_res {
                Ok(Ok(())) => {
                    let name = dest
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("script.sql")
                        .to_string();
                    if let Some(tab) = app.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                        if let Some(ss) = tab.sql_state.as_mut() {
                            ss.file_path = Some(dest);
                        }
                        tab.title = name.clone();
                    }
                    app.persist_sql_drafts(cx);
                    app.show_toast(tf!("已保存为 {name}", "Saved as {name}"), cx);
                    cx.notify();
                }
                Ok(Err(e)) => app.show_toast(tf!("保存失败：{e}", "Save failed: {e}"), cx),
                Err(e) => app.show_toast(tf!("保存失败：{e}", "Save failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn cancel_active_sql(&mut self, cx: &mut Context<Self>) {
        let Some(ss) = self.active_tab_mut().and_then(|tab| tab.sql_state.as_mut()) else {
            return;
        };
        if !ss.is_loading && ss.pending_query.is_none() {
            return;
        }
        ss.pending_query = None;
        ss.is_loading = false;
        ss.messages.push(tr("CANCELLED: 查询已取消", "CANCELLED: Query cancelled").to_string());
        if ss.messages.len() > 500 {
            let drain = ss.messages.len() - 500;
            ss.messages.drain(0..drain);
        }
        if let Some(adapter) = self.data.adapter.clone() {
            self.rt.spawn(async move {
                let _ = adapter.cancel_active_queries().await;
            });
        }
        self.show_toast(tr("已取消当前查询", "Query cancelled"), cx);
        cx.notify();
    }

    pub fn run_active_sql(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.adapter.is_none() {
            self.show_toast(tr("请先连接数据库", "Please connect to a database first"), cx);
            return;
        }
        let tab_id = self.data.active_tab_id.clone();
        self.persist_sql_drafts(cx);
        let run_behavior = self.data.settings.run_behavior.clone();
        let uses_json = self.active_driver().uses_json();
        let backslash_escapes = self.active_driver().uses_backslash_escapes();

        let statements = {
            let Some(ss) = self.active_tab().and_then(|tab| tab.sql_state.as_ref()) else {
                return;
            };
            if ss.is_loading {
                return;
            }
            let (full_text, selection, cursor) = {
                let ed = ss.editor.read(cx);
                (ed.text().to_string(), ed.selected_range(), ed.cursor())
            };
            let stmts = crate::ui::sql_workbench::select_sql_to_run(
                &full_text,
                selection,
                cursor,
                &run_behavior,
                uses_json,
                backslash_escapes,
            );
            if stmts.is_empty() {
                self.show_toast(tr("没有可执行的 SQL 语句", "No SQL statement to execute"), cx);
                return;
            }
            stmts
        };

        if !uses_json {
            let params = crate::ui::sql_workbench::extract_sql_parameters(
                &statements,
                backslash_escapes,
            );
            if !params.is_empty() {
                self.open_sql_params_modal(tab_id, statements, params, false, window, cx);
                return;
            }
        }

        self.run_or_confirm_sql_statements(tab_id, statements, uses_json, cx);
    }

    fn open_sql_params_modal(
        &mut self,
        tab_id: String,
        statements: Vec<String>,
        params: Vec<(String, String)>,
        is_explain: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut fields = Vec::with_capacity(params.len());
        for (token, name) in params {
            let prev = self
                .last_sql_param_values
                .get(&token)
                .or_else(|| self.last_sql_param_values.get(&name))
                .cloned()
                .unwrap_or_default();
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(tf!(
                        "输入 {token} 的值（如 42、text 或 NULL）",
                        "Enter value for {token} (e.g. 42, text, or NULL)"
                    ))
                    .default_value(prev)
            });
            cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| {
                match ev {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => {
                        this.confirm_sql_parameters(cx);
                    }
                    _ => {}
                }
            })
            .detach();
            fields.push(crate::ui::state::SqlParamField {
                token,
                name,
                input,
                as_raw: false,
            });
        }
        if let Some(first) = fields.first() {
            first.input.focus_handle(cx).focus(window, cx);
        }
        self.sql_param_state = Some(crate::ui::state::SqlParamModalState {
            tab_id,
            statements,
            fields,
            is_explain,
        });
        self.data.active_modal = ActiveModal::SqlParameters;
        cx.notify();
    }

    pub fn confirm_sql_parameters(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.sql_param_state.take() else {
            self.data.active_modal = ActiveModal::None;
            cx.notify();
            return;
        };
        let driver = self.active_driver();
        let uses_json = driver.uses_json();
        let backslash_escapes = driver.uses_backslash_escapes();
        let mut bindings = Vec::with_capacity(state.fields.len());
        for f in &state.fields {
            let val = f.input.read(cx).value().to_string();
            self.last_sql_param_values.insert(f.token.clone(), val.clone());
            self.last_sql_param_values.insert(f.name.clone(), val.clone());
            bindings.push((f.token.clone(), val, f.as_raw));
        }
        let substituted = crate::ui::sql_workbench::substitute_sql_parameters(
            &state.statements,
            &bindings,
            driver,
            backslash_escapes,
        );
        self.data.active_modal = ActiveModal::None;
        if state.is_explain {
            if let Some(stmt) = substituted.into_iter().next() {
                self.request_explain(stmt.trim().trim_end_matches(';').trim().into(), cx);
            }
            return;
        }
        self.run_or_confirm_sql_statements(state.tab_id, substituted, uses_json, cx);
    }

    fn run_or_confirm_sql_statements(
        &mut self,
        tab_id: String,
        statements: Vec<String>,
        uses_json: bool,
        cx: &mut Context<Self>,
    ) {
        let read_only = self.data.active_conn.as_ref().map(|c| c.read_only).unwrap_or(false);
        if !read_only && self.data.settings.safe_mode {
            let reasons = crate::ui::sql_workbench::detect_dangerous_sql(&statements, uses_json);
            if !reasons.is_empty() {
                let is_prod = self
                    .data
                    .active_conn
                    .as_ref()
                    .is_some_and(|c| c.env == "prod");
                let conn_name = self
                    .data
                    .active_conn
                    .as_ref()
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| tr("当前连接", "Current Connection").to_string());
                self.data.pending_dangerous_sql = Some(crate::ui::state::PendingDangerousSql {
                    tab_id,
                    statements,
                    reasons,
                    is_prod,
                    conn_name,
                    database: self.data.current_db.clone(),
                });
                self.data.active_modal = ActiveModal::ConfirmDangerousSql;
                cx.notify();
                return;
            }
        }

        self.execute_sql_statements(tab_id, statements, cx);
    }

    pub fn confirm_dangerous_sql(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.data.pending_dangerous_sql.take() else {
            self.data.active_modal = ActiveModal::None;
            cx.notify();
            return;
        };
        self.data.active_modal = ActiveModal::None;
        self.execute_sql_statements(pending.tab_id, pending.statements, cx);
    }

    fn execute_sql_statements(
        &mut self,
        tab_id: String,
        statements: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(adapter) = self.data.adapter.clone() else {
            self.show_toast(tr("请先连接数据库", "Please connect to a database first"), cx);
            return;
        };
        self.persist_sql_drafts(cx);
        let read_only = self.data.active_conn.as_ref().map(|c| c.read_only).unwrap_or(false);
        let timeout_secs = self.data.settings.query_timeout_secs;
        let session = self.session_generation;
        let rt = self.rt.clone();

        let (history_sql, run_gen) = {
            let Some(ss) = self
                .data
                .tabs
                .iter_mut()
                .find(|t| t.id == tab_id)
                .and_then(|tab| tab.sql_state.as_mut())
            else {
                return;
            };
            if ss.is_loading {
                return;
            }
            let history_sql = statements.join(";\n");
            ss.query_generation = ss.query_generation.wrapping_add(1);
            let run_gen = ss.query_generation;
            ss.is_loading = true;
            (history_sql, run_gen)
        };

        let history_sql_for_err = Arc::<str>::from(history_sql.clone());
        crate::crash::record_sql(Some(adapter.driver()), &history_sql);
        let task_started = std::time::Instant::now();
        let task = rt.spawn(async move {
            let started = std::time::Instant::now();
            let batch_future = async {
                let mut all_results = Vec::new();
                let mut msgs = Vec::new();
                for stmt in &statements {
                    let res = adapter.execute_sql(stmt, read_only).await?;
                    msgs.push(res.message.clone());
                    all_results.push(res);
                }
                Ok::<_, crate::adapter::AdapterError>((all_results, msgs))
            };
            let (mut all_results, msgs) = if timeout_secs > 0 {
                match tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), batch_future)
                    .await
                {
                    Ok(res) => res?,
                    Err(_) => {
                        let _ = adapter.cancel_active_queries().await;
                        return Err(crate::adapter::AdapterError::Query(tf!(
                            "查询超时（超过 {timeout_secs} 秒）",
                            "Query timed out (exceeded {timeout_secs}s)"
                        )));
                    }
                }
            } else {
                batch_future.await?
            };

            let total_elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            // If multiple statements ran and some returned tabular results, prioritize tabular results.
            if all_results.len() > 1 && all_results.iter().any(|r| !r.columns.is_empty()) {
                all_results.retain(|r| !r.columns.is_empty());
            } else if all_results.len() > 1 {
                if let Some(last) = all_results.pop() {
                    all_results = vec![last];
                }
            }
            let explainable = statements.len() == 1
                && adapter.driver().supports_explain()
                && crate::adapter::postgres::is_explainable_read_only_sql(&history_sql);
            Ok::<_, crate::adapter::AdapterError>((
                all_results,
                msgs,
                total_elapsed_ms,
                Arc::<str>::from(history_sql),
                explainable,
            ))
        });

        if let Some(ss) = self
            .data
            .tabs
            .iter_mut()
            .find(|t| t.id == tab_id)
            .and_then(|tab| tab.sql_state.as_mut())
        {
            ss.pending_query = Some(std::rc::Rc::new(crate::ui::state::SqlExecution {
                task: task.abort_handle(),
                generation: run_gen,
            }));
        }
        cx.notify();

        let this = cx.weak_entity();
        self.window_cx.spawn(async move |cx| {
            let res = task.await;

            let _ = this.update_in(cx, |app, window, cx| {
                if app.session_generation != session {
                    return;
                }
                let is_current = app
                    .data
                    .tabs
                    .iter()
                    .find(|t| t.id == tab_id)
                    .and_then(|t| t.sql_state.as_ref())
                    .and_then(|ss| ss.pending_query.as_ref())
                    .is_some_and(|p| p.generation == run_gen);
                if !is_current {
                    return;
                }
                if let Some(t) = app.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                    if let Some(ss) = t.sql_state.as_mut() {
                        ss.pending_query = None;
                        ss.is_loading = false;
                    }
                }
                match res {
                    Ok(Ok((results, msgs, total_elapsed_ms, sql, explainable))) => {
                        let ms_str = format!("{total_elapsed_ms:.1} ms");
                        let explainable_sql = explainable.then(|| Arc::clone(&sql));
                        let total_rows: usize = results.iter().map(|r| r.rows.len()).sum();
                        let total_affected: u64 = results.iter().map(|r| r.affected_rows).sum();
                        app.record_execution_log(
                            ExecutionLogSource::SqlWorkbench,
                            sql,
                            total_elapsed_ms,
                            Some(total_rows),
                            (total_affected > 0).then_some(total_affected),
                            None,
                        );

                        if let Some(t) = app.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                            if let Some(ss) = t.sql_state.as_mut() {
                                let ts_now = chrono::Local::now().format("%H:%M:%S").to_string();
                                for m in msgs {
                                    ss.messages.push(format!("[{ts_now}] ✓ {m}"));
                                }
                                if ss.messages.len() > 500 {
                                    let drain = ss.messages.len() - 500;
                                    ss.messages.drain(0..drain);
                                }
                                ss.results = results;
                                ss.active_result_idx = 0;
                                ss.sort_col_idx = None;
                                ss.sort_asc = true;
                                ss.result_search_query.clear();
                                let (sel_row, sel_col) = ss
                                    .active_result()
                                    .map(|first| {
                                        (
                                            (!first.rows.is_empty()).then_some(0),
                                            (!first.columns.is_empty()).then_some(0),
                                        )
                                    })
                                    .unwrap_or((None, None));
                                ss.selected_row = sel_row;
                                ss.selected_col_idx = sel_col;
                                ss.col_summary_cache = None;
                                ss.refresh_col_summary();
                                ss.col_widths.clear();
                                ss.explain = None;
                                ss.explainable_sql = explainable_sql;
                                ss.result_tab = SqlResultTab::Result;
                            }
                        }
                        if app.data.active_tab_id == tab_id {
                            app.sql_result_search_input
                                .update(cx, |s, cx| s.set_value("", window, cx));
                            app.sync_inspector_for_active_cell(window, cx);
                        }
                        app.show_toast(tf!("查询完成 ({ms_str})", "Query finished ({ms_str})"), cx);
                    }
                    Ok(Err(e)) => {
                        let elapsed_ms = task_started.elapsed().as_secs_f64() * 1000.0;
                        let err_msg = e.to_string();
                        app.record_execution_log(
                            ExecutionLogSource::SqlWorkbench,
                            history_sql_for_err,
                            elapsed_ms,
                            None,
                            None,
                            Some(err_msg.clone()),
                        );
                        if let Some(t) = app.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                            if let Some(ss) = t.sql_state.as_mut() {
                                let ts_now = chrono::Local::now().format("%H:%M:%S").to_string();
                                ss.messages.push(format!("[{ts_now}] ERROR: {e}"));
                                if ss.messages.len() > 500 {
                                    let drain = ss.messages.len() - 500;
                                    ss.messages.drain(0..drain);
                                }
                                ss.result_tab = SqlResultTab::Messages;
                            }
                        }
                        if crate::adapter::ssh_tunnel::is_likely_disconnect_error(&err_msg) {
                            app.show_toast(
                                tr(
                                    "连接似乎已断开，正在自动重建连接与隧道…",
                                    "Connection dropped; automatically reconnecting…",
                                ),
                                cx,
                            );
                            app.reconnect_active_connection(cx);
                        } else {
                            app.show_toast(
                                tf!("SQL 执行失败: {err_msg}", "SQL execution failed: {err_msg}"),
                                cx,
                            );
                        }
                    }
                    Err(e) if e.is_cancelled() => {}
                    Err(e) => app.show_toast(tf!("错误: {e}", "Error: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn is_grid_writable(&self) -> bool {
        self.active_driver().supports_grid_edit()
            && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only)
    }

    fn is_unedited_insert_cell(
        &self,
        tab_id: &str,
        schema: &str,
        table: &str,
        row_idx: usize,
        col_name: &str,
    ) -> bool {
        self.data.staged_changes.iter().any(|c| {
            c.tab_id == tab_id
                && c.schema == schema
                && c.table == table
                && c.row_idx == row_idx
                && matches!(&c.kind, StagedChangeKind::Insert { values } if !values.contains_key(col_name))
        })
    }

    pub fn add_new_table_row(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if !self.is_grid_writable() {
            return;
        }
        self.commit_inline_cell_edit(window, cx);
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let tab_id = tab.id.clone();
        let Some(ts) = tab.table_state.as_mut() else {
            return;
        };
        ts.subview = TableSubview::Data;
        let new_row: Vec<Option<String>> = ts
            .columns
            .iter()
            .map(|c| c.default_expr.clone())
            .collect();
        let row_idx = ts.rows.len();
        let schema = ts.schema.clone();
        let table = ts.table.clone();
        let pk_col = ts
            .columns
            .iter()
            .find(|c| c.is_pk)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "id".into());
        let target_col =
            super::data_grid::pick_initial_insert_col(&ts.columns, &ts.hidden_cols, None);
        let can_inline_edit = ts
            .columns
            .get(target_col)
            .is_some_and(super::data_grid::is_inline_editable_col);
        ts.rows.push(new_row);
        ts.data_revision = ts.data_revision.wrapping_add(1);
        ts.added_rows.insert(row_idx);
        ts.selected_row = row_idx;
        ts.selected_col_idx = target_col;
        super::data_grid::reveal_table_cell(ts, row_idx, target_col, true);
        self.data.staged_changes.push(StagedChange {
            tab_id,
            schema,
            table,
            row_idx,
            pk_col,
            pk_val: None,
            extra_pk: Vec::new(),
            kind: StagedChangeKind::Insert {
                values: std::collections::BTreeMap::new(),
            },
        });
        self.sync_inspector_for_active_cell(window, cx);
        if can_inline_edit {
            self.start_inline_cell_edit(row_idx, target_col, window, cx);
        } else {
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    pub fn locate_next_staged_change(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_inline_cell_edit(window, cx);
        let total = self.data.staged_changes.len();
        if total == 0 {
            return;
        }
        let idx = self.data.staged_nav_idx % total;
        self.data.staged_nav_idx = (idx + 1) % total;
        let change = self.data.staged_changes[idx].clone();

        if self.data.active_tab_id != change.tab_id
            && self.data.tabs.iter().any(|t| t.id == change.tab_id)
        {
            self.data.active_tab_id = change.tab_id.clone();
            self.sync_inputs_for_active_tab(window, cx);
        }

        let located = self
            .active_tab_mut()
            .and_then(|t| t.table_state.as_mut())
            .filter(|ts| ts.schema == change.schema && ts.table == change.table)
            .and_then(|ts| {
                if change.row_idx >= ts.rows.len()
                    || ts.cancelled_added_rows.contains(&change.row_idx)
                {
                    return None;
                }
                ts.subview = TableSubview::Data;
                let (col_idx, label, pin_top) = match &change.kind {
                    StagedChangeKind::Insert { values } => {
                        let c = super::data_grid::pick_initial_insert_col(
                            &ts.columns,
                            &ts.hidden_cols,
                            Some(values),
                        );
                        (c, tr("新增行", "Inserted row").to_string(), true)
                    }
                    StagedChangeKind::Update { col, .. } => {
                        let c = ts
                            .columns
                            .iter()
                            .position(|def| def.name == *col)
                            .unwrap_or(0);
                        (c, tf!("修改 · {col}", "Edit · {col}"), false)
                    }
                    StagedChangeKind::Delete => {
                        let c = ts
                            .columns
                            .iter()
                            .enumerate()
                            .find(|(_, def)| !ts.hidden_cols.contains(&def.name))
                            .map(|(i, _)| i)
                            .unwrap_or(0);
                        (c, tr("待删除行", "Pending delete").to_string(), false)
                    }
                };
                ts.selected_row = change.row_idx;
                ts.selected_col_idx = col_idx;
                super::data_grid::reveal_table_cell(ts, change.row_idx, col_idx, pin_top);
                Some(label)
            });

        self.sync_inspector_for_active_cell(window, cx);
        self.focus_handle.focus(window, cx);
        if let Some(label) = located {
            let pos = idx + 1;
            self.show_toast(
                tf!("已定位到{label} ({pos}/{total})", "Located {label} ({pos}/{total})"),
                cx,
            );
        }
        cx.notify();
    }

    pub fn start_inline_cell_edit(
        &mut self,
        row_idx: usize,
        col_idx: usize,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_grid_writable() {
            self.data.drawer_open = true;
            self.data.drawer_tab = DrawerTab::Cell;
            self.sync_inspector_for_active_cell(window, cx);
            cx.notify();
            return;
        }
        let tab_id = self.data.active_tab_id.clone();
        let info = self.active_tab().and_then(|tab| tab.table_state.as_ref()).and_then(|ts| {
            if ts.deleted_rows.contains(&row_idx) || ts.cancelled_added_rows.contains(&row_idx) {
                return None;
            }
            let col = ts.columns.get(col_idx)?;
            if ts.hidden_cols.contains(&col.name) {
                return None;
            }
            let val = ts.rows.cell(row_idx, col_idx).map(str::to_owned);
            let is_added = ts.added_rows.contains(&row_idx);
            let has_pk = ts.columns.iter().any(|c| c.is_pk) || is_added;
            let dt = col.data_type.trim().to_ascii_lowercase();
            let is_complex = matches!(dt.as_str(), "json" | "jsonb" | "array")
                || val
                    .as_deref()
                    .is_some_and(|s| s.contains('\n') || s.contains('\r') || s.chars().count() > 120);
            Some((
                ts.schema.clone(),
                ts.table.clone(),
                col.name.clone(),
                col.default_expr.clone(),
                col.nullable,
                val,
                is_added,
                has_pk,
                is_complex,
            ))
        });
        let Some((schema, table, col_name, default_expr, nullable, val, is_added, has_pk, is_complex)) =
            info
        else {
            return;
        };
        if !has_pk {
            self.show_toast(
                tr(
                    "当前表没有主键，暂不支持网格编辑（请使用 SQL 修改）",
                    "Table has no primary key; grid editing is disabled (use SQL instead)",
                ),
                cx,
            );
            return;
        }
        if is_complex {
            self.data.drawer_open = true;
            self.data.drawer_tab = DrawerTab::Cell;
            self.sync_inspector_for_active_cell(window, cx);
            cx.notify();
            return;
        }
        let unedited_insert =
            is_added && self.is_unedited_insert_cell(&tab_id, &schema, &table, row_idx, &col_name);
        let initial_value = if unedited_insert {
            String::new()
        } else {
            val.unwrap_or_default()
        };
        let placeholder = if unedited_insert {
            if let Some(def) = default_expr.as_deref() {
                tf!("默认: {def}", "Default: {def}")
            } else if !nullable {
                tr("必填，输入值…", "Required, enter value…").to_string()
            } else {
                tr("NULL，输入值…", "NULL, enter value…").to_string()
            }
        } else {
            tr("输入值…", "Enter value…").to_string()
        };
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.selected_row = row_idx;
            ts.selected_col_idx = col_idx;
            ts.editing_cell = Some((row_idx, col_idx));
            super::data_grid::reveal_table_cell(ts, row_idx, col_idx, false);
        }
        self.inline_cell_input.update(cx, |s, cx| {
            s.set_placeholder(placeholder, window, cx);
            s.set_value(initial_value, window, cx);
        });
        self.inline_cell_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn commit_inline_cell_edit(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        self.commit_inline_cell_edit_inner(true, window, cx);
    }

    fn commit_inline_cell_edit_inner(
        &mut self,
        refocus_grid: bool,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let tab_id = self.data.active_tab_id.clone();
        let target = self
            .active_tab_mut()
            .and_then(|t| t.table_state.as_mut())
            .and_then(|ts| {
                let (r, c) = ts.editing_cell.take()?;
                let cur = ts.rows.cell(r, c).map(str::to_owned);
                let col_name = ts.columns.get(c)?.name.clone();
                let is_added = ts.added_rows.contains(&r);
                Some((r, c, cur, ts.schema.clone(), ts.table.clone(), col_name, is_added))
            });
        let Some((row_idx, col_idx, cur_val, schema, table, col_name, is_added)) = target else {
            return;
        };
        let value = self.inline_cell_input.read(cx).value().to_string();
        let unedited_insert =
            is_added && self.is_unedited_insert_cell(&tab_id, &schema, &table, row_idx, &col_name);
        // Preserve NULL or DB default when the user opens inline edit without typing.
        if (cur_val.is_none() || unedited_insert) && value.is_empty() {
            if refocus_grid {
                self.focus_handle.focus(window, cx);
            }
            cx.notify();
            return;
        }
        self.stage_cell_update(row_idx, col_idx, Some(value), cx);
        if refocus_grid {
            self.focus_handle.focus(window, cx);
        }
        self.sync_inspector_for_active_cell(window, cx);
        cx.notify();
    }

    pub fn commit_inline_cell_edit_and_step(
        &mut self,
        delta: isize,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .active_tab()
            .and_then(|t| t.table_state.as_ref())
            .and_then(|ts| ts.editing_cell);
        let Some((row_idx, col_idx)) = current else {
            return;
        };
        self.commit_inline_cell_edit_inner(false, window, cx);
        let next_col = self
            .active_tab()
            .and_then(|t| t.table_state.as_ref())
            .and_then(|ts| {
                let visible: Vec<usize> = ts
                    .columns
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| !ts.hidden_cols.contains(&c.name))
                    .map(|(i, _)| i)
                    .collect();
                let cur_pos = visible.iter().position(|&i| i == col_idx)?;
                let next_pos = cur_pos as isize + delta;
                if next_pos < 0 || next_pos >= visible.len() as isize {
                    return None;
                }
                let nc = visible[next_pos as usize];
                let can_edit = ts
                    .columns
                    .get(nc)
                    .is_some_and(super::data_grid::is_inline_editable_col);
                Some((nc, can_edit))
            });
        if let Some((next_c, can_edit)) = next_col {
            if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                ts.selected_row = row_idx;
                ts.selected_col_idx = next_c;
                super::data_grid::reveal_table_cell(ts, row_idx, next_c, false);
            }
            self.sync_inspector_for_active_cell(window, cx);
            if can_edit {
                self.start_inline_cell_edit(row_idx, next_c, window, cx);
            } else {
                self.focus_handle.focus(window, cx);
                cx.notify();
            }
        } else {
            self.focus_handle.focus(window, cx);
        }
    }

    pub fn cancel_inline_cell_edit(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let had_edit = self
            .active_tab_mut()
            .and_then(|t| t.table_state.as_mut())
            .and_then(|ts| ts.editing_cell.take())
            .is_some();
        if had_edit {
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
        had_edit
    }

    pub fn find_incoming_references(&self, target_table: &str) -> Vec<IncomingForeignKey> {
        let target_lower = target_table.trim().to_ascii_lowercase();
        if target_lower.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        if let Ok(cat) = self.sql_lsp_catalog.read() {
            for ((sch, tbl), cols) in &cat.columns_by_schema_table {
                for col in cols.iter() {
                    if let Some(ref ft) = col.fk_table {
                        let ft_clean = ft
                            .rsplit('.')
                            .next()
                            .unwrap_or(ft)
                            .trim_matches(|c| c == '"' || c == '`' || c == '[' || c == ']')
                            .to_ascii_lowercase();
                        if ft_clean == target_lower {
                            let parent_col = col
                                .fk_column
                                .clone()
                                .unwrap_or_else(|| "id".to_string());
                            let key = (
                                sch.clone(),
                                tbl.clone(),
                                col.name.to_ascii_lowercase(),
                            );
                            if seen.insert(key) {
                                out.push(IncomingForeignKey {
                                    child_schema: if sch.is_empty() {
                                        self.data.current_schema.clone()
                                    } else {
                                        sch.clone()
                                    },
                                    child_table: tbl.clone(),
                                    child_col: col.name.clone(),
                                    parent_col,
                                });
                            }
                        }
                    }
                }
            }
            for (tbl, cols) in &cat.columns_by_table {
                for col in cols.iter() {
                    if let Some(ref ft) = col.fk_table {
                        let ft_clean = ft
                            .rsplit('.')
                            .next()
                            .unwrap_or(ft)
                            .trim_matches(|c| c == '"' || c == '`' || c == '[' || c == ']')
                            .to_ascii_lowercase();
                        if ft_clean == target_lower {
                            let parent_col = col
                                .fk_column
                                .clone()
                                .unwrap_or_else(|| "id".to_string());
                            let key = (
                                self.data.current_schema.to_ascii_lowercase(),
                                tbl.clone(),
                                col.name.to_ascii_lowercase(),
                            );
                            if seen.insert(key) {
                                out.push(IncomingForeignKey {
                                    child_schema: self.data.current_schema.clone(),
                                    child_table: tbl.clone(),
                                    child_col: col.name.clone(),
                                    parent_col,
                                });
                            }
                        }
                    }
                }
            }
        }
        out.sort_by(|a, b| {
            a.child_table
                .cmp(&b.child_table)
                .then_with(|| a.child_col.cmp(&b.child_col))
        });
        out
    }

    pub fn jump_to_incoming_fk(
        &mut self,
        row_idx: usize,
        fk: &IncomingForeignKey,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let parent_val = self
            .active_tab()
            .and_then(|t| t.table_state.as_ref())
            .and_then(|ts| {
                let p_idx = ts
                    .columns
                    .iter()
                    .position(|c| c.name.eq_ignore_ascii_case(&fk.parent_col))?;
                ts.rows.cell(row_idx, p_idx).map(str::to_owned)
            });
        let Some(val) = parent_val else {
            self.show_toast(
                tf!(
                    "当前行的 {} 为 NULL，无法定位关联子表记录",
                    "{} is NULL on this row; cannot locate related child records",
                    fk.parent_col
                ),
                cx,
            );
            return;
        };
        let driver = self.active_driver();
        let where_expr = format!(
            "{} = {}",
            driver.quote_ident(&fk.child_col),
            driver.sql_literal(&Some(val.clone()))
        );
        self.open_table_tab(&fk.child_schema, &fk.child_table, Some(where_expr), window, cx);
        self.show_toast(
            tf!(
                "查看子表 {} ({} = {})",
                "Viewing child table {} ({} = {})",
                fk.child_table,
                fk.child_col,
                val
            ),
            cx,
        );
    }

    pub fn batch_update_checked_rows_col(
        &mut self,
        col_idx: usize,
        value: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !self.is_grid_writable() {
            self.show_toast(
                tr("当前表或连接为只读，无法批量修改", "Table or connection is read-only; cannot batch edit"),
                cx,
            );
            return;
        }
        let target_rows: Vec<usize> = self
            .active_tab()
            .and_then(|t| t.table_state.as_ref())
            .map(|ts| {
                let mut rows: Vec<usize> = ts
                    .checked_rows
                    .iter()
                    .copied()
                    .filter(|r| !ts.deleted_rows.contains(r))
                    .collect();
                rows.sort_unstable();
                rows
            })
            .unwrap_or_default();
        if target_rows.is_empty() {
            return;
        }
        let count = target_rows.len();
        for ri in target_rows {
            self.stage_cell_update(ri, col_idx, value.clone(), cx);
        }
        self.show_toast(
            tf!("已批量暂存更新 {count} 行", "Staged batch update for {count} rows"),
            cx,
        );
        cx.notify();
    }

    pub fn paste_tsv_into_staged_rows(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.is_grid_writable() {
            return false;
        }
        let Some(raw) = cx.read_from_clipboard().and_then(|c| c.text()) else {
            return false;
        };
        let meta = self
            .active_tab()
            .and_then(|t| t.table_state.as_ref())
            .filter(|ts| ts.subview == TableSubview::Data)
            .map(|ts| {
                let visible_indices: Vec<usize> = ts
                    .columns
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| !ts.hidden_cols.contains(&c.name))
                    .map(|(i, _)| i)
                    .collect();
                (
                    ts.schema.clone(),
                    ts.table.clone(),
                    ts.columns.clone(),
                    visible_indices,
                )
            });
        let Some((schema, table, columns, visible_indices)) = meta else {
            return false;
        };
        if visible_indices.is_empty() {
            return false;
        }
        let parsed = super::data_grid::parse_tsv_clipboard_rows(&raw, visible_indices.len());
        if parsed.is_empty() {
            return false;
        }
        let pk_col = columns
            .iter()
            .find(|c| c.is_pk)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "id".into());
        let tab_id = self.data.active_tab_id.clone();
        let inserted_count = parsed.len();
        let mut new_staged = Vec::with_capacity(inserted_count);
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            let mut first_new_idx = None;
            for pasted_row in parsed {
                let mut full_row = vec![None; columns.len()];
                let mut insert_values = std::collections::BTreeMap::new();
                for (vis_pos, &col_idx) in visible_indices.iter().enumerate() {
                    let val = pasted_row.get(vis_pos).cloned().flatten();
                    full_row[col_idx] = val.clone();
                    if let Some(col) = columns.get(col_idx) {
                        if !(col.is_auto_increment && val.is_none()) {
                            insert_values.insert(col.name.clone(), val);
                        }
                    }
                }
                let new_idx = ts.rows.len();
                if first_new_idx.is_none() {
                    first_new_idx = Some(new_idx);
                }
                ts.rows.push(full_row);
                ts.data_revision = ts.data_revision.wrapping_add(1);
                ts.added_rows.insert(new_idx);
                ts.selected_row = new_idx;
                new_staged.push(StagedChange {
                    tab_id: tab_id.clone(),
                    schema: schema.clone(),
                    table: table.clone(),
                    row_idx: new_idx,
                    pk_col: pk_col.clone(),
                    pk_val: None,
                    extra_pk: Vec::new(),
                    kind: StagedChangeKind::Insert {
                        values: insert_values,
                    },
                });
            }
            if let Some(first_idx) = first_new_idx {
                let target_col = visible_indices.first().copied().unwrap_or(0);
                ts.selected_row = first_idx;
                ts.selected_col_idx = target_col;
                super::data_grid::reveal_table_cell(ts, first_idx, target_col, true);
            }
        }
        self.data.staged_changes.extend(new_staged);
        self.show_toast(
            tf!(
                "已从剪贴板粘贴 {inserted_count} 行到暂存区，审核后点击「提交修改」写入",
                "Pasted {inserted_count} rows to staged changes — review and click Commit to write"
            ),
            cx,
        );
        cx.notify();
        true
    }

    pub fn duplicate_table_row(&mut self, row_idx: usize, cx: &mut Context<Self>) {
        if !self.is_grid_writable() {
            self.show_toast(tr("当前连接为只读，无法克隆行", "Connection is read-only; cannot duplicate row"), cx);
            return;
        }
        let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) else {
            return;
        };
        let Some(src_row) = ts.rows.get(row_idx).map(|r| r.to_owned_vec()) else {
            return;
        };
        let (new_row, insert_values) = super::data_grid::build_duplicated_row(&ts.columns, &src_row);
        let new_idx = ts.rows.len();
        let schema = ts.schema.clone();
        let table = ts.table.clone();
        let pk_col = ts
            .columns
            .iter()
            .find(|c| c.is_pk)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "id".into());
        let target_col = super::data_grid::pick_initial_insert_col(
            &ts.columns,
            &ts.hidden_cols,
            Some(&insert_values),
        );
        ts.rows.push(new_row);
        ts.data_revision = ts.data_revision.wrapping_add(1);
        ts.added_rows.insert(new_idx);
        ts.selected_row = new_idx;
        ts.selected_col_idx = target_col;
        super::data_grid::reveal_table_cell(ts, new_idx, target_col, true);
        let tab_id = self.data.active_tab_id.clone();
        self.data.staged_changes.push(StagedChange {
            tab_id,
            schema,
            table,
            row_idx: new_idx,
            pk_col,
            pk_val: None,
            extra_pk: Vec::new(),
            kind: StagedChangeKind::Insert {
                values: insert_values,
            },
        });
        self.show_toast(
            tr(
                "已克隆该行到暂存区，可修改后提交",
                "Duplicated row to staged changes — edit and commit",
            ),
            cx,
        );
    }

    pub fn stage_cell_update(
        &mut self,
        row_idx: usize,
        col_idx: usize,
        new_val: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr("当前连接为只读，无法编辑数据", "Connection is read-only; cannot edit data"),
                cx,
            );
            return;
        }
        if !self.active_driver().supports_grid_edit() {
            self.show_toast(
                tr("当前数据库的网格为只读", "Data grid is read-only for this driver"),
                cx,
            );
            return;
        }
        let (schema, table, col_name, old_val, is_insert, cols_arc, row_snapshot) = {
            let Some(tab) = self.active_tab() else {
                return;
            };
            let Some(ts) = tab.table_state.as_ref() else {
                return;
            };
            if row_idx >= ts.rows.len() || col_idx >= ts.columns.len() {
                return;
            }
            (
                ts.schema.clone(),
                ts.table.clone(),
                ts.columns[col_idx].name.clone(),
                ts.rows.cell(row_idx, col_idx).map(str::to_owned),
                ts.added_rows.contains(&row_idx),
                Arc::clone(&ts.columns),
                ts.rows
                    .get(row_idx)
                    .map(|r| r.to_owned_vec())
                    .unwrap_or_default(),
            )
        };
        if !is_insert && old_val == new_val {
            return;
        }

        let tab_id = self.data.active_tab_id.clone();
        // Until the row is inserted it has no server-assigned key. Unedited
        // columns are omitted so the database evaluates their defaults.
        if is_insert {
            if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                ts.rows.set_cell(row_idx, col_idx, new_val.as_deref());
                ts.data_revision = ts.data_revision.wrapping_add(1);
            }
            for change in &mut self.data.staged_changes {
                if change.tab_id == tab_id
                    && change.schema == schema
                    && change.table == table
                    && change.row_idx == row_idx
                {
                    if let StagedChangeKind::Insert { values } = &mut change.kind {
                        values.insert(col_name, new_val);
                        break;
                    }
                }
            }
            cx.notify();
            return;
        }

        let Some((pk_col, pk_val, extra_pk)) = StagedChange::extract_row_pks(
            &cols_arc,
            &row_snapshot,
            &tab_id,
            &schema,
            &table,
            row_idx,
            &self.data.staged_changes,
        ) else {
            self.show_toast(
                tr(
                    "当前表没有主键，暂不支持网格编辑（请使用 SQL 修改）",
                    "Table has no primary key; grid editing is disabled (use SQL instead)",
                ),
                cx,
            );
            return;
        };
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.rows.set_cell(row_idx, col_idx, new_val.as_deref());
            ts.data_revision = ts.data_revision.wrapping_add(1);
        }

        if let Some(existing) = self.data.staged_changes.iter_mut().find(|s| {
            s.tab_id == tab_id
                && s.schema == schema
                && s.table == table
                && s.row_idx == row_idx
                && matches!(&s.kind, StagedChangeKind::Update { col, .. } if col == &col_name)
        }) {
            if let StagedChangeKind::Update {
                old_val: orig,
                new_val: cur_new,
                ..
            } = &mut existing.kind
            {
                if *orig == new_val {
                    self.data.staged_changes.retain(|s| {
                        !(s.tab_id == tab_id
                            && s.schema == schema
                            && s.table == table
                            && s.row_idx == row_idx
                            && matches!(&s.kind, StagedChangeKind::Update { col, .. } if col == &col_name))
                    });
                } else {
                    *cur_new = new_val;
                }
            }
        } else {
            self.data.staged_changes.push(StagedChange {
                tab_id,
                schema,
                table,
                row_idx,
                pk_col,
                pk_val,
                extra_pk,
                kind: StagedChangeKind::Update {
                    col: col_name,
                    old_val,
                    new_val,
                },
            });
        }
        cx.notify();
    }

    pub fn commit_staged_changes(&mut self, cx: &mut Context<Self>) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr("当前连接为只读，无法提交修改", "Connection is read-only; cannot commit changes"),
                cx,
            );
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let changes = self.data.staged_changes.clone();
        if changes.is_empty() {
            return;
        }
        let sql_log = if self.active_driver().is_mysql_family() {
            crate::adapter::mysql::generate_mysql_staged_sql(&changes)
        } else {
            crate::adapter::postgres::generate_staged_sql(&changes)
        };
        let log_ctx = self.execution_log_context();
        let started = std::time::Instant::now();
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.commit_staged_changes(&changes).await })
                .await;
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                match res {
                    Ok(Ok(n)) => {
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::GridCommit,
                            sql_log,
                            elapsed_ms,
                            None,
                            Some(n),
                            None,
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        let affected_tabs: std::collections::HashSet<String> = app
                            .data
                            .staged_changes
                            .iter()
                            .map(|c| c.tab_id.clone())
                            .collect();
                        app.data.staged_changes.clear();
                        for tab in &mut app.data.tabs {
                            if let Some(ts) = tab.table_state.as_mut() {
                                ts.added_rows.clear();
                                ts.cancelled_added_rows.clear();
                                ts.deleted_rows.clear();
                                if affected_tabs.contains(&tab.id) {
                                    ts.editing_cell = None;
                                }
                            }
                        }
                        app.data.active_modal = ActiveModal::None;
                        app.show_toast(
                            tf!("✓ 事务 COMMIT 成功 ({n} 行受影响)", "✓ Committed transaction ({n} rows affected)"),
                            cx,
                        );
                        for tid in affected_tabs {
                            if app.data.tabs.iter().any(|t| t.id == tid && t.kind == TabKind::Table)
                            {
                                app.load_table_content(tid, false, cx);
                            }
                        }
                    }
                    Ok(Err(e)) => {
                        let msg = e.to_string();
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::GridCommit,
                            sql_log,
                            elapsed_ms,
                            None,
                            None,
                            Some(msg.clone()),
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        app.show_toast(tf!("提交失败: {msg}", "Commit failed: {msg}"), cx);
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::GridCommit,
                            sql_log,
                            elapsed_ms,
                            None,
                            None,
                            Some(msg.clone()),
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        app.show_toast(tf!("错误: {msg}", "Error: {msg}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn discard_staged_changes(&mut self, cx: &mut Context<Self>) {
        let affected_tabs: std::collections::HashSet<String> = self
            .data
            .staged_changes
            .iter()
            .map(|c| c.tab_id.clone())
            .collect();
        self.data.staged_changes.clear();
        for tab in &mut self.data.tabs {
            if let Some(ts) = tab.table_state.as_mut() {
                ts.added_rows.clear();
                ts.cancelled_added_rows.clear();
                ts.deleted_rows.clear();
                if affected_tabs.contains(&tab.id) {
                    ts.editing_cell = None;
                }
            }
        }
        for tid in affected_tabs {
            if self.data.tabs.iter().any(|t| t.id == tid && t.kind == TabKind::Table) {
                self.load_table_content(tid, false, cx);
            }
        }
        self.show_toast(tr("已丢弃暂存修改", "Discarded staged changes"), cx);
    }

    pub fn refresh_ssh_discovery_cache(&mut self) {
        self.data.new_conn.ssh_config_hosts =
            crate::adapter::ssh_tunnel::load_user_ssh_config_hosts();
        self.data.new_conn.ssh_agent_socket =
            crate::adapter::ssh_tunnel::detect_ssh_agent_socket();
    }

    pub fn ensure_nc_inputs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> &NewConnInputs {
        if self.nc_inputs.is_none() {
            let driver_search = cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr(
                    "搜索数据库名称、别名或类别",
                    "Search driver name, alias, or category",
                ))
            });
            cx.subscribe(&driver_search, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.notify_modal(cx);
                }
            })
            .detach();
            let uri = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(tr("粘贴数据库连接 URI", "Paste database connection URI"))
            });
            cx.subscribe_in(&uri, window, |this, input, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    let val = input.read(cx).value().to_string();
                    let existing_driver = this.edited_connection().map(|conn| conn.driver);
                    if let Ok(mut parsed) =
                        ConnectionConfig::from_connection_uri(&val, existing_driver)
                    {
                        if this.data.new_conn.driver == DbDriver::Supabase
                            && parsed.driver == DbDriver::Postgres
                        {
                            parsed.driver = DbDriver::Supabase;
                        }
                        this.data.new_conn.driver = parsed.driver;
                        if this.data.new_conn.editing_id.is_none() {
                            this.data.new_conn.name = parsed.name.clone();
                            this.data.new_conn.tag = parsed.label.clone();
                        } else if let Some(ni) = this.nc_inputs.as_ref() {
                            this.data.new_conn.name = ni.name.read(cx).value().to_string();
                            this.data.new_conn.tag = ni.tag.read(cx).value().to_string();
                        }
                        this.data.new_conn.host = parsed.host.clone();
                        this.data.new_conn.port = parsed.port.to_string();
                        this.data.new_conn.database = parsed.database.clone();
                        this.data.new_conn.username = parsed.username.clone();
                        this.data.new_conn.password = parsed.password.clone();
                        this.data.new_conn.ssl_mode = parsed.ssl_mode;
                        if let Some(path) = parsed.file_path {
                            this.data.new_conn.sqlite_path = path;
                            this.data.new_conn.read_only |= parsed.read_only;
                        }
                        this.sync_new_conn_inputs(window, cx);
                        this.notify_modal(cx);
                    }
                }
            })
            .detach();
            let name = cx.new(|cx| InputState::new(window, cx).default_value("local_postgres"));
            let group = cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr(
                    "留空为未分组，或输入/选择分组名",
                    "Leave blank for ungrouped, or enter/select group",
                ))
            });
            let tag = cx.new(|cx| {
                InputState::new(window, cx).default_value(tr("本地", "Local"))
            });
            let host = cx.new(|cx| InputState::new(window, cx).default_value("127.0.0.1"));
            let port = cx.new(|cx| InputState::new(window, cx).default_value("5432"));
            let path = cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr(
                    "数据库文件的绝对路径",
                    "Absolute path to database file",
                ))
            });
            let db = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(tr(
                        "可选（留空连接整个实例）",
                        "Optional (leave blank to connect to instance)",
                    ))
                    .default_value("postgres")
            });
            let user = cx.new(|cx| InputState::new(window, cx).default_value("postgres"));
            let pass = cx.new(|cx| InputState::new(window, cx).placeholder("••••••••"));
            let ssh_host =
                cx.new(|cx| InputState::new(window, cx).default_value("bastion.internal"));
            let ssh_port = cx.new(|cx| InputState::new(window, cx).default_value("22"));
            let ssh_user = cx.new(|cx| InputState::new(window, cx).default_value("ops"));
            let ssh_key =
                cx.new(|cx| InputState::new(window, cx).default_value("~/.ssh/id_ed25519"));
            let ssh_secret = cx.new(|cx| InputState::new(window, cx).placeholder("••••••••"));
            self.nc_inputs = Some(NewConnInputs {
                driver_search,
                uri,
                name,
                group,
                tag,
                host,
                port,
                path,
                db,
                user,
                pass,
                ssh_host,
                ssh_port,
                ssh_user,
                ssh_key,
                ssh_secret,
            });
        }
        self.nc_inputs.as_ref().unwrap()
    }

    pub fn sync_new_conn_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_ssh_discovery_cache();
        let _ = self.ensure_nc_inputs(window, cx);
        let nc = &self.data.new_conn;
        let Some(ni) = self.nc_inputs.as_ref() else {
            return;
        };
        ni.host
            .update(cx, |s, cx| s.set_value(nc.host.clone(), window, cx));
        ni.port
            .update(cx, |s, cx| s.set_value(nc.port.clone(), window, cx));
        ni.path
            .update(cx, |s, cx| s.set_value(nc.sqlite_path.clone(), window, cx));
        ni.db
            .update(cx, |s, cx| s.set_value(nc.database.clone(), window, cx));
        ni.user
            .update(cx, |s, cx| s.set_value(nc.username.clone(), window, cx));
        ni.pass
            .update(cx, |s, cx| s.set_value(nc.password.clone(), window, cx));
        ni.name
            .update(cx, |s, cx| s.set_value(nc.name.clone(), window, cx));
        ni.group
            .update(cx, |s, cx| s.set_value(nc.group.clone(), window, cx));
        ni.tag
            .update(cx, |s, cx| s.set_value(nc.tag.clone(), window, cx));
    }

    pub fn sync_new_conn_ssh_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.ensure_nc_inputs(window, cx);
        let nc = &self.data.new_conn;
        let Some(ni) = self.nc_inputs.as_ref() else {
            return;
        };
        ni.ssh_host
            .update(cx, |s, cx| s.set_value(nc.ssh_host.clone(), window, cx));
        ni.ssh_port
            .update(cx, |s, cx| s.set_value(nc.ssh_port.clone(), window, cx));
        ni.ssh_user
            .update(cx, |s, cx| s.set_value(nc.ssh_user.clone(), window, cx));
        ni.ssh_key
            .update(cx, |s, cx| s.set_value(nc.ssh_key_path.clone(), window, cx));
        let active_secret = if nc.ssh_auth == "password" {
            nc.ssh_password.clone()
        } else {
            nc.ssh_passphrase.clone()
        };
        ni.ssh_secret
            .update(cx, |s, cx| s.set_value(active_secret, window, cx));
    }

    pub fn open_new_connection_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let default_group = match &self.data.launcher_filter {
            LauncherGroupFilter::Group(g) if !self.data.is_connected => Some(g.clone()),
            _ => None,
        };
        self.open_new_connection_modal_in_group(default_group, window, cx);
    }

    pub fn open_new_connection_modal_in_group(
        &mut self,
        group: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.new_conn = NewConnForm {
            group: group.unwrap_or_default(),
            ..NewConnForm::default()
        };
        let _ = self.ensure_nc_inputs(window, cx);
        if let Some(ni) = self.nc_inputs.as_ref() {
            ni.driver_search.update(cx, |s, cx| s.set_value("", window, cx));
            ni.driver_search.focus_handle(cx).focus(window, cx);
            ni.uri.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.data.open_dropdown = None;
        self.sync_new_conn_inputs(window, cx);
        self.sync_new_conn_ssh_inputs(window, cx);
        self.data.active_modal = ActiveModal::NewConnection { step: 1 };
        cx.notify();
    }

    pub fn open_new_connection_modal_for_driver(
        &mut self,
        driver: DbDriver,
        group: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.recent_drivers.record(driver);
        let default_name = format!(
            "local_{}",
            driver.display_name().to_lowercase().replace(' ', "_")
        );
        self.data.new_conn = NewConnForm {
            driver,
            name: default_name,
            group: group.unwrap_or_default(),
            port: driver.default_port().to_string(),
            database: driver.default_db().into(),
            username: driver.default_user().into(),
            password: String::new(),
            sqlite_path: String::new(),
            ssh_enabled: false,
            ..NewConnForm::default()
        };
        self.data.open_dropdown = None;
        let _ = self.ensure_nc_inputs(window, cx);
        if let Some(ni) = self.nc_inputs.as_ref() {
            ni.uri.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.sync_new_conn_inputs(window, cx);
        self.sync_new_conn_ssh_inputs(window, cx);
        self.data.active_modal = ActiveModal::NewConnection { step: 2 };
        cx.notify();
    }

    pub fn open_quick_uri_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.open_dropdown = None;
        self.quick_uri_input.focus_handle(cx).focus(window, cx);
        self.data.active_modal = ActiveModal::QuickUriConnect;
        cx.notify();
    }

    pub fn connect_quick_uri(&mut self, cx: &mut Context<Self>) {
        let uri = self.quick_uri_input.read(cx).value().to_string();
        let target = uri.trim();
        if target.is_empty() {
            self.show_toast(tr("请输入数据库连接 URI", "Please enter a database connection URI"), cx);
            return;
        }
        match ConnectionConfig::from_connection_uri(target, None) {
            Ok(cfg) => {
                if self.data.active_modal == ActiveModal::QuickUriConnect {
                    self.data.active_modal = ActiveModal::None;
                }
                self.connect_with_config(cfg, cx);
            }
            Err(e) => self.show_toast(format!("{e}"), cx),
        }
    }

    pub fn record_recent_quick_connection(&mut self, cfg: ConnectionConfig) {
        upsert_recent_quick_connection(
            &mut self.data.recent_quick_connections,
            cfg,
            chrono::Utc::now(),
        );
        save_recent_quick_connections(&self.data.recent_quick_connections);
    }

    pub fn open_save_recent_quick_modal(
        &mut self,
        dsn: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self
            .data
            .recent_quick_connections
            .iter()
            .find(|item| item.key() == dsn)
            .cloned()
        else {
            return;
        };
        let mut cfg = entry.config;
        if cfg.normalized_group().is_none() {
            if let LauncherGroupFilter::Group(g) = &self.data.launcher_filter {
                cfg.group = Some(g.clone());
            }
        }
        self.open_edit_connection_modal(cfg, false, window, cx);
        // Treat saving a recent quick connection as creating a brand-new saved connection,
        // while remembering its original DSN so saving updates/links the recent entry.
        self.data.new_conn.editing_id = None;
        self.data.new_conn.source_recent_dsn = Some(dsn.to_string());
        cx.notify();
    }

    pub fn copy_recent_quick_dsn(&mut self, dsn: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(dsn.to_string()));
        self.show_toast(tr("已复制连接 DSN", "Copied connection DSN"), cx);
    }

    pub fn remove_recent_quick_connection(&mut self, dsn: &str, cx: &mut Context<Self>) {
        self.data
            .recent_quick_connections
            .retain(|item| item.key() != dsn);
        save_recent_quick_connections(&self.data.recent_quick_connections);
        self.show_toast(tr("已移出最近连接", "Removed from recent connections"), cx);
    }

    pub fn clear_recent_quick_connections(&mut self, cx: &mut Context<Self>) {
        self.data.recent_quick_connections.clear();
        save_recent_quick_connections(&self.data.recent_quick_connections);
        self.show_toast(tr("已清空最近连接记录", "Cleared recent connections"), cx);
    }

    pub fn open_new_group_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.open_dropdown = None;
        self.group_name_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.group_name_input.focus_handle(cx).focus(window, cx);
        self.data.active_modal = ActiveModal::ManageGroup { renaming: None };
        cx.notify();
    }

    pub fn open_rename_group_modal(
        &mut self,
        old_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.open_dropdown = None;
        self.group_name_input
            .update(cx, |s, cx| s.set_value(old_name.clone(), window, cx));
        self.group_name_input.focus_handle(cx).focus(window, cx);
        self.data.active_modal = ActiveModal::ManageGroup {
            renaming: Some(old_name),
        };
        cx.notify();
    }

    pub fn submit_group_modal(&mut self, cx: &mut Context<Self>) {
        let ActiveModal::ManageGroup { renaming } = self.data.active_modal.clone() else {
            return;
        };
        let new_name = self.group_name_input.read(cx).value().trim().to_string();
        if new_name.is_empty() {
            self.show_toast(tr("请输入分组名称", "Please enter a group name"), cx);
            return;
        }
        match renaming {
            None => {
                if self.data.connection_groups.iter().any(|g| g == &new_name) {
                    self.show_toast(
                        tf!("分组「{new_name}」已存在", "Group \"{new_name}\" already exists"),
                        cx,
                    );
                    return;
                }
                self.data.connection_groups.push(new_name.clone());
                save_connection_groups(&self.data.connection_groups);
                self.data.launcher_filter = LauncherGroupFilter::Group(new_name.clone());
                self.data.active_modal = ActiveModal::None;
                self.maybe_auto_push_sync(cx);
                self.show_toast(
                    tf!("已创建分组「{new_name}」", "Created group \"{new_name}\""),
                    cx,
                );
            }
            Some(old_name) => {
                if old_name == new_name {
                    self.data.active_modal = ActiveModal::None;
                    cx.notify();
                    return;
                }
                if self.data.connection_groups.iter().any(|g| g == &new_name) {
                    self.show_toast(
                        tf!("分组「{new_name}」已存在", "Group \"{new_name}\" already exists"),
                        cx,
                    );
                    return;
                }
                if let Some(slot) = self
                    .data
                    .connection_groups
                    .iter_mut()
                    .find(|g| **g == old_name)
                {
                    *slot = new_name.clone();
                } else {
                    self.data.connection_groups.push(new_name.clone());
                }
                for conn in &mut self.data.connections {
                    if conn.normalized_group() == Some(old_name.as_str()) {
                        conn.group = Some(new_name.clone());
                    }
                }
                if let Some(active) = self.data.active_conn.as_mut() {
                    if active.normalized_group() == Some(old_name.as_str()) {
                        active.group = Some(new_name.clone());
                    }
                }
                if self.data.launcher_filter == LauncherGroupFilter::Group(old_name.clone()) {
                    self.data.launcher_filter = LauncherGroupFilter::Group(new_name.clone());
                }
                if self.data.launcher_collapsed_groups.remove(&old_name) {
                    self.data.launcher_collapsed_groups.insert(new_name.clone());
                }
                save_connections(&self.data.connections);
                save_connection_groups(&self.data.connection_groups);
                self.data.active_modal = ActiveModal::None;
                self.maybe_auto_push_sync(cx);
                self.show_toast(tf!("已重命名为「{new_name}」", "Renamed to \"{new_name}\""), cx);
            }
        }
    }

    pub fn delete_connection_group(&mut self, name: &str, cx: &mut Context<Self>) {
        self.data.connection_groups.retain(|g| g != name);
        let mut moved = 0usize;
        for conn in &mut self.data.connections {
            if conn.normalized_group() == Some(name) {
                conn.group = None;
                moved += 1;
            }
        }
        if let Some(active) = self.data.active_conn.as_mut() {
            if active.normalized_group() == Some(name) {
                active.group = None;
            }
        }
        if self.data.launcher_filter == LauncherGroupFilter::Group(name.to_string()) {
            self.data.launcher_filter = LauncherGroupFilter::All;
        }
        self.data.launcher_collapsed_groups.remove(name);
        save_connections(&self.data.connections);
        save_connection_groups(&self.data.connection_groups);
        self.maybe_auto_push_sync(cx);
        let msg = if moved > 0 {
            tf!(
                "已删除分组「{name}」，{moved} 个连接已移至未分组",
                "Deleted group \"{name}\"; moved {moved} connections to Ungrouped"
            )
        } else {
            tf!("已删除分组「{name}」", "Deleted group \"{name}\"")
        };
        self.show_toast(msg, cx);
    }

    pub fn set_connection_group(
        &mut self,
        conn_id: &str,
        group: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let clean_group = group
            .map(|g| g.trim().to_string())
            .filter(|g| !g.is_empty());
        if let Some(g) = clean_group.as_ref() {
            if !self.data.connection_groups.iter().any(|x| x == g) {
                self.data.connection_groups.push(g.clone());
                save_connection_groups(&self.data.connection_groups);
            }
        }
        if let Some(conn) = self.data.connections.iter_mut().find(|c| c.id == conn_id) {
            conn.group = clean_group.clone();
        }
        if let Some(active) = self.data.active_conn.as_mut() {
            if active.id == conn_id {
                active.group = clean_group.clone();
            }
        }
        save_connections(&self.data.connections);
        self.maybe_auto_push_sync(cx);
        let msg = match clean_group {
            Some(g) => tf!("已移至分组「{g}」", "Moved to group \"{g}\""),
            None => tr("已移至未分组", "Moved to Ungrouped").to_string(),
        };
        self.show_toast(msg, cx);
    }

    pub fn toggle_connection_pinned(&mut self, conn_id: &str, cx: &mut Context<Self>) {
        let mut now_pinned = false;
        if let Some(conn) = self.data.connections.iter_mut().find(|c| c.id == conn_id) {
            conn.pinned = !conn.pinned;
            now_pinned = conn.pinned;
        }
        if let Some(active) = self.data.active_conn.as_mut() {
            if active.id == conn_id {
                active.pinned = now_pinned;
            }
        }
        save_connections(&self.data.connections);
        self.maybe_auto_push_sync(cx);
        self.show_toast(
            if now_pinned {
                tr("已添加到星标置顶", "Pinned connection")
            } else {
                tr("已取消星标置顶", "Unpinned connection")
            },
            cx,
        );
    }

    pub fn copy_connection_dsn(&mut self, conn_id: &str, cx: &mut Context<Self>) {
        let Some(cfg) = self.data.connections.iter().find(|c| c.id == conn_id) else {
            return;
        };
        let dsn = cfg.to_dsn();
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(dsn));
        self.show_toast(tr("已复制连接 DSN", "Copied connection DSN"), cx);
    }

    pub fn duplicate_connection(&mut self, conn_id: &str, cx: &mut Context<Self>) {
        let Some(pos) = self.data.connections.iter().position(|c| c.id == conn_id) else {
            return;
        };
        let mut cloned = self.data.connections[pos].clone();
        cloned.id = format!("conn-{}", uuid::Uuid::new_v4().simple());
        cloned.name = tf!("{} (副本)", "{} (Copy)", cloned.name);
        cloned.pinned = false;
        self.data.connections.insert(pos + 1, cloned);
        save_connections(&self.data.connections);
        self.maybe_auto_push_sync(cx);
        self.show_toast(tr("已复制连接配置", "Duplicated connection"), cx);
    }

    pub fn delete_connection(&mut self, conn_id: &str, cx: &mut Context<Self>) {
        self.data.connections.retain(|c| c.id != conn_id);
        let prev_recent_len = self.data.recent_quick_connections.len();
        self.data
            .recent_quick_connections
            .retain(|item| item.config.id != conn_id);
        crate::config::secrets::delete_connection_secrets(conn_id);
        if self.data.recent_quick_connections.len() != prev_recent_len {
            save_recent_quick_connections(&self.data.recent_quick_connections);
        }
        save_connections(&self.data.connections);
        self.maybe_auto_push_sync(cx);
        self.show_toast(tr("已删除连接", "Deleted connection"), cx);
    }

    pub fn set_launcher_view_mode(&mut self, mode: LauncherViewMode, cx: &mut Context<Self>) {
        if self.data.launcher_view == mode {
            return;
        }
        self.data.launcher_view = mode;
        self.data.settings.launcher_view_mode = mode.as_setting().to_string();
        save_settings(&self.data.settings);
        cx.notify();
    }

    pub fn clear_launcher_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.launcher_search.clear();
        self.data.launcher_driver_filter = None;
        self.launcher_search_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    pub fn open_edit_connection_modal(
        &mut self,
        conn: ConnectionConfig,
        return_to_manager: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let defaults = NewConnForm::default();
        let (ssh_enabled, ssh_host, ssh_port, ssh_user, ssh_auth, ssh_key_path, ssh_password, ssh_passphrase) =
            if let Some(ssh) = conn.ssh {
                let auth = if ssh.auth_type.is_empty() {
                    defaults.ssh_auth
                } else {
                    ssh.auth_type
                };
                (
                    ssh.enabled,
                    if ssh.host.is_empty() {
                        defaults.ssh_host
                    } else {
                        ssh.host
                    },
                    if ssh.port == 0 {
                        defaults.ssh_port
                    } else {
                        ssh.port.to_string()
                    },
                    if ssh.username.is_empty() {
                        defaults.ssh_user
                    } else {
                        ssh.username
                    },
                    auth,
                    if ssh.private_key_path.is_empty() {
                        defaults.ssh_key_path
                    } else {
                        ssh.private_key_path
                    },
                    ssh.password.unwrap_or_default(),
                    ssh.passphrase.unwrap_or_default(),
                )
            } else {
                (
                    false,
                    defaults.ssh_host,
                    defaults.ssh_port,
                    defaults.ssh_user,
                    defaults.ssh_auth,
                    defaults.ssh_key_path,
                    String::new(),
                    String::new(),
                )
            };

        self.data.new_conn = NewConnForm {
            editing_id: Some(conn.id),
            source_recent_dsn: None,
            return_to_manager,
            driver: conn.driver,
            uri: conn.driver_uri.unwrap_or_default(),
            name: conn.name,
            group: conn.group.unwrap_or_default(),
            pinned: conn.pinned,
            tag: conn.label,
            color: conn.color,
            host: conn.host,
            port: conn.port.to_string(),
            database: conn.database,
            username: conn.username,
            password: conn.password,
            sqlite_path: conn.file_path.unwrap_or(defaults.sqlite_path),
            ssl_mode: conn.ssl_mode,
            ssh_enabled,
            ssh_host,
            ssh_port,
            ssh_user,
            ssh_auth,
            ssh_key_path,
            ssh_password,
            ssh_passphrase,
            ssh_config_hosts: Vec::new(),
            ssh_agent_socket: None,
            read_only: conn.read_only,
            mcp_allowed: conn.mcp_allowed,
            test_status: None,
        };
        self.data.open_dropdown = None;
        let _ = self.ensure_nc_inputs(window, cx);
        if let Some(ni) = self.nc_inputs.as_ref() {
            ni.uri.update(cx, |s, cx| {
                s.set_value(self.data.new_conn.uri.clone(), window, cx)
            });
        }
        self.sync_new_conn_inputs(window, cx);
        self.sync_new_conn_ssh_inputs(window, cx);
        self.data.active_modal = ActiveModal::NewConnection { step: 2 };
        cx.notify();
    }

    pub fn save_conn_from_form(&mut self, connect_after: bool, cx: &mut Context<Self>) {
        let cfg = match self.build_conn_from_form(cx) {
            Ok(cfg) => cfg,
            Err(e) => { self.show_toast(e.to_string(), cx); return; }
        };
        if cfg.driver.is_file_based() && !cfg.file_path.as_deref().is_some_and(|p| std::path::Path::new(p).is_absolute()) {
            self.show_toast(
                tr("请选择数据库文件或输入绝对路径", "Select a database file or enter an absolute path"),
                cx,
            );
            return;
        }
        let prev_dsn = self.edited_connection().map(|c| c.to_dsn());
        let source_recent_dsn = self.data.new_conn.source_recent_dsn.take();
        if let Some(edit_id) = self.data.new_conn.editing_id.clone() {
            if let Some(pos) = self.data.connections.iter().position(|c| c.id == edit_id) {
                self.data.connections[pos] = cfg.clone();
            } else {
                self.data.connections.insert(0, cfg.clone());
            }
        } else {
            self.data.connections.insert(0, cfg.clone());
        }
        if let Some(g) = cfg.normalized_group() {
            if !self.data.connection_groups.iter().any(|x| x == g) {
                self.data.connection_groups.push(g.to_string());
                save_connection_groups(&self.data.connection_groups);
            }
        }
        if sync_recent_quick_connections_on_save(
            &mut self.data.recent_quick_connections,
            &cfg,
            prev_dsn.as_deref(),
            source_recent_dsn.as_deref(),
        ) {
            save_recent_quick_connections(&self.data.recent_quick_connections);
        }
        save_connections(&self.data.connections);
        self.maybe_auto_push_sync(cx);

        if connect_after {
            self.data.new_conn.editing_id = Some(cfg.id.clone());
            self.data.open_dropdown = None;
            self.connect_with_config(cfg, cx);
            return;
        }

        let mut needs_reconnect_hint = false;
        if let Some(active) = self.data.active_conn.as_mut() {
            if active.id == cfg.id {
                let conn_params_changed = active.driver != cfg.driver
                    || active.host != cfg.host
                    || active.port != cfg.port
                    || active.username != cfg.username
                    || active.password != cfg.password
                    || active.ssl_mode != cfg.ssl_mode
                    || (!active.driver.supports_grid_edit() && active.read_only != cfg.read_only)
                    || active.driver_uri != cfg.driver_uri
                    || active.database != cfg.database
                    || active.file_path != cfg.file_path
                    || active.ssh != cfg.ssh;
                active.name = cfg.name.clone();
                active.env = cfg.env.clone();
                active.label = cfg.label.clone();
                active.color = cfg.color.clone();
                active.read_only = cfg.read_only;
                active.group = cfg.group.clone();
                active.pinned = cfg.pinned;
                needs_reconnect_hint = conn_params_changed;
            }
        }

        let return_to_manager = self.data.new_conn.return_to_manager;
        self.data.new_conn.editing_id = None;
        self.data.new_conn.return_to_manager = false;
        self.data.open_dropdown = None;
        self.data.active_modal = if return_to_manager {
            ActiveModal::ConnectionManager
        } else {
            ActiveModal::None
        };
        self.nc_inputs = None;
        if needs_reconnect_hint {
            self.show_toast(
                tr(
                    "连接配置已保存（重新连接后生效）",
                    "Connection saved (reconnect to apply changes)",
                ),
                cx,
            );
        } else {
            self.show_toast(tr("连接配置已保存", "Connection saved"), cx);
        }
    }

    fn edited_connection(&self) -> Option<&ConnectionConfig> {
        let id = self.data.new_conn.editing_id.as_deref()?;
        self.data.connections.iter().find(|conn| conn.id == id)
    }

    pub fn build_conn_from_form(&self, cx: &gpui::App) -> crate::adapter::AdapterResult<ConnectionConfig> {
        let nc = &self.data.new_conn;
        let existing = self.edited_connection();
        let existing_driver = existing.map(|conn| conn.driver);
        nc.driver.check_connection_availability(existing_driver)?;
        let Some(ni) = self.nc_inputs.as_ref() else {
            return Err(AdapterError::InvalidConfig(
                tr("连接表单未初始化", "Connection form not initialized").into(),
            ));
        };
        let uri = ni.uri.read(cx).value();
        let parsed_uri = match (!uri.trim().is_empty())
            .then(|| ConnectionConfig::from_connection_uri(&uri, existing_driver))
        {
            Some(Err(error @ AdapterError::NewConnectionUnavailable(_))) => return Err(error),
            parsed => parsed,
        };
        let host = ni.host.read(cx).value().to_string();
        let port: u16 = ni
            .port
            .read(cx)
            .value()
            .trim()
            .parse()
            .unwrap_or(nc.driver.default_port());
        let database = ni.db.read(cx).value().to_string();
        let username = ni.user.read(cx).value().to_string();
        let password = ni.pass.read(cx).value().to_string();
        let name = ni.name.read(cx).value().to_string();
        let group_raw = ni.group.read(cx).value().trim().to_string();
        let group = (!group_raw.is_empty()).then_some(group_raw);
        let tag = ni.tag.read(cx).value().to_string();

        let ssh_secret = ni.ssh_secret.read(cx).value().to_string();

        let file_based = nc.driver.is_file_based();
        let ssh = if !file_based && nc.ssh_enabled {
            let (passphrase, ssh_password) = if nc.ssh_auth == "password" {
                (
                    (!nc.ssh_passphrase.is_empty()).then(|| nc.ssh_passphrase.clone()),
                    (!ssh_secret.is_empty()).then_some(ssh_secret),
                )
            } else if nc.ssh_auth == "agent" {
                (
                    (!nc.ssh_passphrase.is_empty()).then(|| nc.ssh_passphrase.clone()),
                    (!nc.ssh_password.is_empty()).then(|| nc.ssh_password.clone()),
                )
            } else {
                (
                    (!ssh_secret.is_empty()).then_some(ssh_secret),
                    (!nc.ssh_password.is_empty()).then(|| nc.ssh_password.clone()),
                )
            };
            Some(SshTunnelConfig {
                enabled: true,
                host: ni.ssh_host.read(cx).value().to_string(),
                port: ni
                    .ssh_port
                    .read(cx)
                    .value()
                    .trim()
                    .parse()
                    .unwrap_or(22),
                username: ni.ssh_user.read(cx).value().to_string(),
                auth_type: nc.ssh_auth.clone(),
                private_key_path: ni.ssh_key.read(cx).value().to_string(),
                passphrase,
                password: ssh_password,
            })
        } else {
            None
        };

        let tag_lower = tag.to_ascii_lowercase();
        let env = if tag.contains("生产") || tag_lower == "prod" || tag_lower.contains("production") {
            "prod"
        } else if tag.contains("预发") || tag_lower == "staging" || tag_lower.contains("stage") {
            "staging"
        } else if tag.contains("本地") || tag_lower == "local" {
            "local"
        } else {
            "custom"
        };

        let mut cfg = ConnectionConfig {
            id: nc
                .editing_id
                .clone()
                .unwrap_or_else(|| format!("conn-{}", uuid::Uuid::new_v4().simple())),
            driver: nc.driver,
            name: if name.trim().is_empty() {
                format!("new_{}_conn", nc.driver.display_name().to_lowercase())
            } else {
                name
            },
            env: env.to_string(),
            label: if tag.trim().is_empty() {
                tr("自定义", "Custom").to_string()
            } else {
                tag
            },
            color: nc.color.clone(),
            host: if file_based { String::new() } else if host.trim().is_empty() {
                "127.0.0.1".to_string()
            } else {
                host
            },
            port: if file_based { 0 } else { port },
            database: if file_based { "main".into() } else { database.trim().to_string() },
            username: if file_based { String::new() } else if username.trim().is_empty() {
                nc.driver.default_user().to_string()
            } else {
                username
            },
            password: if file_based { String::new() } else { password },
            driver_uri: None,
            file_path: file_based.then(|| ni.path.read(cx).value().to_string()),
            ssl_mode: if file_based { SslMode::Disable } else { nc.ssl_mode },
            ssh,
            read_only: nc.read_only,
            mcp_allowed: nc.mcp_allowed,
            group,
            pinned: nc.pinned,
        };
        if nc.driver.uses_uri_form() && !file_based {
            let Some(parsed) = parsed_uri else {
                return Err(crate::adapter::AdapterError::InvalidConfig(tf!(
                    "请输入 {} 连接 URI",
                    "Please enter a {} connection URI",
                    nc.driver.display_name()
                )));
            };
            let parsed = parsed?;
            if parsed.driver != nc.driver {
                return Err(crate::adapter::AdapterError::InvalidConfig(
                    tr("URI 与数据库类型不匹配", "URI does not match selected driver").into(),
                ));
            }
            cfg = ConnectionConfig {
                id: cfg.id,
                name: cfg.name,
                label: cfg.label,
                env: cfg.env,
                color: cfg.color,
                ssh: cfg.ssh,
                read_only: cfg.read_only,
                mcp_allowed: cfg.mcp_allowed,
                group: cfg.group,
                pinned: cfg.pinned,
                ..parsed
            };
        }
        Ok(cfg)
    }

    pub fn test_new_conn(&mut self, cx: &mut Context<Self>) {
        let cfg = match self.build_conn_from_form(cx) {
            Ok(cfg) => cfg,
            Err(e) => { self.show_toast(e.to_string(), cx); return; }
        };
        self.load_connection(
            ConnectionLoadKind::TestConnection,
            tf!("测试连接 {}", "Testing connection {}", cfg.name),
            async move { create_adapter_async(cfg).await?.test_connection().await },
            |app, info, cx| {
                app.show_toast(
                    tf!(
                        "✓ 连接测试成功 ({} · {}ms)",
                        "✓ Connection succeeded ({} · {}ms)",
                        info.server_version,
                        info.rtt_ms
                    ),
                    cx,
                );
            },
            cx,
        );
    }

    pub fn ensure_inspector_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        if let Some(ed) = self.inspector_editor_input.as_ref() {
            return ed.clone();
        }
        let ed = new_code_editor_state(
            CodeEditorOptions::json(self.data.settings.show_line_numbers)
                .soft_wrap(self.data.inspector_soft_wrap)
                .placeholder(tr("输入文本或 JSON 内容...", "Enter text or JSON...")),
            window,
            cx,
        );
        cx.subscribe_in(&ed, window, |this, ed, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                if ed.read(cx).text().len() > 0 {
                    this.data.inspector_is_null = false;
                }
                this.refresh_inspector_diagnostics(cx);
                this.notify_inspector(cx);
            }
        })
        .detach();
        self.inspector_editor_input = Some(ed.clone());
        ed
    }

    pub fn ensure_sync_inputs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> &SyncSettingsInputs {
        if self.sync_inputs.is_none() {
            let s3_init = self.data.sync_config.s3.clone();
            let dav_init = self.data.sync_config.webdav.clone();
            self.sync_inputs = Some(SyncSettingsInputs {
                s3_endpoint: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(tr(
                            "https://s3.amazonaws.com 或 http://127.0.0.1:9000",
                            "https://s3.amazonaws.com or http://127.0.0.1:9000",
                        ))
                        .default_value(s3_init.endpoint)
                }),
                s3_region: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(tr("us-east-1 或 auto", "us-east-1 or auto"))
                        .default_value(s3_init.region)
                }),
                s3_bucket: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("my-velodb-sync")
                        .default_value(s3_init.bucket)
                }),
                s3_key: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("velodb/config-sync.json")
                        .default_value(s3_init.object_key)
                }),
                s3_ak: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("AKIA...")
                        .default_value(s3_init.access_key_id)
                }),
                s3_sk: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("••••••••")
                        .default_value(s3_init.secret_access_key)
                }),
                s3_token: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(tr("可选（临时 STS 凭证）", "Optional (temporary STS token)"))
                        .default_value(s3_init.session_token)
                }),
                dav_endpoint: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(tr(
                            "https://dav.jianguoyun.com/dav/ 或 Nextcloud WebDAV 地址",
                            "https://dav.example.com/dav/ or Nextcloud WebDAV URL",
                        ))
                        .default_value(dav_init.endpoint)
                }),
                dav_user: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(tr("用户名 / 邮箱", "Username / Email"))
                        .default_value(dav_init.username)
                }),
                dav_pass: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(tr("密码 / 应用专用密码", "Password / App Password"))
                        .default_value(dav_init.password)
                }),
                dav_path: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("velodb/config-sync.json")
                        .default_value(dav_init.remote_path)
                }),
            });
        }
        self.sync_inputs.as_ref().unwrap()
    }

    pub fn build_sync_config_from_inputs(&self, cx: &gpui::App) -> SyncConfig {
        let mut cfg = self.data.sync_config.clone();
        let Some(si) = self.sync_inputs.as_ref() else {
            return cfg;
        };
        cfg.s3.endpoint = si.s3_endpoint.read(cx).value().trim().to_string();
        cfg.s3.region = {
            let r = si.s3_region.read(cx).value().trim().to_string();
            if r.is_empty() { "us-east-1".to_string() } else { r }
        };
        cfg.s3.bucket = si.s3_bucket.read(cx).value().trim().to_string();
        cfg.s3.object_key = {
            let k = si.s3_key.read(cx).value().trim().to_string();
            if k.is_empty() { "velodb/config-sync.json".to_string() } else { k }
        };
        cfg.s3.access_key_id = si.s3_ak.read(cx).value().trim().to_string();
        cfg.s3.secret_access_key = si.s3_sk.read(cx).value().trim().to_string();
        cfg.s3.session_token = si.s3_token.read(cx).value().trim().to_string();

        cfg.webdav.endpoint = si.dav_endpoint.read(cx).value().trim().to_string();
        cfg.webdav.username = si.dav_user.read(cx).value().trim().to_string();
        cfg.webdav.password = si.dav_pass.read(cx).value().to_string();
        cfg.webdav.remote_path = {
            let p = si.dav_path.read(cx).value().trim().to_string();
            if p.is_empty() { "velodb/config-sync.json".to_string() } else { p }
        };
        cfg
    }

    pub fn save_sync_settings_from_inputs(&mut self, cx: &mut Context<Self>) {
        self.data.sync_config = self.build_sync_config_from_inputs(cx);
        save_sync_config(&self.data.sync_config);
        self.show_toast(tr("同步配置已保存", "Sync settings saved"), cx);
        cx.notify();
    }

    pub fn test_sync_connection_action(&mut self, cx: &mut Context<Self>) {
        if self.data.sync_busy {
            return;
        }
        let cfg = self.build_sync_config_from_inputs(cx);
        self.data.sync_config = cfg.clone();
        save_sync_config(&self.data.sync_config);
        self.data.sync_busy = true;
        self.data.sync_status_msg =
            Some(tr("正在测试远端连接…", "Testing remote connection…").to_string());
        cx.notify();

        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res = rt.spawn(async move { test_sync_connection(&cfg).await }).await;
                let _ = this.update_in(cx, |app, _window, cx| {
                    app.data.sync_busy = false;
                    match res {
                        Ok(Ok(info)) => {
                            let msg = format!("✓ {}", info.message);
                            app.data.sync_status_msg = Some(msg.clone());
                            app.show_toast(msg, cx);
                        }
                        Ok(Err(e)) => {
                            let msg = tf!("连接测试失败：{e}", "Connection test failed: {e}");
                            app.data.sync_status_msg = Some(msg.clone());
                            app.show_toast(msg, cx);
                        }
                        Err(e) => {
                            let msg = tf!("连接测试异常：{e}", "Connection test error: {e}");
                            app.data.sync_status_msg = Some(msg.clone());
                            app.show_toast(msg, cx);
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    pub fn push_sync_now(&mut self, silent: bool, cx: &mut Context<Self>) {
        if self.data.sync_busy {
            return;
        }
        let cfg = self.build_sync_config_from_inputs(cx);
        if !cfg.is_configured() {
            if !silent {
                self.show_toast(
                    tr(
                        "请先填写完整的 S3 或 WebDAV 同步配置",
                        "Please complete S3 or WebDAV sync configuration first",
                    ),
                    cx,
                );
            }
            return;
        }
        self.data.sync_config = cfg.clone();
        save_sync_config(&self.data.sync_config);

        let snippets = if cfg.sync_snippets {
            Some(self.data.snippets.clone())
        } else {
            None
        };
        let favorites = if cfg.sync_favorites {
            Some(&self.data.favorites)
        } else {
            None
        };
        let conn_count = self.data.connections.len();
        let snapshot = SyncSnapshot::build(
            cfg.device_id.clone(),
            self.data.settings.clone(),
            self.data.connections.clone(),
            snippets,
            favorites,
        )
        .with_connection_groups(self.data.connection_groups.clone());

        self.data.sync_busy = true;
        if !silent {
            self.data.sync_status_msg = Some(
                tr("正在上传全部主机配置与设置…", "Uploading all connections and settings…")
                    .to_string(),
            );
        }
        cx.notify();

        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res = rt
                    .spawn(async move { push_snapshot(&cfg, &snapshot).await })
                    .await;
                let _ = this.update_in(cx, |app, _window, cx| {
                    app.data.sync_busy = false;
                    match res {
                        Ok(Ok(())) => {
                            let now = chrono::Utc::now();
                            let local_str = now
                                .with_timezone(&chrono::Local)
                                .format("%Y-%m-%d %H:%M:%S")
                                .to_string();
                            let msg = tf!(
                                "✓ 已上传 {conn_count} 个主机连接与全部设置 ({local_str})",
                                "✓ Uploaded {conn_count} connections and settings ({local_str})"
                            );
                            app.data.sync_config.last_sync_at = Some(now);
                            app.data.sync_config.last_sync_status = Some(msg.clone());
                            app.data.sync_status_msg = Some(msg.clone());
                            save_sync_config(&app.data.sync_config);
                            if !silent {
                                app.show_toast(msg, cx);
                            }
                        }
                        Ok(Err(e)) => {
                            let msg = tf!("上传配置失败：{e}", "Upload failed: {e}");
                            app.data.sync_config.last_sync_status = Some(msg.clone());
                            app.data.sync_status_msg = Some(msg.clone());
                            save_sync_config(&app.data.sync_config);
                            if !silent {
                                app.show_toast(msg, cx);
                            }
                        }
                        Err(e) => {
                            let msg = tf!("上传任务异常：{e}", "Upload task error: {e}");
                            app.data.sync_status_msg = Some(msg.clone());
                            if !silent {
                                app.show_toast(msg, cx);
                            }
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    pub fn pull_sync_now(&mut self, silent: bool, cx: &mut Context<Self>) {
        if self.data.sync_busy {
            return;
        }
        let cfg = self.build_sync_config_from_inputs(cx);
        if !cfg.is_configured() {
            if !silent {
                self.show_toast(
                    tr(
                        "请先填写完整的 S3 或 WebDAV 同步配置",
                        "Please complete S3 or WebDAV sync configuration first",
                    ),
                    cx,
                );
            }
            return;
        }
        self.data.sync_config = cfg.clone();
        save_sync_config(&self.data.sync_config);

        self.data.sync_busy = true;
        if !silent {
            self.data.sync_status_msg =
                Some(tr("正在从远端拉取配置…", "Pulling configuration from remote…").to_string());
        }
        cx.notify();

        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res = rt.spawn(async move { pull_snapshot(&cfg).await }).await;
                let _ = this.update_in(cx, |app, window, cx| {
                    app.data.sync_busy = false;
                    match res {
                        Ok(Ok(Some(snapshot))) => {
                            let count = app.apply_pulled_snapshot(snapshot, window, cx);
                            let now = chrono::Utc::now();
                            let local_str = now
                                .with_timezone(&chrono::Local)
                                .format("%Y-%m-%d %H:%M:%S")
                                .to_string();
                            let msg = tf!(
                                "✓ 已同步 {count} 个主机连接与全部设置 ({local_str})",
                                "✓ Synced {count} connections and settings ({local_str})"
                            );
                            app.data.sync_config.last_sync_at = Some(now);
                            app.data.sync_config.last_sync_status = Some(msg.clone());
                            app.data.sync_status_msg = Some(msg.clone());
                            save_sync_config(&app.data.sync_config);
                            if !silent {
                                app.show_toast(msg, cx);
                            }
                        }
                        Ok(Ok(None)) => {
                            let msg = tr(
                                "远端尚无同步配置文件，可先点击「上传到云端」",
                                "No remote sync snapshot found yet — click \"Upload to Cloud\" first",
                            )
                            .to_string();
                            app.data.sync_status_msg = Some(msg.clone());
                            if !silent {
                                app.show_toast(msg, cx);
                            }
                        }
                        Ok(Err(e)) => {
                            let msg = tf!("拉取配置失败：{e}", "Pull failed: {e}");
                            app.data.sync_config.last_sync_status = Some(msg.clone());
                            app.data.sync_status_msg = Some(msg.clone());
                            save_sync_config(&app.data.sync_config);
                            if !silent {
                                app.show_toast(msg, cx);
                            }
                        }
                        Err(e) => {
                            let msg = tf!("拉取任务异常：{e}", "Pull task error: {e}");
                            app.data.sync_status_msg = Some(msg.clone());
                            if !silent {
                                app.show_toast(msg, cx);
                            }
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    pub fn apply_pulled_snapshot(
        &mut self,
        snapshot: SyncSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        let strategy = self.data.sync_config.pull_strategy;

        // 1. Connections & Groups
        let merged_conns = merge_connections(&self.data.connections, &snapshot.connections, strategy);
        let conn_count = merged_conns.len();
        self.data.connections = merged_conns;
        save_connections(&self.data.connections);

        let remote_groups = snapshot.connection_groups.unwrap_or_default();
        let merged_groups = match strategy {
            crate::config::sync::SyncPullStrategy::Overwrite => {
                normalize_connection_groups(&remote_groups, &self.data.connections)
            }
            crate::config::sync::SyncPullStrategy::Merge => {
                let mut combined = remote_groups;
                combined.extend(self.data.connection_groups.iter().cloned());
                normalize_connection_groups(&combined, &self.data.connections)
            }
        };
        self.data.connection_groups = merged_groups;
        save_connection_groups(&self.data.connection_groups);

        // Refresh active connection display metadata if still present
        if let Some(active) = self.data.active_conn.as_mut() {
            if let Some(updated) = self.data.connections.iter().find(|c| c.id == active.id) {
                active.name = updated.name.clone();
                active.env = updated.env.clone();
                active.label = updated.label.clone();
                active.color = updated.color.clone();
                active.read_only = updated.read_only;
            }
        }

        // 2. Settings
        self.data.settings = snapshot.settings;
        self.data.launcher_view =
            LauncherViewMode::from_setting(&self.data.settings.launcher_view_mode);
        let resolved_lang = crate::i18n::set_preference(&self.data.settings.language);
        self.last_rendered_language = resolved_lang;
        self.sidebar_tree = None;
        save_settings(&self.data.settings);
        super::menus::refresh_menus(cx);
        self.refresh_localized_placeholders(window, cx);
        self.sync_component_theme(window, cx);
        self.sync_all_editor_line_numbers(window, cx);
        self.notify_all_views(cx);
        cx.refresh_windows();

        // 3. Snippets
        if self.data.sync_config.sync_snippets {
            if let Some(remote_snips) = snapshot.snippets {
                self.data.snippets = merge_snippets(&self.data.snippets, &remote_snips, strategy);
                save_snippets(&self.data.snippets);
            }
        }

        // 4. Favorites
        if self.data.sync_config.sync_favorites {
            if let Some(remote_favs) = snapshot.favorites {
                self.data.favorites = merge_favorites(&self.data.favorites, &remote_favs, strategy);
                save_favorites(&self.data.favorites);
                self.sidebar_tree = None;
            }
        }

        conn_count
    }

    pub fn maybe_auto_push_sync(&mut self, cx: &mut Context<Self>) {
        if self.data.sync_config.enabled
            && self.data.sync_config.auto_push_on_change
            && self.data.sync_config.is_configured()
            && !self.data.sync_busy
        {
            self.push_sync_now(true, cx);
        }
    }

    pub fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;

        // Command palette keyboard navigation (works even while search input is focused)
        if self.data.active_modal == ActiveModal::CommandPalette {
            match ks.key.as_str() {
                "down" => {
                    let len = self.build_cmd_palette_items().len();
                    if len > 0 {
                        self.data.cmd_selected_idx = (self.data.cmd_selected_idx + 1) % len;
                        cx.notify();
                    }
                    return;
                }
                "up" => {
                    let len = self.build_cmd_palette_items().len();
                    if len > 0 {
                        self.data.cmd_selected_idx =
                            (self.data.cmd_selected_idx + len - 1) % len;
                        cx.notify();
                    }
                    return;
                }
                "enter" => {
                    self.execute_selected_cmd(window, cx);
                    return;
                }
                "escape" => {
                    self.data.active_modal = ActiveModal::None;
                    self.focus_handle.focus(window, cx);
                    cx.notify();
                    return;
                }
                _ => {}
            }
        }

        if self.handle_schema_diff_picker_key(ks.key.as_str(), cx) {
            return;
        }
        if self.handle_er_picker_key(ks.key.as_str(), window, cx) {
            return;
        }

        if self.data.is_connected
            && self.data.active_modal == ActiveModal::None
            && ks.modifiers.platform
            && !ks.modifiers.control
            && !ks.modifiers.alt
        {
            if ks.modifiers.shift && matches!(ks.key.as_str(), "[" | "{") {
                self.cycle_tab(false, window, cx);
                return;
            }
            if ks.modifiers.shift && matches!(ks.key.as_str(), "]" | "}") {
                self.cycle_tab(true, window, cx);
                return;
            }
            if !ks.modifiers.shift {
                if let Some(d) = ks.key.as_str().parse::<usize>().ok().filter(|&n| (1..=9).contains(&n)) {
                    let target = if d == 9 {
                        self.data.tabs.len().saturating_sub(1)
                    } else {
                        d - 1
                    };
                    self.switch_tab_by_index(target, window, cx);
                    return;
                }
            }
        }

        if ks.modifiers.platform
            && ks.key == "v"
            && !ks.modifiers.control
            && !ks.modifiers.shift
            && !ks.modifiers.alt
            && self.data.is_connected
            && self.data.active_modal == ActiveModal::None
            && !self.is_any_text_input_focused(window, cx)
        {
            if self.paste_tsv_into_staged_rows(cx) {
                return;
            }
        }

        if ks.modifiers.platform
            && ks.key == "f"
            && !ks.modifiers.control
            && !ks.modifiers.shift
            && !ks.modifiers.alt
        {
            let in_code_editor = self
                .active_sql_editor()
                .is_some_and(|ed| ed.focus_handle(cx).is_focused(window))
                || self
                    .active_ddl_editor()
                    .is_some_and(|ed| ed.focus_handle(cx).is_focused(window))
                || self
                .inspector_editor_input
                .as_ref()
                .is_some_and(|ed| ed.focus_handle(cx).is_focused(window))
                || self
                    .redis_browser
                    .value_editor
                    .as_ref()
                    .is_some_and(|ed| ed.focus_handle(cx).is_focused(window))
                || self
                    .redis_key_state
                    .as_ref()
                    .is_some_and(|st| st.value_input.focus_handle(cx).is_focused(window))
                || self
                    .mongo_doc_state
                    .as_ref()
                    .is_some_and(|st| st.editor.focus_handle(cx).is_focused(window));
            if self.data.is_connected && self.data.active_modal == ActiveModal::None && !in_code_editor {
                let on_table_data = self
                    .active_tab()
                    .and_then(|t| t.table_state.as_ref())
                    .is_some_and(|ts| ts.subview == TableSubview::Data)
                    && !matches!(
                        self.active_driver(),
                        DbDriver::Redis | DbDriver::Valkey
                    );
                if on_table_data {
                    self.open_grid_search(window, cx);
                } else {
                    self.focus_sidebar_search(window, cx);
                }
                return;
            }
        }

        if ks.key == "escape" {
            if self.data.active_modal != ActiveModal::None {
                if self.data.open_dropdown.is_some() {
                    self.data.open_dropdown = None;
                    cx.notify();
                    return;
                }
                self.dismiss_active_modal(cx);
                self.focus_handle.focus(window, cx);
                return;
            }
            if self.where_autocomplete.close() {
                cx.notify();
                return;
            }
            if self.cancel_inline_cell_edit(window, cx) {
                return;
            }
            if self.data.row_form_editing_col.take().is_some() {
                self.focus_handle.focus(window, cx);
                cx.notify();
                return;
            }
            if self.data.ctx_menu.open
                || self.data.header_ctx_menu.open
                || self.data.sidebar_ctx_menu.open
                || self.data.tab_ctx_menu.open
                || self.data.db_dropdown_open
                || self.data.schema_dropdown_open
                || self.data.open_dropdown.is_some()
                || self
                    .active_tab()
                    .and_then(|t| t.table_state.as_ref())
                    .is_some_and(|ts| ts.filter_dropdown.is_some())
            {
                self.data.ctx_menu.open = false;
                self.data.header_ctx_menu.open = false;
                self.data.sidebar_ctx_menu.open = false;
                self.data.tab_ctx_menu.open = false;
                self.data.db_dropdown_open = false;
                self.data.schema_dropdown_open = false;
                self.data.open_dropdown = None;
                if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                    ts.filter_dropdown = None;
                }
                cx.notify();
                return;
            }
            if self.redis_browser.renaming_key {
                self.redis_browser.renaming_key = false;
                self.focus_handle.focus(window, cx);
                cx.notify();
                return;
            }
            if self.data.monitor_armed_terminate_pid.is_some() {
                self.data.monitor_armed_terminate_pid = None;
                cx.notify();
                return;
            }
            if self.grid_search_input.focus_handle(cx).is_focused(window) {
                self.close_grid_search(window, cx);
                return;
            }
            if self
                .active_tab()
                .and_then(|t| t.table_state.as_ref())
                .is_some_and(|ts| ts.page_jump_open)
            {
                if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                    ts.page_jump_open = false;
                }
                self.focus_handle.focus(window, cx);
                cx.notify();
                return;
            }
            if self.sidebar_filter_input.focus_handle(cx).is_focused(window) {
                if !self.data.sidebar_filter.is_empty() {
                    self.data.sidebar_filter.clear();
                    self.sidebar_filter_input
                        .update(cx, |s, cx| s.set_value("", window, cx));
                }
                self.focus_handle.focus(window, cx);
                cx.notify();
                return;
            }
            if self.data.drawer_open && !self.is_any_text_input_focused(window, cx) {
                self.close_inspector();
                cx.notify();
                return;
            }
            if !self.is_any_text_input_focused(window, cx)
                && self.handle_er_key_down("escape", cx)
            {
                return;
            }
        }

        // ER Diagram zoom / fit shortcuts (+/-/0/1, with or without Cmd/Ctrl)
        if self.data.is_connected
            && self.data.active_modal == ActiveModal::None
            && !ks.modifiers.alt
            && !self.is_any_text_input_focused(window, cx)
            && self.handle_er_key_down(ks.key.as_str(), cx)
        {
            return;
        }

        // Data / SQL result grid keyboard navigation when no input or modal is focused
        if self.data.is_connected
            && self.data.active_modal == ActiveModal::None
            && !ks.modifiers.platform
            && !ks.modifiers.control
            && !ks.modifiers.alt
            && !self.is_any_text_input_focused(window, cx)
        {
            match ks.key.as_str() {
                "up" => self.move_grid_selection(-1, 0, window, cx),
                "down" => self.move_grid_selection(1, 0, window, cx),
                "left" => self.move_grid_selection(0, -1, window, cx),
                "right" => self.move_grid_selection(0, 1, window, cx),
                "enter" | "f2" => {
                    match self.active_tab().map(|t| t.kind) {
                        Some(TabKind::Table) => {
                            let info = self
                                .active_tab()
                                .and_then(|t| t.table_state.as_ref())
                                .filter(|ts| ts.subview == TableSubview::Data)
                                .map(|ts| (ts.selected_row, ts.selected_col_idx));
                            if let Some((r, c)) = info {
                                if self.is_grid_writable() {
                                    self.start_inline_cell_edit(r, c, window, cx);
                                } else {
                                    self.data.drawer_open = true;
                                    self.data.drawer_tab = DrawerTab::Cell;
                                    self.sync_inspector_for_active_cell(window, cx);
                                    cx.notify();
                                }
                            }
                        }
                        Some(TabKind::Sql) => {
                            self.data.drawer_open = true;
                            self.data.drawer_tab = DrawerTab::Cell;
                            self.sync_inspector_for_active_cell(window, cx);
                            cx.notify();
                        }
                        _ => {}
                    }
                }
                "space" => {
                    let toggled_bool = if self.is_grid_writable() {
                        self.active_tab()
                            .and_then(|t| t.table_state.as_ref())
                            .filter(|ts| ts.subview == TableSubview::Data)
                            .and_then(|ts| {
                                let col = ts.columns.get(ts.selected_col_idx)?;
                                if !super::data_grid::is_boolean_col_type(&col.data_type) {
                                    return None;
                                }
                                let cur = ts
                                    .rows
                                    .get(ts.selected_row)?
                                    .get(ts.selected_col_idx)?
                                    .clone();
                                Some((ts.selected_row, ts.selected_col_idx, cur, col.nullable))
                            })
                    } else {
                        None
                    };
                    if let Some((r, c, cur, nullable)) = toggled_bool {
                        let next =
                            super::data_grid::next_boolean_value(cur.as_deref(), nullable);
                        let label = next.as_deref().unwrap_or("NULL").to_string();
                        self.stage_cell_update(r, c, next, cx);
                        self.sync_inspector_for_active_cell(window, cx);
                        self.show_toast(
                            tf!("已切换为 {label}（已暂存）", "Toggled to {label} (staged)"),
                            cx,
                        );
                        cx.notify();
                    } else if matches!(
                        self.active_tab().map(|t| t.kind),
                        Some(TabKind::Table | TabKind::Sql)
                    ) {
                        if self.data.drawer_open {
                            self.close_inspector();
                        } else {
                            self.data.drawer_open = true;
                            self.data.drawer_tab = DrawerTab::Cell;
                            self.sync_inspector_for_active_cell(window, cx);
                        }
                        cx.notify();
                    }
                }
                _ => {}
            }
        }
    }

    fn render_titlebar_tool_item(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        shortcut: Option<&'static str>,
        t: &VeloTheme,
        on_select: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .px(px(8.0))
            .py(px(6.0))
            .rounded(px(5.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .text_size(t.fs_md())
            .text_color(t.text_1)
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_2))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.data.open_dropdown = None;
                on_select(this, window, cx);
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_shrink_0().child(hgi(icon, 14.0, t.text_2)))
                    .child(div().min_w_0().truncate().child(label)),
            )
            .when_some(shortcut, |row, kbd| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(t.surface_2)
                        .border_1()
                        .border_color(t.border)
                        .text_size(t.fs_xs())
                        .text_color(t.text_3)
                        .child(kbd),
                )
            })
            .into_any_element()
    }

    fn render_titlebar_tools_menu(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        const TOOLS_DROPDOWN_ID: &str = "titlebar-tools";
        let is_open = self.data.open_dropdown == Some(TOOLS_DROPDOWN_ID);
        let supports_monitor = self.active_driver().supports_monitor();
        let supports_sql_tools = !self.active_driver().uses_json();
        let tools_tip_theme = *t;

        div()
            .relative()
            .flex_shrink_0()
            .child(
                div()
                    .id("titlebar-tools-btn")
                    .h(px(28.0))
                    .px(px(7.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .cursor_pointer()
                    .bg(if is_open {
                        t.surface_2
                    } else {
                        gpui::transparent_black()
                    })
                    .border_1()
                    .border_color(if is_open {
                        t.border_strong
                    } else {
                        gpui::transparent_black()
                    })
                    .text_size(t.fs_sm())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(if is_open { t.text_1 } else { t.text_2 })
                    .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                    .tooltip(move |window, cx| {
                        build_sidebar_tooltip(
                            tr("工作区工具", "Workspace Tools").to_string(),
                            tools_tip_theme,
                            window,
                            cx,
                        )
                    })
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.data.open_dropdown =
                            if this.data.open_dropdown == Some(TOOLS_DROPDOWN_ID) {
                                None
                            } else {
                                Some(TOOLS_DROPDOWN_ID)
                            };
                        cx.notify();
                    }))
                    .child(hgi("grid", 14.0, if is_open { t.text_1 } else { t.text_2 }))
                    .child(tr("工具", "Tools"))
                    .child(hgi("arrow-down", 11.0, t.text_3)),
            )
            .when(is_open, |d| {
                d.child(
                    deferred(
                        div()
                            .id("titlebar-tools-menu")
                            .absolute()
                            .top(px(34.0))
                            .right_0()
                            .w(px(252.0))
                            .occlude()
                            .rounded(px(8.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border_strong)
                            .shadow_lg()
                            .p(px(5.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                            })
                            .when(supports_monitor, |menu| {
                                menu.child(self.render_titlebar_tool_item(
                                    "tools-menu-monitor",
                                    "activity",
                                    tr("实时监控", "Live Monitor"),
                                    None,
                                    t,
                                    |this, _, cx| this.open_monitor_tab(cx),
                                    cx,
                                ))
                            })
                            .when(supports_sql_tools, |menu| {
                                menu.child(self.render_titlebar_tool_item(
                                    "tools-menu-global-search",
                                    "search",
                                    tr("全局跨表搜索", "Global Cross-Table Search"),
                                    Some("⌘⇧F"),
                                    t,
                                    |this, window, cx| this.open_global_search_modal(window, cx),
                                    cx,
                                ))
                                .child(self.render_titlebar_tool_item(
                                    "tools-menu-schema-diff",
                                    "columns",
                                    tr("表结构对比 (Schema Diff)", "Schema Diff"),
                                    None,
                                    t,
                                    |this, window, cx| {
                                        this.open_schema_diff_modal(None, window, cx)
                                    },
                                    cx,
                                ))
                                .child(self.render_titlebar_tool_item(
                                    "tools-menu-er-diagram",
                                    "layers",
                                    tr("表关系 ER 图", "ER Diagram"),
                                    None,
                                    t,
                                    |this, window, cx| this.open_er_diagram_tab(window, cx),
                                    cx,
                                ))
                            })
                            .when(supports_monitor || supports_sql_tools, |menu| {
                                menu.child(div().h(px(1.0)).bg(t.border).my(px(3.0)).mx(px(4.0)))
                            })
                            .child(self.render_titlebar_tool_item(
                                "tools-menu-new-window",
                                "new-window",
                                tr("新建独立窗口", "New Window"),
                                Some("⌘N"),
                                t,
                                |this, _, cx| this.open_new_window(None, cx),
                                cx,
                            )),
                    )
                    .with_priority(20),
                )
            })
            .into_any_element()
    }

    pub fn render_titlebar(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let conn = self.data.active_conn.as_ref();
        let conn_label = conn.map_or(Some("DB"), ConnectionConfig::display_label);
        let conn_color = conn
            .and_then(|c| crate::ui::theme::parse_hex(&c.color))
            .unwrap_or(t.accent);
        let conn_name = conn
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "velodb".into());
        let conn_tip = conn
            .map(|c| format!("{} · {}", c.name, c.display_host()))
            .unwrap_or_else(|| tr("切换或管理连接", "Switch or Manage Connections").to_string());

        TitleBar::new()
            .h(px(44.0))
            .bg(t.titlebar_bg)
            .border_b_1()
            .border_color(t.border)
            .pl(px(78.0)) // Space for macOS native traffic lights
            .pr(px(12.0))
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(self.data.is_connected, |d| {
                                let sidebar_icon_color = if self.data.sidebar_open {
                                    t.accent
                                } else {
                                    t.text_2
                                };
                                let sidebar_tip_theme = *t;
                                let conn_tip_theme = *t;
                                d.child(
                                    div()
                                        .id("toggle-sidebar-btn")
                                        .flex_shrink_0()
                                        .h(px(28.0))
                                        .w(px(28.0))
                                        .rounded(px(6.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .bg(if self.data.sidebar_open {
                                            t.accent_soft
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .hover(|s| s.bg(t.surface_2))
                                        .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                        .tooltip(move |window, cx| {
                                            build_sidebar_tooltip(
                                                tr("切换左侧栏 (⌘B)", "Toggle Sidebar (⌘B)")
                                                    .to_string(),
                                                sidebar_tip_theme,
                                                window,
                                                cx,
                                            )
                                        })
                                        .on_mouse_down(MouseButton::Left, |_, window, _| {
                                            window.prevent_default();
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.data.open_dropdown = None;
                                            this.toggle_sidebar(cx);
                                        }))
                                        .child(hgi("sidebar-left", 15.0, sidebar_icon_color)),
                                )
                                .child(
                                    div()
                                        .id("conn-pill-btn")
                                        .min_w_0()
                                        .max_w_full()
                                        .h(px(28.0))
                                        .px(px(9.0))
                                        .rounded(px(6.0))
                                        .bg(t.surface_1)
                                        .border_1()
                                        .border_color(t.border)
                                        .flex()
                                        .items_center()
                                        .gap(px(7.0))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.surface_2).border_color(t.border_strong))
                                        .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                        .tooltip(move |window, cx| {
                                            build_sidebar_tooltip(
                                                conn_tip.clone(),
                                                conn_tip_theme,
                                                window,
                                                cx,
                                            )
                                        })
                                        .on_mouse_down(MouseButton::Left, |_, window, _| {
                                            window.prevent_default();
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.data.open_dropdown = None;
                                            this.data.active_modal = ActiveModal::ConnectionManager;
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .w(px(7.0))
                                                .h(px(7.0))
                                                .rounded_full()
                                                .bg(conn_color),
                                        )
                                        .child(
                                            div()
                                                .flex_initial()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(t.fs_md())
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(t.text_1)
                                                .child(conn_name),
                                        )
                                        .when_some(conn_label, |row, label| {
                                            row.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(with_alpha(conn_color, 0.14))
                                                    .text_color(conn_color)
                                                    .text_size(t.fs_xs())
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .child(display_env_label(label).to_owned()),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .child(hgi("arrow-down", 12.0, t.text_3)),
                                        ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id("cmd-trigger-btn")
                            .flex_1()
                            .min_w(px(180.0))
                            .max_w(px(440.0))
                            .h(t.control_h())
                            .px(px(12.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_2).border_color(t.border_strong))
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default();
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.data.open_dropdown = None;
                                this.open_command_palette(window, cx);
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .text_size(t.fs_md())
                                    .text_color(t.text_3)
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .child(hgi("search", 13.0, t.text_3)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .child(tr(
                                                "搜索表、命令或切换连接...",
                                                "Search tables, commands, or connections...",
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_2)
                                    .child("⌘K"),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(4.0))
                            .when(self.data.is_connected, |d| {
                                let inspector_icon_color = if self.data.drawer_open {
                                    t.accent
                                } else {
                                    t.text_2
                                };
                                let inspector_tip_theme = *t;
                                d.child(self.render_titlebar_tools_menu(t, cx))
                                    .child(
                                        div()
                                            .id("toggle-inspector-btn")
                                            .flex_shrink_0()
                                            .h(px(28.0))
                                            .w(px(28.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .bg(if self.data.drawer_open {
                                                t.accent_soft
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .hover(|s| s.bg(t.surface_2))
                                            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                            .tooltip(move |window, cx| {
                                                build_sidebar_tooltip(
                                                    tr(
                                                        "切换右侧检视器 (⌘J)",
                                                        "Toggle Inspector (⌘J)",
                                                    )
                                                    .to_string(),
                                                    inspector_tip_theme,
                                                    window,
                                                    cx,
                                                )
                                            })
                                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                                window.prevent_default();
                                            })
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.data.open_dropdown = None;
                                                this.toggle_inspector(window, cx);
                                            }))
                                            .child(hgi(
                                                "sidebar-right",
                                                15.0,
                                                inspector_icon_color,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .w(px(1.0))
                                            .h(px(16.0))
                                            .bg(t.border_strong)
                                            .mx(px(2.0)),
                                    )
                            })
                            .when_some(self.update_state.badge(), |d, label| {
                                d.child(
                                    div()
                                        .id("titlebar-update")
                                        .flex_shrink_0()
                                        .h(px(28.0))
                                        .px(px(8.0))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .rounded(px(6.0))
                                        .text_size(t.fs_sm())
                                        .text_color(t.accent)
                                        .bg(t.accent_soft)
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, |_, window, _| {
                                            window.prevent_default();
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.data.open_dropdown = None;
                                            this.open_updates(cx);
                                        }))
                                        .child(hgi("download", 13.0, t.accent))
                                        .child(label),
                                )
                            })
                            .child({
                                let log_tip_theme = *t;
                                div()
                                    .id("open-exec-log-btn")
                                    .flex_shrink_0()
                                    .h(px(28.0))
                                    .w(px(28.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        build_sidebar_tooltip(
                                            tr("全局执行日志 (⌘⇧H)", "Global Execution Log (⌘⇧H)")
                                                .to_string(),
                                            log_tip_theme,
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                                        window.prevent_default();
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.data.open_dropdown = None;
                                        this.open_execution_log_modal(window, cx);
                                    }))
                                    .child(hgi("clock", 15.0, t.text_2))
                            })
                            .child({
                                let settings_tip_theme = *t;
                                div()
                                    .id("open-settings-btn")
                                    .flex_shrink_0()
                                    .h(px(28.0))
                                    .w(px(28.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        build_sidebar_tooltip(
                                            tr("偏好设置 (⌘,)", "Preferences (⌘,)").to_string(),
                                            settings_tip_theme,
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                                        window.prevent_default();
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.data.open_dropdown = None;
                                        this.data.active_modal = ActiveModal::Settings;
                                        cx.notify();
                                    }))
                                    .child(hgi("settings", 15.0, t.text_2))
                            }),
                    ),
            )
            .into_any_element()
    }

    pub fn render_statusbar(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        if !self.data.is_connected {
            return div().into_any_element();
        }
        let is_ssh = self
            .data
            .active_conn
            .as_ref()
            .and_then(|c| c.ssh.as_ref())
            .is_some_and(|s| s.enabled);
        let is_ro = self
            .data
            .active_conn
            .as_ref()
            .is_some_and(|c| c.read_only);
        let ssh_label = if is_ssh {
            "SSH"
        } else if self.active_driver().is_file_based() {
            tr("本地文件", "Local File")
        } else {
            "Direct"
        };

        let table_info = self
            .active_tab()
            .and_then(|tab| tab.table_state.as_ref())
            .map(|ts| format!("{}.{}", ts.schema, ts.table))
            .unwrap_or_else(|| {
                if self.data.current_db.is_empty() {
                    tr("未选择数据库", "No database selected").to_string()
                } else if self.active_driver().is_mysql_family()
                    || self.active_driver().is_file_based()
                    || self.active_driver().uses_json()
                {
                    format!("db: {}", self.data.current_db)
                } else {
                    format!(
                        "db: {} · schema: {}",
                        self.data.current_db, self.data.current_schema
                    )
                }
            });

        let selection_info = self.active_tab().and_then(|tab| {
            if let Some(ts) = tab.table_state.as_ref() {
                if !ts.rows.is_empty() {
                    let mut s = tf!(
                        "行 {} · 列 {}",
                        "Row {} · Col {}",
                        ts.selected_row + 1,
                        ts.selected_col_idx + 1
                    );
                    if !ts.checked_rows.is_empty() {
                        s.push_str(&tf!(
                            " · 已选 {} 行",
                            " · {} selected",
                            ts.checked_rows.len()
                        ));
                    }
                    return Some(s);
                }
            } else if let Some(ss) = tab.sql_state.as_ref() {
                if let Some(r) = ss.selected_row {
                    let c = ss.selected_col_idx.map(|i| i + 1).unwrap_or(1);
                    return Some(tf!("行 {} · 列 {}", "Row {} · Col {}", r + 1, c));
                }
            }
            None
        });

        div()
            .h(px(26.0))
            .flex_shrink_0()
            .bg(t.titlebar_bg)
            .border_t_1()
            .border_color(t.border)
            .px(px(10.0))
            .flex()
            .items_center()
            .justify_between()
            .text_size(t.fs_sm())
            .text_color(t.text_3)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .text_color(t.text_2)
                            .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(t.green))
                            .child(self.data.server_version.clone()),
                    )
                    .child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong))
                    .child(
                        div()
                            .when(is_ssh, |d| {
                                d.px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(t.cyan_soft)
                                    .text_color(t.cyan)
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                            })
                            .child(ssh_label),
                    )
                    .when(is_ro, |d| {
                        d.child(
                            div()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(t.amber_soft)
                                .text_color(t.amber)
                                .text_size(t.fs_xs())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child(tr("只读", "Read-only")),
                        )
                    })
                    .child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong))
                    .child(table_info)
                    .when_some(selection_info, |d, info| {
                        d.child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong))
                            .child(div().text_color(t.text_2).child(info))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("statusbar-exec-log-btn")
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .text_color(t.text_2)
                            .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_execution_log_modal(window, cx);
                            }))
                            .child(hgi("clock", 12.0, t.text_2))
                            .child(tr("执行日志", "Logs")),
                    )
                    .child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong))
                    .child(
                        div()
                            .id("safe-mode-btn")
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .text_color(if self.data.settings.safe_mode {
                                t.green
                            } else {
                                t.amber
                            })
                            .hover(|s| s.bg(t.surface_2))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.data.settings.safe_mode = !this.data.settings.safe_mode;
                                save_settings(&this.data.settings);
                                let msg = if this.data.settings.safe_mode {
                                    tr("Safe Mode 已开启", "Safe Mode enabled")
                                } else {
                                    tr("已切换为直接执行模式", "Switched to Direct Mode")
                                };
                                this.show_toast(msg, cx);
                            }))
                            .child(hgi(
                                if self.data.settings.safe_mode {
                                    "shield-check"
                                } else {
                                    "alert"
                                },
                                12.0,
                                if self.data.settings.safe_mode {
                                    t.green
                                } else {
                                    t.amber
                                },
                            ))
                            .child(if self.data.settings.safe_mode {
                                tr("安全模式", "Safe Mode")
                            } else {
                                tr("直连模式", "Direct Mode")
                            }),
                    )
                    .child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong))
                    .child(
                        div()
                            .id("mcp-status-btn")
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .text_color(if self.data.settings.mcp_enabled {
                                t.cyan
                            } else {
                                t.text_3
                            })
                            .hover(|s| s.bg(t.surface_2))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_mcp_settings(cx);
                            }))
                            .child(hgi(
                                "plug",
                                12.0,
                                if self.data.settings.mcp_enabled {
                                    t.cyan
                                } else {
                                    t.text_3
                                },
                            ))
                            .child(self.mcp_status_label(cx)),
                    )
                    .child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong))
                    .child("UTF-8"),
            )
            .into_any_element()
    }
    pub(super) fn render_active_tab_body(
        &mut self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_kind = self.active_tab().map(|tab| tab.kind);
        match active_kind {
            Some(TabKind::Table) => self.render_table_view(t, cx),
            Some(TabKind::Sql) => self.render_sql_workbench(t, cx),
            Some(TabKind::Monitor) => self.render_monitor_view(t, cx),
            Some(TabKind::ErDiagram) => self.render_er_diagram_view(t, cx),
            None if matches!(self.active_driver(), DbDriver::Redis | DbDriver::Valkey) => {
                let is_ro = self.data.active_conn.as_ref().is_some_and(|c| c.read_only);
                self.render_redis_detail_pane(self.redis_browser.keys.len(), is_ro, t, cx)
            }
            None => div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .text_color(t.text_3)
                .child(
                    div()
                        .w(px(48.0))
                        .h(px(48.0))
                        .rounded(px(12.0))
                        .bg(t.surface_2)
                        .border_1()
                        .border_color(t.border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(hgi("database", 24.0, t.accent)),
                )
                .child(
                    div()
                        .text_size(t.fs_md())
                        .text_color(t.text_2)
                        .child(if self.data.current_db.is_empty() {
                            tr(
                                "请先在左侧选择数据库，或新建一条查询开始探索",
                                "Select a database on the left, or open a new query to start",
                            )
                        } else {
                            tr(
                                "从左侧对象树选择数据表，或使用下方快捷入口",
                                "Select a table from the sidebar, or use the quick actions below",
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id("empty-new-sql-btn")
                                .px(px(12.0))
                                .py(px(6.0))
                                .rounded(px(7.0))
                                .bg(t.accent_soft)
                                .border_1()
                                .border_color(with_alpha(t.accent, 0.35))
                                .text_size(t.fs_sm())
                                .text_color(t.accent)
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(with_alpha(t.accent, 0.24)))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.add_sql_tab(window, cx);
                                }))
                                .child(hgi("terminal", 13.0, t.accent))
                                .child(tr("新建查询", "New Query"))
                                .child(
                                    div()
                                        .px(px(4.0))
                                        .rounded(px(3.0))
                                        .bg(t.panel_bg)
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child("⌘T"),
                                ),
                        )
                        .child(
                            div()
                                .id("empty-cmd-palette-btn")
                                .px(px(12.0))
                                .py(px(6.0))
                                .rounded(px(7.0))
                                .bg(t.surface_2)
                                .border_1()
                                .border_color(t.border)
                                .text_size(t.fs_sm())
                                .text_color(t.text_1)
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(t.surface_3).border_color(t.border_strong))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_command_palette(window, cx);
                                }))
                                .child(hgi("search", 13.0, t.text_2))
                                .child(tr("快速搜索", "Quick Search"))
                                .child(
                                    div()
                                        .px(px(4.0))
                                        .rounded(px(3.0))
                                        .bg(t.panel_bg)
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child("⌘K"),
                                ),
                        ),
                )
                .into_any_element(),
        }
    }
}

impl Render for VeloDbApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current_lang = crate::i18n::current();
        if self.last_rendered_language != current_lang {
            self.last_rendered_language = current_lang;
            self.data.settings.language = load_settings().language;
            self.sidebar_tree = None;
            self.refresh_localized_placeholders(window, cx);
            self.notify_all_views(cx);
        }
        if !self.data.drawer_open || !self.data.is_connected {
            self.release_inspector_cache();
        }
        let t = self.theme(window);

        let main_content = if !self.data.is_connected {
            self.render_launcher(&t, window, cx)
        } else {
            let active_kind = self.active_tab().map(|tab| tab.kind);
            let sidebar_w = self.data.settings.sidebar_width.clamp(180.0, 520.0);
            let inspector_w = self.data.settings.inspector_width.clamp(260.0, 900.0);

            div()
                .flex_1()
                .flex()
                .min_h_0()
                .relative()
                .when(self.data.sidebar_open, |d| {
                    d.child(
                        div()
                            .w(px(sidebar_w))
                            .h_full()
                            .flex_shrink_0()
                            .relative()
                            .child(
                                self.sidebar_view
                                    .clone()
                                    .cached(gpui::StyleRefinement::default().absolute().size_full()),
                            ),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .min_h_0()
                        .relative()
                        .child(self.render_tabbar(&t, cx))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .min_h_0()
                                .relative()
                                .child(
                                    self.workspace_view
                                        .clone()
                                        .cached(gpui::StyleRefinement::default().absolute().size_full()),
                                ),
                        )
                        .when(!self.data.staged_changes.is_empty(), |d| {
                            d.child(self.render_staged_bar(&t, cx))
                        }),
                )
                .when(
                    self.data.drawer_open
                        && matches!(active_kind, Some(TabKind::Table | TabKind::Sql)),
                    |d| {
                        d.child(
                            self.inspector_view.clone().cached(
                                gpui::StyleRefinement::default()
                                    .absolute()
                                    .top_0()
                                    .right_0()
                                    .bottom_0()
                                    .w(px(inspector_w)),
                            ),
                        )
                    },
                )
                .into_any_element()
        };

        div()
            .id("velodb-root")
            .track_focus(&self.focus_handle)
            .map(|root| self.menu_actions(root, cx))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let mut changed = false;
                    if this.data.ctx_menu.open {
                        this.data.ctx_menu.open = false;
                        changed = true;
                    }
                    if this.data.header_ctx_menu.open {
                        this.data.header_ctx_menu.open = false;
                        changed = true;
                    }
                    if this.data.sidebar_ctx_menu.open {
                        this.data.sidebar_ctx_menu.open = false;
                        changed = true;
                    }
                    if this.data.tab_ctx_menu.open {
                        this.data.tab_ctx_menu.open = false;
                        changed = true;
                    }
                    if this.data.db_dropdown_open {
                        this.data.db_dropdown_open = false;
                        this.redis_browser.type_dropdown_open = false;
                        changed = true;
                    }
                    if this.data.schema_dropdown_open {
                        this.data.schema_dropdown_open = false;
                        changed = true;
                    }
                    if this.data.open_dropdown.is_some() {
                        this.data.open_dropdown = None;
                        changed = true;
                    }
                    if this.data.monitor_armed_terminate_pid.is_some() {
                        this.data.monitor_armed_terminate_pid = None;
                        changed = true;
                    }
                    if this.where_autocomplete.close() {
                        changed = true;
                    }
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        if ts.filter_dropdown.is_some() {
                            ts.filter_dropdown = None;
                            changed = true;
                        }
                        if ts.page_jump_open {
                            ts.page_jump_open = false;
                            changed = true;
                        }
                    }
                    if changed {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                if this.handle_er_mouse_move(ev, cx) {
                    return;
                }
                if this.data.sidebar_resizing {
                    let new_w = f32::from(ev.position.x).clamp(180.0, 520.0);
                    if (new_w - this.data.settings.sidebar_width).abs() > 0.5 {
                        this.data.settings.sidebar_width = new_w;
                        cx.notify();
                    }
                } else if this.data.inspector_resizing {
                    let win_w = f32::from(window.viewport_size().width);
                    let new_w = (win_w - f32::from(ev.position.x)).clamp(260.0, 900.0);
                    if (new_w - this.data.settings.inspector_width).abs() > 0.5 {
                        this.data.settings.inspector_width = new_w;
                        cx.notify();
                    }
                } else if let Some((start_y, start_h)) = this.data.sql_split_resizing {
                    let new_h = (start_h + (f32::from(ev.position.y) - start_y)).clamp(120.0, 560.0);
                    if (new_h - this.data.settings.sql_editor_height).abs() > 0.5 {
                        this.data.settings.sql_editor_height = new_h;
                        this.notify_workspace(cx);
                    }
                } else if let Some(rs) = this.data.col_resizing.clone() {
                    let delta = f32::from(ev.position.x) - rs.start_x;
                    let new_w = (rs.start_width + delta).clamp(64.0, 800.0);
                    match rs.target {
                        crate::ui::state::ColResizeTarget::Table { col_name } => {
                            if let Some(ts) =
                                this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                            {
                                let cur = ts
                                    .col_widths
                                    .get(&col_name)
                                    .copied()
                                    .unwrap_or(rs.start_width);
                                if (new_w - cur).abs() > 0.5 {
                                    ts.col_widths.insert(col_name, new_w);
                                    this.notify_workspace(cx);
                                }
                            }
                        }
                        crate::ui::state::ColResizeTarget::Sql { col_idx } => {
                            if let Some(ss) =
                                this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                            {
                                let cur = ss
                                    .col_widths
                                    .get(&col_idx)
                                    .copied()
                                    .unwrap_or(rs.start_width);
                                if (new_w - cur).abs() > 0.5 {
                                    ss.col_widths.insert(col_idx, new_w);
                                    this.notify_workspace(cx);
                                }
                            }
                        }
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let mut changed = false;
                    let mut persist = false;
                    if this.data.sidebar_resizing {
                        this.data.sidebar_resizing = false;
                        persist = true;
                        changed = true;
                    }
                    if this.data.inspector_resizing {
                        this.data.inspector_resizing = false;
                        persist = true;
                        changed = true;
                    }
                    if this.data.sql_split_resizing.is_some() {
                        this.data.sql_split_resizing = None;
                        persist = true;
                        changed = true;
                    }
                    if this.data.col_resizing.is_some() {
                        this.data.col_resizing = None;
                        changed = true;
                    }
                    let er_ended = this.clear_er_drag();
                    if persist {
                        save_settings(&this.data.settings);
                    }
                    if changed {
                        cx.notify();
                    } else if er_ended {
                        this.notify_workspace(cx);
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let mut changed = false;
                    let mut persist = false;
                    if this.data.sidebar_resizing {
                        this.data.sidebar_resizing = false;
                        persist = true;
                        changed = true;
                    }
                    if this.data.inspector_resizing {
                        this.data.inspector_resizing = false;
                        persist = true;
                        changed = true;
                    }
                    if this.data.sql_split_resizing.is_some() {
                        this.data.sql_split_resizing = None;
                        persist = true;
                        changed = true;
                    }
                    if this.data.col_resizing.is_some() {
                        this.data.col_resizing = None;
                        changed = true;
                    }
                    let er_ended = this.clear_er_drag();
                    if persist {
                        save_settings(&this.data.settings);
                    }
                    if changed {
                        cx.notify();
                    } else if er_ended {
                        this.notify_workspace(cx);
                    }
                }),
            )
            .size_full()
            .flex()
            .flex_col()
            .font_family(cx.theme().font_family.clone())
            .bg(t.window_bg)
            .text_color(t.text_1)
            .text_size(t.fs_md())
            .child(self.render_titlebar(&t, cx))
            .child(main_content)
            .child(self.render_statusbar(&t, cx))
            .when(self.data.ctx_menu.open, |d| {
                d.child(self.render_context_menu(&t, window, cx))
            })
            .when(self.data.header_ctx_menu.open, |d| {
                d.child(self.render_header_context_menu(&t, window, cx))
            })
            .when(self.data.sidebar_ctx_menu.open, |d| {
                d.child(self.render_sidebar_context_menu(&t, window, cx))
            })
            .when(self.data.tab_ctx_menu.open, |d| {
                d.child(self.render_tab_context_menu(&t, window, cx))
            })
            .when(self.data.active_modal != ActiveModal::None, |d| {
                d.child(
                    self.modal_view
                        .clone()
                        .cached(gpui::StyleRefinement::default().absolute().inset_0()),
                )
            })
            .when(
                self.pending_connection
                    .as_ref()
                    .is_some_and(|load| !load.kind.is_sidebar_inline())
                    || self.crash_notice.is_some()
                    || self.data.toast.is_some(),
                |d| {
                    d.child(
                        div()
                            .absolute()
                            .bottom(px(44.0))
                            .right(px(24.0))
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap(px(8.0))
                            .when_some(self.crash_notice.clone(), |d, notice| {
                                use gpui_component::{
                                    button::{Button, ButtonVariants as _},
                                    Sizable as _,
                                };
                                let open_path = notice.log_path.clone();
                                let copy_path = notice.log_path.clone();
                                d.child(
                                    div()
                                        .id("crash-notice")
                                        .w(px(340.0))
                                        .px(px(14.0))
                                        .py(px(11.0))
                                        .rounded(px(9.0))
                                        .bg(t.panel_bg)
                                        .border_1()
                                        .border_color(t.amber)
                                        .shadow_lg()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .w(px(7.0))
                                                        .h(px(7.0))
                                                        .rounded_full()
                                                        .bg(t.amber),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(t.fs_md())
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(t.text_1)
                                                        .child(tr(
                                                            "上次会话异常退出",
                                                            "Previous session exited unexpectedly",
                                                        )),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_2)
                                                .truncate()
                                                .child(notice.summary),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_3)
                                                .truncate()
                                                .child(notice.log_path.display().to_string()),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_end()
                                                .gap(px(6.0))
                                                .pt(px(2.0))
                                                .child(
                                                    Button::new("crash-open-log")
                                                        .xsmall()
                                                        .ghost()
                                                        .label(tr("打开日志", "Open Log"))
                                                        .on_click(cx.listener(move |_, _, _, _| {
                                                            crate::crash::open_crash_log(&open_path);
                                                        })),
                                                )
                                                .child(
                                                    Button::new("crash-copy-path")
                                                        .xsmall()
                                                        .ghost()
                                                        .label(tr("复制路径", "Copy Path"))
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            cx.write_to_clipboard(
                                                                gpui::ClipboardItem::new_string(
                                                                    copy_path.display().to_string(),
                                                                ),
                                                            );
                                                            this.show_toast(
                                                                tr(
                                                                    "已复制日志路径",
                                                                    "Copied crash log path",
                                                                ),
                                                                cx,
                                                            );
                                                        })),
                                                )
                                                .child(
                                                    Button::new("crash-dismiss")
                                                        .xsmall()
                                                        .ghost()
                                                        .label(tr("关闭", "Dismiss"))
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.crash_notice = None;
                                                            cx.notify();
                                                        })),
                                                ),
                                        ),
                                )
                            })
                            .when_some(
                                self.pending_connection
                                    .as_ref()
                                    .filter(|load| !load.kind.is_sidebar_inline()),
                                |d, load| {
                                    d.child(
                                        div()
                                            .w(px(258.0))
                                            .px(px(14.0))
                                            .py(px(9.0))
                                            .rounded(px(9.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.border_strong)
                                            .shadow_lg()
                                            .flex()
                                            .flex_col()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(t.fs_md())
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(t.text_1)
                                                    .child(tf!("正在{}…", "{}…", load.label)),
                                            )
                                            .child(load.bar.clone()),
                                    )
                                },
                            )
                            .when_some(self.data.toast.clone(), |d, msg| {
                                d.child(
                                    div()
                                        .id("toast")
                                        .role(gpui::Role::Status)
                                        .aria_label(msg.clone())
                                        .px(px(14.0))
                                        .py(px(9.0))
                                        .rounded(px(9.0))
                                        .bg(t.panel_bg)
                                        .border_1()
                                        .border_color(t.border_strong)
                                        .shadow_lg()
                                        .text_size(t.fs_md())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(t.text_1)
                                        .child(msg),
                                )
                            }),
                    )
                },
            )
    }
}

pub(crate) fn build_qualified_table_sql(driver: DbDriver, schema: &str, name: &str) -> String {
    let q_name = driver.quote_ident(name);
    if schema.is_empty() {
        q_name
    } else {
        format!("{}.{q_name}", driver.quote_ident(schema))
    }
}

pub(crate) fn build_rename_table_sql(
    driver: DbDriver,
    schema: &str,
    old_name: &str,
    new_name: &str,
) -> String {
    let old_q = build_qualified_table_sql(driver, schema, old_name);
    match driver {
        DbDriver::Mysql | DbDriver::Mariadb => {
            let new_q = build_qualified_table_sql(driver, schema, new_name);
            format!("RENAME TABLE {old_q} TO {new_q};")
        }
        _ => {
            let new_ident = driver.quote_ident(new_name);
            format!("ALTER TABLE {old_q} RENAME TO {new_ident};")
        }
    }
}

fn alloc_unique_sql_param(
    used: &mut std::collections::HashSet<String>,
    prefix: &str,
    col_name: &str,
) -> String {
    let mut base: String = col_name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if base.is_empty() || base.bytes().all(|b| b == b'_') {
        base = "col".to_string();
    } else if base.as_bytes()[0].is_ascii_digit() {
        base = format!("p_{base}");
    }
    let stem = if prefix.is_empty() {
        base
    } else {
        format!("{prefix}{base}")
    };
    let mut candidate = stem.clone();
    let mut suffix = 2usize;
    while !used.insert(candidate.clone()) {
        candidate = format!("{stem}_{suffix}");
        suffix += 1;
    }
    format!(":{candidate}")
}

pub(crate) fn build_dml_template_sql(
    driver: DbDriver,
    schema: &str,
    table: &str,
    columns: &[crate::adapter::ColumnDef],
    kind: super::state::DmlTemplateKind,
) -> String {
    let qualified = build_qualified_table_sql(driver, schema, table);
    let mut used_params = std::collections::HashSet::new();
    match kind {
        super::state::DmlTemplateKind::Insert => {
            if columns.is_empty() {
                return format!("INSERT INTO {qualified} (col1, col2)\nVALUES (:col1, :col2);");
            }
            let col_names: Vec<String> = columns
                .iter()
                .map(|c| driver.quote_ident(&c.name))
                .collect();
            let placeholders: Vec<String> = columns
                .iter()
                .map(|c| alloc_unique_sql_param(&mut used_params, "", &c.name))
                .collect();
            format!(
                "INSERT INTO {qualified} ({})\nVALUES ({});",
                col_names.join(", "),
                placeholders.join(", ")
            )
        }
        super::state::DmlTemplateKind::Update => {
            if columns.is_empty() {
                if driver == DbDriver::Clickhouse {
                    return format!("ALTER TABLE {qualified}\nUPDATE col1 = :col1\nWHERE id = :id;");
                }
                return format!("UPDATE {qualified}\nSET col1 = :col1\nWHERE id = :id;");
            }
            let pk_cols: Vec<&crate::adapter::ColumnDef> =
                columns.iter().filter(|c| c.is_pk).collect();
            let set_cols: Vec<&crate::adapter::ColumnDef> = if !pk_cols.is_empty() {
                let non_pk: Vec<_> = columns.iter().filter(|c| !c.is_pk).collect();
                if non_pk.is_empty() {
                    columns.iter().collect()
                } else {
                    non_pk
                }
            } else {
                columns.iter().collect()
            };
            let set_names: std::collections::HashSet<&str> =
                set_cols.iter().map(|c| c.name.as_str()).collect();
            let set_clause = set_cols
                .iter()
                .map(|c| {
                    let param = alloc_unique_sql_param(&mut used_params, "", &c.name);
                    format!("  {} = {param}", driver.quote_ident(&c.name))
                })
                .collect::<Vec<_>>()
                .join(",\n");
            let where_cols: Vec<&crate::adapter::ColumnDef> = if !pk_cols.is_empty() {
                pk_cols
            } else {
                columns.iter().take(1).collect()
            };
            let where_clause = where_cols
                .iter()
                .map(|c| {
                    let prefix = if set_names.contains(c.name.as_str()) {
                        "where_"
                    } else {
                        ""
                    };
                    let param = alloc_unique_sql_param(&mut used_params, prefix, &c.name);
                    format!("{} = {param}", driver.quote_ident(&c.name))
                })
                .collect::<Vec<_>>()
                .join(" AND ");
            if driver == DbDriver::Clickhouse {
                format!("ALTER TABLE {qualified}\nUPDATE\n{set_clause}\nWHERE {where_clause};")
            } else {
                format!("UPDATE {qualified}\nSET\n{set_clause}\nWHERE {where_clause};")
            }
        }
    }
}

pub(crate) fn build_clone_table_sql(driver: DbDriver, schema: &str, table: &str) -> String {
    let copy_name = format!("{table}_copy");
    let src = build_qualified_table_sql(driver, schema, table);
    let dst = build_qualified_table_sql(driver, schema, &copy_name);
    match driver {
        DbDriver::Mysql | DbDriver::Mariadb => tf!(
            "-- 方式一：仅复制表结构（含索引/自增）\nCREATE TABLE {dst} LIKE {src};\n-- 方式二：复制结构与全部数据\n-- INSERT INTO {dst} SELECT * FROM {src};",
            "-- Option 1: Copy structure only (including indexes & auto-increment)\nCREATE TABLE {dst} LIKE {src};\n-- Option 2: Copy structure and all data\n-- INSERT INTO {dst} SELECT * FROM {src};"
        ),
        DbDriver::Clickhouse => tf!(
            "-- 方式一：仅复制表结构（沿用原表引擎）\nCREATE TABLE {dst} AS {src};\n-- 方式二：复制结构与全部数据\n-- INSERT INTO {dst} SELECT * FROM {src};",
            "-- Option 1: Copy structure only (preserving table engine)\nCREATE TABLE {dst} AS {src};\n-- Option 2: Copy structure and all data\n-- INSERT INTO {dst} SELECT * FROM {src};"
        ),
        DbDriver::Sqlserver => tf!(
            "-- 复制表结构与全部数据（仅复制结构请追加 WHERE 1 = 0）\nSELECT * INTO {dst}\nFROM {src};",
            "-- Copy structure and all data (append WHERE 1 = 0 for structure only)\nSELECT * INTO {dst}\nFROM {src};"
        ),
        _ => tf!(
            "-- 复制表结构与全部数据（仅复制结构请使用 WITH NO DATA 或 WHERE 1 = 0）\nCREATE TABLE {dst} AS\nSELECT * FROM {src};",
            "-- Copy structure and all data (use WITH NO DATA or WHERE 1 = 0 for structure only)\nCREATE TABLE {dst} AS\nSELECT * FROM {src};"
        ),
    }
}

pub(crate) fn build_danger_table_sql(
    driver: DbDriver,
    action: TableDangerAction,
    schema: &str,
    table: &str,
) -> String {
    let qualified = build_qualified_table_sql(driver, schema, table);
    match action {
        TableDangerAction::Truncate if driver == DbDriver::Sqlite => format!("DELETE FROM {qualified};"),
        TableDangerAction::Truncate => format!("TRUNCATE TABLE {qualified};"),
        TableDangerAction::Drop => format!("DROP TABLE {qualified};"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_ddl_sql_builders_quote_per_driver() {
        assert_eq!(
            build_qualified_table_sql(DbDriver::Postgres, "public", "users"),
            "\"public\".\"users\""
        );
        assert_eq!(
            build_qualified_table_sql(DbDriver::Mysql, "app_db", "users"),
            "`app_db`.`users`"
        );
        assert_eq!(
            build_rename_table_sql(DbDriver::Postgres, "public", "old_tbl", "new_tbl"),
            "ALTER TABLE \"public\".\"old_tbl\" RENAME TO \"new_tbl\";"
        );
        assert_eq!(
            build_rename_table_sql(DbDriver::Mysql, "app_db", "old_tbl", "new_tbl"),
            "RENAME TABLE `app_db`.`old_tbl` TO `app_db`.`new_tbl`;"
        );
        assert_eq!(
            build_danger_table_sql(
                DbDriver::Postgres,
                TableDangerAction::Truncate,
                "public",
                "logs"
            ),
            "TRUNCATE TABLE \"public\".\"logs\";"
        );
        assert_eq!(
            build_danger_table_sql(DbDriver::Mysql, TableDangerAction::Drop, "app_db", "logs"),
            "DROP TABLE `app_db`.`logs`;"
        );

        let cols = vec![
            crate::adapter::ColumnDef {
                name: "id".into(),
                data_type: "bigint".into(),
                is_pk: true,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: false,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            },
            crate::adapter::ColumnDef {
                name: "email".into(),
                data_type: "text".into(),
                is_pk: false,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: true,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            },
        ];
        assert_eq!(
            build_dml_template_sql(
                DbDriver::Postgres,
                "public",
                "users",
                &cols,
                crate::ui::state::DmlTemplateKind::Insert
            ),
            "INSERT INTO \"public\".\"users\" (\"id\", \"email\")\nVALUES (:id, :email);"
        );
        assert_eq!(
            build_dml_template_sql(
                DbDriver::Postgres,
                "public",
                "users",
                &cols,
                crate::ui::state::DmlTemplateKind::Update
            ),
            "UPDATE \"public\".\"users\"\nSET\n  \"email\" = :email\nWHERE \"id\" = :id;"
        );
        assert!(build_clone_table_sql(DbDriver::Mysql, "app", "orders")
            .contains("CREATE TABLE `app`.`orders_copy` LIKE `app`.`orders`;"));
        assert!(build_clone_table_sql(DbDriver::Sqlserver, "dbo", "orders")
            .contains("SELECT * INTO [dbo].[orders_copy]"));
        assert!(build_clone_table_sql(DbDriver::Clickhouse, "analytics", "events")
            .contains("CREATE TABLE `analytics`.`events_copy` AS `analytics`.`events`;"));

        // Non-ASCII / digit-prefixed / all-PK columns produce valid, non-colliding parameter tokens
        let tricky_cols = vec![
            crate::adapter::ColumnDef {
                name: "姓名".into(),
                data_type: "text".into(),
                is_pk: true,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: false,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            },
            crate::adapter::ColumnDef {
                name: "年龄".into(),
                data_type: "int".into(),
                is_pk: true,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: false,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            },
            crate::adapter::ColumnDef {
                name: "2fa_enabled".into(),
                data_type: "bool".into(),
                is_pk: true,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: false,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            },
        ];
        let tricky_ins = build_dml_template_sql(
            DbDriver::Postgres,
            "public",
            "t",
            &tricky_cols,
            crate::ui::state::DmlTemplateKind::Insert,
        );
        assert!(tricky_ins.contains("VALUES (:col, :col_2, :p_2fa_enabled);"), "{tricky_ins}");
        let tricky_upd = build_dml_template_sql(
            DbDriver::Clickhouse,
            "analytics",
            "t",
            &tricky_cols,
            crate::ui::state::DmlTemplateKind::Update,
        );
        assert!(tricky_upd.starts_with("ALTER TABLE `analytics`.`t`\nUPDATE"), "{tricky_upd}");
        assert!(tricky_upd.contains(":where_col"), "{tricky_upd}");
        assert!(tricky_upd.contains(":where_p_2fa_enabled"), "{tricky_upd}");
    }
}
