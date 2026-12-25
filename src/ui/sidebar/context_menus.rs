use super::*;

impl VeloDbApp {
    pub fn render_sidebar_context_menu(
        &self,
        t: &VeloTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cm = &self.data.sidebar_ctx_menu;
        let schema = cm.schema.clone();
        let name = cm.name.clone();
        let can_open = cm.can_open;
        let is_table = cm.object_type == SchemaObjectType::Table;
        let is_fav = self.is_favorite(&schema, &name);
        let read_only = self.data.active_conn.as_ref().is_some_and(|c| c.read_only);

        let est_height = if is_table {
            680.0
        } else if can_open {
            400.0
        } else {
            180.0
        };
        let vp = window.viewport_size();
        let max_x = (f32::from(vp.width) - 240.0).max(8.0);
        let max_y = (f32::from(vp.height) - est_height - 12.0).max(8.0);
        let menu_left = cm.x.clamp(8.0, max_x);
        let menu_top = cm.y.clamp(8.0, max_y);
        let menu_max_h = (f32::from(vp.height) - menu_top - 12.0).max(160.0);

        let menu_item = |id: &'static str,
                         icon: &'static str,
                         icon_color: gpui::Hsla,
                         label: &'static str,
                         danger: bool,
                         disabled: bool,
                         on_click: Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut App)>| {
            div()
                .id(id)
                .px(px(9.0))
                .py(px(6.0))
                .rounded(px(5.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(t.fs_md())
                .text_color(if disabled {
                    t.text_3
                } else if danger {
                    t.red
                } else {
                    t.text_1
                })
                .when(!disabled, |d| {
                    d.cursor_pointer()
                        .hover(move |s| {
                            s.bg(if danger { t.red } else { t.accent })
                                .text_color(gpui::white())
                        })
                        .on_click(on_click)
                })
                .when(disabled, |d| d.opacity(0.55))
                .child(hgi(icon, 13.0, if disabled { t.text_3 } else { icon_color }))
                .child(label)
        };

        let s_open = schema.clone();
        let n_open = name.clone();
        let s_open_new = schema.clone();
        let n_open_new = name.clone();
        let s_struct = schema.clone();
        let n_struct = name.clone();
        let s_ddl = schema.clone();
        let n_ddl = name.clone();
        let s_fav = schema.clone();
        let n_fav = name.clone();
        let s_sel = schema.clone();
        let n_sel = name.clone();
        let s_ins = schema.clone();
        let n_ins = name.clone();
        let s_upd = schema.clone();
        let n_upd = name.clone();
        let s_clone = schema.clone();
        let n_clone = name.clone();
        let s_cnt = schema.clone();
        let n_cnt = name.clone();
        let n_copy = name.clone();
        let s_copy_ddl = schema.clone();
        let n_copy_ddl = name.clone();
        let s_exp = schema.clone();
        let n_exp = name.clone();
        let s_imp = schema.clone();
        let n_imp = name.clone();
        let s_dump = schema.clone();
        let n_dump = name.clone();
        let s_ren = schema.clone();
        let n_ren = name.clone();
        let s_trunc = schema.clone();
        let n_trunc = name.clone();
        let s_drop = schema.clone();
        let n_drop = name.clone();
        let full_name = if schema.is_empty() {
            name.clone()
        } else {
            format!("{schema}.{name}")
        };

        let menu_content = div()
            .id("sidebar-ctx-menu-scroll")
            .w_full()
            .h_auto()
            .min_w_0()
            .max_h(px(menu_max_h))
            .overflow_y_scrollbar()
            .p(px(5.0))
            .flex()
            .flex_col()
            .when(can_open, |d| {
                d.child(menu_item(
                    "sb-ctx-open-data",
                    "table",
                    t.text_2,
                    tr("打开表数据", "Open Table Data"),
                    false,
                    false,
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.data.sidebar_ctx_menu.open = false;
                        this.open_table_tab_with_subview(
                            &s_open,
                            &n_open,
                            None,
                            TableSubview::Data,
                            window,
                            cx,
                        );
                    })),
                ))
                .child(menu_item(
                    "sb-ctx-open-new-tab",
                    "plus",
                    t.text_2,
                    tr("在新标签页打开", "Open in New Tab"),
                    false,
                    false,
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.data.sidebar_ctx_menu.open = false;
                        this.open_table_in_new_tab(&s_open_new, &n_open_new, window, cx);
                    })),
                ))
                .child(menu_item(
                    "sb-ctx-open-struct",
                    "columns",
                    t.text_2,
                    tr("查看表结构", "View Structure"),
                    false,
                    false,
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.data.sidebar_ctx_menu.open = false;
                        this.open_table_tab_with_subview(
                            &s_struct,
                            &n_struct,
                            None,
                            TableSubview::Structure,
                            window,
                            cx,
                        );
                    })),
                ))
                .when(self.active_driver().supports_ddl(), |d| {
                    let s_diff = s_ddl.clone();
                    let n_diff = n_ddl.clone();
                    d.child(menu_item(
                        "sb-ctx-open-ddl",
                        "file-code",
                        t.text_2,
                        tr("查看建表语句 (DDL)", "View DDL"),
                        false,
                        false,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.sidebar_ctx_menu.open = false;
                            this.open_table_ddl_tab(&s_ddl, &n_ddl, window, cx);
                        })),
                    ))
                    .child(menu_item(
                        "sb-ctx-schema-diff",
                        "columns",
                        t.accent,
                        tr("对比表结构 (Schema Diff)…", "Schema Diff…"),
                        false,
                        false,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.sidebar_ctx_menu.open = false;
                            this.open_schema_diff_modal(
                                Some((s_diff.clone(), n_diff.clone())),
                                window,
                                cx,
                            );
                        })),
                    ))
                    .child(menu_item(
                        "sb-ctx-data-diff",
                        "layers",
                        t.accent,
                        tr("比对表数据 (Data Diff)…", "Data Diff…"),
                        false,
                        false,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.sidebar_ctx_menu.open = false;
                            let sch = this.data.sidebar_ctx_menu.schema.clone();
                            let tbl = this.data.sidebar_ctx_menu.name.clone();
                            this.open_data_diff_modal(Some((sch, tbl)), window, cx);
                        })),
                    ))
                })
            })
            .child(menu_item(
                "sb-ctx-toggle-fav",
                if is_fav { "star-filled" } else { "star" },
                if is_fav { t.amber } else { t.text_2 },
                if is_fav {
                    tr("取消收藏", "Remove from Favorites")
                } else {
                    tr("收藏", "Add to Favorites")
                },
                false,
                false,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.sidebar_ctx_menu.open = false;
                    this.toggle_favorite(&s_fav, &n_fav, cx);
                })),
            ))
            .when(can_open, |d| {
                d.child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                    .child(menu_item(
                        "sb-ctx-select-sql",
                        "play",
                        t.text_2,
                        if self.active_driver().uses_json() {
                            tr("新建 JSON 查询", "New JSON Query")
                        } else {
                            tr("新建 SELECT 查询", "New SELECT Query")
                        },
                        false,
                        false,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.sidebar_ctx_menu.open = false;
                            this.open_table_select_sql(&s_sel, &n_sel, window, cx);
                        })),
                    ))
                    .when(!self.active_driver().uses_json(), |d| d.child(menu_item(
                        "sb-ctx-count-sql",
                        "activity",
                        t.text_2,
                        tr("统计总行数 (COUNT)", "Count Rows (COUNT)"),
                        false,
                        false,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.sidebar_ctx_menu.open = false;
                            this.open_table_count_sql(&s_cnt, &n_cnt, window, cx);
                        })),
                    )))
                    .when(is_table && !self.active_driver().uses_json(), |d| {
                        d.child(menu_item(
                            "sb-ctx-insert-tpl",
                            "code",
                            t.text_2,
                            tr("生成 INSERT 模板", "Generate INSERT Template"),
                            false,
                            false,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.sidebar_ctx_menu.open = false;
                                this.open_table_dml_template(
                                    &s_ins,
                                    &n_ins,
                                    crate::ui::state::DmlTemplateKind::Insert,
                                    window,
                                    cx,
                                );
                            })),
                        ))
                        .child(menu_item(
                            "sb-ctx-update-tpl",
                            "code",
                            t.text_2,
                            tr("生成 UPDATE 模板", "Generate UPDATE Template"),
                            false,
                            false,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.sidebar_ctx_menu.open = false;
                                this.open_table_dml_template(
                                    &s_upd,
                                    &n_upd,
                                    crate::ui::state::DmlTemplateKind::Update,
                                    window,
                                    cx,
                                );
                            })),
                        ))
                        .child(menu_item(
                            "sb-ctx-clone-sql",
                            "copy",
                            t.text_2,
                            tr("生成克隆表 SQL…", "Generate Clone Table SQL…"),
                            false,
                            false,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.sidebar_ctx_menu.open = false;
                                this.open_table_clone_sql(&s_clone, &n_clone, window, cx);
                            })),
                        ))
                    })
            })
            .child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
            .child(menu_item(
                "sb-ctx-copy-name",
                "copy",
                t.text_2,
                tr("复制名称", "Copy Name"),
                false,
                false,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.sidebar_ctx_menu.open = false;
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(n_copy.clone()));
                    this.show_toast(tf!("已复制: {n_copy}", "Copied: {n_copy}"), cx);
                })),
            ))
            .child(menu_item(
                "sb-ctx-copy-full",
                "copy",
                t.text_2,
                tr("复制完整名 (schema.table)", "Copy Full Name (schema.table)"),
                false,
                false,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.sidebar_ctx_menu.open = false;
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(full_name.clone()));
                    this.show_toast(tf!("已复制: {full_name}", "Copied: {full_name}"), cx);
                })),
            ))
            .when(can_open, |d| {
                let s_ai = s_copy_ddl.clone();
                let n_ai = n_copy_ddl.clone();
                d.when(self.active_driver().supports_ddl(), |d| {
                    d.child(menu_item(
                        "sb-ctx-copy-ddl",
                        "code",
                        t.text_2,
                        tr("复制 DDL", "Copy DDL"),
                        false,
                        false,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.sidebar_ctx_menu.open = false;
                            this.copy_table_ddl(&s_copy_ddl, &n_copy_ddl, cx);
                        })),
                    ))
                    .child(menu_item(
                        "sb-ctx-copy-ai-ctx",
                        "plug",
                        t.cyan,
                        tr("复制表上下文给 AI Agent", "Copy Table Context for AI"),
                        false,
                        false,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.sidebar_ctx_menu.open = false;
                            let Some(adapter) = this.data.adapter.clone() else {
                                return;
                            };
                            let driver_name = this.active_driver().display_name().to_string();
                            let db = this.data.current_db.clone();
                            let conn_id = this
                                .data
                                .active_conn
                                .as_ref()
                                .map(|c| c.id.clone())
                                .unwrap_or_default();
                            let sch = s_ai.clone();
                            let tbl = n_ai.clone();
                            let rt = this.rt.clone();
                            cx.spawn(async move |this, cx| {
                                let st = rt
                                    .spawn(async move {
                                        adapter.get_table_structure(&sch, &tbl).await
                                    })
                                    .await;
                                let _ = this.update(cx, |app, cx| match st {
                                    Ok(Ok(structure)) => {
                                        let prompt = format!(
                                            "Database: {driver_name} ({db})\nMCP Resource: db://{conn_id}/{}/{}\n\n```sql\n{}\n```",
                                            structure.schema, structure.table, structure.ddl
                                        );
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            prompt,
                                        ));
                                        app.show_toast(
                                            tr(
                                                "已复制表结构与 MCP Resource 上下文（可直接发给 AI）",
                                                "Copied table schema & MCP resource context for AI",
                                            ),
                                            cx,
                                        );
                                    }
                                    Ok(Err(e)) => app.show_toast(
                                        tf!("获取表结构失败: {e}", "Failed to inspect table: {e}"),
                                        cx,
                                    ),
                                    Err(e) => app.show_toast(e.to_string(), cx),
                                });
                            })
                            .detach();
                        })),
                    ))
                })
                .child(menu_item(
                    "sb-ctx-export",
                    "download",
                    t.text_2,
                    tr("导出表数据...", "Export Table Data…"),
                    false,
                    false,
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.data.sidebar_ctx_menu.open = false;
                        this.open_table_export(&s_exp, &n_exp, window, cx);
                    })),
                ))
                .when(is_table && !self.active_driver().uses_json(), |d| {
                    d.child(menu_item(
                        "sb-ctx-import",
                        "upload",
                        t.text_2,
                        tr("导入数据到此表...", "Import Data into Table…"),
                        false,
                        read_only,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.sidebar_ctx_menu.open = false;
                            this.open_table_import(&s_imp, &n_imp, window, cx);
                        })),
                    ))
                    .child(menu_item(
                        "sb-ctx-dump-table",
                        "database",
                        t.text_2,
                        tr("备份此表 (.sql)...", "Dump Table (.sql)…"),
                        false,
                        false,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.sidebar_ctx_menu.open = false;
                            this.open_db_dump_modal_for_table(&s_dump, &n_dump, window, cx);
                        })),
                    ))
                })
            })
            .when(
                is_table && self.active_driver() == crate::adapter::DbDriver::Mongodb,
                |d| {
                    let n_drop_coll = name.clone();
                    d.child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                        .child(menu_item(
                            "sb-ctx-mongo-drop-coll",
                            "trash",
                            t.red,
                            tr("删除集合 (drop)", "Drop Collection"),
                            true,
                            read_only,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.sidebar_ctx_menu.open = false;
                                this.data.active_modal =
                                    crate::ui::state::ActiveModal::ConfirmDropMongoCollection {
                                        collection: n_drop_coll.clone(),
                                    };
                                cx.notify();
                            })),
                        ))
                },
            )
            .when(is_table && self.active_driver().supports_grid_edit(), |d| {
                d.child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                    .child(menu_item(
                        "sb-ctx-rename",
                        "edit",
                        t.text_2,
                        tr("重命名表...", "Rename Table…"),
                        false,
                        read_only,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.sidebar_ctx_menu.open = false;
                            this.open_rename_table_modal(&s_ren, &n_ren, window, cx);
                        })),
                    ))
                    .child(menu_item(
                        "sb-ctx-truncate",
                        "alert",
                        t.red,
                        tr("清空表数据...", "Truncate Table…"),
                        true,
                        read_only,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.sidebar_ctx_menu.open = false;
                            this.open_table_danger_modal(
                                TableDangerAction::Truncate,
                                &s_trunc,
                                &n_trunc,
                                cx,
                            );
                        })),
                    ))
                    .child(menu_item(
                        "sb-ctx-drop",
                        "trash",
                        t.red,
                        tr("删除表 (DROP TABLE)...", "Drop Table (DROP TABLE)…"),
                        true,
                        read_only,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.sidebar_ctx_menu.open = false;
                            this.open_table_danger_modal(
                                TableDangerAction::Drop,
                                &s_drop,
                                &n_drop,
                                cx,
                            );
                        })),
                    ))
            })
            .child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
            .child(menu_item(
                "sb-ctx-refresh",
                "refresh",
                t.text_2,
                tr("刷新对象列表", "Refresh Objects"),
                false,
                false,
                Box::new(cx.listener(|this, _, _, cx| {
                    this.data.sidebar_ctx_menu.open = false;
                    let s = this.data.current_schema.clone();
                    this.refresh_schema(s, cx);
                })),
            ));

        div()
            .id("sidebar-ctx-menu")
            .absolute()
            .left(px(menu_left))
            .top(px(menu_top))
            .w(px(228.0))
            .rounded(px(14.0))
            .bg(t.popover_bg())
            .border_1()
            .border_color(t.glass_rim_strong())
            .shadow(t.glass_shadow())
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu_content)
            .into_any_element()
    }

    pub fn render_tab_context_menu(
        &self,
        t: &VeloTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cm = &self.data.tab_ctx_menu;
        let tid1 = cm.tab_id.clone();
        let tid2 = cm.tab_id.clone();
        let tid3 = cm.tab_id.clone();
        let vp = window.viewport_size();
        let max_x = (f32::from(vp.width) - 186.0).max(8.0);
        let max_y = (f32::from(vp.height) - 160.0).max(8.0);

        let menu_item = |id: &'static str,
                         label: &'static str,
                         danger: bool,
                         on_click: Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut App)>| {
            div()
                .id(id)
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(5.0))
                .text_size(t.fs_md())
                .text_color(if danger { t.red } else { t.text_1 })
                .cursor_pointer()
                .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                .on_click(on_click)
                .child(label)
        };

        div()
            .id("tab-ctx-menu")
            .absolute()
            .left(px(cm.x.clamp(8.0, max_x)))
            .top(px(cm.y.clamp(8.0, max_y)))
            .w(px(172.0))
            .p(px(5.0))
            .rounded(px(14.0))
            .bg(t.popover_bg())
            .border_1()
            .border_color(t.glass_rim_strong())
            .shadow(t.glass_shadow())
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu_item(
                "tab-ctx-close",
                tr("关闭标签页 (⌘W)", "Close Tab (⌘W)"),
                false,
                Box::new(cx.listener(move |this, _, window, cx| {
                    this.data.tab_ctx_menu.open = false;
                    this.close_tab(&tid1, window, cx);
                })),
            ))
            .child(menu_item(
                "tab-ctx-close-others",
                tr("关闭其他标签页", "Close Other Tabs"),
                false,
                Box::new(cx.listener(move |this, _, window, cx| {
                    this.data.tab_ctx_menu.open = false;
                    this.close_other_tabs(&tid2, window, cx);
                })),
            ))
            .child(menu_item(
                "tab-ctx-close-right",
                tr("关闭右侧标签页", "Close Tabs to Right"),
                false,
                Box::new(cx.listener(move |this, _, window, cx| {
                    this.data.tab_ctx_menu.open = false;
                    this.close_tabs_to_right(&tid3, window, cx);
                })),
            ))
            .child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
            .child(menu_item(
                "tab-ctx-close-all",
                tr("关闭全部标签页", "Close All Tabs"),
                true,
                Box::new(cx.listener(move |this, _, window, cx| {
                    this.data.tab_ctx_menu.open = false;
                    this.close_all_tabs(window, cx);
                })),
            ))
            .into_any_element()
    }
}

