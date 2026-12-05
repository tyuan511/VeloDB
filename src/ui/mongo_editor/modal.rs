use super::*;

impl VeloDbApp {
    pub(in crate::ui) fn modal_mongo_doc_editor(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = self.mongo_doc_state.as_ref() else {
            return div().into_any_element();
        };
        let is_edit = st.doc_id.is_some();
        let busy = st.busy;
        let loading = st.loading;
        let disabled = busy || loading;
        let coll = st.collection.clone();
        let doc_id_del = st.doc_id.clone();

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child({
                        let coll_name = &st.collection;
                        match &st.doc_id {
                            Some(id) => tf!(
                                "集合：{coll_name} · _id: {id}",
                                "Collection: {coll_name} · _id: {id}"
                            ),
                            None => tf!(
                                "集合：{coll_name} · 插入新文档（未指定 _id 将自动生成 ObjectId）",
                                "Collection: {coll_name} · Insert document (auto-generates ObjectId if _id omitted)"
                            ),
                        }
                    })
                    .child(
                        div()
                            .id("mongo-fmt-json-btn")
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(t.surface_2)
                            .text_color(t.text_2)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(st) = this.mongo_doc_state.as_mut() {
                                    let raw = st.editor.read(cx).text().to_string();
                                    match serde_json::from_str::<Value>(raw.trim()) {
                                        Ok(v) => {
                                            if let Ok(pretty) = serde_json::to_string_pretty(&v) {
                                                st.editor.update(cx, |e, cx| {
                                                    e.set_value(pretty, window, cx)
                                                });
                                                sync_json_editor(&st.editor, true, cx);
                                                st.error = None;
                                            }
                                        }
                                        Err(e) => {
                                            st.error =
                                                Some(tf!("JSON 格式错误：{e}", "Invalid JSON: {e}"))
                                        }
                                    }
                                    cx.notify();
                                }
                            }))
                            .child(tr("格式化 JSON", "Format JSON")),
                    ),
            )
            .child(if loading {
                div()
                    .h(px(280.0))
                    .rounded(px(6.0))
                    .bg(t.panel_bg)
                    .border_1()
                    .border_color(t.border)
                    .p(px(14.0))
                    .text_size(t.fs_sm())
                    .text_color(t.text_3)
                    .child(tr("正在拉取完整原始文档…", "Fetching full document…"))
                    .into_any_element()
            } else {
                render_code_editor_box(
                    &st.editor,
                    CodeEditorBoxOptions::from_theme(t)
                        .bg(t.panel_bg)
                        .radius(px(6.0))
                        .font_size(t.fs_sm())
                        .fixed_height(px(280.0)),
                )
            })
            .when_some(st.error.as_ref(), |d, err| {
                d.child(alert_banner(true, err.clone(), t))
            })
            .into_any_element();

        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(div().when_some(doc_id_del, |d, id| {
                d.child(
                    dialog_button(
                        "mongo-del-doc-btn",
                        tr("删除此文档", "Delete Document"),
                        false,
                        t,
                    )
                        .when(disabled, |b| b.opacity(0.45).cursor_default())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !disabled {
                                this.delete_mongo_doc(coll.clone(), id.clone(), cx);
                            }
                        })),
                )
            }))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        dialog_button("mongo-cancel-btn", tr("取消", "Cancel"), false, t).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.data.active_modal = ActiveModal::None;
                                this.mongo_doc_state = None;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        dialog_button(
                            "mongo-save-btn",
                            if loading {
                                tr("读取中…", "Loading…")
                            } else if busy {
                                tr("保存中…", "Saving…")
                            } else if is_edit {
                                tr("保存文档", "Save")
                            } else {
                                tr("插入文档", "Insert")
                            },
                            true,
                            t,
                        )
                        .when(disabled, |b| b.opacity(0.45).cursor_default())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !disabled {
                                this.save_mongo_doc(cx);
                            }
                        })),
                    ),
            )
            .into_any_element();

        self.modal_shell(
            "mongo-doc-modal",
            640.0,
            if is_edit {
                tr("编辑 MongoDB 文档", "Edit MongoDB Document").into()
            } else {
                tr("新增 MongoDB 文档", "Insert MongoDB Document").into()
            },
            body,
            Some(footer),
            t,
            cx,
        )
    }
}
