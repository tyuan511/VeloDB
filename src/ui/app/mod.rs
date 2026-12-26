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

pub(in crate::ui) fn forced_dark_preference(theme: &str) -> Option<bool> {
    match theme {
        "dark" => Some(true),
        "light" => Some(false),
        _ => None,
    }
}

fn apply_settings_to_component_theme(
    settings: &crate::config::AppSettings,
    window: &Window,
    cx: &mut App,
    blink: Option<gpui_base::input::CursorBlink>,
) {
    let forced_dark = forced_dark_preference(settings.theme.as_str());
    let is_dark = forced_dark.unwrap_or_else(|| {
        matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        )
    });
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
    let velo_theme = VeloTheme::from_settings_mode(
        is_dark,
        settings.vibrancy,
        settings.window_opacity,
        None,
        settings.effective_font_size(),
    );
    ComponentTheme::update(cx, |ct| {
        ct.font_family = ui_font;
        ct.mono_font_family = mono_font;
        ct.font_size = fs;
        ct.mono_font_size = editor_fs;
        ct.radius = px(9.0);
        ct.radius_lg = px(14.0);
        ct.focus_ring = false;
        let c = &mut ct.colors;
        c.background = velo_theme.content_bg;
        c.foreground = velo_theme.text_1;
        c.muted = velo_theme.surface_2;
        c.muted_foreground = velo_theme.text_3;
        c.border = velo_theme.border;
        c.input = velo_theme.border_strong;
        c.ring = velo_theme.accent;
        c.primary = velo_theme.accent;
        c.primary_hover = with_alpha(velo_theme.accent, 0.88);
        c.primary_active = with_alpha(velo_theme.accent, 0.78);
        c.primary_foreground = gpui::white();
        c.secondary = velo_theme.surface_2;
        c.secondary_hover = velo_theme.surface_3;
        c.secondary_active = velo_theme.surface_3;
        c.secondary_foreground = velo_theme.text_1;
        c.accent = velo_theme.surface_2;
        c.accent_foreground = velo_theme.text_1;
        c.popover = velo_theme.popover_bg();
        c.popover_foreground = velo_theme.text_1;
        c.title_bar = gpui::transparent_black();
        c.title_bar_border = gpui::transparent_black();
        c.slider_bar = velo_theme.accent;
        c.slider_thumb = gpui::white();
        c.caret = velo_theme.accent;
        c.selection = velo_theme.accent_soft;
        ct.notification.placement = gpui::Anchor::TopRight;
        ct.notification.width = px(360.0);
        ct.notification.max_items = 4;
        ct.notification.margins.top = px(48.0);
        ct.notification.margins.right = px(14.0);
        ct.notification.margins.bottom = px(14.0);
        ct.notification.margins.left = px(14.0);
        if let Some(blink) = blink {
            ct.cursor_blink = blink;
        }
    });
    if let Some(blink) = blink {
        gpui_base::Theme::global_mut(cx).cursor_blink = blink;
    }
    crate::ui::platform::apply_window_style(
        window,
        settings.vibrancy,
        settings.window_opacity,
        forced_dark,
        cx,
    );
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
    let initial_settings = load_settings();
    let options = gpui::WindowOptions {
        window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
        window_min_size: Some(gpui::size(px(900.0), px(620.0))),
        titlebar: Some(gpui::TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: cfg!(target_os = "macos")
                .then(|| gpui::point(px(20.0), px(20.0))),
        }),
        app_owns_titlebar_drag: true,
        window_background: crate::ui::platform::window_background_appearance(
            initial_settings.vibrancy,
            initial_settings.window_opacity,
        ),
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
        let app_weak = app_view.downgrade();
        crate::ui::mcp_approval::McpApprovalGlobal::register_window(
            window.window_handle(),
            app_weak.clone(),
            cx,
        );
        window.defer(cx, move |window, cx| {
            crate::ui::mcp_approval::push_pending_approvals_to_window(app_weak, window, cx);
        });
        let root_view = cx.new(|cx| {
            let mut root = gpui_component::Root::new(app_view, window, cx);
            root.style().background = Some(gpui::transparent_black().into());
            root
        });
        crate::ui::platform::apply_window_surface(
            window,
            initial_settings.vibrancy,
            initial_settings.window_opacity,
            forced_dark_preference(initial_settings.theme.as_str()),
        );
        root_view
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
                    .child(app.render_sidebar(&t, window, app_cx))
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
    pub(super) data_diff_state: Option<super::data_diff::DataDiffModalState>,
    pub(super) privilege_state: Option<super::privileges::PrivilegeModalState>,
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
    pub(super) update_checking: bool,
    pub(super) crash_notice: Option<crate::crash::CrashNotice>,
    pub(super) mcp_page: super::mcp_settings::McpPage,
    pub(super) window_cx: gpui::AsyncWindowContext,
    pub(super) sidebar_tree: Option<Rc<super::sidebar::SidebarTree>>,
    pub(super) sidebar_scroll: gpui::UniformListScrollHandle,
    pub(super) pending_connection: Option<ConnectionLoad>,
    toast_timer: Option<gpui::Task<()>>,
    monitor_timer: Option<gpui::Task<()>>,
    sql_timer: Option<gpui::Task<()>>,
    pub(in crate::ui) sql_progress_bar: Option<Entity<ConnectionProgressBar>>,
    monitor_refresh_in_flight: bool,
    /// A staged-change commit is running; staging is frozen until it finishes.
    pub(in crate::ui) staged_commit_in_flight: bool,
    pub(in crate::ui) staged_commit_spinner: Option<Entity<LoadingSpinner>>,
    pub(in crate::ui) staged_redo_stack: Vec<StagedChange>,
    monitor_req_id: u64,
    pub(super) session_generation: u64,
    pub(super) main_window: Option<gpui::AnyWindowHandle>,
    pub(super) settings_window: Option<gpui::AnyWindowHandle>,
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
    pub opacity_slider: Entity<gpui_component::slider::SliderState>,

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


mod statusbar;
mod titlebar;
mod conn_modals;
mod conn_save;
mod connections;
mod inline_edit;
mod staged_commit;
mod init;
mod query_exec;
mod render_root;
mod sql_builders;
mod sql_tabs;
mod state_sync;
mod sync_hooks;
mod table_load;
mod table_ops;
mod tabs;
#[cfg(test)]
mod tests;

pub(crate) use sql_builders::*;
