use crate::adapter::{
    mysql::generate_mysql_staged_sql,
    postgres::generate_staged_sql,
    SchemaObjectType, SslMode,
};
use crate::config::sync::{save_sync_config, SyncProvider, SyncPullStrategy};
use crate::config::{save_settings, save_snippets, AppSettings, SqlSnippet};
use crate::ui::app::{build_danger_table_sql, build_rename_table_sql, VeloDbApp};
use crate::ui::checkbox::{checkbox_row, checkbox_size};
use crate::ui::icons::{db_driver_icon, hgi, macos_icon};
use crate::ui::sidebar::{build_sidebar_tooltip, matches_search_query, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::state::{ActiveModal, SettingsCategory, TableDangerAction};
use crate::ui::theme::{parse_hex, with_alpha, VeloTheme};
use gpui::{
    deferred, div, prelude::*, px, AnyElement, Context, InteractiveElement, MouseButton,
    Focusable, ParentElement, Styled,
};
use gpui_component::input::Input;
use gpui_component::scroll::ScrollableElement;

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
            ActiveModal::Settings => self.modal_settings(t, cx),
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
        };

        div()
            .id("modal-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .bg(gpui::hsla(0.0, 0.0, 0.0, 0.48))
            .flex()
            .items_start()
            .justify_center()
            .pt(px(56.0))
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
            let label = format!("切换标签页：{}", tab.title);
            if !q_lower.is_empty()
                && !label.to_lowercase().contains(&q_lower)
                && !matches_search_query("", &tab.title, &q)
            {
                continue;
            }
            let tid = tab.id.clone();
            items.push((
                label,
                "标签",
                Box::new(move |app, window, cx| app.activate_tab(tid.clone(), window, cx)),
            ));
        }

        // 2. Collect openable objects (tables, views, materialized views), pinning favorites first.
        let mut fav_objects = Vec::new();
        let mut other_objects = Vec::new();
        for objects in self.data.schema_objects.values() {
            for obj in objects {
                let kind_label = match obj.object_type {
                    SchemaObjectType::Table => "数据表",
                    SchemaObjectType::View => "视图",
                    SchemaObjectType::MaterializedView => "物化视图",
                    _ => continue,
                };
                if !matches_search_query(&obj.schema, &obj.name, &q)
                    && !(q.is_empty() || kind_label.contains(&q))
                {
                    continue;
                }
                let is_fav = self.is_favorite(&obj.schema, &obj.name);
                let sch = obj.schema.clone();
                let name = obj.name.clone();
                let label = if is_fav {
                    format!("★ {kind_label}：{sch}.{name}")
                } else {
                    format!("{kind_label}：{sch}.{name}")
                };
                let badge = if is_fav { "收藏" } else { "跳转" };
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
                let label = format!("切换数据库：{db}");
                if q_lower.is_empty()
                    || label.to_lowercase().contains(&q_lower)
                    || matches_search_query("", db, &q)
                {
                    let db_c = db.clone();
                    items.push((
                        label,
                        "切库",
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
                let label = format!("切换 Schema：{sch}");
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
            let label = format!(
                "切换连接：{} ({} · {})",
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
                    "连接",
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
                "新建 SQL 查询标签页 (⌘T)".into(),
                "查询",
                Box::new(|app, window, cx| app.add_sql_tab(window, cx)),
            ));
            if !self.active_driver().uses_json() {
                cmd_items.push((
                    "全局跨表数据搜索 (⌘⇧F)".into(),
                    "搜索",
                    Box::new(|app, window, cx| app.open_global_search_modal(window, cx)),
                ));
                cmd_items.push((
                    "表结构差异对比 (Schema Diff)…".into(),
                    "对比",
                    Box::new(|app, window, cx| app.open_schema_diff_modal(None, window, cx)),
                ));
            }
            if self.active_driver().supports_monitor() {
                cmd_items.push((
                    "打开实时监控".into(),
                    "监控",
                    Box::new(|app, _, cx| app.open_monitor_tab(cx)),
                ));
            }
            if !self.active_driver().uses_json() {
                cmd_items.push((
                    "打开表关系 ER 图 (Schema Visualizer)".into(),
                    "关系图",
                    Box::new(|app, window, cx| {
                        app.open_er_diagram_tab(window, cx);
                    }),
                ));
                cmd_items.push((
                    "整库 / 多表 SQL 备份导出 (.sql)…".into(),
                    "备份",
                    Box::new(|app, window, cx| {
                        app.open_db_dump_modal(super::state::DbDumpMode::Export, window, cx);
                    }),
                ));
                cmd_items.push((
                    "导入执行 .sql 脚本文件…".into(),
                    "导入",
                    Box::new(|app, window, cx| {
                        app.open_db_dump_modal(super::state::DbDumpMode::ImportScript, window, cx);
                    }),
                ));
            }
            if self.active_driver().supports_ddl()
                && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only)
            {
                cmd_items.push((
                    "新建数据表…".into(),
                    "建表",
                    Box::new(|app, window, cx| app.open_create_table_modal(window, cx)),
                ));
                cmd_items.push((
                    "从文件导入为新表 (CSV / JSON / XLSX)…".into(),
                    "导入",
                    Box::new(|app, window, cx| app.open_import_new_table_modal(window, cx)),
                ));
                if self.active_driver().can_switch_database() {
                    cmd_items.push((
                        "新建数据库…".into(),
                        "建库",
                        Box::new(|app, window, cx| app.open_create_database_modal(window, cx)),
                    ));
                }
            }
            cmd_items.push((
                "切换侧栏显示 (⌘B)".into(),
                "布局",
                Box::new(|app, _, cx| app.toggle_sidebar(cx)),
            ));
            cmd_items.push((
                "切换右侧检视器 (⌘J)".into(),
                "布局",
                Box::new(|app, window, cx| app.toggle_inspector(window, cx)),
            ));
            if !self.recently_closed_tabs.is_empty() {
                cmd_items.push((
                    "重新打开最近关闭的标签页 (⌘⇧T)".into(),
                    "标签",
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
                        "导出当前表 / 查询结果…".into(),
                        "导出",
                        Box::new(move |app, _, cx| app.open_export_modal(target, cx)),
                    ));
                }
            }
        }
        cmd_items.push((
            "查看本地 MCP 服务配置".into(),
            "MCP",
            Box::new(|app, _, cx| {
                app.open_mcp_settings(cx);
            }),
        ));
        cmd_items.push((
            "打开偏好设置 (⌘,)".into(),
            "设置",
            Box::new(|app, _, cx| {
                app.data.active_modal = ActiveModal::Settings;
                cx.notify();
            }),
        ));
        cmd_items.push((
            "云端配置同步 (S3 / WebDAV)".into(),
            "同步",
            Box::new(|app, _, cx| {
                app.data.settings_cat = SettingsCategory::Sync;
                app.data.active_modal = ActiveModal::Settings;
                cx.notify();
            }),
        ));
        cmd_items.push((
            "新建数据库连接 (⌘⇧N)…".into(),
            "连接",
            Box::new(|app, window, cx| {
                app.open_new_connection_modal(window, cx);
            }),
        ));
        cmd_items.push((
            "新建独立工作窗口 (⌘N)".into(),
            "窗口",
            Box::new(|app, _, cx| {
                app.open_new_window(None, cx);
            }),
        ));
        cmd_items.push((
            "切换浅色 / 深色 / 跟随系统主题".into(),
            "外观",
            Box::new(|app, window, cx| {
                app.data.settings.theme = match app.data.settings.theme.as_str() {
                    "system" => "light",
                    "light" => "dark",
                    _ => "system",
                }
                .to_string();
                app.sync_component_theme(window, cx);
                save_settings(&app.data.settings);
                app.show_toast(format!("主题已切换：{}", app.data.settings.theme), cx);
            }),
        ));
        if self.data.is_connected {
            cmd_items.push((
                "重新连接当前数据库（重建 SSH 隧道）".into(),
                "视图",
                Box::new(|app, _, cx| app.reconnect_active_connection(cx)),
            ));
            cmd_items.push((
                "断开连接并返回首页".into(),
                "视图",
                Box::new(|app, _, cx| app.disconnect(cx)),
            ));
        }

        items.extend(
            cmd_items
                .into_iter()
                .filter(|(label, _, _)| q_lower.is_empty() || label.to_lowercase().contains(&q_lower)),
        );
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
                    .child(format!("为表 {schema}.{table} 输入新名称：")),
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
                            .child("将执行的 SQL："),
                    )
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(px(6.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .font_family(self.data.settings.font_family.clone())
                            .text_size(t.fs_sm())
                            .text_color(t.text_1)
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
                    .child("取消"),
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
                    .child("确认重命名"),
            )
            .into_any_element();

        self.modal_shell(
            "rename-table-modal",
            460.0,
            format!("重命名表 · {table}"),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    fn modal_create_database(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let name = self.create_db_input.read(cx).value().trim().to_string();
        let preview = if name.is_empty() {
            "-- 请输入数据库名称".to_string()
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
                    .child("新数据库名称"),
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
                dialog_button("create-db-cancel", "取消", false, t).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.data.active_modal = ActiveModal::None;
                        this.focus_handle.focus(window, cx);
                        cx.notify();
                    }),
                ),
            )
            .child(
                dialog_button("create-db-confirm", "创建并切换", true, t).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.confirm_create_database(window, cx);
                    }),
                ),
            )
            .into_any_element();

        self.modal_shell(
            "create-database-modal",
            440.0,
            "新建数据库".into(),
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
                format!("清空表 · {table}"),
                format!("此操作将永久清空表 {schema}.{table} 中的所有数据行且不可撤销。"),
                "确认清空",
            ),
            TableDangerAction::Drop => (
                format!("删除表 · {table}"),
                format!("此操作将永久删除表 {schema}.{table} 及其全部数据与索引，且不可撤销。"),
                "确认删除 (DROP TABLE)",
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
                            .child("将执行的 SQL："),
                    )
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(px(6.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .font_family(self.data.settings.font_family.clone())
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
                    .child("取消"),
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
                                .child("没有匹配的命令或数据表"),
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
                    .child("↑↓ 选择 · ⏎ 执行 · Esc 关闭")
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
                        .child("暂无已保存的连接"),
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
                                .child(label.to_owned()),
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
                                            "在新窗口中连接".to_string(),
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
                                            "复制连接 DSN".to_string(),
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
                                            "克隆连接".to_string(),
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
                                            "编辑连接".to_string(),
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
                                            "删除连接".to_string(),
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
                    .child("断开连接"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(self.import_menu("cm-import-btn", t, cx))
                    .child(
                        dialog_button("cm-new-btn", "新建连接", true, t)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_new_connection_modal(window, cx);
                            })),
                    ),
            )
            .into_any_element();

        self.modal_shell(
            "conn-manager-modal",
            560.0,
            "数据库连接管理".into(),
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
                                .child("已保存"),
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
                                .child("保存"),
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
                    .child("粘贴数据库连接 URI 即可直接建立会话，连接成功后会记录在「最近连接」中，随时可保存。"),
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
                    .child("支持 postgresql://、mysql://、sqlite:///path/to.db、redis://、mongodb://、clickhouse:// 等协议"),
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
                                        .child("最近连接（点击重连，未保存可点击保存）"),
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
                                        .child("清空"),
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
                dialog_button("quick-uri-cancel", "取消", false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.dismiss_active_modal(cx);
                    },
                )),
            )
            .child(
                dialog_button("quick-uri-submit", "立即连接", true, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.connect_quick_uri(cx);
                    },
                )),
            )
            .into_any_element();

        self.modal_shell(
            "quick-uri-modal",
            520.0,
            "URI 快速直连".into(),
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
            format!("重命名分组 · {old}")
        } else {
            "新建连接分组".to_string()
        };
        let confirm_label = if renaming.is_some() {
            "保存名称"
        } else {
            "创建分组"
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
                    .child("分组名称"),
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
                        "该分组内的所有连接都会自动更新为新分组名称。"
                    } else {
                        "可在首页左侧栏切换分组，或在连接卡片菜单中随时移动所属分组。"
                    }),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                dialog_button("group-modal-cancel", "取消", false, t).on_click(cx.listener(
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
            list = list.child(div().py(px(16.0)).text_color(t.text_2).child("没有匹配的数据库"));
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
                    div().text_size(t.fs_sm()).font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_2).child(title)
                ))
                .child(div().grid().grid_cols(2).gap(px(6.0)).children(drivers.into_iter().map(|drv| {
                        let name = drv.display_name();
                        div()
                            .id(name)
                            .role(gpui::Role::Button)
                            .aria_label(name)
                            .when(recent, |d| d.aria_description("最近选择"))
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
                                    .child("最近选择"),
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

        self.modal_shell("new-conn-step1", 560.0, "选择数据库类型".into(), body, None, t, cx)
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
                })).child("更改数据库类型…")))
            .child(field_box(
                if nc.driver.uses_uri_form() && !nc.driver.is_file_based() { "连接 URI" } else { "快捷粘贴连接 URI（可选）" },
                Input::new(&ni.uri).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
            ))
            .when(nc.driver.uses_uri_form(), |d| d.child(div().text_size(t.fs_sm()).text_color(t.text_2).child(nc.driver.uri_placeholder())))
            .child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(10.0))
                    .child(field_box(
                        "连接名称",
                        Input::new(&ni.name).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(field_box(
                        "环境标签（自定义）",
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
                        "所属分组（可选）",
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
                                        .child("未分组")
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
                            .child("连接主色（应用于首页图标与工作台主题色）"),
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
                "数据库文件",
                div().flex().items_center().gap(px(8.0))
                    .child(div().flex_1().min_w_0().child(Input::new(&ni.path)
                        .appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md())))
                    .child(div().id("choose-sqlite-file").cursor_pointer().text_color(t.accent)
                        .on_click(cx.listener(|_, _, _, cx| {
                            let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                                files: true, directories: false, multiple: false, prompt: Some("选择数据库文件".into()),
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
                        })).child("选择文件…"))
                    .into_any_element(),
            )))
            .when(!nc.driver.is_file_based() && !nc.driver.uses_uri_form(), |d| d.child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(10.0))
                    .child(field_box(
                        "主机地址",
                        Input::new(&ni.host).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(field_box(
                        "端口",
                        Input::new(&ni.port).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(field_box(
                        "数据库名",
                        Input::new(&ni.db).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(field_box(
                        "用户名",
                        Input::new(&ni.user).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(field_box(
                        "密码",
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
                                    .child("SSL 模式"),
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
                                                .child("SSH 跳板机转发 (SSH Tunnel)"),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_3)
                                                .child("通过 Bastion 跳板机加密转发内网数据库端口"),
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
                                                        .child("从 ~/.ssh/config 快速导入"),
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
                                                        .child(format!(
                                                            "选择 Host（{host_count} 个） ▾"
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
                                                                                        format!("已导入 SSH Host: {}", entry.alias),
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
                                                    .child("认证方式"),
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
                                                            .child("私钥认证"),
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
                                                            .child("密码认证"),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .grid()
                                            .grid_cols(2)
                                            .gap(px(10.0))
                                            .child(field_box(
                                                "跳板机地址 (SSH Host)",
                                                Input::new(&ni.ssh_host)
                                                    .appearance(false)
                                                    .px_0()
                                                    .py_0()
                                                    .h(t.control_h())
                                                    .text_size(t.fs_md())
                                                    .into_any_element(),
                                            ))
                                            .child(field_box(
                                                "SSH 端口",
                                                Input::new(&ni.ssh_port)
                                                    .appearance(false)
                                                    .px_0()
                                                    .py_0()
                                                    .h(t.control_h())
                                                    .text_size(t.fs_md())
                                                    .into_any_element(),
                                            ))
                                            .child(field_box(
                                                "SSH 用户名",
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
                                                    "私钥路径",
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
                                                                            prompt: Some("选择 SSH 私钥文件".into()),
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
                                                                .child("选择…"),
                                                        )
                                                        .into_any_element(),
                                                ))
                                            })
                                            .when(!is_agent_auth, |g| {
                                                g.child(field_box(
                                                    if is_pwd_auth {
                                                        "SSH 密码"
                                                    } else {
                                                        "私钥口令（可选）"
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
                                                format!("已检测到 SSH Agent：{}", p.display()),
                                            ),
                                            None => (
                                                t.amber,
                                                "未检测到 SSH_AUTH_SOCK 或 1Password Agent，请先启动本地 ssh-agent".into(),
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
                            .child("只读安全锁（禁止写入与 DDL 变更）"),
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
                            .child("允许 MCP 服务访问此连接"),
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
                .child("取消")
                .into_any_element()
        } else {
            div()
                .id("nc-back-step1")
                .role(gpui::Role::Button)
                .aria_label("返回选择类型")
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
                .child("返回选择类型")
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
                            .child("测试连接"),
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
                            .child("保存"),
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
                            .child("保存并连接"),
                    ),
            )
            .into_any_element();

        self.modal_shell(
            "new-conn-step2",
            600.0,
            if is_editing {
                format!("编辑 {} 连接", nc.driver.display_name())
            } else {
                format!("新建 {} 连接", nc.driver.display_name())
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
                            .child(format!("显示 {visible_count} / {total_count} 列")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(action_pill("col-vis-all", "全选").on_click(cx.listener(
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
                            .child(action_pill("col-vis-invert", "反选").on_click(cx.listener(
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
                            .child(action_pill("col-vis-none", "隐藏").on_click(cx.listener(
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
                                .child("没有匹配的列"),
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
                                .flex_shrink_0()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(t.surface_2)
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child(c.data_type.clone()),
                        )
                    })),
            )
            .into_any_element();

        self.modal_shell("cols-modal", 400.0, "列显示配置".into(), body, None, t, cx)
    }

    fn modal_confirm_dangerous_sql(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(pending) = self.data.pending_dangerous_sql.as_ref() else {
            return div().into_any_element();
        };
        let title = if pending.is_prod {
            "生产环境高危 SQL 执行确认"
        } else {
            "高危 SQL 执行确认"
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
                                format!(
                                    "当前连接「{}」为生产环境（库：{}），检测到破坏性语句：",
                                    pending.conn_name, pending.database
                                )
                            } else {
                                format!(
                                    "即将在「{}」（库：{}）执行可能造成数据丢失的语句：",
                                    pending.conn_name, pending.database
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
                            .child("待执行语句预览"),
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
                            .text_size(t.fs_xs())
                            .text_color(t.text_1)
                            .child(sql_preview),
                    ),
            )
            .child(
                div()
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child("提示：该保护由「安全模式」控制，可在底部状态栏或偏好设置中切换。"),
            )
            .into_any_element();

        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(
                dialog_button("danger-sql-cancel", "取消", false, t).on_click(cx.listener(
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
                    .child("仍要执行"),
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
                        .child("⚠ 安全模式：当前连接为生产环境，请仔细核对事务 SQL。"),
                )
            })
            .child(
                div()
                    .p(px(12.0))
                    .rounded(px(6.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .text_size(t.fs_sm())
                    .child(sql_text),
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
                    .bg(t.green)
                    .text_color(gpui::rgb(0x06281e))
                    .text_size(t.fs_md())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.commit_staged_changes(cx);
                    }))
                    .child("确认执行 COMMIT"),
            )
            .into_any_element();

        self.modal_shell(
            "preview-sql-modal",
            580.0,
            "预览事务 SQL".into(),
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
                    .child(format!("在数据库 {} 中新建集合：", self.data.current_db)),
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
                dialog_button("cancel-mongo-coll", "取消", false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        cx.notify();
                    },
                )),
            )
            .child(
                dialog_button("confirm-mongo-coll", "创建集合", true, t).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.confirm_create_mongo_collection(window, cx);
                    },
                )),
            )
            .into_any_element();

        self.modal_shell(
            "create-mongo-coll-modal",
            440.0,
            "新建 MongoDB 集合".into(),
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
                        .child("⚠ 当前为生产环境连接，删除集合操作不可恢复！"),
                )
            })
            .child(
                div()
                    .text_size(t.fs_md())
                    .text_color(t.text_1)
                    .child(format!(
                        "确定永久删除数据库「{}」中的 MongoDB 集合「{}」及其全部文档和索引吗？",
                        self.data.current_db, collection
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
                dialog_button("cancel-drop-mongo-coll", "取消", false, t).on_click(cx.listener(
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
                    .child("确认删除集合"),
            )
            .into_any_element();

        self.modal_shell(
            "confirm-drop-mongo-coll-modal",
            460.0,
            format!("删除集合 · {collection}"),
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
                    .child("检测到查询参数占位符，请填写绑定值（数值和 NULL 默认自动识别，勾选「原样」可传入原始 SQL 片段如 IN 列表）"),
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
                                    .child("原样 SQL"),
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
                            .child("最终执行预览"),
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
                            .text_size(t.fs_sm())
                            .text_color(t.text_1)
                            .child(preview_sql),
                    ),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(
                dialog_button("sql-param-cancel", "取消", false, t).on_click(cx.listener(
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
                        "生成执行计划 (⏎)"
                    } else {
                        "执行查询 (⏎)"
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
                "填写 EXPLAIN 查询参数".into()
            } else {
                "填写 SQL 查询参数".into()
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
                                    this.show_toast("请输入片段名称并确保编辑区有 SQL", cx);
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
                                this.show_toast(format!("已保存片段：{name}"), cx);
                            }))
                            .child("保存当前 SQL"),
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
                                .child("没有匹配的代码片段"),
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
                                        this.show_toast(format!("已追加片段：{name_insert}"), cx);
                                    }))
                                    .child("追加"),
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
                                        this.show_toast(format!("已替换编辑区：{name_replace}"), cx);
                                    }))
                                    .child("替换"),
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
                                            this.show_toast("当前编辑区为空，无法覆盖片段", cx);
                                            return;
                                        }
                                        if let Some(snip) =
                                            this.data.snippets.iter_mut().find(|x| x.id == id_update)
                                        {
                                            snip.sql = cur_sql.into();
                                            save_snippets(&this.data.snippets);
                                            this.show_toast(
                                                format!("已用当前 SQL 更新片段：{name_update}"),
                                                cx,
                                            );
                                        }
                                    }))
                                    .child("覆盖"),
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
            "管理 SQL 代码片段".into(),
            body,
            None,
            t,
            cx,
        )
    }

    fn modal_settings(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let cat = self.data.settings_cat;
        let s = &self.data.settings;

        let nav_items: [(SettingsCategory, u32, u32, &'static str, &'static str); 9] = [
            (SettingsCategory::General, 0x4da3ff, 0x0a7aff, "paint", "常规与外观"),
            (SettingsCategory::Grid, 0x7c83ff, 0x5856d6, "table", "数据网格与格式"),
            (SettingsCategory::Editor, 0xc084fc, 0x9333ea, "code", "SQL 编辑器"),
            (SettingsCategory::Safety, 0x4ade80, 0x16a34a, "shield-check", "安全与查询"),
            (SettingsCategory::Keys, 0xfb923c, 0xea580c, "keyboard", "快捷键"),
            (SettingsCategory::Mcp, 0x2dd4bf, 0x0d9488, "plug", "MCP 服务"),
            (SettingsCategory::Sync, 0x38bdf8, 0x0284c7, "cloud", "云端同步"),
            (SettingsCategory::Updates, 0x60a5fa, 0x2563eb, "download", "软件更新"),
            (SettingsCategory::Advanced, 0x94a3b8, 0x475569, "sliders", "高级与配置"),
        ];

        let row = |label: &'static str, desc: &'static str, ctrl: AnyElement| {
            div()
                .px(px(14.0))
                .py(px(11.0))
                .border_b_1()
                .border_color(t.border)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(t.fs_md())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child(label),
                        )
                        .child(div().text_size(t.fs_sm()).text_color(t.text_3).child(desc)),
                )
                .child(ctrl)
        };

        let pane_body: AnyElement = match cat {
            SettingsCategory::General => div()
                .rounded(px(9.0))
                .bg(t.surface_1)
                .border_1()
                .border_color(t.border)
                .child(row(
                    "界面主题",
                    "默认跟随系统，可手动指定浅色或深色",
                    self.select_dropdown(
                        "set-theme",
                        match s.theme.as_str() {
                            "light" => "浅色",
                            "dark" => "深色",
                            _ => "跟随系统",
                        }
                        .into(),
                        false,
                        vec![
                            (
                                "跟随系统",
                                s.theme == "system" || (s.theme != "light" && s.theme != "dark"),
                                Box::new(cx.listener(|this, _, window, cx| {
                                    this.data.settings.theme = "system".into();
                                    this.data.open_dropdown = None;
                                    this.sync_component_theme(window, cx);
                                    save_settings(&this.data.settings);
                                    this.maybe_auto_push_sync(cx);
                                    cx.notify();
                                })),
                            ),
                            (
                                "浅色",
                                s.theme == "light",
                                Box::new(cx.listener(|this, _, window, cx| {
                                    this.data.settings.theme = "light".into();
                                    this.data.open_dropdown = None;
                                    this.sync_component_theme(window, cx);
                                    save_settings(&this.data.settings);
                                    this.maybe_auto_push_sync(cx);
                                    cx.notify();
                                })),
                            ),
                            (
                                "深色",
                                s.theme == "dark",
                                Box::new(cx.listener(|this, _, window, cx| {
                                    this.data.settings.theme = "dark".into();
                                    this.data.open_dropdown = None;
                                    this.sync_component_theme(window, cx);
                                    save_settings(&this.data.settings);
                                    this.maybe_auto_push_sync(cx);
                                    cx.notify();
                                })),
                            ),
                        ],
                        t,
                        cx,
                    ),
                ))
                .child(row(
                    "macOS 毛玻璃透明效果",
                    "开启窗口与侧边栏毛玻璃半透明质感",
                    self.toggle_pill(
                        "set-vibrancy",
                        s.vibrancy,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.data.settings.vibrancy = !this.data.settings.vibrancy;
                            save_settings(&this.data.settings);
                                    this.maybe_auto_push_sync(cx);
                            cx.notify();
                        }),
                    ),
                ))
                .child(row(
                    "表格行高密度",
                    "控制数据网格的行高紧凑度",
                    self.select_dropdown(
                        "set-density",
                        match s.row_density.as_str() {
                            "compact" => "紧凑",
                            "spacious" => "宽松",
                            _ => "舒适",
                        }
                        .into(),
                        false,
                        vec![
                            (
                                "紧凑",
                                s.row_density == "compact",
                                Box::new(cx.listener(|this, _, _, cx| {
                                    this.data.settings.row_density = "compact".into();
                                    this.data.open_dropdown = None;
                                    save_settings(&this.data.settings);
                                    this.maybe_auto_push_sync(cx);
                                    cx.notify();
                                })),
                            ),
                            (
                                "舒适",
                                s.row_density != "compact" && s.row_density != "spacious",
                                Box::new(cx.listener(|this, _, _, cx| {
                                    this.data.settings.row_density = "comfortable".into();
                                    this.data.open_dropdown = None;
                                    save_settings(&this.data.settings);
                                    this.maybe_auto_push_sync(cx);
                                    cx.notify();
                                })),
                            ),
                            (
                                "宽松",
                                s.row_density == "spacious",
                                Box::new(cx.listener(|this, _, _, cx| {
                                    this.data.settings.row_density = "spacious".into();
                                    this.data.open_dropdown = None;
                                    save_settings(&this.data.settings);
                                    this.maybe_auto_push_sync(cx);
                                    cx.notify();
                                })),
                            ),
                        ],
                        t,
                        cx,
                    ),
                ))
                .child(row(
                    "全局字号",
                    "统一调整侧边栏、输入框、表格、右侧检视器与编辑器字号 (11px – 16px)",
                    self.select_dropdown(
                        "set-global-fs",
                        format!("{} px", s.font_size),
                        false,
                        [11u16, 12, 13, 14, 15, 16]
                            .into_iter()
                            .map(|sz| {
                                let label: &'static str = match sz {
                                    11 => "11 px",
                                    12 => "12 px",
                                    13 => "13 px",
                                    14 => "14 px",
                                    15 => "15 px",
                                    _ => "16 px",
                                };
                                (
                                    label,
                                    s.font_size == sz,
                                    Box::new(cx.listener(move |this, _, window, cx| {
                                        this.data.settings.set_global_font_size(sz);
                                        this.data.open_dropdown = None;
                                        this.sync_component_theme(window, cx);
                                        save_settings(&this.data.settings);
                                        this.maybe_auto_push_sync(cx);
                                        cx.notify();
                                    })) as Box<dyn Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App)>,
                                )
                            })
                            .collect(),
                        t,
                        cx,
                    ),
                ))
                .into_any_element(),

            SettingsCategory::Grid => div()
                .rounded(px(9.0))
                .bg(t.surface_1)
                .border_1()
                .border_color(t.border)
                .child(row(
                    "默认分页 LIMIT",
                    "打开表时默认拉取的行数",
                    self.select_dropdown(
                        "set-limit",
                        format!("{} 行", s.default_limit),
                        false,
                        [(50usize, "50 行"), (100, "100 行"), (500, "500 行"), (1000, "1000 行")]
                            .into_iter()
                            .map(|(lim, label)| {
                                (
                                    label,
                                    s.default_limit == lim,
                                    Box::new(cx.listener(move |this, _, _, cx| {
                                        this.data.settings.default_limit = lim;
                                        this.data.open_dropdown = None;
                                        save_settings(&this.data.settings);
                                    this.maybe_auto_push_sync(cx);
                                        cx.notify();
                                    })) as Box<dyn Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App)>,
                                )
                            })
                            .collect(),
                        t,
                        cx,
                    ),
                ))
                .child(row(
                    "NULL 空值显示",
                    "单元格为空值时的占位文案",
                    self.select_dropdown(
                        "set-null-lbl",
                        s.null_label.clone(),
                        false,
                        ["NULL", "∅", "(null)"]
                            .into_iter()
                            .map(|lbl| {
                                (
                                    lbl,
                                    s.null_label == lbl,
                                    Box::new(cx.listener(move |this, _, _, cx| {
                                        this.data.settings.null_label = lbl.into();
                                        this.data.open_dropdown = None;
                                        save_settings(&this.data.settings);
                                    this.maybe_auto_push_sync(cx);
                                        cx.notify();
                                    })) as Box<dyn Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App)>,
                                )
                            })
                            .collect(),
                        t,
                        cx,
                    ),
                ))
                .child(row(
                    "数值千分位逗号",
                    "为 int4 / int8 数值列启用千分位逗号",
                    self.toggle_pill(
                        "set-thousand",
                        s.thousand_sep,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.data.settings.thousand_sep = !this.data.settings.thousand_sep;
                            save_settings(&this.data.settings);
                                    this.maybe_auto_push_sync(cx);
                            cx.notify();
                        }),
                    ),
                ))
                .child(row(
                    "外键快捷跳转",
                    "在外键列显示跳转图标，支持一键定位关联表",
                    self.toggle_pill(
                        "set-fk-jump",
                        s.show_fk_jump,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.data.settings.show_fk_jump = !this.data.settings.show_fk_jump;
                            save_settings(&this.data.settings);
                                    this.maybe_auto_push_sync(cx);
                            cx.notify();
                        }),
                    ),
                ))
                .into_any_element(),

            SettingsCategory::Editor => div()
                .rounded(px(9.0))
                .bg(t.surface_1)
                .border_1()
                .border_color(t.border)
                .overflow_hidden()
                .child(row(
                    "显示行号",
                    "在 SQL 编辑器左侧显示行号槽",
                    self.toggle_pill(
                        "set-line-nums",
                        s.show_line_numbers,
                        t,
                        cx.listener(|this, _, window, cx| {
                            this.data.settings.show_line_numbers =
                                !this.data.settings.show_line_numbers;
                            this.sync_all_editor_line_numbers(window, cx);
                            save_settings(&this.data.settings);
                            this.maybe_auto_push_sync(cx);
                            cx.notify();
                        }),
                    ),
                ))
                .child(row(
                    "关键字自动大写",
                    "格式化时自动将 SELECT / WHERE 转为大写",
                    self.toggle_pill(
                        "set-upper",
                        s.auto_uppercase,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.data.settings.auto_uppercase = !this.data.settings.auto_uppercase;
                            save_settings(&this.data.settings);
                                    this.maybe_auto_push_sync(cx);
                            cx.notify();
                        }),
                    ),
                ))
                .child(row(
                    "默认执行范围",
                    "无选中文本时按 ⌘⏎ 执行光标所在语句还是全部语句",
                    self.select_dropdown(
                        "set-run-behavior",
                        if s.run_behavior == "all" {
                            "全部语句".to_string()
                        } else {
                            "光标所在语句".to_string()
                        },
                        false,
                        [
                            ("statement", "光标所在语句"),
                            ("all", "全部语句"),
                        ]
                        .into_iter()
                        .map(|(val, label)| {
                            (
                                label,
                                s.run_behavior == val,
                                Box::new(cx.listener(move |this, _, _, cx| {
                                    this.data.settings.run_behavior = val.to_string();
                                    this.data.open_dropdown = None;
                                    save_settings(&this.data.settings);
                                    this.maybe_auto_push_sync(cx);
                                    cx.notify();
                                })) as Box<dyn Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App)>,
                            )
                        })
                        .collect(),
                        t,
                        cx,
                    ),
                ))
                .into_any_element(),

            SettingsCategory::Safety => div()
                .rounded(px(9.0))
                .bg(t.surface_1)
                .border_1()
                .border_color(t.border)
                .overflow_hidden()
                .child(row(
                    "安全模式（暂存修改）",
                    "默认将表格增删改写入暂存区，手动提交后生效",
                    self.toggle_pill(
                        "set-safe-mode",
                        s.safe_mode,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.data.settings.safe_mode = !this.data.settings.safe_mode;
                            save_settings(&this.data.settings);
                                    this.maybe_auto_push_sync(cx);
                            cx.notify();
                        }),
                    ),
                ))
                .child(row(
                    "SQL 查询超时",
                    "超过指定时间后自动中止 SQL 工作台查询",
                    self.select_dropdown(
                        "set-query-timeout",
                        if s.query_timeout_secs == 0 {
                            "不限时".to_string()
                        } else {
                            format!("{} 秒", s.query_timeout_secs)
                        },
                        false,
                        [
                            (10_u64, "10 秒"),
                            (30_u64, "30 秒"),
                            (60_u64, "60 秒"),
                            (120_u64, "120 秒"),
                            (0_u64, "不限时"),
                        ]
                        .into_iter()
                        .map(|(secs, label)| {
                            (
                                label,
                                s.query_timeout_secs == secs,
                                Box::new(cx.listener(move |this, _, _, cx| {
                                    this.data.settings.query_timeout_secs = secs;
                                    this.data.open_dropdown = None;
                                    save_settings(&this.data.settings);
                                    this.maybe_auto_push_sync(cx);
                                    cx.notify();
                                })) as Box<dyn Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App)>,
                            )
                        })
                        .collect(),
                        t,
                        cx,
                    ),
                ))
                .into_any_element(),

            SettingsCategory::Keys => div()
                .rounded(px(9.0))
                .bg(t.surface_1)
                .border_1()
                .border_color(t.border)
                .overflow_hidden()
                .children([
                    ("全局命令面板（搜表 / 切库 / 切连接 / 命令）", "⌘ K"),
                    ("全局跨表数据搜索", "⌘ ⇧ F"),
                    ("在当前数据表结果中查找", "⌘ F"),
                    ("新建 SQL 标签页", "⌘ T"),
                    ("关闭当前标签页 / 重新打开关闭的标签页", "⌘ W / ⌘ ⇧ T"),
                    ("切换第 1–9 个标签页 / 前后切换标签页", "⌘ 1–9 / ⌘ ⇧ [ ]"),
                    ("运行 SQL 查询 / 停止运行", "⌘ ⏎ / ⌘ ."),
                    ("查看执行计划 (EXPLAIN) / 格式化 SQL", "⌘ ⇧ E / ⌘ ⇧ L"),
                    ("打开 / 保存 SQL 文件", "⌘ O / ⌘ S"),
                    ("刷新当前数据 / 监控 / ER 图", "⌘ R"),
                    ("网格内联编辑单元格 / 快速预览检视器", "Enter / Space"),
                    ("切换侧栏 / 切换右侧检视器", "⌘ B / ⌘ J"),
                    ("新建独立窗口 / 新建连接", "⌘ N / ⌘ ⇧ N"),
                    ("打开偏好设置", "⌘ ,"),
                    ("关闭弹窗或取消编辑", "Esc"),
                ].into_iter().map(|(name, k)| {
                    div()
                        .px(px(14.0))
                        .py(px(9.0))
                        .border_b_1()
                        .border_color(t.border)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(t.fs_md()).child(name))
                        .child(
                            div()
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .bg(t.surface_2)
                                .border_1()
                                .border_color(t.border)
                                .text_size(t.fs_sm())
                                .child(k),
                        )
                }))
                .into_any_element(),

            SettingsCategory::Mcp => self.render_mcp_settings(t, cx),

            SettingsCategory::Updates => div()
                .rounded(px(9.0))
                .bg(t.surface_1)
                .border_1()
                .border_color(t.border)
                .child(self.render_update_status(t, cx))
                .child(row(
                    "启动时自动检查更新",
                    "发现新版本时在标题栏提示",
                    self.toggle_pill(
                        "set-auto-check-updates", s.auto_check_updates, t,
                        cx.listener(|this, _, _, cx| {
                            this.data.settings.auto_check_updates = !this.data.settings.auto_check_updates;
                            save_settings(&this.data.settings);
                            this.maybe_auto_push_sync(cx);
                            cx.notify();
                        }),
                    ),
                ))
                .into_any_element(),

            SettingsCategory::Sync => {
                let sync = &self.data.sync_config;
                let busy = self.data.sync_busy;
                let conn_count = self.data.connections.len();
                let Some(si) = self.sync_inputs.as_ref() else {
                    return div().into_any_element();
                };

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
                                .rounded(px(6.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border)
                                .px(px(8.0))
                                .py(px(1.0))
                                .child(input_el),
                        )
                };

                let provider_form: AnyElement = match sync.provider {
                    SyncProvider::S3 => div()
                        .rounded(px(9.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border)
                        .p(px(14.0))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(t.fs_sm())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.text_2)
                                .child("S3 兼容存储配置（支持 AWS S3 / Cloudflare R2 / MinIO / 阿里云 OSS / 腾讯云 COS）"),
                        )
                        .child(
                            div()
                                .grid()
                                .grid_cols(2)
                                .gap(px(10.0))
                                .child(field_box(
                                    "Endpoint 地址",
                                    Input::new(&si.s3_endpoint)
                                        .appearance(false)
                                        .px_0()
                                        .py_0()
                                        .h(t.control_h())
                                        .text_size(t.fs_md())
                                        .into_any_element(),
                                ))
                                .child(field_box(
                                    "Region 区域",
                                    Input::new(&si.s3_region)
                                        .appearance(false)
                                        .px_0()
                                        .py_0()
                                        .h(t.control_h())
                                        .text_size(t.fs_md())
                                        .into_any_element(),
                                ))
                                .child(field_box(
                                    "Bucket 存储桶",
                                    Input::new(&si.s3_bucket)
                                        .appearance(false)
                                        .px_0()
                                        .py_0()
                                        .h(t.control_h())
                                        .text_size(t.fs_md())
                                        .into_any_element(),
                                ))
                                .child(field_box(
                                    "远端对象路径 (Object Key)",
                                    Input::new(&si.s3_key)
                                        .appearance(false)
                                        .px_0()
                                        .py_0()
                                        .h(t.control_h())
                                        .text_size(t.fs_md())
                                        .into_any_element(),
                                ))
                                .child(field_box(
                                    "Access Key ID",
                                    Input::new(&si.s3_ak)
                                        .appearance(false)
                                        .px_0()
                                        .py_0()
                                        .h(t.control_h())
                                        .text_size(t.fs_md())
                                        .into_any_element(),
                                ))
                                .child(field_box(
                                    "Secret Access Key",
                                    Input::new(&si.s3_sk)
                                        .appearance(false)
                                        .px_0()
                                        .py_0()
                                        .h(t.control_h())
                                        .text_size(t.fs_md())
                                        .into_any_element(),
                                )),
                        )
                        .child(field_box(
                            "Session Token（可选，临时凭证使用）",
                            Input::new(&si.s3_token)
                                .appearance(false)
                                .px_0()
                                .py_0()
                                .h(t.control_h())
                                .text_size(t.fs_md())
                                .into_any_element(),
                        ))
                        .child(
                            div()
                                .pt(px(4.0))
                                .border_t_1()
                                .border_color(t.border)
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(t.fs_md())
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .child("Path-Style 路径风格访问"),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_3)
                                                .child("MinIO / R2 / 自建 S3 推荐开启；OSS 等可按需关闭"),
                                        ),
                                )
                                .child(self.toggle_pill(
                                    "set-sync-path-style",
                                    sync.s3.path_style,
                                    t,
                                    cx.listener(|this, _, _, cx| {
                                        this.data.sync_config.s3.path_style =
                                            !this.data.sync_config.s3.path_style;
                                        save_sync_config(&this.data.sync_config);
                                        cx.notify();
                                    }),
                                )),
                        )
                        .into_any_element(),

                    SyncProvider::WebDav => div()
                        .rounded(px(9.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border)
                        .p(px(14.0))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(t.fs_sm())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.text_2)
                                .child("WebDAV 配置（支持坚果云 / Nextcloud / ownCloud / 群晖 NAS / Alist）"),
                        )
                        .child(field_box(
                            "WebDAV 服务地址 (Endpoint URL)",
                            Input::new(&si.dav_endpoint)
                                .appearance(false)
                                .px_0()
                                .py_0()
                                .h(t.control_h())
                                .text_size(t.fs_md())
                                .into_any_element(),
                        ))
                        .child(
                            div()
                                .grid()
                                .grid_cols(2)
                                .gap(px(10.0))
                                .child(field_box(
                                    "用户名",
                                    Input::new(&si.dav_user)
                                        .appearance(false)
                                        .px_0()
                                        .py_0()
                                        .h(t.control_h())
                                        .text_size(t.fs_md())
                                        .into_any_element(),
                                ))
                                .child(field_box(
                                    "密码 / 应用专用密码",
                                    Input::new(&si.dav_pass)
                                        .appearance(false)
                                        .px_0()
                                        .py_0()
                                        .h(t.control_h())
                                        .text_size(t.fs_md())
                                        .into_any_element(),
                                )),
                        )
                        .child(field_box(
                            "远端文件路径（自动创建父目录）",
                            Input::new(&si.dav_path)
                                .appearance(false)
                                .px_0()
                                .py_0()
                                .h(t.control_h())
                                .text_size(t.fs_md())
                                .into_any_element(),
                        ))
                        .into_any_element(),
                };

                let status_text = self
                    .data
                    .sync_status_msg
                    .clone()
                    .unwrap_or_else(|| {
                        format!(
                            "当前本地共 {conn_count} 个主机连接 · 同步文件保存于远端配置快照"
                        )
                    });

                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    // Enable + Provider selector
                    .child(
                        div()
                            .rounded(px(9.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .overflow_hidden()
                            .child(row(
                                "启用云端配置同步",
                                "跨设备同步全部主机连接配置（含凭证/SSH 配置）与全部应用偏好设置",
                                self.toggle_pill(
                                    "set-sync-enabled",
                                    sync.enabled,
                                    t,
                                    cx.listener(|this, _, _, cx| {
                                        this.data.sync_config.enabled =
                                            !this.data.sync_config.enabled;
                                        save_sync_config(&this.data.sync_config);
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(10.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .child("存储后端协议"),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .children(
                                                [SyncProvider::S3, SyncProvider::WebDav]
                                                    .into_iter()
                                                    .enumerate()
                                                    .map(|(i, prov)| {
                                                        let active = sync.provider == prov;
                                                        div()
                                                            .id(("sync-prov-pill", i))
                                                            .h(px(28.0))
                                                            .px(px(12.0))
                                                            .rounded(px(6.0))
                                                            .bg(if active {
                                                                t.accent_soft
                                                            } else {
                                                                t.panel_bg
                                                            })
                                                            .border_1()
                                                            .border_color(if active {
                                                                t.accent
                                                            } else {
                                                                t.border
                                                            })
                                                            .text_size(t.fs_md())
                                                            .font_weight(if active {
                                                                gpui::FontWeight::SEMIBOLD
                                                            } else {
                                                                gpui::FontWeight::NORMAL
                                                            })
                                                            .text_color(if active {
                                                                t.accent
                                                            } else {
                                                                t.text_2
                                                            })
                                                            .flex()
                                                            .items_center()
                                                            .cursor_pointer()
                                                            .hover(|s| s.border_color(t.accent))
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.data.sync_config.provider =
                                                                        prov;
                                                                    save_sync_config(
                                                                        &this.data.sync_config,
                                                                    );
                                                                    cx.notify();
                                                                },
                                                            ))
                                                            .child(prov.display_name())
                                                    }),
                                            ),
                                    ),
                            ),
                    )
                    // Provider-specific form
                    .child(provider_form)
                    // Sync strategy & automation toggles
                    .child(
                        div()
                            .rounded(px(9.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .child(row(
                                "拉取冲突策略",
                                "从云端拉取时对主机连接列表的处理方式",
                                self.select_dropdown(
                                    "set-sync-strategy",
                                    sync.pull_strategy.display_name().into(),
                                    false,
                                    vec![
                                        (
                                            "合并主机（保留本地独有）",
                                            sync.pull_strategy == SyncPullStrategy::Merge,
                                            Box::new(cx.listener(|this, _, _, cx| {
                                                this.data.sync_config.pull_strategy =
                                                    SyncPullStrategy::Merge;
                                                this.data.open_dropdown = None;
                                                save_sync_config(&this.data.sync_config);
                                                cx.notify();
                                            })),
                                        ),
                                        (
                                            "完全覆盖本地",
                                            sync.pull_strategy == SyncPullStrategy::Overwrite,
                                            Box::new(cx.listener(|this, _, _, cx| {
                                                this.data.sync_config.pull_strategy =
                                                    SyncPullStrategy::Overwrite;
                                                this.data.open_dropdown = None;
                                                save_sync_config(&this.data.sync_config);
                                                cx.notify();
                                            })),
                                        ),
                                    ],
                                    t,
                                    cx,
                                ),
                            ))
                            .child(row(
                                "同步 SQL 片段与收藏表",
                                "除主机连接与设置外，同时同步已保存的 SQL 片段与收藏表",
                                self.toggle_pill(
                                    "set-sync-extras",
                                    sync.sync_snippets && sync.sync_favorites,
                                    t,
                                    cx.listener(|this, _, _, cx| {
                                        let next = !(this.data.sync_config.sync_snippets
                                            && this.data.sync_config.sync_favorites);
                                        this.data.sync_config.sync_snippets = next;
                                        this.data.sync_config.sync_favorites = next;
                                        save_sync_config(&this.data.sync_config);
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(row(
                                "启动时自动拉取配置",
                                "打开 VeloDB 时自动从云端同步最新主机配置与设置",
                                self.toggle_pill(
                                    "set-sync-auto-startup",
                                    sync.auto_sync_on_startup,
                                    t,
                                    cx.listener(|this, _, _, cx| {
                                        this.data.sync_config.auto_sync_on_startup =
                                            !this.data.sync_config.auto_sync_on_startup;
                                        save_sync_config(&this.data.sync_config);
                                        cx.notify();
                                    }),
                                ),
                            ))
                            .child(row(
                                "变更时自动上传",
                                "新增/修改主机连接或调整设置后自动静默上传至云端",
                                self.toggle_pill(
                                    "set-sync-auto-push",
                                    sync.auto_push_on_change,
                                    t,
                                    cx.listener(|this, _, _, cx| {
                                        this.data.sync_config.auto_push_on_change =
                                            !this.data.sync_config.auto_push_on_change;
                                        save_sync_config(&this.data.sync_config);
                                        cx.notify();
                                    }),
                                ),
                            )),
                    )
                    // Status bar & action buttons
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(9.0))
                            .rounded(px(8.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .text_size(t.fs_sm())
                            .text_color(t.text_2)
                            .child(status_text),
                    )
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
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("sync-save-btn")
                                            .h(px(30.0))
                                            .px(px(12.0))
                                            .rounded(px(6.0))
                                            .bg(t.surface_2)
                                            .border_1()
                                            .border_color(t.border)
                                            .text_size(t.fs_md())
                                            .text_color(t.text_1)
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.surface_3))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.save_sync_settings_from_inputs(cx);
                                            }))
                                            .child("保存配置"),
                                    )
                                    .child(
                                        div()
                                            .id("sync-test-btn")
                                            .h(px(30.0))
                                            .px(px(12.0))
                                            .rounded(px(6.0))
                                            .bg(t.surface_2)
                                            .border_1()
                                            .border_color(t.border)
                                            .text_size(t.fs_md())
                                            .text_color(t.text_1)
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.surface_3))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.test_sync_connection_action(cx);
                                            }))
                                            .child(if busy { "处理中…" } else { "测试连接" }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("sync-pull-btn")
                                            .h(px(30.0))
                                            .px(px(12.0))
                                            .rounded(px(6.0))
                                            .bg(t.surface_2)
                                            .border_1()
                                            .border_color(t.border_strong)
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.surface_3))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.pull_sync_now(false, cx);
                                            }))
                                            .child(hgi("download", 13.0, t.text_1))
                                            .child("从云端拉取"),
                                    )
                                    .child(
                                        div()
                                            .id("sync-push-btn")
                                            .h(px(30.0))
                                            .px(px(13.0))
                                            .rounded(px(6.0))
                                            .bg(t.accent)
                                            .text_color(gpui::white())
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.92))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.push_sync_now(false, cx);
                                            }))
                                            .child(hgi("upload", 13.0, gpui::white()))
                                            .child("上传到云端"),
                                    ),
                            ),
                    )
                    .into_any_element()
            }

            SettingsCategory::Advanced => {
                let toml_preview = s.to_toml_string();
                let toml_copy = toml_preview.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(t.fs_sm())
                            .text_color(t.text_3)
                            .child("实时配置预览 (~/.config/velodb/settings.toml)"),
                    )
                    .child(
                        div()
                            .p(px(12.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .max_h(px(260.0))
                            .overflow_y_scrollbar()
                            .text_size(t.fs_sm())
                            .child(toml_preview),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("copy-toml-btn")
                                    .h(px(28.0))
                                    .px(px(12.0))
                                    .rounded(px(6.0))
                                    .bg(t.accent)
                                    .text_color(gpui::white())
                                    .text_size(t.fs_md())
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            toml_copy.clone(),
                                        ));
                                        this.show_toast("已复制 settings.toml", cx);
                                    }))
                                    .child("复制 settings.toml"),
                            )
                            .child(
                                div()
                                    .id("reset-settings-btn")
                                    .h(px(28.0))
                                    .px(px(12.0))
                                    .rounded(px(6.0))
                                    .bg(t.red_soft)
                                    .text_color(t.red)
                                    .text_size(t.fs_md())
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.data.settings = AppSettings::default();
                                        save_settings(&this.data.settings);
                                        this.maybe_auto_push_sync(cx);
                                        this.show_toast("已恢复默认设置", cx);
                                    }))
                                    .child("恢复默认设置"),
                            ),
                    )
                    .into_any_element()
            }
        };

        div()
            .id("settings-modal-card")
            .w(px(780.0))
            .h(px(560.0))
            .bg(t.panel_bg)
            .border_1()
            .border_color(t.border_strong)
            .rounded(px(16.0))
            .shadow_lg()
            .overflow_hidden()
            .flex()
            .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
            .child(
                div()
                    .w(px(210.0))
                    .flex_shrink_0()
                    .bg(t.sidebar_bg)
                    .border_r_1()
                    .border_color(t.border)
                    .p(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .px(px(10.0))
                            .pb(px(8.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(t.fs_sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_3)
                            .child("偏好设置")
                            .child("⌘,"),
                    )
                    .children(nav_items.into_iter().enumerate().map(
                        |(i, (c, top_hex, bot_hex, ico, label))| {
                            let active = cat == c;
                            div()
                                .id(("snav", i))
                                .px(px(10.0))
                                .py(px(7.5))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .gap(px(9.0))
                                .text_size(t.fs_md())
                                .cursor_pointer()
                                .bg(if active {
                                    t.accent_soft
                                } else {
                                    gpui::transparent_black()
                                })
                                .text_color(if active { t.accent } else { t.text_2 })
                                .font_weight(if active {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .hover(|s| s.bg(t.surface_2))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if c == SettingsCategory::Mcp {
                                        this.open_mcp_settings(cx);
                                        return;
                                    }
                                    this.data.open_dropdown = None;
                                    this.data.settings_cat = c;
                                    cx.notify();
                                }))
                                .child(macos_icon(top_hex, bot_hex, ico))
                                .child(label)
                        },
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .px(px(20.0))
                            .py(px(14.0))
                            .border_b_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(t.fs_lg())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(cat.title()),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.fs_sm())
                                            .text_color(t.text_3)
                                            .child(cat.desc()),
                                    ),
                            )
                            .child(
                                div()
                                    .id("settings-close-x")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.dismiss_active_modal(cx);
                                    }))
                                    .child(hgi("cancel", 14.0, t.text_2)),
                            ),
                    )
                    .child(div().flex_1().overflow_y_scrollbar().p(px(18.0)).child(pane_body)),
            )
            .into_any_element()
    }

    pub(super) fn select_dropdown<L: Into<gpui::SharedString>>(
        &self,
        id: &'static str,
        current_label: String,
        full_width: bool,
        options: Vec<(
            L,
            bool,
            Box<dyn Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App)>,
        )>,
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
                            .left_0()
                            .when(full_width, |d| d.right_0())
                            .when(!full_width, |d| d.min_w(px(128.0)))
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
            .w(px(36.0))
            .h(px(20.0))
            .rounded(px(99.0))
            .bg(if checked { t.accent } else { t.surface_3 })
            .p(px(2.0))
            .flex()
            .items_center()
            .justify_end()
            .when(!checked, |d| d.justify_start())
            .cursor_pointer()
            .on_click(on_click)
            .child(div().w(px(16.0)).h(px(16.0)).rounded_full().bg(gpui::white()))
            .into_any_element()
    }
}
