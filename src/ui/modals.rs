use crate::adapter::{
    category_display_name,
    mysql::generate_mysql_staged_sql,
    postgres::generate_staged_sql,
    SchemaObjectType, SslMode,
};
use crate::config::{save_settings, save_snippets, ExecutionLogSource, SqlSnippet};
use crate::i18n::{display_env_label, tr};
use crate::tf;
use crate::ui::app::{build_danger_table_sql, build_rename_table_sql, VeloDbApp};
use crate::ui::checkbox::{checkbox_row, checkbox_size};
use crate::ui::icons::{db_driver_icon, hgi};
use crate::ui::sidebar::{build_sidebar_tooltip, matches_search_query, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::sql_workbench::sql_preview;
use crate::ui::state::{
    ActiveModal, ExecutionLogConnFilter, ExecutionLogSourceFilter, SettingsCategory,
    TableDangerAction,
};
use crate::ui::syntax_highlighter::highlight_sql_styled_text;
use crate::ui::theme::{parse_hex, with_alpha, VeloTheme};
use gpui::{
    deferred, div, prelude::*, px, AnyElement, Context, InteractiveElement, MouseButton,
    Focusable, ParentElement, Styled,
};
use gpui_component::input::Input;
use gpui_component::scroll::ScrollableElement;
use gpui_component::ActiveTheme as _;

pub(super) type SelectDropdownOption<L> = (
    L,
    bool,
    Box<dyn Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App)>,
);

pub(super) fn dialog_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    primary: bool,
    t: &VeloTheme,
) -> gpui_base::Button {
    let label = label.into();
    gpui_base::Button::new(id)
        .accessibility_label(label.clone())
        .min_w(px(76.0))
        .h(px(t.font_size + 23.0))
        .px(px(16.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(if primary { t.accent } else { t.border_strong })
        .bg(if primary { t.accent } else { t.panel_bg })
        .text_color(if primary { gpui::white() } else { t.text_1 })
        .text_size(t.fs_lg())
        .font_weight(gpui::FontWeight::MEDIUM)
        .flex().items_center().justify_center()
        .cursor_pointer()
        .hover(|s| if primary { s.opacity(0.88) } else { s.bg(t.surface_2) })
        .focus_visible(|s| s.border_2().border_color(t.accent))
        .styles(|s| s.disabled(|s| s.opacity(0.45)))
        .child(label)
}

impl VeloDbApp {
    pub fn render_active_modal(
        &mut self,
        t: &VeloTheme,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.data.active_modal == ActiveModal::Settings
            && self.data.settings_cat == SettingsCategory::Sync
        {
            let _ = self.ensure_sync_inputs(window, cx);
        }
        if matches!(self.data.active_modal, ActiveModal::NewConnection { .. }) {
            let _ = self.ensure_nc_inputs(window, cx);
        }
        let content: AnyElement = match &self.data.active_modal {
            ActiveModal::None => return div().into_any_element(),
            ActiveModal::CommandPalette => self.modal_cmd_palette(t, cx),
            ActiveModal::ImportConnections => self.modal_connection_import(t, cx),
            ActiveModal::QuickUriConnect => self.modal_quick_uri(t, cx),
            ActiveModal::ManageGroup { renaming } => {
                self.modal_manage_group(renaming.as_deref(), t, cx)
            }
            ActiveModal::ConnectionManager => self.modal_conn_manager(t, cx),
            ActiveModal::NewConnection { step } => self.modal_new_conn(*step, t, cx),
            ActiveModal::ColumnsPicker => self.modal_columns_picker(t, cx),
            ActiveModal::PreviewSql => self.modal_preview_sql(t, cx),
            ActiveModal::ExportImport { is_import } => self.modal_export_import(*is_import, t, cx),
            ActiveModal::SnippetsManager => self.modal_snippets(t, cx),
            ActiveModal::Settings => self.modal_settings(t, window, cx),
            ActiveModal::RenameTable { schema, table } => {
                self.modal_rename_table(schema, table, t, cx)
            }
            ActiveModal::ConfirmTableAction {
                action,
                schema,
                table,
            } => self.modal_confirm_table_action(*action, schema, table, t, cx),
            ActiveModal::ConfirmDangerousSql => self.modal_confirm_dangerous_sql(t, cx),
            ActiveModal::SqlParameters => self.modal_sql_parameters(t, cx),
            ActiveModal::CreateTable => self.modal_create_table(t, cx),
            ActiveModal::AlterStructure => self.modal_alter_structure(t, cx),
            ActiveModal::RedisKeyEditor => self.modal_redis_key_editor(t, cx),
            ActiveModal::MongoDocEditor => self.modal_mongo_doc_editor(t, cx),
            ActiveModal::SchemaDiff => self.modal_schema_diff(t, cx),
            ActiveModal::GlobalSearch => self.modal_global_search(t, cx),
            ActiveModal::CreateDatabase => self.modal_create_database(t, cx),
            ActiveModal::CreateMongoCollection => self.modal_create_mongo_collection(t, cx),
            ActiveModal::ConfirmDropMongoCollection { collection } => {
                self.modal_confirm_drop_mongo_collection(collection, t, cx)
            }
            ActiveModal::DatabaseDump => self.modal_database_dump(t, cx),
            ActiveModal::ExecutionLog => self.modal_execution_log(t, cx),
        };

        let is_settings = self.data.active_modal == ActiveModal::Settings;
        div()
            .id("modal-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .bg(if is_settings {
                gpui::hsla(0.0, 0.0, 0.0, if t.is_dark { 0.56 } else { 0.34 })
            } else {
                gpui::hsla(0.0, 0.0, 0.0, 0.48)
            })
            .flex()
            .when(is_settings, |d| d.items_center())
            .when(!is_settings, |d| d.items_start().pt(px(56.0)))
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.data.open_dropdown.is_some() {
                        this.data.open_dropdown = None;
                        cx.notify();
                    }
                }),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.dismiss_active_modal(cx);
            }))
            .child(content)
            .into_any_element()
    }

    pub(super) fn modal_shell(
        &self,
        id: &'static str,
        width: f32,
        title: String,
        body: AnyElement,
        footer: Option<AnyElement>,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .w(px(width))
            .max_h(px(720.0))
            .bg(t.panel_bg)
            .border_1()
            .border_color(t.border_strong)
            .rounded(px(12.0))
            .shadow_lg()
            .overflow_hidden()
            .flex()
            .flex_col()
            .on_click(cx.listener(|_, _, _, cx| {
                cx.stop_propagation();
            }))
            .child(
                div()
                    .px(px(16.0))
                    .py(px(13.0))
                    .border_b_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.fs_lg())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .id("modal-close-x")
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(t.text_2)
                            .hover(|s| s.bg(t.surface_2))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dismiss_active_modal(cx);
                            }))
                            .child(hgi("cancel", 14.0, t.text_2)),
                    ),
            )
            .child(div().flex_1().overflow_y_scrollbar().child(body))
            .when_some(footer, |d, f| {
                d.child(
                    div()
                        .px(px(16.0))
                        .py(px(12.0))
                        .border_t_1()
                        .border_color(t.border)
                        .bg(t.surface_1)
                        .flex()
                        .justify_end()
                        .gap(px(8.0))
                        .child(f),
                )
            })
            .into_any_element()
    }

    pub fn build_cmd_palette_items(
        &self,
    ) -> Vec<(
        String,
        &'static str,
        Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>,
    )> {
        let q = self.data.cmd_query.trim().to_string();
        let q_lower = q.to_lowercase();
        let mut items: Vec<(
            String,
            &'static str,
            Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>,
        )> = Vec::new();

        // 1. Currently open tabs
        for tab in &self.data.tabs {
            if tab.id == self.data.active_tab_id {
                continue;
            }
            let label = tf!("切换标签页：{}", "Switch Tab: {}", tab.title);
            if !q_lower.is_empty()
                && !label.to_lowercase().contains(&q_lower)
                && !matches_search_query("", &tab.title, &q)
            {
                continue;
            }
            let tid = tab.id.clone();
            items.push((
                label,
                tr("标签", "Tab"),
                Box::new(move |app, window, cx| app.activate_tab(tid.clone(), window, cx)),
            ));
        }

        // 2. Collect openable objects (tables, views, materialized views), pinning favorites first.
        let mut fav_objects = Vec::new();
        let mut other_objects = Vec::new();
        for objects in self.data.schema_objects.values() {
            for obj in objects {
                let kind_label = match obj.object_type {
                    SchemaObjectType::Table => tr("数据表", "Table"),
                    SchemaObjectType::View => tr("视图", "View"),
                    SchemaObjectType::MaterializedView => tr("物化视图", "Materialized View"),
                    _ => continue,
                };
                if !matches_search_query(&obj.schema, &obj.name, &q)
                    && !(q.is_empty() || kind_label.to_lowercase().contains(&q_lower))
                {
                    continue;
                }
                let is_fav = self.is_favorite(&obj.schema, &obj.name);
                let sch = obj.schema.clone();
                let name = obj.name.clone();
                let label = if is_fav {
                    tf!("★ {kind_label}：{sch}.{name}", "★ {kind_label}: {sch}.{name}")
                } else {
                    tf!("{kind_label}：{sch}.{name}", "{kind_label}: {sch}.{name}")
                };
                let badge = if is_fav {
                    tr("收藏", "Favorite")
                } else {
                    tr("跳转", "Go to")
                };
                let entry: (
                    String,
                    &'static str,
                    Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>,
                ) = (
                    label,
                    badge,
                    Box::new(move |app, window, cx| {
                        app.open_table_tab(&sch, &name, None, window, cx)
                    }),
                );
                if is_fav {
                    fav_objects.push(entry);
                } else if other_objects.len() < 80 {
                    other_objects.push(entry);
                }
            }
        }
        items.extend(fav_objects);
        items.extend(other_objects);

        // 3. Databases & Schemas switchers (when connected)
        if self.data.is_connected && self.data.databases.len() > 1 {
            let mut db_added = 0usize;
            for db in &self.data.databases {
                if db == &self.data.current_db {
                    continue;
                }
                let label = tf!("切换数据库：{db}", "Switch Database: {db}");
                if q_lower.is_empty()
                    || label.to_lowercase().contains(&q_lower)
                    || matches_search_query("", db, &q)
                {
                    let db_c = db.clone();
                    items.push((
                        label,
                        tr("切库", "Database"),
                        Box::new(move |app, _, cx| app.switch_database(db_c.clone(), cx)),
                    ));
                    db_added += 1;
                    if db_added >= 40 {
                        break;
                    }
                }
            }
        }
        let has_schema_picker = self.data.is_connected
            && !self.active_driver().is_mysql_family()
            && !self.active_driver().uses_json()
            && self.data.schemas.len() > 1;
        if has_schema_picker {
            for sch in &self.data.schemas {
                if sch == &self.data.current_schema {
                    continue;
                }
                let label = tf!("切换 Schema：{sch}", "Switch Schema: {sch}");
                if q_lower.is_empty()
                    || label.to_lowercase().contains(&q_lower)
                    || matches_search_query("", sch, &q)
                {
                    let sch_c = sch.clone();
                    items.push((
                        label,
                        "Schema",
                        Box::new(move |app, _, cx| app.refresh_schema(sch_c.clone(), cx)),
                    ));
                }
            }
        }

        // 4. Saved connections switcher
        let active_conn_id = self.data.active_conn.as_ref().map(|c| c.id.as_str());
        for conn in &self.data.connections {
            if active_conn_id == Some(conn.id.as_str()) {
                continue;
            }
            let host_display = conn.display_host();
            let label = tf!(
                "切换连接：{} ({} · {})",
                "Switch Connection: {} ({} · {})",
                conn.name,
                conn.driver.display_name(),
                host_display,
            );
            if q_lower.is_empty()
                || label.to_lowercase().contains(&q_lower)
                || matches_search_query(&host_display, &conn.name, &q)
            {
                let conn_c = conn.clone();
                items.push((
                    label,
                    tr("连接", "Connection"),
                    Box::new(move |app, _, cx| app.connect_with_config(conn_c.clone(), cx)),
                ));
            }
        }

        let mut cmd_items: Vec<(
            String,
            &'static str,
            Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>,
        )> = Vec::new();
        if self.data.is_connected {
            cmd_items.push((
                tr("新建 SQL 查询标签页 (⌘T)", "New SQL Query Tab (⌘T)").into(),
                tr("查询", "Query"),
                Box::new(|app, window, cx| app.add_sql_tab(window, cx)),
            ));
            if !self.active_driver().uses_json() {
                cmd_items.push((
                    tr("全局跨表数据搜索 (⌘⇧F)", "Global Cross-Table Data Search (⌘⇧F)").into(),
                    tr("搜索", "Search"),
                    Box::new(|app, window, cx| app.open_global_search_modal(window, cx)),
                ));
                cmd_items.push((
                    tr("表结构差异对比 (Schema Diff)…", "Schema Diff…").into(),
                    tr("对比", "Diff"),
                    Box::new(|app, window, cx| app.open_schema_diff_modal(None, window, cx)),
                ));
            }
            if self.active_driver().supports_monitor() {
                cmd_items.push((
                    tr("打开实时监控", "Open Live Monitor").into(),
                    tr("监控", "Monitor"),
                    Box::new(|app, _, cx| app.open_monitor_tab(cx)),
                ));
            }
            if !self.active_driver().uses_json() {
                cmd_items.push((
                    tr("打开表关系 ER 图 (Schema Visualizer)", "Open ER Diagram (Schema Visualizer)").into(),
                    tr("关系图", "ER Diagram"),
                    Box::new(|app, window, cx| {
                        app.open_er_diagram_tab(window, cx);
                    }),
                ));
                cmd_items.push((
                    tr("整库 / 多表 SQL 备份导出 (.sql)…", "Export Database / Tables SQL Dump (.sql)…").into(),
                    tr("备份", "Dump"),
                    Box::new(|app, window, cx| {
                        app.open_db_dump_modal(super::state::DbDumpMode::Export, window, cx);
                    }),
                ));
                cmd_items.push((
                    tr("导入执行 .sql 脚本文件…", "Import & Execute .sql Script…").into(),
                    tr("导入", "Import"),
                    Box::new(|app, window, cx| {
                        app.open_db_dump_modal(super::state::DbDumpMode::ImportScript, window, cx);
                    }),
                ));
            }
            if self.active_driver().supports_ddl()
                && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only)
            {
                cmd_items.push((
                    tr("新建数据表…", "Create Table…").into(),
                    tr("建表", "DDL"),
                    Box::new(|app, window, cx| app.open_create_table_modal(window, cx)),
                ));
                cmd_items.push((
                    tr("从文件导入为新表 (CSV / JSON / XLSX)…", "Import File as New Table (CSV / JSON / XLSX)…").into(),
                    tr("导入", "Import"),
                    Box::new(|app, window, cx| app.open_import_new_table_modal(window, cx)),
                ));
                if self.active_driver().can_switch_database() {
                    cmd_items.push((
                        tr("新建数据库…", "Create Database…").into(),
                        tr("建库", "DDL"),
                        Box::new(|app, window, cx| app.open_create_database_modal(window, cx)),
                    ));
                }
            }
            cmd_items.push((
                tr("切换侧栏显示 (⌘B)", "Toggle Sidebar (⌘B)").into(),
                tr("布局", "Layout"),
                Box::new(|app, _, cx| app.toggle_sidebar(cx)),
            ));
            cmd_items.push((
                tr("切换右侧检视器 (⌘J)", "Toggle Inspector (⌘J)").into(),
                tr("布局", "Layout"),
                Box::new(|app, window, cx| app.toggle_inspector(window, cx)),
            ));
            if !self.recently_closed_tabs.is_empty() {
                cmd_items.push((
                    tr("重新打开最近关闭的标签页 (⌘⇧T)", "Reopen Recently Closed Tab (⌘⇧T)").into(),
                    tr("标签", "Tab"),
                    Box::new(|app, window, cx| app.reopen_last_closed_tab(window, cx)),
                ));
            }
            if let Some(kind) = self.active_tab().map(|t| t.kind) {
                if matches!(kind, super::state::TabKind::Table | super::state::TabKind::Sql) {
                    let target = if kind == super::state::TabKind::Table {
                        super::state::ExportTarget::Table
                    } else {
                        super::state::ExportTarget::SqlResult
                    };
                    cmd_items.push((
                        tr("导出当前表 / 查询结果…", "Export Current Table / Query Result…").into(),
                        tr("导出", "Export"),
                        Box::new(move |app, _, cx| app.open_export_modal(target, cx)),
                    ));
                }
            }
        }
        cmd_items.push((
            tr("全局执行日志 (⌘⇧H)", "Global Execution Log (⌘⇧H)").into(),
            tr("日志", "Logs"),
            Box::new(|app, window, cx| {
                app.open_execution_log_modal(window, cx);
            }),
        ));
        cmd_items.push((
            tr("查看本地 MCP 服务配置", "Local MCP Server Settings").into(),
            "MCP",
            Box::new(|app, _, cx| {
                app.open_mcp_settings(cx);
            }),
        ));
        cmd_items.push((
            tr("打开偏好设置 (⌘,)", "Open Preferences (⌘,)").into(),
            tr("设置", "Settings"),
            Box::new(|app, _, cx| {
                app.data.active_modal = ActiveModal::Settings;
                cx.notify();
            }),
        ));
        cmd_items.push((
            tr("云端配置同步 (S3 / WebDAV)", "Cloud Sync Settings (S3 / WebDAV)").into(),
            tr("同步", "Sync"),
            Box::new(|app, _, cx| {
                app.data.settings_cat = SettingsCategory::Sync;
                app.data.active_modal = ActiveModal::Settings;
                cx.notify();
            }),
        ));
        cmd_items.push((
            tr("新建数据库连接 (⌘⇧N)…", "New Database Connection (⌘⇧N)…").into(),
            tr("连接", "Connection"),
            Box::new(|app, window, cx| {
                app.open_new_connection_modal(window, cx);
            }),
        ));
        cmd_items.push((
            tr("新建独立工作窗口 (⌘N)", "New Window (⌘N)").into(),
            tr("窗口", "Window"),
            Box::new(|app, _, cx| {
                app.open_new_window(None, cx);
            }),
        ));
        cmd_items.push((
            tr("切换界面语言：English", "Switch Language: 简体中文").into(),
            tr("语言", "Language"),
            Box::new(|app, window, cx| {
                let next = if crate::i18n::is_en() { "zh-CN" } else { "en" };
                app.apply_language_preference(next, window, cx);
                app.show_toast(
                    tr("界面语言已切换为简体中文", "Language switched to English"),
                    cx,
                );
            }),
        ));
        cmd_items.push((
            tr("切换浅色 / 深色 / 跟随系统主题", "Cycle Theme (Light / Dark / System)").into(),
            tr("外观", "Theme"),
            Box::new(|app, window, cx| {
                app.data.settings.theme = match app.data.settings.theme.as_str() {
                    "system" => "light",
                    "light" => "dark",
                    _ => "system",
                }
                .to_string();
                app.sync_component_theme(window, cx);
                save_settings(&app.data.settings);
                let theme_label = match app.data.settings.theme.as_str() {
                    "light" => tr("浅色", "Light"),
                    "dark" => tr("深色", "Dark"),
                    _ => tr("跟随系统", "System"),
                };
                app.show_toast(
                    tf!("主题已切换：{theme_label}", "Theme switched to {theme_label}"),
                    cx,
                );
            }),
        ));
        if self.data.is_connected {
            cmd_items.push((
                tr("重新连接当前数据库（重建 SSH 隧道）", "Reconnect Database (Rebuild SSH Tunnel)").into(),
                tr("连接", "Connection"),
                Box::new(|app, _, cx| app.reconnect_active_connection(cx)),
            ));
            cmd_items.push((
                tr("断开连接并返回首页", "Disconnect and Return to Home").into(),
                tr("连接", "Connection"),
                Box::new(|app, _, cx| app.disconnect(cx)),
            ));
        }

        items.extend(cmd_items.into_iter().filter(|(label, tag, _)| {
            q_lower.is_empty()
                || label.to_lowercase().contains(&q_lower)
                || tag.to_lowercase().contains(&q_lower)
        }));
        items
    }

    fn modal_rename_table(
        &self,
        schema: &str,
        table: &str,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let new_preview = self.rename_table_input.read(cx).value().trim().to_string();
        let preview_target = if new_preview.is_empty() {
            table
        } else {
            new_preview.as_str()
        };
        let sql_preview =
            build_rename_table_sql(self.active_driver(), schema, table, preview_target);

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(t.fs_md())
                    .text_color(t.text_2)
                    .child(tf!(
                        "为表 {schema}.{table} 输入新名称：",
                        "Enter a new name for {schema}.{table}:"
                    )),
            )
            .child(
                div()
                    .rounded(px(7.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border_strong)
                    .px(px(10.0))
                    .py(px(2.0))
                    .child(
                        Input::new(&self.rename_table_input)
                            .appearance(false)
                            .px_0()
                            .py_0()
                            .h(t.control_h())
                            .text_size(t.fs_md()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(t.fs_sm())
                            .text_color(t.text_3)
                            .child(tr("将执行的 SQL：", "SQL to execute:")),
                    )
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(px(6.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(t.fs_sm())
                            .text_color(t.text_1)
                            .child(highlight_sql_styled_text(
                                sql_preview,
                                cx.theme().highlight_theme.as_ref(),
                            )),
                    ),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .id("rename-table-cancel")
                    .px(px(12.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(t.surface_2)
                    .text_size(t.fs_md())
                    .text_color(t.text_1)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_3))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        cx.notify();
                    }))
                    .child(tr("取消", "Cancel")),
            )
            .child(
                div()
                    .id("rename-table-confirm")
                    .px(px(14.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(t.accent)
                    .text_size(t.fs_md())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(gpui::white())
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.confirm_rename_table(window, cx);
                    }))
                    .child(tr("确认重命名", "Rename")),
            )
            .into_any_element();

        self.modal_shell(
            "rename-table-modal",
            460.0,
            tf!("重命名表 · {table}", "Rename Table · {table}"),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    fn modal_create_database(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let name = self.create_db_input.read(cx).value().trim().to_string();
        let preview = if name.is_empty() {
            tr("-- 请输入数据库名称", "-- Enter database name").to_string()
        } else {
            format!(
                "CREATE DATABASE {};",
                self.active_driver().quote_ident(&name)
            )
        };
        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(t.fs_sm())
                    .text_color(t.text_2)
                    .child(tr("新数据库名称", "New Database Name")),
            )
            .child(
                div()
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .child(
                        Input::new(&self.create_db_input)
                            .appearance(false)
                            .px_0()
                            .py_0()
                            .h(t.control_h())
                            .text_size(t.fs_md()),
                    ),
            )
            .child(
                div()
                    .p(px(8.0))
                    .rounded(px(6.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child(preview),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .gap(px(8.0))
            .child(
                dialog_button("create-db-cancel", tr("取消", "Cancel"), false, t).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.data.active_modal = ActiveModal::None;
                        this.focus_handle.focus(window, cx);
                        cx.notify();
                    }),
                ),
            )
            .child(
                dialog_button("create-db-confirm", tr("创建并切换", "Create & Switch"), true, t).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.confirm_create_database(window, cx);
                    }),
                ),
            )
            .into_any_element();

        self.modal_shell(
            "create-database-modal",
            440.0,
            tr("新建数据库", "Create Database").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    fn modal_confirm_table_action(
        &self,
        action: TableDangerAction,
        schema: &str,
        table: &str,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (title, desc, confirm_label) = match action {
            TableDangerAction::Truncate => (
                tf!("清空表 · {table}", "Truncate Table · {table}"),
                tf!(
                    "此操作将永久清空表 {schema}.{table} 中的所有数据行且不可撤销。",
                    "This will permanently delete all rows from {schema}.{table}. This action cannot be undone."
                ),
                tr("确认清空", "Truncate"),
            ),
            TableDangerAction::Drop => (
                tf!("删除表 · {table}", "Drop Table · {table}"),
                tf!(
                    "此操作将永久删除表 {schema}.{table} 及其全部数据与索引，且不可撤销。",
                    "This will permanently drop table {schema}.{table} along with all its data and indexes. This action cannot be undone."
                ),
                tr("确认删除 (DROP TABLE)", "Drop Table (DROP TABLE)"),
            ),
        };
        let sql_preview = build_danger_table_sql(self.active_driver(), action, schema, table);
        let sch_exec = schema.to_string();
        let tbl_exec = table.to_string();

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .p(px(10.0))
                    .rounded(px(7.0))
                    .bg(t.red_soft)
                    .border_1()
                    .border_color(with_alpha(t.red, 0.35))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(hgi("alert", 16.0, t.red))
                    .child(
                        div()
                            .flex_1()
                            .text_size(t.fs_md())
                            .text_color(t.text_1)
                            .child(desc),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(t.fs_sm())
                            .text_color(t.text_3)
                            .child(tr("将执行的 SQL：", "SQL to execute:")),
                    )
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(px(6.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(t.fs_sm())
                            .text_color(t.red)
                            .child(sql_preview),
                    ),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .id("danger-table-cancel")
                    .px(px(12.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(t.surface_2)
                    .text_size(t.fs_md())
                    .text_color(t.text_1)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_3))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        cx.notify();
                    }))
                    .child(tr("取消", "Cancel")),
            )
            .child(
                div()
                    .id("danger-table-confirm")
                    .px(px(14.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(t.red)
                    .text_size(t.fs_md())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(gpui::white())
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.execute_table_danger_action(
                            action,
                            sch_exec.clone(),
                            tbl_exec.clone(),
                            cx,
                        );
                    }))
                    .child(confirm_label),
            )
            .into_any_element();

        self.modal_shell(
            "confirm-table-action-modal",
            480.0,
            title,
            body,
            Some(footer),
            t,
            cx,
        )
    }

    pub fn execute_selected_cmd(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let items = self.build_cmd_palette_items();
        if items.is_empty() {
            return;
        }
        let idx = self.data.cmd_selected_idx.min(items.len() - 1);
        let (_, _, act) = items.into_iter().nth(idx).unwrap();
        self.data.active_modal = ActiveModal::None;
        act(self, window, cx);
    }

    fn modal_cmd_palette(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let filtered = self.build_cmd_palette_items();
        let selected_idx = if filtered.is_empty() {
            0
        } else {
            self.data.cmd_selected_idx.min(filtered.len() - 1)
        };

        div()
            .id("cmd-modal-card")
            .w(px(580.0))
            .bg(t.panel_bg)
            .border_1()
            .border_color(t.border_strong)
            .rounded(px(12.0))
            .shadow_lg()
            .overflow_hidden()
            .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
            .child(
                div()
                    .px(px(14.0))
                    .py(px(10.0))
                    .border_b_1()
                    .border_color(t.border)
                    .child(
                        Input::new(&self.cmd_search_input)
                            .appearance(false)
                            .px_0()
                            .py_0()
                            .h(t.control_h())
                            .text_size(t.fs_md()),
                    ),
            )
            .child(
                div()
                    .max_h(px(340.0))
                    .overflow_y_scrollbar()
                    .p(px(6.0))
                    .flex()
                    .flex_col()
                    .when(filtered.is_empty(), |d| {
                        d.child(
                            div()
                                .p(px(18.0))
                                .text_center()
                                .text_size(t.fs_md())
                                .text_color(t.text_3)
                                .child(tr("没有匹配的命令或数据表", "No matching commands or tables")),
                        )
                    })
                    .children(filtered.into_iter().enumerate().map(|(i, (label, tag, act))| {
                        let is_sel = i == selected_idx;
                        div()
                            .id(("cmd-item", i))
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(t.fs_md())
                            .bg(if is_sel {
                                t.accent_soft
                            } else {
                                gpui::transparent_black()
                            })
                            .text_color(if is_sel { t.text_1 } else { t.text_2 })
                            .cursor_pointer()
                            .hover(|s| s.bg(t.accent_soft).text_color(t.text_1))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.data.active_modal = ActiveModal::None;
                                act(this, window, cx);
                            }))
                            .child(label)
                            .child(
                                div()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_xs())
                                    .child(tag),
                            )
                    })),
            )
            .child(
                div()
                    .px(px(12.0))
                    .py(px(6.0))
                    .border_t_1()
                    .border_color(t.border)
                    .bg(t.surface_1)
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child(tr("↑↓ 选择 · ⏎ 执行 · Esc 关闭", "↑↓ Navigate · ⏎ Run · Esc Close"))
                    .child("⌘K"),
            )
            .into_any_element()
    }

    fn modal_conn_manager(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let active_id = self
            .data
            .active_conn
            .as_ref()
            .map(|c| c.id.as_str())
            .unwrap_or("");
        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .when(self.data.connections.is_empty(), |d| {
                d.child(
                    div()
                        .py(px(24.0))
                        .text_center()
                        .text_size(t.fs_md())
                        .text_color(t.text_3)
                        .child(tr("暂无已保存的连接", "No saved connections")),
                )
            })
            .children(self.data.connections.iter().enumerate().map(|(i, c)| {
                let c_color = parse_hex(&c.color).unwrap_or(t.accent);
                let is_active = c.id == active_id;
                let connect_id = c.id.clone();
                let new_win_id = c.id.clone();
                let dsn_id = c.id.clone();
                let edit_id = c.id.clone();
                let del_id = c.id.clone();
                let nw_tip_theme = *t;
                let dsn_tip_theme = *t;
                let clone_tip_theme = *t;
                let edit_tip_theme = *t;
                let del_tip_theme = *t;
                let clone_id = c.id.clone();
                div()
                    .id(("cm-item", i))
                    .p(px(10.0))
                    .rounded(px(9.0))
                    .border_1()
                    .border_color(if is_active { t.accent } else { t.border })
                    .bg(if is_active {
                        t.accent_soft
                    } else {
                        t.surface_1
                    })
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.accent))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(cfg) = this.data.connections.iter().find(|c| c.id == connect_id).cloned() {
                            this.connect_with_config(cfg, cx);
                        }
                    }))
                    .child(db_driver_icon(c.driver, c_color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .when(c.pinned, |d| d.child(hgi("star-filled", 11.0, t.amber)))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(c.name.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_3)
                                    .child(format!(
                                        "{} · {}",
                                        c.driver.display_name(),
                                        c.display_host()
                                    )),
                            ),
                    )
                    .when_some(c.normalized_group(), |row, grp| {
                        row.child(
                            div()
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .bg(t.surface_2)
                                .text_color(t.text_2)
                                .text_size(t.fs_xs())
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(hgi("folder", 10.0, t.text_3))
                                .child(grp.to_owned()),
                        )
                    })
                    .when_some(c.display_label(), |row, label| {
                        row.child(
                            div()
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .bg(with_alpha(c_color, 0.14))
                                .text_color(c_color)
                                .text_size(t.fs_xs())
                                .child(display_env_label(label).to_owned()),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .id(("cm-new-win", i))
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        build_sidebar_tooltip(
                                            tr("在新窗口中连接", "Connect in New Window").to_string(),
                                            nw_tip_theme,
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        if let Some(cfg) = this
                                            .data
                                            .connections
                                            .iter()
                                            .find(|c| c.id == new_win_id)
                                            .cloned()
                                        {
                                            this.data.active_modal = ActiveModal::None;
                                            this.open_new_window(Some(cfg), cx);
                                            cx.notify();
                                        }
                                    }))
                                    .child(hgi("new-window", 13.0, t.text_2)),
                            )
                            .child(
                                div()
                                    .id(("cm-copy-dsn", i))
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        build_sidebar_tooltip(
                                            tr("复制连接 DSN", "Copy Connection DSN").to_string(),
                                            dsn_tip_theme,
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.copy_connection_dsn(&dsn_id, cx);
                                    }))
                                    .child(hgi("copy", 13.0, t.text_2)),
                            )
                            .child(
                                div()
                                    .id(("cm-clone-conn", i))
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        build_sidebar_tooltip(
                                            tr("克隆连接", "Duplicate Connection").to_string(),
                                            clone_tip_theme,
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.duplicate_connection(&clone_id, cx);
                                    }))
                                    .child(hgi("plus", 13.0, t.text_2)),
                            )
                            .child(
                                div()
                                    .id(("cm-edit-conn", i))
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        build_sidebar_tooltip(
                                            tr("编辑连接", "Edit Connection").to_string(),
                                            edit_tip_theme,
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        if let Some(cfg) = this.data.connections.iter().find(|c| c.id == edit_id).cloned() {
                                            this.open_edit_connection_modal(cfg, true, window, cx);
                                        }
                                    }))
                                    .child(hgi("edit", 13.0, t.text_2)),
                            )
                            .child(
                                div()
                                    .id(("cm-del-conn", i))
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.red_soft))
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        build_sidebar_tooltip(
                                            tr("删除连接", "Delete Connection").to_string(),
                                            del_tip_theme,
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.delete_connection(&del_id, cx);
                                    }))
                                    .child(hgi("trash", 13.0, t.text_3)),
                            ),
                    )
            }))
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .child(
                div()
                    .id("cm-disconnect-btn")
                    .h(px(t.font_size + 23.0))
                    .px(px(16.0))
                    .rounded(px(8.0))
                    .bg(t.red_soft)
                    .text_color(t.red)
                    .text_size(t.fs_lg())
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.disconnect(cx);
                    }))
                    .child(tr("断开连接", "Disconnect")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(self.import_menu("cm-import-btn", t, cx))
                    .child(
                        dialog_button("cm-new-btn", tr("新建连接", "New Connection"), true, t)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_new_connection_modal(window, cx);
                            })),
                    ),
            )
            .into_any_element();

        self.modal_shell(
            "conn-manager-modal",
            560.0,
            tr("数据库连接管理", "Manage Connections").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    fn modal_quick_uri(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let recent_rows: Vec<AnyElement> = self
            .data
            .recent_quick_connections
            .iter()
            .take(5)
            .enumerate()
            .map(|(i, entry)| {
                let key = entry.key();
                let (conn, is_saved) = match self
                    .data
                    .connections
                    .iter()
                    .find(|c| c.id == entry.config.id || c.to_dsn() == key)
                {
                    Some(saved) => (saved, true),
                    None => (&entry.config, false),
                };
                let cfg_connect = conn.clone();
                let dsn_save = key.clone();
                let dsn_remove = key;
                let c_color = parse_hex(&conn.color).unwrap_or(t.cyan);
                let rel_time = entry.format_relative_time();

                div()
                    .id(("quick-uri-recent-row", i))
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(8.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .gap(px(9.0))
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.accent).bg(t.surface_2))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        this.connect_with_config(cfg_connect.clone(), cx);
                    }))
                    .child(db_driver_icon(conn.driver, c_color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.5))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(t.fs_sm())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.text_1)
                                            .child(conn.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .px(px(5.0))
                                            .py(px(0.5))
                                            .rounded(px(4.0))
                                            .bg(t.surface_2)
                                            .text_size(t.fs_xs())
                                            .text_color(t.text_3)
                                            .child(conn.driver.display_name()),
                                    ),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(format!("{} · {rel_time}", conn.display_host())),
                            ),
                    )
                    .when(is_saved, |d| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(5.0))
                                .bg(t.surface_2)
                                .text_color(t.text_3)
                                .text_size(t.fs_xs())
                                .child(tr("已保存", "Saved")),
                        )
                    })
                    .when(!is_saved, |d| {
                        d.child(
                            div()
                                .id(("quick-uri-recent-save", i))
                                .h(px(24.0))
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .bg(t.accent_soft)
                                .text_color(t.accent)
                                .text_size(t.fs_xs())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .gap(px(3.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.open_save_recent_quick_modal(&dsn_save, window, cx);
                                }))
                                .child(hgi("bookmark", 11.0, t.accent))
                                .child(tr("保存", "Save")),
                        )
                    })
                    .child(
                        div()
                            .id(("quick-uri-recent-del", i))
                            .w(px(22.0))
                            .h(px(22.0))
                            .rounded(px(5.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(t.red_soft))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.remove_recent_quick_connection(&dsn_remove, cx);
                            }))
                            .child(hgi("cancel", 11.0, t.text_3)),
                    )
                    .into_any_element()
            })
            .collect();

        let has_recent = !recent_rows.is_empty();

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(t.fs_md())
                    .text_color(t.text_2)
                    .child(tr(
                        "粘贴数据库连接 URI 即可直接建立会话，连接成功后会记录在「最近连接」中，随时可保存。",
                        "Paste a database connection URI to connect directly. Successful sessions are recorded in Recent so you can reconnect or save anytime.",
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(8.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border_strong)
                    .child(hgi("link-up", 14.0, t.text_3))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Input::new(&self.quick_uri_input)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h(t.control_h())
                                    .text_size(t.fs_md()),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(t.fs_sm())
                    .text_color(t.text_3)
                    .child(tr(
                        "支持 postgresql://、mysql://、sqlite:///path/to.db、redis://、mongodb://、clickhouse:// 等协议",
                        "Supports postgresql://, mysql://, sqlite:///path/to.db, redis://, mongodb://, clickhouse://, and more",
                    )),
            )
            .when(has_recent, |d| {
                d.child(
                    div()
                        .mt(px(4.0))
                        .pt(px(12.0))
                        .border_t_1()
                        .border_color(t.border)
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_size(t.fs_xs())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.text_3)
                                        .child(hgi("clock", 11.0, t.cyan))
                                        .child(tr(
                                            "最近连接（点击重连，未保存可点击保存）",
                                            "Recent (click to reconnect, or save unsaved ones)",
                                        )),
                                )
                                .child(
                                    div()
                                        .id("quick-uri-recent-clear")
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(t.red))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.clear_recent_quick_connections(cx);
                                        }))
                                        .child(tr("清空", "Clear")),
                                ),
                        )
                        .children(recent_rows),
                )
            })
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                dialog_button("quick-uri-cancel", tr("取消", "Cancel"), false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.dismiss_active_modal(cx);
                    },
                )),
            )
            .child(
                dialog_button("quick-uri-submit", tr("立即连接", "Connect"), true, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.connect_quick_uri(cx);
                    },
                )),
            )
            .into_any_element();

        self.modal_shell(
            "quick-uri-modal",
            520.0,
            tr("URI 快速直连", "Quick URI Connect").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    fn modal_manage_group(
        &self,
        renaming: Option<&str>,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = if let Some(old) = renaming {
            tf!("重命名分组 · {old}", "Rename Group · {old}")
        } else {
            tr("新建连接分组", "New Connection Group").to_string()
        };
        let confirm_label = if renaming.is_some() {
            tr("保存名称", "Save Name")
        } else {
            tr("创建分组", "Create Group")
        };

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(t.fs_sm())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.text_2)
                    .child(tr("分组名称", "Group Name")),
            )
            .child(
                div()
                    .px(px(10.0))
                    .py(px(3.0))
                    .rounded(px(8.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border_strong)
                    .child(
                        Input::new(&self.group_name_input)
                            .appearance(false)
                            .px_0()
                            .py_0()
                            .h(t.control_h())
                            .text_size(t.fs_md()),
                    ),
            )
            .child(
                div()
                    .text_size(t.fs_sm())
                    .text_color(t.text_3)
                    .child(if renaming.is_some() {
                        tr(
                            "该分组内的所有连接都会自动更新为新分组名称。",
                            "All connections in this group will be updated to the new name.",
                        )
                    } else {
                        tr(
                            "可在首页左侧栏切换分组，或在连接卡片菜单中随时移动所属分组。",
                            "Switch groups from the home sidebar, or move connections from their card menu anytime.",
                        )
                    }),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                dialog_button("group-modal-cancel", tr("取消", "Cancel"), false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.dismiss_active_modal(cx);
                    },
                )),
            )
            .child(
                dialog_button("group-modal-submit", confirm_label, true, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.submit_group_modal(cx);
                    },
                )),
            )
            .into_any_element();

        self.modal_shell("manage-group-modal", 440.0, title, body, Some(footer), t, cx)
    }

    fn database_picker(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(ni) = self.nc_inputs.as_ref() else {
            return div().into_any_element();
        };
        let search = ni.driver_search.read(cx).value();
        let (recent, catalog) = self.recent_drivers.matching_choices(&search);
        let mut list = div()
            .id("driver-results")
            .max_h(px(416.0))
            .overflow_y_scrollbar()
            .px(px(16.0))
            .pb(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0));
        if catalog.is_empty() {
            list = list.child(div().py(px(16.0)).text_color(t.text_2).child(tr("没有匹配的数据库", "No matching databases")));
        }
        let categories = crate::adapter::CATEGORIES.iter().map(|&category| {
            let drivers = catalog.iter().copied().filter(|d| d.profile().category == category).collect();
            (Some(category), drivers)
        });
        for (category, drivers) in std::iter::once((None, recent)).chain(categories) {
            if drivers.is_empty() { continue; }
            let recent = category.is_none();
            list = list.child(div().id(category.unwrap_or("recent-drivers")).flex().flex_col().flex_shrink_0().gap(px(5.0))
                .when_some(category, |group, title| group.child(
                    div().text_size(t.fs_sm()).font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_2).child(category_display_name(title))
                ))
                .child(div().grid().grid_cols(2).gap(px(6.0)).children(drivers.into_iter().map(|drv| {
                        let name = drv.display_name();
                        div()
                            .id(name)
                            .role(gpui::Role::Button)
                            .aria_label(name)
                            .when(recent, |d| d.aria_description(tr("最近选择", "Recent")))
                            .tab_stop(true)
                            .focusable()
                            .min_w_0()
                            .h(px(44.0))
                            .px(px(12.0))
                            .rounded(px(9.0))
                            .border_1()
                            .border_color(t.border)
                            .bg(t.surface_1)
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .cursor_pointer()
                            .hover(|s| s.border_color(t.accent).bg(t.accent_soft))
                            .focus_visible(|s| s.border_color(t.accent))
                            .active(|s| s.bg(t.surface_2))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.recent_drivers.record(drv);
                                if this.data.new_conn.driver != drv || this.data.new_conn.editing_id.is_none() {
                                    if let Some(ni) = this.nc_inputs.as_ref() {
                                        ni.uri.update(cx, |s, cx| s.set_value("", window, cx));
                                    }
                                    let nc = &mut this.data.new_conn;
                                    nc.driver = drv;
                                    nc.port = drv.default_port().to_string();
                                    nc.database = drv.default_db().into();
                                    nc.username = drv.default_user().into();
                                    nc.password.clear();
                                    nc.sqlite_path.clear();
                                    nc.ssh_enabled = false;
                                    if nc.editing_id.is_none() { nc.name = format!("local_{}", name.to_lowercase().replace(' ', "_")); }
                                    this.sync_new_conn_inputs(window, cx);
                                }
                                this.data.active_modal = ActiveModal::NewConnection { step: 2 };
                                cx.notify();
                            }))
                            .child(db_driver_icon(drv, t.border))
                            .child(
                                div()
                                    .min_w_0().truncate()
                                    .text_size(t.fs_md())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text_1)
                                    .child(name),
                            )
                            .when(recent, |d| d.child(
                                div()
                                    .flex_shrink_0()
                                    .rounded(px(4.0))
                                    .px(px(5.0))
                                    .py(px(2.0))
                                    .bg(t.accent_soft)
                                    .text_color(t.accent)
                                    .text_size(t.fs_xs())
                                    .child(tr("最近选择", "Recent")),
                            ))

                }))));
        }
        let body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(16.0))
                    .pt(px(16.0))
                    .pb(px(10.0))
                    .child(Input::new(&ni.driver_search)),
            )
            .child(list)
            .into_any_element();

        self.modal_shell("new-conn-step1", 560.0, tr("选择数据库类型", "Select Database Type").into(), body, None, t, cx)
    }

    fn modal_new_conn(&self, step: u8, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        if step == 1 {
            return self.database_picker(t, cx);
        }

        let Some(ni) = self.nc_inputs.as_ref() else {
            return div().into_any_element();
        };
        let swatches = [
            "#ef4444", "#f59e0b", "#10b981", "#3b82f6", "#6366f1", "#8b5cf6", "#06b6d4",
        ];
        let nc = &self.data.new_conn;
        let is_editing = nc.editing_id.is_some();

        let field_box = |label: &'static str, input_el: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(t.fs_sm())
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(t.text_2)
                        .child(label),
                )
                .child(
                    div()
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded(px(6.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border)
                        .child(input_el),
                )
        };

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .when(is_editing, |d| d.child(div().id("change-driver").cursor_pointer().text_color(t.accent)
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some(ni) = this.nc_inputs.as_ref() {
                        this.data.new_conn.name = ni.name.read(cx).value().to_string();
                        this.data.new_conn.group = ni.group.read(cx).value().to_string();
                        this.data.new_conn.tag = ni.tag.read(cx).value().to_string();
                        let ds = ni.driver_search.clone();
                        ds.update(cx, |s, cx| s.set_value("", window, cx));
                        ds.focus_handle(cx).focus(window, cx);
                    }
                    this.data.active_modal = ActiveModal::NewConnection { step: 1 };
                    cx.notify();
                })).child(tr("更改数据库类型…", "Change Database Type…"))))
            .child(field_box(
                if nc.driver.uses_uri_form() && !nc.driver.is_file_based() {
                    tr("连接 URI", "Connection URI")
                } else {
                    tr("快捷粘贴连接 URI（可选）", "Paste Connection URI (Optional)")
                },
                Input::new(&ni.uri).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
            ))
            .when(nc.driver.uses_uri_form(), |d| d.child(div().text_size(t.fs_sm()).text_color(t.text_2).child(nc.driver.uri_placeholder())))
            .child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(10.0))
                    .child(field_box(
                        tr("连接名称", "Connection Name"),
                        Input::new(&ni.name).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(field_box(
                        tr("环境标签（自定义）", "Environment Tag (Custom)"),
                        Input::new(&ni.tag).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    )),
            )
            // Group picker & input
            .child({
                let current_group = ni.group.read(cx).value().trim().to_string();
                let groups = self.data.connection_groups.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(field_box(
                        tr("所属分组（可选）", "Group (Optional)"),
                        Input::new(&ni.group)
                            .appearance(false)
                            .px_0()
                            .py_0()
                            .h(t.control_h())
                            .text_size(t.fs_md())
                            .into_any_element(),
                    ))
                    .when(!groups.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .child({
                                    let active = current_group.is_empty();
                                    div()
                                        .id("nc-group-chip-none")
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(if active { t.accent } else { t.border })
                                        .bg(if active { t.accent_soft } else { t.surface_1 })
                                        .text_color(if active { t.accent } else { t.text_2 })
                                        .text_size(t.fs_xs())
                                        .cursor_pointer()
                                        .hover(|s| s.border_color(t.accent))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.data.new_conn.group.clear();
                                            if let Some(ni) = this.nc_inputs.as_ref() {
                                                ni.group.update(cx, |s, cx| {
                                                    s.set_value("", window, cx)
                                                });
                                            }
                                            cx.notify();
                                        }))
                                        .child(tr("未分组", "Ungrouped"))
                                })
                                .children(groups.into_iter().enumerate().map(|(gi, grp)| {
                                    let active = current_group == grp;
                                    let grp_click = grp.clone();
                                    div()
                                        .id(("nc-group-chip", gi))
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(if active { t.accent } else { t.border })
                                        .bg(if active { t.accent_soft } else { t.surface_1 })
                                        .text_color(if active { t.accent } else { t.text_2 })
                                        .text_size(t.fs_xs())
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .cursor_pointer()
                                        .hover(|s| s.border_color(t.accent))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.data.new_conn.group = grp_click.clone();
                                            if let Some(ni) = this.nc_inputs.as_ref() {
                                                ni.group.update(cx, |s, cx| {
                                                    s.set_value(grp_click.clone(), window, cx)
                                                });
                                            }
                                            cx.notify();
                                        }))
                                        .child(hgi("folder", 10.0, if active { t.accent } else { t.text_3 }))
                                        .child(grp)
                                })),
                        )
                    })
            })
            // Color picker bar
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(t.fs_sm())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(t.text_2)
                            .child(tr(
                                "连接主色（应用于首页图标与工作台主题色）",
                                "Accent Color (applied to home badge & workspace tint)",
                            )),
                    )
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(9.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .children(swatches.into_iter().enumerate().map(|(i, hex)| {
                                        let c = parse_hex(hex).unwrap_or(t.accent);
                                        let active = nc.color.eq_ignore_ascii_case(hex);
                                        div()
                                            .id(("nc-swatch", i))
                                            .w(px(20.0))
                                            .h(px(20.0))
                                            .rounded_full()
                                            .bg(c)
                                            .cursor_pointer()
                                            .border_2()
                                            .border_color(if active {
                                                t.text_1
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.data.new_conn.color = hex.to_string();
                                                cx.notify();
                                            }))
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_2)
                                    .child(nc.color.to_uppercase()),
                            ),
                    ),
            )
            .when(nc.driver.is_file_based(), |d| d.child(field_box(
                tr("数据库文件", "Database File"),
                div().flex().items_center().gap(px(8.0))
                    .child(div().flex_1().min_w_0().child(Input::new(&ni.path)
                        .appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md())))
                    .child(div().id("choose-sqlite-file").cursor_pointer().text_color(t.accent)
                        .on_click(cx.listener(|_, _, _, cx| {
                            let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                                files: true, directories: false, multiple: false, prompt: Some(tr("选择数据库文件", "Select Database File").into()),
                            });
                            cx.spawn(async move |this, cx| {
                                if let Ok(Ok(Some(paths))) = picker.await {
                                    if let Some(path) = paths.first() {
                                        let _ = this.update_in(cx, |app, window, cx| {
                                            if let Some(ni) = app.nc_inputs.as_ref() {
                                                ni.path.update(cx, |s, cx| s.set_value(path.to_string_lossy().into_owned(), window, cx));
                                            }
                                        });
                                    }
                                }
                            }).detach();
                        })).child(tr("选择文件…", "Browse…")))
                    .into_any_element(),
            )))
            .when(!nc.driver.is_file_based() && !nc.driver.uses_uri_form(), |d| d.child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(10.0))
                    .child(field_box(
                        tr("主机地址", "Host"),
                        Input::new(&ni.host).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(field_box(
                        tr("端口", "Port"),
                        Input::new(&ni.port).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(field_box(
                        tr("数据库名", "Database"),
                        Input::new(&ni.db).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(field_box(
                        tr("用户名", "Username"),
                        Input::new(&ni.user).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(field_box(
                        tr("密码", "Password"),
                        Input::new(&ni.pass).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(t.fs_sm())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.text_2)
                                    .child(tr("SSL 模式", "SSL Mode")),
                            )
                            .child(self.select_dropdown(
                                "nc-ssl",
                                nc.ssl_mode.as_str().to_string(),
                                true,
                                vec![
                                    (
                                        "disable",
                                        nc.ssl_mode == SslMode::Disable,
                                        Box::new(cx.listener(|this, _, _, cx| {
                                            this.data.new_conn.ssl_mode = SslMode::Disable;
                                            this.data.open_dropdown = None;
                                            cx.notify();
                                        })),
                                    ),
                                    (
                                        "prefer",
                                        nc.ssl_mode == SslMode::Prefer,
                                        Box::new(cx.listener(|this, _, _, cx| {
                                            this.data.new_conn.ssl_mode = SslMode::Prefer;
                                            this.data.open_dropdown = None;
                                            cx.notify();
                                        })),
                                    ),
                                    (
                                        "require",
                                        nc.ssl_mode == SslMode::Require,
                                        Box::new(cx.listener(|this, _, _, cx| {
                                            this.data.new_conn.ssl_mode = SslMode::Require;
                                            this.data.open_dropdown = None;
                                            cx.notify();
                                        })),
                                    ),
                                    (
                                        "verify-full",
                                        nc.ssl_mode == SslMode::VerifyFull,
                                        Box::new(cx.listener(|this, _, _, cx| {
                                            this.data.new_conn.ssl_mode = SslMode::VerifyFull;
                                            this.data.open_dropdown = None;
                                            cx.notify();
                                        })),
                                    ),
                                ],
                                t,
                                cx,
                            )),
                    ),
            ))
            .when(!nc.driver.is_file_based(), |d| {
                let is_pwd_auth = nc.ssh_auth == "password";
                let is_agent_auth = nc.ssh_auth == "agent";
                let is_key_auth = !is_pwd_auth && !is_agent_auth;
                let ssh_cfg_hosts = nc.ssh_config_hosts.clone();
                let agent_sock = nc.ssh_agent_socket.clone();
                let ssh_cfg_open = self.data.open_dropdown == Some("ssh-config-host");
                d.child(
                    div()
                        .rounded(px(9.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border)
                        .child(
                            div()
                                .px(px(12.0))
                                .py(px(10.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_size(t.fs_md())
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .child(tr("SSH 跳板机转发 (SSH Tunnel)", "SSH Tunnel")),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_3)
                                                .child(tr(
                                                    "通过 Bastion 跳板机加密转发内网数据库端口",
                                                    "Forward private database ports securely through a bastion host",
                                                )),
                                        ),
                                )
                                .child(self.toggle_pill(
                                    "nc-ssh-toggle",
                                    nc.ssh_enabled,
                                    t,
                                    cx.listener(|this, _, _, cx| {
                                        this.data.new_conn.ssh_enabled =
                                            !this.data.new_conn.ssh_enabled;
                                        if this.data.new_conn.ssh_enabled {
                                            this.refresh_ssh_discovery_cache();
                                        }
                                        cx.notify();
                                    }),
                                )),
                        )
                        .when(nc.ssh_enabled, |d| {
                            d.child(
                                div()
                                    .p(px(12.0))
                                    .border_t_1()
                                    .border_color(t.border)
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.0))
                                    .when(!ssh_cfg_hosts.is_empty(), |box_d| {
                                        let host_count = ssh_cfg_hosts.len();
                                        box_d.child(
                                            div()
                                                .relative()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .text_size(t.fs_sm())
                                                        .text_color(t.text_2)
                                                        .child(tr("从 ~/.ssh/config 快速导入", "Import from ~/.ssh/config")),
                                                )
                                                .child(
                                                    div()
                                                        .id("ssh-cfg-import-trigger")
                                                        .px(px(8.0))
                                                        .py(px(4.0))
                                                        .rounded(px(6.0))
                                                        .bg(t.surface_2)
                                                        .border_1()
                                                        .border_color(if ssh_cfg_open {
                                                            t.accent
                                                        } else {
                                                            t.border
                                                        })
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.text_1)
                                                        .cursor_pointer()
                                                        .hover(|s| s.border_color(t.accent))
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.data.open_dropdown =
                                                                if this.data.open_dropdown
                                                                    == Some("ssh-config-host")
                                                                {
                                                                    None
                                                                } else {
                                                                    Some("ssh-config-host")
                                                                };
                                                            cx.notify();
                                                        }))
                                                        .child(tf!(
                                                            "选择 Host（{host_count} 个） ▾",
                                                            "Select Host ({host_count}) ▾"
                                                        )),
                                                )
                                                .when(ssh_cfg_open, |dd| {
                                                    dd.child(
                                                        div()
                                                            .id("ssh-cfg-import-menu")
                                                            .occlude()
                                                            .absolute()
                                                            .right_0()
                                                            .top(px(28.0))
                                                            .w(px(280.0))
                                                            .rounded(px(8.0))
                                                            .bg(t.panel_bg)
                                                            .border_1()
                                                            .border_color(t.border_strong)
                                                            .shadow_lg()
                                                            .flex()
                                                            .flex_col()
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                |_, _, cx| cx.stop_propagation(),
                                                            )
                                                            .child(
                                                                div()
                                                                    .id("ssh-cfg-import-menu-scroll")
                                                                    .w_full()
                                                                    .h_auto()
                                                                    .min_w_0()
                                                                    .max_h(px(220.0))
                                                                    .overflow_y_scrollbar()
                                                                    .p(px(4.0))
                                                                    .flex()
                                                                    .flex_col()
                                                                    .gap(px(2.0))
                                                            .children(
                                                                ssh_cfg_hosts
                                                                    .into_iter()
                                                                    .enumerate()
                                                                    .map(|(idx, entry)| {
                                                                        let sub = format!(
                                                                            "{}@{}:{}",
                                                                            entry.user,
                                                                            entry.host_name,
                                                                            entry.port
                                                                        );
                                                                        let alias =
                                                                            entry.alias.clone();
                                                                        div()
                                                                            .id((
                                                                                "ssh-cfg-host",
                                                                                idx,
                                                                            ))
                                                                            .px(px(8.0))
                                                                            .py(px(6.0))
                                                                            .rounded(px(5.0))
                                                                            .cursor_pointer()
                                                                            .hover(|s| {
                                                                                s.bg(t.surface_2)
                                                                            })
                                                                            .on_click(cx.listener(
                                                                                move |this, _, window, cx| {
                                                                                    this.data.open_dropdown = None;
                                                                                    let h = entry.host_name.clone();
                                                                                    let p = entry.port.to_string();
                                                                                    let u = entry.user.clone();
                                                                                    if let Some(ni) = this.nc_inputs.as_ref() {
                                                                                        ni.ssh_host.update(cx, |s, cx| {
                                                                                            s.set_value(h, window, cx);
                                                                                        });
                                                                                        ni.ssh_port.update(cx, |s, cx| {
                                                                                            s.set_value(p, window, cx);
                                                                                        });
                                                                                        ni.ssh_user.update(cx, |s, cx| {
                                                                                            s.set_value(u, window, cx);
                                                                                        });
                                                                                    }
                                                                                    if let Some(id_file) = entry.identity_file.clone() {
                                                                                        this.data.new_conn.ssh_auth = "key".to_string();
                                                                                        if let Some(ni) = this.nc_inputs.as_ref() {
                                                                                            ni.ssh_key.update(cx, |s, cx| {
                                                                                                s.set_value(id_file, window, cx);
                                                                                            });
                                                                                        }
                                                                                    } else if this.data.new_conn.ssh_agent_socket.is_some() {
                                                                                        this.data.new_conn.ssh_auth = "agent".to_string();
                                                                                    }
                                                                                    this.show_toast(
                                                                                        tf!(
                                                                                            "已导入 SSH Host: {}",
                                                                                            "Imported SSH Host: {}",
                                                                                            entry.alias
                                                                                        ),
                                                                                        cx,
                                                                                    );
                                                                                    cx.notify();
                                                                                },
                                                                            ))
                                                                            .flex()
                                                                            .flex_col()
                                                                            .gap(px(1.0))
                                                                            .child(
                                                                                div()
                                                                                    .text_size(t.fs_sm())
                                                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                                                    .text_color(t.text_1)
                                                                                    .child(alias),
                                                                            )
                                                                            .child(
                                                                                div()
                                                                                    .text_size(t.fs_xs())
                                                                                    .text_color(t.text_3)
                                                                                    .child(sub),
                                                                            )
                                                                    }),
                                                            ),
                                                            ),
                                                    )
                                                }),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_size(t.fs_sm())
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(t.text_2)
                                                    .child(tr("认证方式", "Auth Method")),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .p(px(2.0))
                                                    .rounded(px(6.0))
                                                    .bg(t.surface_2)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .child(
                                                        div()
                                                            .id("ssh-auth-key")
                                                            .px(px(10.0))
                                                            .py(px(3.0))
                                                            .rounded(px(4.0))
                                                            .text_size(t.fs_sm())
                                                            .cursor_pointer()
                                                            .bg(if is_key_auth {
                                                                t.panel_bg
                                                            } else {
                                                                gpui::transparent_black()
                                                            })
                                                            .text_color(if is_key_auth {
                                                                t.text_1
                                                            } else {
                                                                t.text_3
                                                            })
                                                            .on_click(cx.listener(|this, _, window, cx| {
                                                                if this.data.new_conn.ssh_auth != "key" {
                                                                    if this.data.new_conn.ssh_auth == "password" {
                                                                        if let Some(ni) = this.nc_inputs.as_ref() {
                                                                            this.data.new_conn.ssh_password = ni
                                                                                .ssh_secret
                                                                                .read(cx)
                                                                                .value()
                                                                                .to_string();
                                                                        }
                                                                    }
                                                                    this.data.new_conn.ssh_auth =
                                                                        "key".to_string();
                                                                    let next_val = this
                                                                        .data
                                                                        .new_conn
                                                                        .ssh_passphrase
                                                                        .clone();
                                                                    if let Some(ni) = this.nc_inputs.as_ref() {
                                                                        ni.ssh_secret.update(cx, |s, cx| {
                                                                            s.set_value(next_val, window, cx)
                                                                        });
                                                                    }
                                                                    cx.notify();
                                                                }
                                                            }))
                                                            .child(tr("私钥认证", "Private Key")),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("ssh-auth-agent")
                                                            .px(px(10.0))
                                                            .py(px(3.0))
                                                            .rounded(px(4.0))
                                                            .text_size(t.fs_sm())
                                                            .cursor_pointer()
                                                            .bg(if is_agent_auth {
                                                                t.panel_bg
                                                            } else {
                                                                gpui::transparent_black()
                                                            })
                                                            .text_color(if is_agent_auth {
                                                                t.text_1
                                                            } else {
                                                                t.text_3
                                                            })
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                if this.data.new_conn.ssh_auth != "agent" {
                                                                    if let Some(ni) = this.nc_inputs.as_ref() {
                                                                        if this.data.new_conn.ssh_auth == "password" {
                                                                            this.data.new_conn.ssh_password = ni
                                                                                .ssh_secret
                                                                                .read(cx)
                                                                                .value()
                                                                                .to_string();
                                                                        } else {
                                                                            this.data.new_conn.ssh_passphrase = ni
                                                                                .ssh_secret
                                                                                .read(cx)
                                                                                .value()
                                                                                .to_string();
                                                                        }
                                                                    }
                                                                    this.data.new_conn.ssh_auth =
                                                                        "agent".to_string();
                                                                    cx.notify();
                                                                }
                                                            }))
                                                            .child("SSH Agent"),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("ssh-auth-password")
                                                            .px(px(10.0))
                                                            .py(px(3.0))
                                                            .rounded(px(4.0))
                                                            .text_size(t.fs_sm())
                                                            .cursor_pointer()
                                                            .bg(if is_pwd_auth {
                                                                t.panel_bg
                                                            } else {
                                                                gpui::transparent_black()
                                                            })
                                                            .text_color(if is_pwd_auth {
                                                                t.text_1
                                                            } else {
                                                                t.text_3
                                                            })
                                                            .on_click(cx.listener(|this, _, window, cx| {
                                                                if this.data.new_conn.ssh_auth != "password" {
                                                                    if this.data.new_conn.ssh_auth == "key" {
                                                                        if let Some(ni) = this.nc_inputs.as_ref() {
                                                                            this.data.new_conn.ssh_passphrase = ni
                                                                                .ssh_secret
                                                                                .read(cx)
                                                                                .value()
                                                                                .to_string();
                                                                        }
                                                                    }
                                                                    this.data.new_conn.ssh_auth =
                                                                        "password".to_string();
                                                                    let next_val = this
                                                                        .data
                                                                        .new_conn
                                                                        .ssh_password
                                                                        .clone();
                                                                    if let Some(ni) = this.nc_inputs.as_ref() {
                                                                        ni.ssh_secret.update(cx, |s, cx| {
                                                                            s.set_value(next_val, window, cx)
                                                                        });
                                                                    }
                                                                    cx.notify();
                                                                }
                                                            }))
                                                            .child(tr("密码认证", "Password")),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .grid()
                                            .grid_cols(2)
                                            .gap(px(10.0))
                                            .child(field_box(
                                                tr("跳板机地址 (SSH Host)", "SSH Host"),
                                                Input::new(&ni.ssh_host)
                                                    .appearance(false)
                                                    .px_0()
                                                    .py_0()
                                                    .h(t.control_h())
                                                    .text_size(t.fs_md())
                                                    .into_any_element(),
                                            ))
                                            .child(field_box(
                                                tr("SSH 端口", "SSH Port"),
                                                Input::new(&ni.ssh_port)
                                                    .appearance(false)
                                                    .px_0()
                                                    .py_0()
                                                    .h(t.control_h())
                                                    .text_size(t.fs_md())
                                                    .into_any_element(),
                                            ))
                                            .child(field_box(
                                                tr("SSH 用户名", "SSH Username"),
                                                Input::new(&ni.ssh_user)
                                                    .appearance(false)
                                                    .px_0()
                                                    .py_0()
                                                    .h(t.control_h())
                                                    .text_size(t.fs_md())
                                                    .into_any_element(),
                                            ))
                                            .when(is_key_auth, |g| {
                                                g.child(field_box(
                                                    tr("私钥路径", "Private Key Path"),
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .child(
                                                            div().flex_1().min_w_0().child(
                                                                Input::new(&ni.ssh_key)
                                                                    .appearance(false)
                                                                    .px_0()
                                                                    .py_0()
                                                                    .h(t.control_h())
                                                                    .text_size(t.fs_md()),
                                                            ),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("choose-ssh-key")
                                                                .cursor_pointer()
                                                                .text_size(t.fs_sm())
                                                                .text_color(t.accent)
                                                                .on_click(cx.listener(|_, _, _, cx| {
                                                                    let picker = cx.prompt_for_paths(
                                                                        gpui::PathPromptOptions {
                                                                            files: true,
                                                                            directories: false,
                                                                            multiple: false,
                                                                            prompt: Some(tr("选择 SSH 私钥文件", "Select SSH Private Key").into()),
                                                                        },
                                                                    );
                                                                    cx.spawn(async move |this, cx| {
                                                                        if let Ok(Ok(Some(paths))) = picker.await {
                                                                            if let Some(path) = paths.first() {
                                                                                let _ = this.update_in(cx, |app, window, cx| {
                                                                                    if let Some(ni) = app.nc_inputs.as_ref() {
                                                                                        ni.ssh_key.update(cx, |s, cx| {
                                                                                            s.set_value(path.to_string_lossy().into_owned(), window, cx);
                                                                                        });
                                                                                    }
                                                                                });
                                                                            }
                                                                        }
                                                                    })
                                                                    .detach();
                                                                }))
                                                                .child(tr("选择…", "Browse…")),
                                                        )
                                                        .into_any_element(),
                                                ))
                                            })
                                            .when(!is_agent_auth, |g| {
                                                g.child(field_box(
                                                    if is_pwd_auth {
                                                        tr("SSH 密码", "SSH Password")
                                                    } else {
                                                        tr("私钥口令（可选）", "Key Passphrase (Optional)")
                                                    },
                                                    Input::new(&ni.ssh_secret)
                                                        .appearance(false)
                                                        .px_0()
                                                        .py_0()
                                                        .h(t.control_h())
                                                        .text_size(t.fs_md())
                                                        .into_any_element(),
                                                ))
                                            }),
                                    )
                                    .when(is_agent_auth, |d| {
                                        let (dot_color, msg) = match agent_sock {
                                            Some(p) => (
                                                t.green,
                                                tf!(
                                                    "已检测到 SSH Agent：{}",
                                                    "SSH Agent detected: {}",
                                                    p.display()
                                                ),
                                            ),
                                            None => (
                                                t.amber,
                                                tr(
                                                    "未检测到 SSH_AUTH_SOCK 或 1Password Agent，请先启动本地 ssh-agent",
                                                    "SSH_AUTH_SOCK or 1Password Agent not found; please start local ssh-agent first",
                                                )
                                                .into(),
                                            ),
                                        };
                                        d.child(
                                            div()
                                                .px(px(10.0))
                                                .py(px(7.0))
                                                .rounded(px(6.0))
                                                .bg(t.surface_2)
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .w(px(7.0))
                                                        .h(px(7.0))
                                                        .rounded(px(99.0))
                                                        .bg(dot_color),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.text_2)
                                                        .child(msg),
                                                ),
                                        )
                                    }),
                            )
                        }),
                )
            })
            // Read-Only lock
            .child(
                div()
                    .px(px(12.0))
                    .py(px(9.0))
                    .rounded(px(9.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(tr(
                                "只读安全锁（禁止写入与 DDL 变更）",
                                "Read-Only Lock (block writes & DDL)",
                            )),
                    )
                    .child(self.toggle_pill(
                        "nc-ro-toggle",
                        nc.read_only,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.data.new_conn.read_only = !this.data.new_conn.read_only;
                            cx.notify();
                        }),
                    )),
            )
            // MCP access toggle
            .child(
                div()
                    .px(px(12.0))
                    .py(px(9.0))
                    .rounded(px(9.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(tr("允许 MCP 服务访问此连接", "Allow Local MCP Access")),
                    )
                    .child(self.toggle_pill(
                        "nc-mcp-toggle",
                        nc.mcp_allowed,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.data.new_conn.mcp_allowed = !this.data.new_conn.mcp_allowed;
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element();

        let footer_left: AnyElement = if is_editing {
            div()
                .id("nc-cancel-edit")
                .h(px(28.0))
                .px(px(10.0))
                .rounded(px(6.0))
                .bg(t.surface_2)
                .border_1()
                .border_color(t.border)
                .text_size(t.fs_md())
                .flex()
                .items_center()
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_3))
                .on_click(cx.listener(|this, _, _, cx| {
                    let return_to_manager = this.data.new_conn.return_to_manager;
                    this.data.new_conn.editing_id = None;
                    this.data.new_conn.source_recent_dsn = None;
                    this.data.new_conn.return_to_manager = false;
                    this.data.open_dropdown = None;
                    this.data.active_modal = if return_to_manager {
                        ActiveModal::ConnectionManager
                    } else {
                        ActiveModal::None
                    };
                    this.nc_inputs = None;
                    cx.notify();
                }))
                .child(tr("取消", "Cancel"))
                .into_any_element()
        } else {
            div()
                .id("nc-back-step1")
                .role(gpui::Role::Button)
                .aria_label(tr("返回选择类型", "Back to Database Picker"))
                .focusable()
                .tab_stop(true)
                .focus_visible(|s| s.border_color(t.accent))
                .h(px(28.0))
                .px(px(10.0))
                .rounded(px(6.0))
                .bg(t.surface_2)
                .border_1()
                .border_color(t.border)
                .text_size(t.fs_md())
                .flex()
                .items_center()
                .gap(px(5.0))
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_3))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.data.active_modal = ActiveModal::NewConnection { step: 1 };
                    cx.notify();
                }))
                .child(hgi("arrow-left", 13.0, t.text_2))
                .child(tr("返回选择类型", "Back"))
                .into_any_element()
        };

        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .child(footer_left)
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("nc-test-btn")
                            .h(px(28.0))
                            .px(px(10.0))
                            .rounded(px(6.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .text_size(t.fs_md())
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_3))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.test_new_conn(cx);
                            }))
                            .child(tr("测试连接", "Test Connection")),
                    )
                    .child(
                        div()
                            .id("nc-save-only-btn")
                            .h(px(28.0))
                            .px(px(10.0))
                            .rounded(px(6.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_3))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_conn_from_form(false, cx);
                            }))
                            .child(tr("保存", "Save")),
                    )
                    .child(
                        div()
                            .id("nc-save-connect-btn")
                            .h(px(28.0))
                            .px(px(12.0))
                            .rounded(px(6.0))
                            .bg(t.accent)
                            .text_color(gpui::white())
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.92))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_conn_from_form(true, cx);
                            }))
                            .child(tr("保存并连接", "Save & Connect")),
                    ),
            )
            .into_any_element();

        self.modal_shell(
            "new-conn-step2",
            600.0,
            if is_editing {
                tf!("编辑 {} 连接", "Edit {} Connection", nc.driver.display_name())
            } else {
                tf!("新建 {} 连接", "New {} Connection", nc.driver.display_name())
            },
            body,
            Some(footer),
            t,
            cx,
        )
    }

    fn modal_columns_picker(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(ts) = self.active_tab().and_then(|tab| tab.table_state.as_ref()) else {
            return div().into_any_element();
        };
        let query = self.columns_search_input.read(cx).value();
        let filtered: Vec<&crate::adapter::ColumnDef> = ts
            .columns
            .iter()
            .filter(|c| {
                matches_search_query("", &c.name, &query)
                    || matches_search_query("", &c.data_type, &query)
            })
            .collect();
        let total_count = ts.columns.len();
        let visible_count = total_count.saturating_sub(ts.hidden_cols.len());
        let filtered_names_all: Vec<String> = filtered.iter().map(|c| c.name.clone()).collect();
        let filtered_names_none = filtered_names_all.clone();
        let filtered_names_invert = filtered_names_all.clone();

        let action_pill = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .bg(t.surface_1)
                .border_1()
                .border_color(t.border)
                .text_size(t.fs_xs())
                .text_color(t.text_2)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                .child(label)
        };

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .h(t.control_h())
                    .px(px(10.0))
                    .rounded(px(6.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(hgi("search", 13.0, t.text_3))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.columns_search_input)
                                .appearance(false)
                                .cleanable(true)
                                .px_0()
                                .py_0()
                                .h(px(24.0))
                                .text_size(t.fs_sm()),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child(tf!(
                                "显示 {visible_count} / {total_count} 列",
                                "Showing {visible_count} / {total_count} columns"
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(action_pill("col-vis-all", tr("全选", "Show All")).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(ts) = this
                                        .active_tab_mut()
                                        .and_then(|tab| tab.table_state.as_mut())
                                    {
                                        for name in &filtered_names_all {
                                            ts.hidden_cols.remove(name);
                                        }
                                    }
                                    cx.notify();
                                },
                            )))
                            .child(action_pill("col-vis-invert", tr("反选", "Invert")).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(ts) = this
                                        .active_tab_mut()
                                        .and_then(|tab| tab.table_state.as_mut())
                                    {
                                        for name in &filtered_names_invert {
                                            if ts.hidden_cols.contains(name) {
                                                ts.hidden_cols.remove(name);
                                            } else {
                                                ts.hidden_cols.insert(name.clone());
                                            }
                                        }
                                    }
                                    cx.notify();
                                },
                            )))
                            .child(action_pill("col-vis-none", tr("隐藏", "Hide All")).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(ts) = this
                                        .active_tab_mut()
                                        .and_then(|tab| tab.table_state.as_mut())
                                    {
                                        for name in &filtered_names_none {
                                            ts.hidden_cols.insert(name.clone());
                                        }
                                    }
                                    cx.notify();
                                },
                            ))),
                    ),
            )
            .child(
                div()
                    .id("col-vis-scroll")
                    .max_h(px(360.0))
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .when(filtered.is_empty(), |d| {
                        d.child(
                            div()
                                .py(px(18.0))
                                .text_center()
                                .text_size(t.fs_sm())
                                .text_color(t.text_3)
                                .child(tr("没有匹配的列", "No matching columns")),
                        )
                    })
                    .children(filtered.into_iter().enumerate().map(|(i, c)| {
                        let visible = !ts.hidden_cols.contains(&c.name);
                        let col_name = c.name.clone();
                        checkbox_row(
                            ("col-vis-row", i),
                            format!("{} ({})", c.name, c.data_type),
                            visible,
                            checkbox_size(t),
                            t,
                            cx.listener(move |this, &next_visible, _, cx| {
                                if let Some(ts) =
                                    this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                                {
                                    if next_visible {
                                        ts.hidden_cols.remove(&col_name);
                                    } else {
                                        ts.hidden_cols.insert(col_name.clone());
                                    }
                                }
                                cx.notify();
                            }),
                        )
                        .gap(px(8.0))
                        .p(px(6.0))
                        .rounded(px(6.0))
                        .hover(|s| s.bg(t.surface_1))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(if visible { t.text_1 } else { t.text_3 })
                                .child(c.name.clone()),
                        )
                        .child(
                            div()
                                .flex_shrink(1.0)
                                .min_w_0()
                                .max_w(px(130.0))
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(t.surface_2)
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .truncate()
                                .child(super::data_grid::compact_type_badge_label(&c.data_type)),
                        )
                    })),
            )
            .into_any_element();

        self.modal_shell(
            "cols-modal",
            400.0,
            tr("列显示配置", "Visible Columns").into(),
            body,
            None,
            t,
            cx,
        )
    }

    fn modal_confirm_dangerous_sql(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(pending) = self.data.pending_dangerous_sql.as_ref() else {
            return div().into_any_element();
        };
        let title = if pending.is_prod {
            tr("生产环境高危 SQL 执行确认", "Confirm Dangerous SQL on Production")
        } else {
            tr("高危 SQL 执行确认", "Confirm Dangerous SQL")
        };
        let sql_preview = pending.statements.join(";\n");

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(8.0))
                    .bg(t.red_soft)
                    .border_1()
                    .border_color(with_alpha(t.red, 0.35))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.red)
                            .child(if pending.is_prod {
                                tf!(
                                    "当前连接「{}」为生产环境（库：{}），检测到破坏性语句：",
                                    "Connection \"{}\" is a production environment (db: {}). Destructive statement detected:",
                                    pending.conn_name,
                                    pending.database
                                )
                            } else {
                                tf!(
                                    "即将在「{}」（库：{}）执行可能造成数据丢失的语句：",
                                    "About to execute statements on \"{}\" (db: {}) that may cause data loss:",
                                    pending.conn_name,
                                    pending.database
                                )
                            }),
                    )
                    .children(pending.reasons.iter().map(|reason| {
                        div()
                            .text_size(t.fs_sm())
                            .text_color(t.text_1)
                            .child(format!("• {reason}"))
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child(tr("待执行语句预览", "SQL Preview")),
                    )
                    .child(
                        div()
                            .id("danger-sql-preview")
                            .max_h(px(180.0))
                            .overflow_y_scrollbar()
                            .p(px(10.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(t.fs_xs())
                            .text_color(t.text_1)
                            .child(highlight_sql_styled_text(
                                sql_preview,
                                cx.theme().highlight_theme.as_ref(),
                            )),
                    ),
            )
            .child(
                div()
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child(tr(
                        "提示：该保护由「安全模式」控制，可在底部状态栏或偏好设置中切换。",
                        "Tip: This guard is controlled by Safe Mode and can be toggled in the status bar or Preferences.",
                    )),
            )
            .into_any_element();

        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(
                dialog_button("danger-sql-cancel", tr("取消", "Cancel"), false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.data.pending_dangerous_sql = None;
                        this.data.active_modal = ActiveModal::None;
                        cx.notify();
                    },
                )),
            )
            .child(
                div()
                    .id("danger-sql-confirm")
                    .min_w(px(96.0))
                    .h(px(t.font_size + 23.0))
                    .px(px(16.0))
                    .rounded(px(8.0))
                    .bg(t.red)
                    .text_color(gpui::white())
                    .text_size(t.fs_lg())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.88))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.confirm_dangerous_sql(cx);
                    }))
                    .child(tr("仍要执行", "Execute Anyway")),
            )
            .into_any_element();

        self.modal_shell(
            "danger-sql-modal",
            560.0,
            title.into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    fn modal_preview_sql(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let sql_text = if self.active_driver().is_mysql_family() {
            generate_mysql_staged_sql(&self.data.staged_changes)
        } else {
            generate_staged_sql(&self.data.staged_changes)
        };
        let is_prod = self
            .data
            .active_conn
            .as_ref()
            .map(|c| c.env == "prod")
            .unwrap_or(false);

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .when(self.data.settings.safe_mode && is_prod, |d| {
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(6.0))
                        .bg(t.red_soft)
                        .text_color(t.red)
                        .text_size(t.fs_md())
                        .child(tr(
                            "⚠ 安全模式：当前连接为生产环境，请仔细核对事务 SQL。",
                            "⚠ Safe Mode: Connected to production. Please review the transaction SQL carefully.",
                        )),
                )
            })
            .child(
                div()
                    .id("preview-sql-code")
                    .max_h(px(280.0))
                    .overflow_y_scrollbar()
                    .p(px(12.0))
                    .rounded(px(6.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(t.fs_sm())
                    .text_color(t.text_1)
                    .child(highlight_sql_styled_text(
                        sql_text,
                        cx.theme().highlight_theme.as_ref(),
                    )),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .gap(px(8.0))
            .child(
                div()
                    .id("confirm-commit-btn")
                    .h(px(28.0))
                    .px(px(12.0))
                    .rounded(px(6.0))
                    .bg(t.green_solid())
                    .text_color(gpui::white())
                    .text_size(t.fs_md())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.commit_staged_changes(cx);
                    }))
                    .child(tr("确认执行 COMMIT", "Commit Changes")),
            )
            .into_any_element();

        self.modal_shell(
            "preview-sql-modal",
            580.0,
            tr("预览事务 SQL", "Preview Transaction SQL").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    fn modal_create_mongo_collection(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(t.fs_md())
                    .text_color(t.text_2)
                    .child(tf!(
                        "在数据库 {} 中新建集合：",
                        "Create collection in database {}:",
                        self.data.current_db
                    )),
            )
            .child(
                div()
                    .rounded(px(7.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border_strong)
                    .px(px(10.0))
                    .py(px(2.0))
                    .child(
                        Input::new(&self.create_db_input)
                            .appearance(false)
                            .px_0()
                            .py_0()
                            .h(px(30.0))
                            .text_size(t.fs_md()),
                    ),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .child(
                dialog_button("cancel-mongo-coll", tr("取消", "Cancel"), false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        cx.notify();
                    },
                )),
            )
            .child(
                dialog_button("confirm-mongo-coll", tr("创建集合", "Create Collection"), true, t).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.confirm_create_mongo_collection(window, cx);
                    },
                )),
            )
            .into_any_element();

        self.modal_shell(
            "create-mongo-coll-modal",
            440.0,
            tr("新建 MongoDB 集合", "New MongoDB Collection").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    fn modal_confirm_drop_mongo_collection(
        &self,
        collection: &str,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_prod = self
            .data
            .active_conn
            .as_ref()
            .is_some_and(|c| c.env == "prod");
        let coll_owned = collection.to_string();
        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .when(is_prod, |d| {
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(t.red_soft)
                        .border_1()
                        .border_color(with_alpha(t.red, 0.35))
                        .text_size(t.fs_sm())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.red)
                        .child(tr(
                            "⚠ 当前为生产环境连接，删除集合操作不可恢复！",
                            "⚠ Production connection: dropping a collection cannot be undone!",
                        )),
                )
            })
            .child(
                div()
                    .text_size(t.fs_md())
                    .text_color(t.text_1)
                    .child(tf!(
                        "确定永久删除数据库「{0}」中的 MongoDB 集合「{1}」及其全部文档和索引吗？",
                        "Permanently drop MongoDB collection \"{1}\" in database \"{0}\" along with all its documents and indexes?",
                        self.data.current_db,
                        collection
                    )),
            )
            .child(
                div()
                    .p(px(10.0))
                    .rounded(px(6.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .text_size(t.fs_sm())
                    .text_color(t.red)
                    .child(format!("db.getCollection(\"{collection}\").drop()")),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .child(
                dialog_button("cancel-drop-mongo-coll", tr("取消", "Cancel"), false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        cx.notify();
                    },
                )),
            )
            .child(
                div()
                    .id("confirm-drop-mongo-coll")
                    .px(px(14.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(t.red)
                    .text_color(gpui::white())
                    .text_size(t.fs_md())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        this.drop_mongo_collection(coll_owned.clone(), cx);
                    }))
                    .child(tr("确认删除集合", "Drop Collection")),
            )
            .into_any_element();

        self.modal_shell(
            "confirm-drop-mongo-coll-modal",
            460.0,
            tf!("删除集合 · {collection}", "Drop Collection · {collection}"),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    fn modal_sql_parameters(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.sql_param_state.as_ref() else {
            return div().into_any_element();
        };
        let driver = self.active_driver();
        let backslash_escapes = driver.uses_backslash_escapes();
        let bindings: Vec<(String, String, bool)> = state
            .fields
            .iter()
            .map(|f| (f.token.clone(), f.input.read(cx).value().to_string(), f.as_raw))
            .collect();
        let preview_sql = crate::ui::sql_workbench::substitute_sql_parameters(
            &state.statements,
            &bindings,
            driver,
            backslash_escapes,
        )
        .join(";\n");

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(t.fs_sm())
                    .text_color(t.text_2)
                    .child(tr(
                        "检测到查询参数占位符，请填写绑定值（数值和 NULL 默认自动识别，勾选「原样」可传入原始 SQL 片段如 IN 列表）",
                        "Query parameter placeholders detected. Enter bound values (numbers and NULL are auto-detected; toggle Raw SQL for fragments like IN lists).",
                    )),
            )
            .child(
                div()
                    .max_h(px(220.0))
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .children(state.fields.iter().enumerate().map(|(idx, f)| {
                        let as_raw = f.as_raw;
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .w(px(110.0))
                                    .flex_shrink_0()
                                    .truncate()
                                    .px(px(7.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(t.accent_soft)
                                    .text_size(t.fs_sm())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.accent)
                                    .child(f.token.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(t.border)
                                    .child(
                                        Input::new(&f.input)
                                            .appearance(false)
                                            .px_0()
                                            .py_0()
                                            .h(t.control_h())
                                            .text_size(t.fs_md()),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("sql-param-raw", idx))
                                    .flex_shrink_0()
                                    .h(t.control_h())
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(if as_raw { t.accent_soft } else { t.surface_2 })
                                    .border_1()
                                    .border_color(if as_raw { t.accent } else { t.border })
                                    .text_size(t.fs_xs())
                                    .text_color(if as_raw { t.accent } else { t.text_2 })
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(st) = this.sql_param_state.as_mut() {
                                            if let Some(field) = st.fields.get_mut(idx) {
                                                field.as_raw = !field.as_raw;
                                            }
                                        }
                                        cx.notify();
                                    }))
                                    .child(tr("原样 SQL", "Raw SQL")),
                            )
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_3)
                            .child(tr("最终执行预览", "Execution Preview")),
                    )
                    .child(
                        div()
                            .max_h(px(120.0))
                            .overflow_y_scrollbar()
                            .p(px(10.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(t.fs_sm())
                            .text_color(t.text_1)
                            .child(highlight_sql_styled_text(
                                preview_sql,
                                cx.theme().highlight_theme.as_ref(),
                            )),
                    ),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(
                dialog_button("sql-param-cancel", tr("取消", "Cancel"), false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.sql_param_state = None;
                        this.data.active_modal = ActiveModal::None;
                        cx.notify();
                    },
                )),
            )
            .child(
                dialog_button(
                    "sql-param-run",
                    if state.is_explain {
                        tr("生成执行计划 (⏎)", "Run EXPLAIN (⏎)")
                    } else {
                        tr("执行查询 (⏎)", "Run Query (⏎)")
                    },
                    true,
                    t,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.confirm_sql_parameters(cx);
                })),
            )
            .into_any_element();

        self.modal_shell(
            "sql-params-modal",
            580.0,
            if state.is_explain {
                tr("填写 EXPLAIN 查询参数", "EXPLAIN Query Parameters").into()
            } else {
                tr("填写 SQL 查询参数", "SQL Query Parameters").into()
            },
            body,
            Some(footer),
            t,
            cx,
        )
    }

    fn modal_snippets(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let search_q = self.snippet_search_input.read(cx).value().trim().to_ascii_lowercase();
        let filtered_snippets: Vec<(usize, &SqlSnippet)> = self
            .data
            .snippets
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                search_q.is_empty()
                    || s.name.to_ascii_lowercase().contains(&search_q)
                    || s.sql.to_ascii_lowercase().contains(&search_q)
            })
            .collect();

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .child(
                                Input::new(&self.snippet_name_input)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h(t.control_h())
                                    .text_size(t.fs_md()),
                            ),
                    )
                    .child(
                        div()
                            .id("save-new-snip-btn")
                            .h(px(30.0))
                            .px(px(12.0))
                            .rounded(px(6.0))
                            .bg(t.accent)
                            .text_color(gpui::white())
                            .text_size(t.fs_md())
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                let name = this.snippet_name_input.read(cx).value().trim().to_string();
                                let Some(editor) = this.active_sql_editor() else { return };
                                let value = editor.read(cx).value();
                                let sql = value.trim();
                                if name.is_empty() || sql.is_empty() {
                                    this.show_toast(
                                        tr(
                                            "请输入片段名称并确保编辑区有 SQL",
                                            "Enter a snippet name and make sure the editor has SQL",
                                        ),
                                        cx,
                                    );
                                    return;
                                }
                                this.data.snippets.insert(
                                    0,
                                    SqlSnippet {
                                        id: format!("snip-{}", uuid::Uuid::new_v4().simple()),
                                        name: name.clone(),
                                        sql: sql.into(),
                                    },
                                );
                                save_snippets(&this.data.snippets);
                                this.snippet_name_input
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                this.show_toast(tf!("已保存片段：{name}", "Saved snippet: {name}"), cx);
                            }))
                            .child(tr("保存当前 SQL", "Save Current SQL")),
                    ),
            )
            .child(
                div()
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(hgi("search", 12.0, t.text_3))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.snippet_search_input)
                                .appearance(false)
                                .cleanable(true)
                                .px_0()
                                .py_0()
                                .h(px(22.0))
                                .text_size(t.fs_sm()),
                        ),
                    )
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child(format!("{} / {}", filtered_snippets.len(), self.data.snippets.len())),
                    ),
            )
            .child(
                div()
                    .max_h(px(340.0))
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .when(filtered_snippets.is_empty(), |d| {
                        d.child(
                            div()
                                .py(px(20.0))
                                .text_center()
                                .text_size(t.fs_sm())
                                .text_color(t.text_3)
                                .child(tr("没有匹配的代码片段", "No matching snippets")),
                        )
                    })
                    .children(filtered_snippets.into_iter().map(|(i, s)| {
                        let sql_replace = s.sql.clone();
                        let sql_insert = s.sql.clone();
                        let name_replace = s.name.clone();
                        let name_insert = s.name.clone();
                        let name_update = s.name.clone();
                        let id_update = s.id.clone();
                        let id_del = s.id.clone();
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .p(px(9.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(s.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.fs_sm())
                                            .text_color(t.text_3)
                                            .truncate()
                                            .child(super::sql_workbench::sql_preview(&s.sql)),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("insert-snip", i))
                                    .h(px(24.0))
                                    .px(px(8.0))
                                    .rounded(px(5.0))
                                    .bg(t.accent_soft)
                                    .border_1()
                                    .border_color(with_alpha(t.accent, 0.35))
                                    .text_size(t.fs_xs())
                                    .text_color(t.accent)
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let Some(editor) = this.active_sql_editor() else { return };
                                        editor.update(cx, |st, cx| {
                                            let cur = st.text().to_string();
                                            let next = if cur.trim().is_empty() {
                                                sql_insert.to_string()
                                            } else {
                                                format!("{}\n\n{}", cur.trim_end(), sql_insert)
                                            };
                                            st.set_value(next, window, cx);
                                        });
                                        this.data.active_modal = ActiveModal::None;
                                        this.show_toast(
                                            tf!("已追加片段：{name_insert}", "Appended snippet: {name_insert}"),
                                            cx,
                                        );
                                    }))
                                    .child(tr("追加", "Append")),
                            )
                            .child(
                                div()
                                    .id(("load-snip", i))
                                    .h(px(24.0))
                                    .px(px(8.0))
                                    .rounded(px(5.0))
                                    .bg(t.surface_2)
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_1)
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_3))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let Some(editor) = this.active_sql_editor() else { return };
                                        editor.update(cx, |st, cx| {
                                            st.set_value(sql_replace.to_string(), window, cx)
                                        });
                                        this.data.active_modal = ActiveModal::None;
                                        this.show_toast(
                                            tf!("已替换编辑区：{name_replace}", "Replaced editor with: {name_replace}"),
                                            cx,
                                        );
                                    }))
                                    .child(tr("替换", "Replace")),
                            )
                            .child(
                                div()
                                    .id(("update-snip", i))
                                    .h(px(24.0))
                                    .px(px(7.0))
                                    .rounded(px(5.0))
                                    .bg(t.surface_2)
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_2)
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let Some(editor) = this.active_sql_editor() else { return };
                                        let cur_sql = editor.read(cx).value().trim().to_string();
                                        if cur_sql.is_empty() {
                                            this.show_toast(
                                                tr(
                                                    "当前编辑区为空，无法覆盖片段",
                                                    "Editor is empty; cannot overwrite snippet",
                                                ),
                                                cx,
                                            );
                                            return;
                                        }
                                        if let Some(snip) =
                                            this.data.snippets.iter_mut().find(|x| x.id == id_update)
                                        {
                                            snip.sql = cur_sql.into();
                                            save_snippets(&this.data.snippets);
                                            this.show_toast(
                                                tf!(
                                                    "已用当前 SQL 更新片段：{name_update}",
                                                    "Updated snippet with current SQL: {name_update}"
                                                ),
                                                cx,
                                            );
                                        }
                                    }))
                                    .child(tr("覆盖", "Overwrite")),
                            )
                            .child(
                                div()
                                    .id(("del-snip", i))
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.red_soft))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.data.snippets.retain(|x| x.id != id_del);
                                        save_snippets(&this.data.snippets);
                                        cx.notify();
                                    }))
                                    .child(hgi("trash", 13.0, t.red)),
                            )
                    })),
            )
            .into_any_element();

        self.modal_shell(
            "snippets-modal",
            600.0,
            tr("管理 SQL 代码片段", "Manage SQL Snippets").into(),
            body,
            None,
            t,
            cx,
        )
    }

    pub(super) fn select_dropdown<L: Into<gpui::SharedString>>(
        &self,
        id: &'static str,
        current_label: String,
        full_width: bool,
        options: Vec<SelectDropdownOption<L>>,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_open = self.data.open_dropdown == Some(id);
        div()
            .relative()
            .when(full_width, |d| d.w_full())
            .child(
                div()
                    .id(id)
                    .h(if full_width { px(32.0) } else { px(28.0) })
                    .min_w(if full_width { px(120.0) } else { px(108.0) })
                    .px(px(10.0))
                    .rounded(px(6.0))
                    .bg(if full_width { t.surface_1 } else { t.panel_bg })
                    .border_1()
                    .border_color(if is_open { t.accent } else { t.border })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .text_size(t.fs_md())
                    .text_color(t.text_1)
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.border_strong))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if this.data.open_dropdown == Some(id) {
                                this.data.open_dropdown = None;
                            } else {
                                this.data.open_dropdown = Some(id);
                            }
                            cx.notify();
                        }),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(current_label))
                    .child(hgi("arrow-down", 12.0, t.text_3)),
            )
            .when(is_open, |d| {
                d.child(
                    deferred(
                        div()
                            .id(gpui::SharedString::from(format!("{id}-menu")))
                            .absolute()
                            .top(if full_width { px(36.0) } else { px(32.0) })
                            .when(full_width, |d| d.left_0().right_0())
                            .when(!full_width, |d| d.right_0().min_w(px(140.0)))
                            .when(options.len() > 6, |menu| menu.max_h(px(210.0)).overflow_y_scroll())
                            .occlude()
                            .rounded(px(8.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border_strong)
                            .shadow_lg()
                            .p(px(4.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .children(options.into_iter().enumerate().map(
                                |(idx, (label, active, on_select))| {
                                    div()
                                        .id(gpui::SharedString::from(format!("{id}-opt-{idx}")))
                                        .px(px(8.0))
                                        .py(px(6.0))
                                        .rounded(px(5.0))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .text_size(t.fs_md())
                                        .whitespace_nowrap()
                                        .cursor_pointer()
                                        .bg(if active {
                                            t.accent_soft
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .text_color(if active { t.accent } else { t.text_1 })
                                        .font_weight(if active {
                                            gpui::FontWeight::SEMIBOLD
                                        } else {
                                            gpui::FontWeight::NORMAL
                                        })
                                        .hover(|s| s.bg(t.surface_2))
                                        .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                                            cx.stop_propagation();
                                            on_select(ev, window, cx);
                                        })
                                        .child(div().min_w_0().truncate().child(label.into()))
                                        .when(active, |d| {
                                            d.child(div().text_size(t.fs_xs()).child("✓"))
                                        })
                                },
                            )),
                    )
                    .with_priority(20),
                )
            })
            .into_any_element()
    }

    pub(super) fn toggle_pill(
        &self,
        id: &'static str,
        checked: bool,
        t: &VeloTheme,
        on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> AnyElement {
        div()
            .id(id)
            .w(px(38.0))
            .h(px(22.0))
            .rounded(px(99.0))
            .bg(if checked { t.accent } else { t.surface_3 })
            .border_1()
            .border_color(if checked {
                with_alpha(t.accent, 0.9)
            } else {
                t.border_strong
            })
            .p(px(2.0))
            .flex()
            .items_center()
            .justify_end()
            .when(!checked, |d| d.justify_start())
            .cursor_pointer()
            .hover(|s| s.opacity(0.92))
            .on_click(on_click)
            .child(
                div()
                    .w(px(16.0))
                    .h(px(16.0))
                    .rounded_full()
                    .bg(gpui::white())
                    .shadow_sm(),
            )
            .into_any_element()
    }

    fn modal_execution_log(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let query = self.exec_log_search_input.read(cx).value();
        let q_lower = query.trim().to_ascii_lowercase();
        let conn_filter = self.data.exec_log_conn_filter.clone();
        let source_filter = self.data.exec_log_source_filter;
        let only_errors = self.data.exec_log_only_errors;
        let expanded_idx = self.data.exec_log_expanded_idx;
        let total_logs = self.data.execution_logs.len();

        // Build deduplicated connection choices: active connection first, then saved connections, then any historical connection seen in logs.
        let mut conn_choices: Vec<(Option<String>, String, bool)> = Vec::new();
        let mut push_conn = |id: Option<String>, name: String, is_active: bool| {
            let exists = conn_choices.iter().any(|(cid, cname, _)| match (&id, cid) {
                (Some(a), Some(b)) => a == b,
                (None, None) => cname == &name,
                _ => false,
            });
            if !exists && !name.is_empty() {
                conn_choices.push((id, name, is_active));
            }
        };
        if self.data.is_connected {
            if let Some(c) = &self.data.active_conn {
                push_conn(Some(c.id.clone()), c.name.clone(), true);
            }
        }
        for c in &self.data.connections {
            push_conn(Some(c.id.clone()), c.name.clone(), false);
        }
        for entry in &self.data.execution_logs {
            if let Some(cname) = &entry.conn_name {
                push_conn(entry.conn_id.clone(), cname.clone(), false);
            }
        }

        let current_conn_label = match &conn_filter {
            ExecutionLogConnFilter::All => tr("全部连接", "All Connections").to_string(),
            ExecutionLogConnFilter::Connection { id, name } => {
                let is_active = self.data.is_connected
                    && self
                        .data
                        .active_conn
                        .as_ref()
                        .is_some_and(|c| id.as_deref() == Some(c.id.as_str()));
                if is_active {
                    tf!("{name} (当前)", "{name} (Current)")
                } else {
                    name.clone()
                }
            }
        };

        let mut conn_options: Vec<SelectDropdownOption<String>> =
            Vec::with_capacity(conn_choices.len() + 1);
        conn_options.push((
            tr("全部连接", "All Connections").to_string(),
            matches!(conn_filter, ExecutionLogConnFilter::All),
            Box::new(cx.listener(|this, _, _, cx| {
                this.data.exec_log_conn_filter = ExecutionLogConnFilter::All;
                this.data.exec_log_source_filter = ExecutionLogSourceFilter::All;
                this.data.exec_log_expanded_idx = None;
                this.data.open_dropdown = None;
                cx.notify();
            })),
        ));
        for (cid, cname, is_active) in conn_choices {
            let selected = match &conn_filter {
                ExecutionLogConnFilter::Connection { id, name } => {
                    (cid.is_some() && id.as_deref() == cid.as_deref())
                        || (cid.is_none() && id.is_none() && name == &cname)
                }
                ExecutionLogConnFilter::All => false,
            };
            let label = if is_active {
                tf!("{cname} (当前)", "{cname} (Current)")
            } else {
                cname.clone()
            };
            conn_options.push((
                label,
                selected,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.exec_log_conn_filter = ExecutionLogConnFilter::Connection {
                        id: cid.clone(),
                        name: cname.clone(),
                    };
                    this.data.exec_log_source_filter = ExecutionLogSourceFilter::All;
                    this.data.exec_log_expanded_idx = None;
                    this.data.open_dropdown = None;
                    cx.notify();
                })),
            ));
        }

        let filtered: Vec<&crate::config::ExecutionLogEntry> = self
            .data
            .execution_logs
            .iter()
            .filter(|entry| {
                let conn_ok = conn_filter.matches(entry);
                let src_ok = source_filter.matches(entry.source);
                let err_ok = !only_errors || entry.is_error;
                let text_ok = q_lower.is_empty()
                    || entry.sql.to_ascii_lowercase().contains(&q_lower)
                    || entry.timestamp.to_ascii_lowercase().contains(&q_lower)
                    || entry.source.label().to_ascii_lowercase().contains(&q_lower)
                    || entry
                        .conn_name
                        .as_deref()
                        .is_some_and(|n| n.to_ascii_lowercase().contains(&q_lower))
                    || entry
                        .database
                        .as_deref()
                        .is_some_and(|d| d.to_ascii_lowercase().contains(&q_lower))
                    || entry
                        .error_message
                        .as_deref()
                        .is_some_and(|e| e.to_ascii_lowercase().contains(&q_lower));
                conn_ok && src_ok && err_ok && text_ok
            })
            .collect();

        let conn_dropdown = self.select_dropdown(
            "exec-log-conn-dd",
            current_conn_label,
            false,
            conn_options,
            t,
            cx,
        );

        let source_pill = |id: &'static str,
                           label: &'static str,
                           target: ExecutionLogSourceFilter| {
            let active = source_filter == target;
            div()
                .id(id)
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .text_size(t.fs_xs())
                .cursor_pointer()
                .bg(if active { t.accent_soft } else { t.surface_1 })
                .border_1()
                .border_color(if active { t.accent } else { t.border })
                .text_color(if active { t.accent } else { t.text_2 })
                .font_weight(if active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::NORMAL
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.data.exec_log_source_filter = target;
                    this.data.exec_log_expanded_idx = None;
                    cx.notify();
                }))
                .child(label)
        };

        let conn_has_logs = self
            .data
            .execution_logs
            .iter()
            .any(|entry| conn_filter.matches(entry));
        let source_candidates: [(&'static str, &'static str, ExecutionLogSourceFilter); 6] = [
            (
                "exec-src-sql",
                tr("SQL 工作台", "SQL Workbench"),
                ExecutionLogSourceFilter::SqlWorkbench,
            ),
            (
                "exec-src-grid",
                tr("网格提交", "Grid Commit"),
                ExecutionLogSourceFilter::GridCommit,
            ),
            (
                "exec-src-ddl",
                tr("结构 / 库表", "DDL / Admin"),
                ExecutionLogSourceFilter::DdlAndAdmin,
            ),
            (
                "exec-src-import",
                tr("导入 / 还原", "Import / Restore"),
                ExecutionLogSourceFilter::ImportAndRestore,
            ),
            ("exec-src-nosql", "Redis / Mongo", ExecutionLogSourceFilter::NoSql),
            ("exec-src-mcp", "MCP", ExecutionLogSourceFilter::Mcp),
        ];
        let visible_sources: Vec<(&'static str, &'static str, ExecutionLogSourceFilter)> =
            source_candidates
                .into_iter()
                .filter(|(_, _, target)| {
                    source_filter == *target
                        || self
                            .data
                            .execution_logs
                            .iter()
                            .any(|entry| conn_filter.matches(entry) && target.matches(entry.source))
                })
                .collect();

        let shown_count = filtered.len();
        let can_open_sql = self.data.is_connected;

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(180.0))
                            .h(px(30.0))
                            .px(px(10.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(hgi("search", 13.0, t.text_3))
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.exec_log_search_input)
                                        .appearance(false)
                                        .cleanable(true)
                                        .px_0()
                                        .py_0()
                                        .h(px(22.0))
                                        .text_size(t.fs_sm()),
                                ),
                            ),
                    )
                    .child(div().w(px(190.0)).flex_shrink_0().child(conn_dropdown))
                    .child(
                        div()
                            .id("exec-log-only-err")
                            .h(px(28.0))
                            .px(px(9.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .text_size(t.fs_xs())
                            .cursor_pointer()
                            .bg(if only_errors { t.red_soft } else { t.surface_1 })
                            .border_1()
                            .border_color(if only_errors { t.red } else { t.border })
                            .text_color(if only_errors { t.red } else { t.text_2 })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.data.exec_log_only_errors = !this.data.exec_log_only_errors;
                                this.data.exec_log_expanded_idx = None;
                                cx.notify();
                            }))
                            .child(tr("仅报错", "Errors only")),
                    )
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .flex_shrink_0()
                            .child(tf!("{shown_count} / {total_logs} 条", "{shown_count} / {total_logs}")),
                    ),
            )
            .when(conn_has_logs || !visible_sources.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(source_pill(
                            "exec-src-all",
                            tr("全部来源", "All Sources"),
                            ExecutionLogSourceFilter::All,
                        ))
                        .children(visible_sources.into_iter().map(|(id, label, target)| {
                            source_pill(id, label, target)
                        })),
                )
            })
            .child(
                div()
                    .id("exec-log-scroll")
                    .h(px(450.0))
                    .overflow_y_scrollbar()
                    .pr(px(4.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .when(filtered.is_empty(), |d| {
                        d.child(
                            div()
                                .py(px(48.0))
                                .text_center()
                                .text_size(t.fs_sm())
                                .text_color(t.text_3)
                                .child(if total_logs == 0 {
                                    tr("暂无全局执行日志", "No execution logs yet")
                                } else {
                                    tr("当前筛选条件下没有匹配的执行日志", "No matching execution logs")
                                }),
                        )
                    })
                    .children(filtered.into_iter().enumerate().map(|(i, entry)| {
                        let is_expanded = expanded_idx == Some(i);
                        let sql_copy = entry.sql.clone();
                        let sql_new_tab = entry.sql.clone();
                        let conn_badge = match (&entry.conn_name, &entry.database) {
                            (Some(c), Some(db)) if !db.is_empty() => Some(format!("{c} / {db}")),
                            (Some(c), _) => Some(c.clone()),
                            _ => None,
                        };
                        let source_color = if entry.is_error {
                            t.red
                        } else if entry.source == ExecutionLogSource::GridCommit
                            || entry.source.is_ddl_or_admin()
                        {
                            t.amber
                        } else if entry.source == ExecutionLogSource::Mcp {
                            t.cyan
                        } else {
                            t.accent
                        };
                        div()
                            .id(("exec-log-item", i))
                            .p(px(10.0))
                            .rounded(px(9.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(if is_expanded {
                                t.accent
                            } else if entry.is_error {
                                with_alpha(t.red, 0.4)
                            } else {
                                t.border
                            })
                            .cursor_pointer()
                            .hover(|s| s.border_color(t.accent))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.data.exec_log_expanded_idx =
                                    if this.data.exec_log_expanded_idx == Some(i) {
                                        None
                                    } else {
                                        Some(i)
                                    };
                                cx.notify();
                            }))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .w(px(7.0))
                                                    .h(px(7.0))
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(if entry.is_error { t.red } else { t.green }),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .font_family(self.data.settings.font_family.clone())
                                                    .text_size(t.fs_sm())
                                                    .text_color(t.text_1)
                                                    .child(sql_preview(&entry.sql)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .flex_shrink_0()
                                            .child(
                                                div()
                                                    .px(px(6.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(with_alpha(source_color, 0.14))
                                                    .text_size(t.fs_xs())
                                                    .text_color(source_color)
                                                    .child(entry.source.label()),
                                            )
                                            .child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(t.surface_2)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_3)
                                                    .child(entry.elapsed_ms.clone()),
                                            ),
                                    ),
                            )
                            .when(!is_expanded, |d| {
                                d.when_some(entry.error_message.as_ref(), |d2, err| {
                                    d2.child(
                                        div()
                                            .text_size(t.fs_xs())
                                            .text_color(t.red)
                                            .truncate()
                                            .child(err.clone()),
                                    )
                                })
                            })
                            .when(is_expanded, |d| {
                                d.child(
                                    div()
                                        .id(("exec-log-sql-full", i))
                                        .max_h(px(200.0))
                                        .p(px(9.0))
                                        .rounded(px(6.0))
                                        .bg(t.panel_bg)
                                        .border_1()
                                        .border_color(t.border)
                                        .font_family(self.data.settings.font_family.clone())
                                        .text_size(t.fs_xs())
                                        .on_click(cx.listener(|_, _, _, cx| {
                                            cx.stop_propagation();
                                        }))
                                        .overflow_y_scrollbar()
                                        .child(highlight_sql_styled_text(
                                            entry.sql.to_string(),
                                            cx.theme().highlight_theme.as_ref(),
                                        )),
                                )
                                .when_some(entry.error_message.as_ref(), |d2, err| {
                                    d2.child(
                                        div()
                                            .px(px(8.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .bg(t.red_soft)
                                            .text_size(t.fs_xs())
                                            .text_color(t.red)
                                            .child(err.clone()),
                                    )
                                })
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .flex_wrap()
                                            .gap(px(6.0))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_3)
                                                    .child(entry.timestamp.clone()),
                                            )
                                            .when_some(conn_badge, |d, badge| {
                                                d.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(t.surface_2)
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.text_2)
                                                        .child(badge),
                                                )
                                            })
                                            .when_some(entry.driver.clone(), |d, drv| {
                                                d.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(t.surface_2)
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.text_3)
                                                        .child(drv),
                                                )
                                            })
                                            .when_some(entry.row_count, |d, rc| {
                                                d.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(t.surface_2)
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.text_3)
                                                        .child(tf!("{rc} 行", "{rc} rows")),
                                                )
                                            })
                                            .when_some(entry.affected_rows, |d, aff| {
                                                d.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(t.surface_2)
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.text_3)
                                                        .child(tf!("影响 {aff} 行", "{aff} affected")),
                                                )
                                            })
                                            .when(entry.is_error, |d| {
                                                d.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(t.red_soft)
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.red)
                                                        .child("ERROR"),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .flex_shrink_0()
                                            .child(
                                                div()
                                                    .id(("exec-log-copy", i))
                                                    .px(px(7.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(t.panel_bg)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_2)
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        cx.write_to_clipboard(
                                                            gpui::ClipboardItem::new_string(
                                                                sql_copy.to_string(),
                                                            ),
                                                        );
                                                        this.show_toast(
                                                            tr("已复制 SQL", "SQL copied"),
                                                            cx,
                                                        );
                                                    }))
                                                    .child(tr("复制", "Copy")),
                                            )
                                            .when(can_open_sql, |d| {
                                                d.child(
                                                    div()
                                                        .id(("exec-log-open-sql", i))
                                                        .px(px(7.0))
                                                        .py(px(2.0))
                                                        .rounded(px(4.0))
                                                        .bg(t.panel_bg)
                                                        .border_1()
                                                        .border_color(t.border)
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.text_2)
                                                        .cursor_pointer()
                                                        .hover(|s| {
                                                            s.bg(t.surface_2).text_color(t.text_1)
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                cx.stop_propagation();
                                                                this.data.active_modal =
                                                                    ActiveModal::None;
                                                                this.add_sql_tab_with_sql(
                                                                    sql_new_tab.to_string(),
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(tr("在 SQL 页签打开", "Open in SQL")),
                                                )
                                            }),
                                    ),
                            )
                    })),
            )
            .into_any_element();

        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div().when(total_logs > 0, |d| {
                    d.child(
                        div()
                            .id("exec-log-clear-btn")
                            .h(px(t.font_size + 21.0))
                            .px(px(12.0))
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(with_alpha(t.red, 0.4))
                            .bg(t.red_soft)
                            .text_color(t.red)
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.88))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.clear_all_execution_logs(cx);
                            }))
                            .child(tr("清空全部日志", "Clear All Logs")),
                    )
                }),
            )
            .child(
                dialog_button("exec-log-close", tr("关闭", "Close"), false, t).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.dismiss_active_modal(cx);
                    }),
                ),
            )
            .into_any_element();

        self.modal_shell(
            "exec-log-modal",
            860.0,
            tr("全局执行日志", "Global Execution Log").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }
}
