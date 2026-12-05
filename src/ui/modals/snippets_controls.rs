use super::*;

impl VeloDbApp {
    pub(super) fn modal_snippets(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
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
                    .child(div().flex_1().child(input_frame(&self.snippet_name_input, t)))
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
                                            .child(crate::ui::sql_workbench::sql_preview(&s.sql)),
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

    pub(in crate::ui) fn select_dropdown<L: Into<gpui::SharedString>>(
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

    pub(in crate::ui) fn toggle_pill(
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

}
