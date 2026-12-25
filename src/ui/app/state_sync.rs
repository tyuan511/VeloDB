use super::*;

impl VeloDbApp {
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
        self.notify_settings_window(cx);
        cx.notify();
    }

    pub(in crate::ui) fn has_active_resize(&self) -> bool {
        self.data.sidebar_resizing
            || self.data.inspector_resizing
            || self.data.sql_split_resizing.is_some()
            || self.data.sql_vsplit_resizing.is_some()
            || self.data.col_resizing.is_some()
    }

    pub(in crate::ui) fn finish_active_resizes(&mut self, clear_er_drag: bool, cx: &mut Context<Self>) {
        let mut root_changed = false;
        let mut sidebar_changed = false;
        let mut inspector_changed = false;
        let mut workspace_changed = false;
        let mut persist = false;

        if self.data.sidebar_resizing {
            self.data.sidebar_resizing = false;
            persist = true;
            root_changed = true;
            sidebar_changed = true;
        }
        if self.data.inspector_resizing {
            self.data.inspector_resizing = false;
            persist = true;
            root_changed = true;
            inspector_changed = true;
        }
        if self.data.sql_split_resizing.is_some() {
            self.data.sql_split_resizing = None;
            persist = true;
            workspace_changed = true;
        }
        if self.data.sql_vsplit_resizing.is_some() {
            self.data.sql_vsplit_resizing = None;
            persist = true;
            workspace_changed = true;
        }
        if self.data.col_resizing.is_some() {
            self.data.col_resizing = None;
            workspace_changed = true;
        }
        if clear_er_drag && self.clear_er_drag() {
            workspace_changed = true;
        }
        if persist {
            save_settings(&self.data.settings);
        }
        if sidebar_changed {
            self.notify_sidebar(cx);
        }
        if inspector_changed {
            self.notify_inspector(cx);
        }
        if workspace_changed {
            self.notify_workspace(cx);
        }
        if root_changed {
            cx.notify();
        }
    }

    pub fn refresh_localized_placeholders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::i18n::tr;
        let entries: [(&Entity<InputState>, &'static str); 21] = [
            (&self.quick_uri_input, tr("粘贴数据库连接 URI，如 postgresql://user:pass@host:5432/db", "Paste database URI, e.g. postgresql://user:pass@host:5432/db")),
            (&self.launcher_search_input, tr("搜索连接名称、地址、标签或数据库类型...", "Search connections by name, host, tag, or driver...")),
            (&self.group_name_input, tr("输入分组名称（例如：生产业务、数据仓库、本地开发）", "Enter group name (e.g. Production, Analytics, Local Dev)")),
            (&self.sidebar_filter_input, tr("搜索表、集合或键名...", "Search tables, collections, or keys...")),
            (&self.where_input, tr("输入筛选条件…", "Enter filter condition…")),
            (&self.cmd_search_input, tr("搜索表名、打开监控、切换连接或执行命令...", "Search tables, open monitor, switch connections, or run commands...")),
            (&self.snippet_name_input, tr("输入片段名称（例如：月活用户统计）", "Enter snippet name (e.g. Monthly Active Users)")),
            (&self.snippet_search_input, tr("搜索代码片段名称或 SQL…", "Search snippets by name or SQL…")),
            (&self.sql_result_search_input, tr("筛选结果…", "Filter results…")),
            (&self.rename_table_input, tr("输入新的表名...", "Enter new table name...")),
            (&self.create_db_input, tr("例如 analytics", "e.g. analytics")),
            (&self.db_search_input, tr("搜索数据库…", "Search databases…")),
            (&self.schema_search_input, tr("搜索 Schema…", "Search schemas…")),
            (&self.columns_search_input, tr("搜索列名或类型…", "Search columns or types…")),
            (&self.exec_log_search_input, tr("搜索 SQL、连接、数据库或错误信息…", "Search SQL, connection, database, or error…")),
            (&self.row_form_search_input, tr("搜索字段名或值…", "Search field name or value…")),
            (&self.row_form_edit_input, tr("输入字段值，回车暂存", "Enter value, press Enter to stage")),
            (&self.grid_search_input, tr("在当前结果中查找…", "Find in current results…")),
            (&self.page_jump_input, tr("页码", "Page")),
            (&self.import_new_table_input, tr("输入新表名，例如 imported_orders", "Enter new table name, e.g. imported_orders")),
            (&self.font_search_input, tr("搜索已安装字体…", "Search installed fonts…")),
        ];
        for (input, ph) in entries {
            input.update(cx, |s, cx| s.set_placeholder(ph, window, cx));
        }
        let opt_set = |input: Option<&Entity<InputState>>, ph: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            if let Some(inp) = input {
                inp.update(cx, |s, cx| s.set_placeholder(ph, window, cx));
            }
        };
        opt_set(self.db_dump_state.as_ref().map(|s| &s.table_search_input), tr("搜索要导出的表…", "Search tables to export…"), window, cx);
        opt_set(self.er_diagram_state.as_ref().map(|s| &s.search_input), tr("输入表名筛选…", "Filter tables…"), window, cx);
        opt_set(self.schema_diff_state.as_ref().map(|s| &s.search_input), tr("搜索…", "Search…"), window, cx);
        if let Some(st) = &self.global_search_state {
            st.query_input.update(cx, |s, cx| s.set_placeholder(tr("输入要跨表查找的值（如订单号、邮箱、ID）…", "Enter value to search across tables (e.g. order ID, email)…"), window, cx));
            st.table_filter_input.update(cx, |s, cx| s.set_placeholder(tr("表名范围过滤（留空扫描当前库全部表）…", "Filter table names (leave blank to scan all tables)…"), window, cx));
        }
        if let Some(st) = &self.sync_inputs {
            for (inp, ph) in [
                (&st.s3_endpoint, tr("https://s3.amazonaws.com 或 http://127.0.0.1:9000", "https://s3.amazonaws.com or http://127.0.0.1:9000")),
                (&st.s3_region, tr("us-east-1 或 auto", "us-east-1 or auto")),
                (&st.s3_token, tr("可选（临时 STS 凭证）", "Optional (temporary STS token)")),
                (&st.dav_endpoint, tr("https://dav.jianguoyun.com/dav/ 或 Nextcloud WebDAV 地址", "https://dav.example.com/dav/ or Nextcloud WebDAV URL")),
                (&st.dav_user, tr("用户名 / 邮箱", "Username / Email")),
                (&st.dav_pass, tr("密码 / 应用专用密码", "Password / App Password")),
            ] {
                inp.update(cx, |s, cx| s.set_placeholder(ph, window, cx));
            }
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
        crate::ui::menus::refresh_menus(cx);
        self.refresh_localized_placeholders(window, cx);
        self.notify_all_views(cx);
        cx.refresh_windows();
    }

    pub fn sync_component_theme(&self, window: &Window, cx: &mut App) {
        apply_settings_to_component_theme(&self.data.settings, window, cx, None);
        self.sync_other_window_surfaces(Some(window.window_handle()), cx);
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
        let vibrancy = self.data.settings.vibrancy;
        let opacity = self.data.settings.window_opacity;
        let font_size = self.data.settings.effective_font_size();
        let font_bits = font_size.to_bits();
        let color_str = conn_color.unwrap_or("");
        thread_local! {
            static THEME_CACHE: std::cell::RefCell<Option<((bool, bool, u8, String, u32), VeloTheme)>> =
                const { std::cell::RefCell::new(None) };
        }
        THEME_CACHE.with(|cache| {
            let mut slot = cache.borrow_mut();
            if let Some(((c_dark, c_vib, c_opa, c_col, c_fs), cached_theme)) = slot.as_ref() {
                if *c_dark == is_dark
                    && *c_vib == vibrancy
                    && *c_opa == opacity
                    && *c_fs == font_bits
                    && c_col.as_str() == color_str
                {
                    return *cached_theme;
                }
            }
            let computed = VeloTheme::from_settings_mode(
                is_dark,
                vibrancy,
                opacity,
                conn_color,
                font_size,
            );
            *slot = Some(((is_dark, vibrancy, opacity, color_str.to_string(), font_bits), computed));
            computed
        })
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
        let fixed_inputs = [
            &self.quick_uri_input,
            &self.sidebar_filter_input,
            &self.where_input,
            &self.cmd_search_input,
            &self.snippet_name_input,
            &self.snippet_search_input,
            &self.sql_result_search_input,
            &self.inline_cell_input,
            &self.rename_table_input,
            &self.create_db_input,
            &self.db_search_input,
            &self.schema_search_input,
            &self.columns_search_input,
            &self.exec_log_search_input,
            &self.row_form_search_input,
            &self.row_form_edit_input,
            &self.grid_search_input,
            &self.page_jump_input,
            &self.import_new_table_input,
        ];
        if fixed_inputs.into_iter().any(|i| i.focus_handle(cx).is_focused(window)) {
            return true;
        }
        let focused = |i: &Entity<InputState>| i.focus_handle(cx).is_focused(window);
        let focused_ed = |e: &Entity<EditorState>| e.focus_handle(cx).is_focused(window);
        self.active_sql_editor().is_some_and(focused_ed)
            || self.active_ddl_editor().is_some_and(focused_ed)
            || self.inspector_editor_input.as_ref().is_some_and(focused_ed)
            || self.redis_browser.value_editor.as_ref().is_some_and(focused_ed)
            || self.redis_browser.ttl_input.as_ref().is_some_and(focused)
            || self.redis_browser.rename_input.as_ref().is_some_and(focused)
            || self.global_search_state.as_ref().is_some_and(|st| focused(&st.query_input) || focused(&st.table_filter_input))
            || self.schema_diff_state.as_ref().is_some_and(|st| focused(&st.search_input))
            || self.db_dump_state.as_ref().is_some_and(|st| focused(&st.table_search_input))
            || self.er_diagram_state.as_ref().is_some_and(|st| focused(&st.search_input))
            || self.mongo_doc_state.as_ref().is_some_and(|st| focused_ed(&st.editor))
            || self.nc_inputs.as_ref().is_some_and(|ni| ni.any_focused(window, cx))
            || self.sync_inputs.as_ref().is_some_and(|si| si.any_focused(window, cx))
            || self.active_tab().and_then(|t| t.table_state.as_ref()).is_some_and(|ts| ts.filter_conditions.iter().any(|c| focused(&c.value_input)))
            || self.sql_param_state.as_ref().is_some_and(|st| st.fields.iter().any(|f| focused(&f.input)))
            || self
                .data_diff_state
                .as_ref()
                .is_some_and(|st| focused(&st.source_table_input) || focused(&st.target_table_input))
            || self.privilege_state.as_ref().is_some_and(|st| {
                focused(&st.new_user_input)
                    || focused(&st.new_host_input)
                    || focused(&st.new_pass_input)
                    || focused(&st.grant_table_input)
            })
            || self
                .data
                .pending_dangerous_sql
                .as_ref()
                .and_then(|p| p.confirm_input.as_ref())
                .is_some_and(&focused)
            || self.create_table_state.as_ref().is_some_and(|st| {
                focused(&st.table_input) || st.columns.iter().any(|c| focused(&c.name_input) || focused(&c.type_input) || focused(&c.default_input))
            })
            || self.alter_structure_state.as_ref().is_some_and(|st| {
                [&st.col_name_input, &st.col_type_input, &st.col_default_input, &st.idx_name_input, &st.idx_cols_input].into_iter().any(focused)
            })
            || self.redis_key_state.as_ref().is_some_and(|st| focused(&st.key_input) || focused(&st.ttl_input) || focused_ed(&st.value_input))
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

}
