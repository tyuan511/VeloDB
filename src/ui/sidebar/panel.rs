use super::*;

pub(super) const SIDEBAR_HEADER_H: f32 = 38.0;

impl VeloDbApp {
    pub fn render_sidebar(
        &mut self,
        t: &VeloTheme,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_schema_picker = self.active_driver().is_postgres() || (self.active_driver().uses_uri_form() && !self.active_driver().uses_json());
        let has_selected_db = !self.data.current_db.trim().is_empty();

        let (
            switching_db,
            switching_schema,
            is_refreshing_meta,
            sidebar_bar,
            sidebar_spinner,
            sidebar_switch_label,
        ) = match self.pending_connection.as_ref() {
            Some(load) if load.kind.is_sidebar_inline() => match &load.kind {
                ConnectionLoadKind::SwitchDatabase { target_db } => (
                    Some(target_db.clone()),
                    None,
                    false,
                    Some(load.bar.clone()),
                    Some(load.spinner.clone()),
                    Some(tf!("正在切换至 {target_db}…", "Switching to {target_db}…")),
                ),
                ConnectionLoadKind::SwitchSchema { target_schema } => (
                    None,
                    Some(target_schema.clone()),
                    false,
                    Some(load.bar.clone()),
                    Some(load.spinner.clone()),
                    Some(tf!("正在切换至 {target_schema}…", "Switching to {target_schema}…")),
                ),
                ConnectionLoadKind::RefreshMetadata => (
                    None,
                    None,
                    true,
                    Some(load.bar.clone()),
                    Some(load.spinner.clone()),
                    None,
                ),
                _ => (None, None, false, None, None, None),
            },
            _ => (None, None, false, None, None, None),
        };
        let is_switching_scope = switching_db.is_some() || switching_schema.is_some();

        let sidebar_w = self.data.settings.sidebar_width.clamp(180.0, 520.0);
        let resizing = self.data.sidebar_resizing;
        let sidebar_tip_theme = *t;

        let sidebar_island = div()
            .size_full()
            .rounded(px(16.0))
            .bg(t.glass_island_bg())
            .border_1()
            .border_color(t.glass_rim())
            .shadow(t.island_shadow())
            .overflow_hidden()
            .flex()
            .flex_col()
            .min_h_0()
            .relative()
            // Top fused titlebar row: clears macOS traffic lights on the left, holds collapse button on the right
            .child(
                div()
                    .id("sidebar-titlebar-drag")
                    .w_full()
                    .h(px(SIDEBAR_HEADER_H))
                    .flex_shrink_0()
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .justify_end()
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        if !window.default_prevented() {
                            window.start_window_move();
                        }
                    })
                    .when(cfg!(target_os = "macos"), |d| {
                        d.on_double_click(|_, window, _| {
                            window.titlebar_double_click();
                        })
                    })
                    .child(
                        div()
                            .id("toggle-sidebar-btn")
                            .size(px(24.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(t.glass_hover_pill()))
                            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                            .tooltip(move |window, cx| {
                                build_sidebar_tooltip(
                                    tr("切换左侧栏 (⌘B)", "Toggle Sidebar (⌘B)").to_string(),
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
                            .child(hgi("sidebar-left", 14.0, t.text_2)),
                    ),
            )
            // Sidebar top: database switcher + (PG schema switcher) + refresh + filter
            .child(
                div()
                    .pt(px(2.0))
                    .px(px(10.0))
                    .pb(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .border_b_1()
                    .border_color(t.hairline())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child({
                                let is_switching_db = switching_db.is_some();
                                let db_label = if let Some(target_db) = switching_db.as_ref() {
                                    format!("db: {target_db}")
                                } else if has_selected_db {
                                    format!("db: {}", self.data.current_db)
                                } else {
                                    tr("请选择数据库", "Select database").to_string()
                                };
                                let db_tip = if let Some(target_db) = switching_db.as_ref() {
                                    tf!("正在切换至 {target_db}…", "Switching to {target_db}…")
                                } else if has_selected_db {
                                    self.data.current_db.clone()
                                } else {
                                    tr("请选择数据库", "Select database").to_string()
                                };
                                let db_spinner =
                                    is_switching_db.then(|| sidebar_spinner.clone()).flatten();
                                div()
                                    .id("db-dropdown-btn")
                                    .flex_1()
                                    .min_w_0()
                                    .h(t.control_h())
                                    .px(px(9.0))
                                    .rounded(px(9.0))
                                    .bg(if is_switching_db {
                                        t.accent_soft
                                    } else {
                                        t.glass_capsule_bg()
                                    })
                                    .border_1()
                                    .border_color(if self.data.db_dropdown_open || is_switching_db {
                                        t.accent
                                    } else {
                                        t.glass_rim()
                                    })
                                    .text_size(t.fs_md())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(if is_switching_db {
                                        t.accent
                                    } else if has_selected_db {
                                        t.text_1
                                    } else {
                                        t.text_3
                                    })
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(if is_switching_db {
                                            t.accent_soft
                                        } else {
                                            t.glass_hover_pill()
                                        })
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(4.0))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.data.db_dropdown_open = !this.data.db_dropdown_open;
                                        this.data.schema_dropdown_open = false;
                                        if this.data.db_dropdown_open {
                                            this.db_search_input
                                                .update(cx, |s, cx| s.set_value("", window, cx));
                                            this.db_search_input
                                                .focus_handle(cx)
                                                .focus(window, cx);
                                        }
                                        cx.notify();
                                    }))
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip({
                                        let tip_theme = *t;
                                        move |window, cx| {
                                            build_sidebar_tooltip(
                                                db_tip.clone(),
                                                tip_theme,
                                                window,
                                                cx,
                                            )
                                        }
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(
                                                div().flex_shrink_0().child(
                                                    if let Some(spinner) = db_spinner {
                                                        spinner.into_any_element()
                                                    } else {
                                                        hgi("database", 12.0, t.text_3)
                                                            .into_any_element()
                                                    },
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .child(db_label),
                                            ),
                                    )
                                    .child(if is_switching_db {
                                        div()
                                            .flex_shrink_0()
                                            .text_size(t.fs_xs())
                                            .text_color(t.accent)
                                            .child(tr("切换中", "Switching"))
                                            .into_any_element()
                                    } else {
                                        div()
                                            .flex_shrink_0()
                                            .child(hgi("arrow-down", 12.0, t.text_3))
                                            .into_any_element()
                                    })
                            })
                            .when(
                                ((self.active_driver().supports_ddl()
                                    || self.active_driver() == crate::adapter::DbDriver::Mongodb)
                                    && has_selected_db
                                    && !self
                                        .data
                                        .active_conn
                                        .as_ref()
                                        .is_some_and(|c| c.read_only))
                                    || (matches!(
                                        self.active_driver(),
                                        crate::adapter::DbDriver::Redis
                                            | crate::adapter::DbDriver::Valkey
                                    ) && !self
                                        .data
                                        .active_conn
                                        .as_ref()
                                        .is_some_and(|c| c.read_only)),
                                |d| {
                                    let ct_tip_theme = *t;
                                    let is_rd = matches!(
                                        self.active_driver(),
                                        crate::adapter::DbDriver::Redis
                                            | crate::adapter::DbDriver::Valkey
                                    );
                                    let is_mongo = self.active_driver()
                                        == crate::adapter::DbDriver::Mongodb;
                                    d.child(
                                        div()
                                            .id("create-table-btn")
                                            .flex_shrink_0()
                                            .h(t.control_h())
                                            .w(t.control_h())
                                            .rounded(px(9.0))
                                            .bg(t.glass_capsule_bg())
                                            .border_1()
                                            .border_color(t.glass_rim())
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.glass_hover_pill()))
                                            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                            .tooltip(move |window, cx| {
                                                build_sidebar_tooltip(
                                                    if is_rd {
                                                        tr("新增 Redis 键", "New Redis Key").to_string()
                                                    } else if is_mongo {
                                                        tr("新建 MongoDB 集合", "New MongoDB Collection").to_string()
                                                    } else {
                                                        tr("新建数据表", "New Table").to_string()
                                                    },
                                                    ct_tip_theme,
                                                    window,
                                                    cx,
                                                )
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if is_rd {
                                                    this.open_redis_new_key_modal(window, cx);
                                                } else if is_mongo {
                                                    this.open_create_mongo_collection_modal(
                                                        window, cx,
                                                    );
                                                } else {
                                                    this.open_create_table_modal(window, cx);
                                                }
                                            }))
                                            .child(hgi("plus", 14.0, t.text_2)),
                                    )
                                    .when(!is_rd && !is_mongo, |d2| {
                                        let imp_tip_theme = *t;
                                        d2.child(
                                            div()
                                                .id("import-new-table-sidebar-btn")
                                                .flex_shrink_0()
                                                .h(t.control_h())
                                                .w(t.control_h())
                                                .rounded(px(9.0))
                                                .bg(t.glass_capsule_bg())
                                                .border_1()
                                                .border_color(t.glass_rim())
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.glass_hover_pill()))
                                                .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                                .tooltip(move |window, cx| {
                                                    build_sidebar_tooltip(
                                                        tr(
                                                            "从文件导入为新表 (CSV/JSON/XLSX)",
                                                            "Import File as New Table (CSV/JSON/XLSX)",
                                                        )
                                                        .to_string(),
                                                        imp_tip_theme,
                                                        window,
                                                        cx,
                                                    )
                                                })
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.open_import_new_table_modal(window, cx);
                                                }))
                                                .child(hgi("upload", 13.5, t.text_2)),
                                        )
                                    })
                                },
                            )
                            .child({
                                let refresh_spinner = is_refreshing_meta
                                    .then(|| sidebar_spinner.clone())
                                    .flatten();
                                div()
                                    .id("refresh-schema-btn")
                                    .flex_shrink_0()
                                    .h(t.control_h())
                                    .w(t.control_h())
                                    .rounded(px(9.0))
                                    .bg(if is_refreshing_meta {
                                        t.accent_soft
                                    } else {
                                        t.glass_capsule_bg()
                                    })
                                    .border_1()
                                    .border_color(if is_refreshing_meta {
                                        t.accent
                                    } else {
                                        t.glass_rim()
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(if is_refreshing_meta {
                                            t.accent_soft
                                        } else {
                                            t.glass_hover_pill()
                                        })
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if matches!(
                                            this.active_driver(),
                                            crate::adapter::DbDriver::Redis
                                                | crate::adapter::DbDriver::Valkey
                                        ) {
                                            this.load_redis_keys(cx);
                                        } else {
                                            let s = this.data.current_schema.clone();
                                            this.refresh_schema(s, cx);
                                        }
                                    }))
                                    .child(if let Some(spinner) = refresh_spinner {
                                        spinner.into_any_element()
                                    } else {
                                        hgi("refresh", 14.0, t.text_2).into_any_element()
                                    })
                            }),
                    )
                    .when(has_schema_picker && has_selected_db, |d| {
                        let is_switching_schema = switching_schema.is_some();
                        let schema_label = if let Some(target_schema) = switching_schema.as_ref() {
                            format!("schema: {target_schema}")
                        } else {
                            format!("schema: {}", self.data.current_schema)
                        };
                        let sch_tip = if let Some(target_schema) = switching_schema.as_ref() {
                            tf!("正在切换至 {target_schema}…", "Switching to {target_schema}…")
                        } else {
                            self.data.current_schema.clone()
                        };
                        let schema_spinner = is_switching_schema
                            .then(|| sidebar_spinner.clone())
                            .flatten();
                        d.child(
                            div()
                                .id("schema-dropdown-btn")
                                .w_full()
                                .h(t.control_h())
                                .px(px(9.0))
                                .rounded(px(9.0))
                                .bg(if is_switching_schema {
                                    t.accent_soft
                                } else {
                                    t.glass_capsule_bg()
                                })
                                .border_1()
                                .border_color(
                                    if self.data.schema_dropdown_open || is_switching_schema {
                                        t.accent
                                    } else {
                                        t.glass_rim()
                                    },
                                )
                                .text_size(t.fs_sm())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(if is_switching_schema {
                                    t.accent
                                } else {
                                    t.text_2
                                })
                                .cursor_pointer()
                                .hover(|s| {
                                    if is_switching_schema {
                                        s.bg(t.accent_soft)
                                    } else {
                                        s.bg(t.glass_hover_pill()).text_color(t.text_1)
                                    }
                                })
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(4.0))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.data.schema_dropdown_open =
                                        !this.data.schema_dropdown_open;
                                    this.data.db_dropdown_open = false;
                                    if this.data.schema_dropdown_open {
                                        this.schema_search_input
                                            .update(cx, |s, cx| s.set_value("", window, cx));
                                        this.schema_search_input
                                            .focus_handle(cx)
                                            .focus(window, cx);
                                    }
                                    cx.notify();
                                }))
                                .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                .tooltip({
                                    let tip_theme = *t;
                                    move |window, cx| {
                                        build_sidebar_tooltip(sch_tip.clone(), tip_theme, window, cx)
                                    }
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .when_some(schema_spinner, |d, spinner| {
                                            d.child(div().flex_shrink_0().child(spinner))
                                        })
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .child(schema_label),
                                        ),
                                )
                                .child(if is_switching_schema {
                                    div()
                                        .flex_shrink_0()
                                        .text_size(t.fs_xs())
                                        .text_color(t.accent)
                                        .child(tr("切换中", "Switching"))
                                        .into_any_element()
                                } else {
                                    div()
                                        .flex_shrink_0()
                                        .child(hgi("arrow-down", 12.0, t.text_3))
                                        .into_any_element()
                                }),
                        )
                    })
                    .when(
                        !matches!(
                            self.active_driver(),
                            crate::adapter::DbDriver::Redis | crate::adapter::DbDriver::Valkey
                        ),
                        |d| {
                            d.child({
                        let fav_only = self.data.sidebar_favorites_only;
                        let is_filtering =
                            !self.data.sidebar_filter.trim().is_empty() || fav_only;
                        let match_badge = if has_selected_db
                            && !self.data.schema_objects.is_empty()
                            && is_filtering
                        {
                            let tree = self.ensure_sidebar_tree();
                            Some(format!("{}/{}", tree.matched_objects, tree.total_objects))
                        } else {
                            None
                        };
                        let fav_tip_theme = *t;
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h(t.control_h())
                                    .rounded_full()
                                    .bg(t.glass_capsule_bg())
                                    .border_1()
                                    .border_color(if !self.data.sidebar_filter.trim().is_empty() {
                                        t.accent
                                    } else {
                                        t.glass_rim()
                                    })
                                    .px(px(10.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(hgi("search", 13.0, t.text_3))
                                    .child(
                                        div().flex_1().min_w_0().h_full().flex().items_center().child(
                                            Input::new(&self.sidebar_filter_input)
                                                .appearance(false)
                                                .cleanable(true)
                                                .px_0()
                                                .py_0()
                                                .h_full()
                                                .text_size(t.fs_md()),
                                        ),
                                    )
                                    .when_some(match_badge, |d, badge| {
                                        d.child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_3)
                                                .child(badge),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .id("sidebar-fav-filter-btn")
                                    .flex_shrink_0()
                                    .h(t.control_h())
                                    .w(t.control_h())
                                    .rounded_full()
                                    .bg(if fav_only {
                                        t.amber_soft
                                    } else {
                                        t.glass_capsule_bg()
                                    })
                                    .border_1()
                                    .border_color(if fav_only {
                                        t.amber
                                    } else {
                                        t.glass_rim()
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(if fav_only {
                                            t.amber_soft
                                        } else {
                                            t.glass_hover_pill()
                                        })
                                    })
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        build_sidebar_tooltip(
                                            if fav_only {
                                                tr("显示全部对象", "Show All Objects").to_string()
                                            } else {
                                                tr("仅显示收藏", "Favorites Only").to_string()
                                            },
                                            fav_tip_theme,
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.data.sidebar_favorites_only =
                                            !this.data.sidebar_favorites_only;
                                        this.sidebar_tree = None;
                                        cx.notify();
                                    }))
                                    .child(hgi(
                                        if fav_only { "star-filled" } else { "star" },
                                        13.0,
                                        if fav_only { t.amber } else { t.text_2 },
                                    )),
                            )
                    })
                        },
                    ),
            )
            // Inline loading bar directly below the sidebar header
            .when_some(sidebar_bar, |d, bar| {
                d.child(div().w_full().flex_shrink_0().child(bar))
            })
            // Tree
            .child(
                if matches!(
                    self.active_driver(),
                    crate::adapter::DbDriver::Redis | crate::adapter::DbDriver::Valkey
                ) {
                    self.render_redis_sidebar_body(t, cx)
                } else {
                div()
                    .flex_1()
                    .w_full()
                    .min_w_0()
                    .min_h_0()
                    .relative()
                    .overflow_hidden()
                    .child(
                        div()
                            .size_full()
                            .when(is_switching_scope, |d| d.opacity(0.32))
                            .when(!is_switching_scope && is_refreshing_meta, |d| d.opacity(0.6))
                            .when(has_selected_db && !self.data.schema_objects.is_empty(), |d| {
                                d.child(self.render_object_tree(t, cx))
                            })
                            .when(!has_selected_db && switching_db.is_none(), |d| {
                                d.child(
                                    div()
                                        .px(px(16.0))
                                        .py(px(36.0))
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .w(px(36.0))
                                                .h(px(36.0))
                                                .rounded(px(9.0))
                                                .bg(t.surface_2)
                                                .border_1()
                                                .border_color(t.border)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(hgi("database", 16.0, t.text_3)),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.fs_md())
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(t.text_2)
                                                .child(tr("尚未选择数据库", "No Database Selected")),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_3)
                                                .text_center()
                                                .child(tr("请先选择一个数据库以浏览数据表与对象", "Select a database first to browse tables and objects")),
                                        )
                                        .when(!self.data.databases.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .id("sidebar-pick-db-btn")
                                                    .mt(px(4.0))
                                                    .h(t.control_h())
                                                    .px(px(12.0))
                                                    .rounded(px(6.0))
                                                    .bg(t.accent_soft)
                                                    .border_1()
                                                    .border_color(t.accent)
                                                    .text_size(t.fs_md())
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(t.accent)
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.0))
                                                    .cursor_pointer()
                                                    .hover(|s| s.opacity(0.9))
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation();
                                                    })
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.data.db_dropdown_open = true;
                                                        this.data.schema_dropdown_open = false;
                                                        this.db_search_input.update(cx, |s, cx| {
                                                            s.set_value("", window, cx)
                                                        });
                                                        this.db_search_input
                                                            .focus_handle(cx)
                                                            .focus(window, cx);
                                                        cx.notify();
                                                    }))
                                                    .child(tr("选择数据库", "Select Database")),
                                            )
                                        }),
                                )
                            })
                            .when(
                                has_selected_db
                                    && self.data.schema_objects.is_empty()
                                    && !is_switching_scope,
                                |d| {
                                    d.child(
                                        div()
                                            .p(px(16.0))
                                            .text_center()
                                            .text_size(t.fs_sm())
                                            .text_color(t.text_3)
                                            .child(tr("当前数据库暂无对象", "No objects in this database")),
                                    )
                                },
                            ),
                    )
                    .when_some(sidebar_switch_label, |d, switch_label| {
                        d.child(
                            div()
                                .id("sidebar-switching-overlay")
                                .absolute()
                                .inset_0()
                                .bg(with_alpha(t.sidebar_bg, 0.25))
                                .flex()
                                .items_center()
                                .justify_center()
                                .px(px(12.0))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(
                                    div()
                                        .max_w_full()
                                        .px(px(12.0))
                                        .py(px(8.0))
                                        .rounded(px(8.0))
                                        .bg(t.panel_bg)
                                        .border_1()
                                        .border_color(t.border_strong)
                                        .shadow_md()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .when_some(sidebar_spinner, |d, spinner| {
                                            d.child(div().flex_shrink_0().child(spinner))
                                        })
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(t.fs_sm())
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(t.text_1)
                                                .child(switch_label),
                                        ),
                                ),
                        )
                    })
                    .into_any_element()
                },
            );

        div()
            .w(px(sidebar_w))
            .h_full()
            .flex_shrink_0()
            .pt(px(8.0))
            .pl(px(8.0))
            .pb(px(8.0))
            .relative()
            .flex()
            .child(sidebar_island)
            // Database Dropdown Popover (rendered on top via deferred + absolute outer container)
            .when(self.data.db_dropdown_open, |d| {
                d.child(self.render_db_dropdown_popover(t, cx))
            })
            .when(self.data.schema_dropdown_open && has_schema_picker, |d| {
                d.child(self.render_schema_dropdown_popover(t, cx))
            })
            // Right-edge draggable resize handle
            .child(
                div()
                    .id("sidebar-resize-handle")
                    .absolute()
                    .top(px(12.0))
                    .bottom(px(12.0))
                    .right(px(-3.0))
                    .w(px(6.0))
                    .cursor_col_resize()
                    .flex()
                    .justify_center()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.data.sidebar_resizing = true;
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .w(px(2.0))
                            .h_full()
                            .rounded_full()
                            .bg(if resizing {
                                t.accent
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| s.bg(t.accent)),
                    ),
            )
            .into_any_element()
    }

}
