use super::*;

impl VeloDbApp {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_inspector_cell_body(
        &self,
        active_tab: &crate::ui::state::TabItem,
        header_label: &str,
        inspector_editor: &gpui::Entity<gpui_component::input::EditorState>,
        col_type: &str,
        sel_r: usize,
        sel_c: usize,
        can_stage: bool,
        orig_val: Option<&str>,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
            let col_type = col_type.to_owned();
            let is_null = self.data.inspector_is_null;
            let snapshot = self.inspector_cache.snapshot(
                inspector_editor.read(cx).text(),
                is_json_col_type(self.active_inspector_col_type()),
                is_null,
            );
            let content_state = &snapshot.content;
            let is_valid_json = matches!(content_state, InspectorContentState::ValidJson { .. });
            let toolbar = inspector_toolbar_capabilities(&col_type, content_state);
            let is_modified = can_stage && snapshot.is_modified(orig_val);
            let view_mode = if is_valid_json {
                self.data.inspector_view_mode
            } else {
                InspectorViewMode::Editor
            };
            let soft_wrap = self.data.inspector_soft_wrap;

            let mini_btn = |id: &'static str,
                            label: &'static str,
                            active: bool,
                            disabled: bool| {
                div()
                    .id(id)
                    .h(px(24.0))
                    .px(px(8.0))
                    .rounded(px(5.0))
                    .bg(if active { t.accent_soft } else { t.surface_2 })
                    .border_1()
                    .border_color(if active { t.accent } else { t.border })
                    .text_size(t.fs_sm())
                    .text_color(if disabled {
                        t.text_3
                    } else if active {
                        t.accent
                    } else {
                        t.text_2
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(!disabled, |d| {
                        d.cursor_pointer().hover(move |s| {
                            if active {
                                s.bg(t.accent_soft)
                            } else {
                                s.bg(t.surface_3).text_color(t.text_1)
                            }
                        })
                    })
                    .child(label)
            };

        let (status_bar, main_viewer) = self.render_inspector_cell_status_and_viewer(inspector_editor, view_mode, content_state, can_stage, t, cx);

            div()
                .flex_1()
                .min_h_0()
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(t.fs_sm())
                                .text_color(t.text_3)
                                .child(if can_stage {
                                    tr("当前单元格", "Current Cell")
                                } else {
                                    tr("只读预览", "Read-only Preview")
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .when(is_null, |d| {
                                    d.child(
                                        div()
                                            .px(px(5.0))
                                            .py(px(1.0))
                                            .rounded(px(4.0))
                                            .bg(t.surface_2)
                                            .text_size(t.fs_xs())
                                            .text_color(t.text_3)
                                            .child("NULL"),
                                    )
                                })
                                .when(is_modified, |d| {
                                    d.child(
                                        div()
                                            .px(px(5.0))
                                            .py(px(1.0))
                                            .rounded(px(4.0))
                                            .bg(t.amber_soft)
                                            .text_size(t.fs_xs())
                                            .text_color(t.amber)
                                            .child(tr("已修改", "Modified")),
                                    )
                                })
                                .child(
                                    div()
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(4.0))
                                        .bg(t.surface_2)
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child(col_type.clone()),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_size(t.fs_md())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(header_label.to_owned()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .min_h(px(28.0))
                        .flex()
                        .items_center()
                        .when(toolbar.show_json_controls, |d| d.justify_between())
                        .when(!toolbar.show_json_controls, |d| d.justify_end())
                        .gap(px(6.0))
                        .when(toolbar.show_json_controls, |d| {
                            d.child(
                                div()
                                    .flex()
                                    .p(px(2.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .child(
                                        div()
                                            .id("insp-mode-editor")
                                            .px(px(8.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .text_size(t.fs_sm())
                                            .cursor_pointer()
                                            .bg(if view_mode == InspectorViewMode::Editor {
                                                t.panel_bg
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .text_color(if view_mode == InspectorViewMode::Editor {
                                                t.text_1
                                            } else {
                                                t.text_2
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.data.inspector_view_mode =
                                                    InspectorViewMode::Editor;
                                                cx.notify();
                                            }))
                                            .child(tr("源码", "Source")),
                                    )
                                    .child(
                                        div()
                                            .id("insp-mode-tree")
                                            .px(px(8.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .text_size(t.fs_sm())
                                            .bg(if view_mode == InspectorViewMode::Tree {
                                                t.panel_bg
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .text_color(if !is_valid_json {
                                                t.text_3
                                            } else if view_mode == InspectorViewMode::Tree {
                                                t.text_1
                                            } else {
                                                t.text_2
                                            })
                                            .when(is_valid_json, |d| {
                                                d.cursor_pointer().on_click(cx.listener(
                                                    |this, _, _, cx| {
                                                        this.data.inspector_view_mode =
                                                            InspectorViewMode::Tree;
                                                        cx.notify();
                                                    },
                                                ))
                                            })
                                            .child(tr("树形", "Tree")),
                                    ),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .when(
                                    toolbar.show_json_controls
                                        && view_mode == InspectorViewMode::Editor,
                                    |d| {
                                        let format_disabled = !is_valid_json;
                                        let minify_disabled = !can_stage || !is_valid_json;
                                        d.child(
                                            mini_btn(
                                                "format-json-btn",
                                                tr("格式化", "Format"),
                                                false,
                                                format_disabled,
                                            )
                                            .when(!format_disabled, |b| {
                                                b.on_click(cx.listener(|this, _, window, cx| {
                                                    let Some(ed) = this.inspector_editor_input.clone() else {
                                                        return;
                                                    };
                                                    let raw = ed.read(cx).text().to_string();
                                                    match serde_json::from_str::<serde_json::Value>(
                                                        &raw,
                                                    )
                                                    .and_then(|v| serde_json::to_string_pretty(&v))
                                                    {
                                                        Ok(pretty) => {
                                                            this.data.inspector_is_null = false;
                                                            ed.update(cx, |s, cx| {
                                                                s.set_highlighter("json", cx);
                                                                s.set_value(pretty, window, cx);
                                                            });
                                                            this.refresh_inspector_diagnostics(cx);
                                                            this.show_toast(
                                                                tr("JSON 已格式化", "JSON formatted"),
                                                                cx,
                                                            );
                                                        }
                                                        Err(_) => this.show_toast(
                                                            tr(
                                                                "当前内容不是合法 JSON",
                                                                "Content is not valid JSON",
                                                            ),
                                                            cx,
                                                        ),
                                                    }
                                                }))
                                            }),
                                        )
                                        .child(
                                            mini_btn(
                                                "minify-json-btn",
                                                tr("压缩", "Minify"),
                                                false,
                                                minify_disabled,
                                            )
                                            .when(!minify_disabled, |b| {
                                                b.on_click(cx.listener(|this, _, window, cx| {
                                                    let Some(ed) = this.inspector_editor_input.clone() else {
                                                        return;
                                                    };
                                                    let raw = ed.read(cx).text().to_string();
                                                    match serde_json::from_str::<serde_json::Value>(
                                                        &raw,
                                                    )
                                                    .and_then(|v| serde_json::to_string(&v))
                                                    {
                                                        Ok(compact) => {
                                                            this.data.inspector_is_null = false;
                                                            ed.update(cx, |s, cx| {
                                                                s.set_highlighter("json", cx);
                                                                s.set_value(compact, window, cx);
                                                            });
                                                            this.refresh_inspector_diagnostics(cx);
                                                            this.show_toast(
                                                                tr("JSON 已压缩", "JSON minified"),
                                                                cx,
                                                            );
                                                        }
                                                        Err(_) => this.show_toast(
                                                            tr(
                                                                "当前内容不是合法 JSON",
                                                                "Content is not valid JSON",
                                                            ),
                                                            cx,
                                                        ),
                                                    }
                                                }))
                                            }),
                                        )
                                    },
                                )
                                .when(
                                    toolbar.show_wrap_toggle
                                        && view_mode == InspectorViewMode::Editor,
                                    |d| {
                                        d.child(
                                            mini_btn(
                                                "insp-wrap-btn",
                                                tr("换行", "Wrap"),
                                                soft_wrap,
                                                false,
                                            )
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.data.inspector_soft_wrap =
                                                        !this.data.inspector_soft_wrap;
                                                    let wrap = this.data.inspector_soft_wrap;
                                                    if let Some(ed) = this.inspector_editor_input.as_ref() {
                                                        ed.update(cx, |ed, cx| {
                                                            ed.set_soft_wrap(wrap, window, cx)
                                                        });
                                                    }
                                                    this.notify_inspector(cx);
                                                })),
                                        )
                                    },
                                )
                                .when(
                                    toolbar.show_json_controls
                                        && view_mode == InspectorViewMode::Tree,
                                    |d| {
                                        d.child(
                                            mini_btn(
                                                "tree-expand-all-btn",
                                                tr("展开", "Expand"),
                                                false,
                                                false,
                                            )
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.inspector_tree.reset(false);
                                                    this.notify_inspector(cx);
                                                })),
                                        )
                                        .child(
                                            mini_btn(
                                                "tree-collapse-all-btn",
                                                tr("折叠", "Collapse"),
                                                false,
                                                false,
                                            )
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.inspector_tree.reset(true);
                                                    this.notify_inspector(cx);
                                                })),
                                        )
                                    },
                                )
                                .child(
                                    mini_btn("copy-insp-btn", tr("复制", "Copy"), false, false)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let val = if this.data.inspector_is_null {
                                                "NULL".to_string()
                                            } else {
                                                this.inspector_editor_input
                                                    .as_ref()
                                                    .map(|ed| ed.read(cx).text().to_string())
                                                    .unwrap_or_default()
                                            };
                                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                                val,
                                            ));
                                            this.show_toast(
                                                tr("已复制检视器内容", "Inspector content copied"),
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                )
                .child(main_viewer)
                .when(can_stage, |d| {
                    let meta_opt = active_tab
                        .table_state
                        .as_ref()
                        .and_then(|ts| ts.columns.get(sel_c))
                        .or_else(|| {
                            active_tab
                                .sql_state
                                .as_ref()
                                .and_then(|ss| ss.active_result_col_def(sel_c))
                        })
                        .map(|c| (c.enum_values.clone(), c.data_type.clone()));
                    let Some((enum_vals, dt)) = meta_opt else {
                        return d;
                    };
                    let is_bool = crate::ui::data_grid::is_boolean_col_type(&dt);
                    if enum_vals.is_empty() && !is_bool {
                        return d;
                    }
                    let choices: Vec<(&'static str, String, Option<String>)> = if !enum_vals.is_empty() {
                        enum_vals
                            .into_iter()
                            .take(24)
                            .map(|v| ("enum", v.clone(), Some(v)))
                            .collect()
                    } else {
                        vec![
                            ("bool", "true".into(), Some("true".into())),
                            ("bool", "false".into(), Some("false".into())),
                            ("bool", "NULL".into(), None),
                        ]
                    };
                    let label = if is_bool {
                        tr("布尔快捷切换", "Boolean Quick Set")
                    } else {
                        tr("枚举候选值", "Enum Values")
                    };
                    d.child(
                        div()
                            .flex_shrink_0()
                            .px(px(9.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(label),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(5.0))
                                    .children(choices.into_iter().enumerate().map(
                                        |(idx, (_, text, next_opt))| {
                                            div()
                                                .id(("insp-meta-choice", idx))
                                                .px(px(8.0))
                                                .py(px(2.5))
                                                .rounded(px(5.0))
                                                .bg(t.surface_2)
                                                .border_1()
                                                .border_color(t.border)
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_1)
                                                .cursor_pointer()
                                                .hover(|s| {
                                                    s.bg(t.accent_soft)
                                                        .border_color(t.accent)
                                                        .text_color(t.accent)
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.stage_cell_update(
                                                            sel_r,
                                                            sel_c,
                                                            next_opt.clone(),
                                                            cx,
                                                        );
                                                        this.sync_inspector_for_active_cell(
                                                            window, cx,
                                                        );
                                                        this.show_toast(
                                                            tr("已写入暂存区", "Change staged"),
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .child(text)
                                        },
                                    )),
                            ),
                    )
                })
                .when_some(
                    {
                        let ts_preview = if is_null {
                            None
                        } else {
                            let ed = inspector_editor.read(cx);
                            let rope = ed.text();
                            if rope.len() <= 64 {
                                let short_text = rope.to_string();
                                parse_timestamp_preview_at(&col_type, &short_text, Utc::now())
                            } else {
                                None
                            }
                        };
                        if ts_preview.is_some() || (can_stage && is_datetime_col_type(&col_type)) {
                            Some((ts_preview, col_type.clone()))
                        } else {
                            None
                        }
                    },
                    |d, (ts_preview, ts_col_type)| {
                        let now_val = format_now_for_cell(&ts_col_type, ts_preview.as_ref());
                        d.child(
                            div()
                                .flex_shrink_0()
                                .px(px(9.0))
                                .py(px(6.0))
                                .rounded(px(6.0))
                                .bg(t.surface_1)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(5.0))
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_2)
                                                .child(tr("时间换算", "Timestamp"))
                                                .when_some(
                                                    ts_preview.as_ref().map(|p| p.relative.clone()),
                                                    |d, rel| {
                                                        d.child(
                                                            div()
                                                                .px(px(5.0))
                                                                .py(px(0.5))
                                                                .rounded(px(4.0))
                                                                .bg(t.accent_soft)
                                                                .text_color(t.accent)
                                                                .child(rel),
                                                        )
                                                    },
                                                ),
                                        )
                                        .when(can_stage, |d| {
                                            d.child(
                                                div()
                                                    .id("insp-fill-now-btn")
                                                    .px(px(6.0))
                                                    .py(px(1.5))
                                                    .rounded(px(4.0))
                                                    .bg(t.surface_2)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_2)
                                                    .cursor_pointer()
                                                    .hover(|s| {
                                                        s.bg(t.accent_soft)
                                                            .border_color(t.accent)
                                                            .text_color(t.accent)
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.data.inspector_is_null = false;
                                                            let v = now_val.clone();
                                                            if let Some(ed) = this.inspector_editor_input.as_ref() {
                                                                ed.update(cx, |ed, cx| {
                                                                    ed.set_value(v, window, cx);
                                                                });
                                                            }
                                                            this.show_toast(
                                                                tr(
                                                                    "已填入当前时间，点击「应用到暂存区」生效",
                                                                    "Filled current time; click Stage to apply",
                                                                ),
                                                                cx,
                                                            );
                                                            cx.notify();
                                                        },
                                                    ))
                                                    .child(tr("填入 NOW()", "Fill NOW()")),
                                            )
                                        }),
                                )
                                .when_some(ts_preview, |d, p| {
                                    d.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .text_size(t.fs_xs())
                                            .text_color(t.text_3)
                                            .child(format!("UTC:   {}", p.utc))
                                            .child(format!("Local: {}", p.local))
                                            .child(format!("Unix:  {}", p.unix_secs)),
                                    )
                                }),
                        )
                    },
                )
                .child(div().flex_shrink_0().child(status_bar))
                .when(can_stage, |d| {
                    let stage_col_type = col_type.clone();
                    d.child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("apply-insp-btn")
                                    .flex_1()
                                    .h(t.control_h())
                                    .rounded(px(6.0))
                                    .bg(t.accent)
                                    .text_color(gpui::white())
                                    .text_size(t.fs_md())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.data.inspector_is_null {
                                            this.stage_cell_update(sel_r, sel_c, None, cx);
                                            this.show_toast(
                                                tr("已设为 NULL 并加入暂存区", "Set to NULL and staged"),
                                                cx,
                                            );
                                            return;
                                        }
                                        let val = this
                                            .inspector_editor_input
                                            .as_ref()
                                            .map(|ed| ed.read(cx).text().to_string())
                                            .unwrap_or_default();
                                        if is_json_col_type(&stage_col_type) {
                                            match serde_json::from_str::<serde_json::Value>(&val)
                                                .and_then(|v| serde_json::to_string(&v))
                                            {
                                                Ok(compact) => {
                                                    this.stage_cell_update(
                                                        sel_r,
                                                        sel_c,
                                                        Some(compact),
                                                        cx,
                                                    );
                                                    this.show_toast(
                                                        tr("单元格修改已加入暂存区", "Cell edit staged"),
                                                        cx,
                                                    );
                                                }
                                                Err(_) => {
                                                    this.show_toast(
                                                        tr(
                                                            "JSON 语法有误，请先修正后再应用",
                                                            "Invalid JSON syntax; fix before staging",
                                                        ),
                                                        cx,
                                                    );
                                                }
                                            }
                                        } else {
                                            let next = match serde_json::from_str::<serde_json::Value>(
                                                &val,
                                            ) {
                                                Ok(
                                                    v @ (serde_json::Value::Object(_)
                                                    | serde_json::Value::Array(_)),
                                                ) => serde_json::to_string(&v).unwrap_or(val),
                                                _ => val,
                                            };
                                            this.stage_cell_update(sel_r, sel_c, Some(next), cx);
                                            this.show_toast(
                                                tr("单元格修改已加入暂存区", "Cell edit staged"),
                                                cx,
                                            );
                                        }
                                    }))
                                    .child(tr("应用到暂存区", "Stage Change")),
                            )
                            .when(!is_null, |b| {
                                b.child(
                                    div()
                                        .id("insp-set-null-btn")
                                        .h(t.control_h())
                                        .px(px(10.0))
                                        .rounded(px(6.0))
                                        .bg(t.surface_2)
                                        .border_1()
                                        .border_color(t.border)
                                        .text_size(t.fs_md())
                                        .text_color(t.text_2)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.red_soft).text_color(t.red))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.stage_cell_update(sel_r, sel_c, None, cx);
                                            this.sync_inspector_for_active_cell(window, cx);
                                            this.show_toast(
                                                tr("已设为 NULL 并加入暂存区", "Set to NULL and staged"),
                                                cx,
                                            );
                                        }))
                                        .child(tr("设为 NULL", "Set NULL")),
                                )
                            })
                            .when(is_modified, |b| {
                                b.child(
                                    div()
                                        .id("insp-revert-btn")
                                        .h(t.control_h())
                                        .px(px(10.0))
                                        .rounded(px(6.0))
                                        .bg(t.surface_2)
                                        .border_1()
                                        .border_color(t.border)
                                        .text_size(t.fs_md())
                                        .text_color(t.text_2)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.sync_inspector_for_active_cell(window, cx);
                                            this.show_toast(
                                                tr("已还原为当前单元格内容", "Reverted to cell value"),
                                                cx,
                                            );
                                        }))
                                        .child(tr("还原", "Revert")),
                                )
                            }),
                    )
                })
                .into_any_element()
    }
}
