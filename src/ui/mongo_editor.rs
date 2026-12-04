use crate::ui::app::VeloDbApp;
use crate::ui::code_editor::{
    new_code_editor_state, render_code_editor_box, sync_json_editor, CodeEditorBoxOptions,
    CodeEditorOptions,
};
use crate::ui::modals::dialog_button;
use crate::ui::state::{ActiveModal, MongoDocModalState};
use crate::ui::theme::VeloTheme;
use gpui::{
    div, prelude::*, px, AnyElement, Context, Focusable, InteractiveElement, ParentElement, Styled,
    Window,
};
use gpui_component::input::InputEvent;
use serde_json::{json, Value};

impl VeloDbApp {
    pub fn open_mongo_new_doc_modal(
        &mut self,
        collection: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast("当前连接为只读模式，无法新增文档", cx);
            return;
        }
        let template = "{\n  \"name\": \"\",\n  \"createdAt\": \"2026-01-01T00:00:00Z\"\n}".to_string();
        let editor = new_code_editor_state(
            CodeEditorOptions::json(self.data.settings.show_line_numbers).default_value(template),
            window,
            cx,
        );
        cx.subscribe_in(&editor, window, |_this, ed, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                sync_json_editor(&ed, true, cx);
            }
        })
        .detach();
        self.mongo_doc_state = Some(MongoDocModalState {
            collection,
            doc_id: None,
            editor: editor.clone(),
            loading: false,
            busy: false,
            error: None,
        });
        self.data.active_modal = ActiveModal::MongoDocEditor;
        editor.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn open_mongo_edit_doc_modal(
        &mut self,
        collection: String,
        doc_id: String,
        fallback_json: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast("当前连接为只读模式，无法编辑文档", cx);
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let editor = new_code_editor_state(
            CodeEditorOptions::json(self.data.settings.show_line_numbers),
            window,
            cx,
        );
        cx.subscribe_in(&editor, window, |_this, ed, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                sync_json_editor(&ed, true, cx);
            }
        })
        .detach();
        self.mongo_doc_state = Some(MongoDocModalState {
            collection: collection.clone(),
            doc_id: Some(doc_id.clone()),
            editor: editor.clone(),
            loading: true,
            busy: false,
            error: None,
        });
        self.data.active_modal = ActiveModal::MongoDocEditor;
        cx.notify();

        let payload = json!({
            "op": "find_one",
            "collection": collection,
            "id": doc_id,
        })
        .to_string();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res = rt
                    .spawn(async move { adapter.execute_sql(&payload, true).await })
                    .await;
                let _ = this.update_in(cx, |app, window, cx| {
                    if app.session_generation != session {
                        return;
                    }
                    let Some(st) = app.mongo_doc_state.as_mut() else {
                        return;
                    };
                    if st.editor != editor {
                        return;
                    }
                    st.loading = false;
                    match res {
                        Ok(Ok(qres)) => {
                            let raw = qres
                                .rows
                                .first()
                                .and_then(|r| r.first())
                                .and_then(|c| c.as_deref())
                                .unwrap_or("");
                            let clean = serde_json::from_str::<Value>(raw)
                                .ok()
                                .and_then(|mut v| {
                                    if let Value::Object(ref mut m) = v {
                                        m.remove("_id");
                                    }
                                    serde_json::to_string_pretty(&v).ok()
                                })
                                .unwrap_or(fallback_json);
                            editor.update(cx, |e, cx| e.set_value(clean, window, cx));
                            sync_json_editor(&editor, true, cx);
                            editor.focus_handle(cx).focus(window, cx);
                        }
                        Ok(Err(e)) => {
                            st.error = Some(format!("拉取原始文档失败（已回退为预览内容）：{e}"));
                            editor.update(cx, |e, cx| e.set_value(fallback_json, window, cx));
                            sync_json_editor(&editor, true, cx);
                        }
                        Err(e) => {
                            st.error = Some(format!("拉取原始文档失败：{e}"));
                            editor.update(cx, |e, cx| e.set_value(fallback_json, window, cx));
                            sync_json_editor(&editor, true, cx);
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    pub fn duplicate_mongo_doc(
        &mut self,
        collection: String,
        doc_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast("当前连接为只读模式，无法克隆文档", cx);
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let editor = new_code_editor_state(
            CodeEditorOptions::json(self.data.settings.show_line_numbers),
            window,
            cx,
        );
        cx.subscribe_in(&editor, window, |_this, ed, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                sync_json_editor(&ed, true, cx);
            }
        })
        .detach();
        self.mongo_doc_state = Some(MongoDocModalState {
            collection: collection.clone(),
            doc_id: None, // New document mode!
            editor: editor.clone(),
            loading: true,
            busy: false,
            error: None,
        });
        self.data.active_modal = ActiveModal::MongoDocEditor;
        cx.notify();

        let payload = json!({
            "op": "find_one",
            "collection": collection,
            "id": doc_id,
        })
        .to_string();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res = rt
                    .spawn(async move { adapter.execute_sql(&payload, true).await })
                    .await;
                let _ = this.update_in(cx, |app, window, cx| {
                    if app.session_generation != session {
                        return;
                    }
                    let Some(st) = app.mongo_doc_state.as_mut() else {
                        return;
                    };
                    if st.editor != editor {
                        return;
                    }
                    st.loading = false;
                    match res {
                        Ok(Ok(qres)) => {
                            let raw = qres
                                .rows
                                .first()
                                .and_then(|r| r.first())
                                .and_then(|c| c.as_deref())
                                .unwrap_or("{}");
                            let clean = serde_json::from_str::<Value>(raw)
                                .ok()
                                .and_then(|mut v| {
                                    if let Value::Object(ref mut m) = v {
                                        m.remove("_id");
                                    }
                                    serde_json::to_string_pretty(&v).ok()
                                })
                                .unwrap_or_else(|| "{}".into());
                            editor.update(cx, |e, cx| e.set_value(clean, window, cx));
                            sync_json_editor(&editor, true, cx);
                            editor.focus_handle(cx).focus(window, cx);
                        }
                        Ok(Err(e)) => st.error = Some(format!("读取原文档失败：{e}")),
                        Err(e) => st.error = Some(format!("读取原文档失败：{e}")),
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    pub fn open_create_mongo_collection_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast("当前连接为只读模式，无法新建集合", cx);
            return;
        }
        self.create_db_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.data.active_modal = ActiveModal::CreateMongoCollection;
        self.create_db_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn confirm_create_mongo_collection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.create_db_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.show_toast("请输入集合名称", cx);
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let payload = json!({ "op": "create_collection", "collection": name }).to_string();
        let session = self.session_generation;
        let rt = self.rt.clone();
        self.data.active_modal = ActiveModal::None;
        let _ = window;
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.execute_sql(&payload, false).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                match res {
                    Ok(Ok(_)) => {
                        app.show_toast(format!("✓ 已创建集合 {name}"), cx);
                        let sch = app.data.current_schema.clone();
                        app.refresh_schema(sch, cx);
                    }
                    Ok(Err(e)) => app.show_toast(format!("创建集合失败：{e}"), cx),
                    Err(e) => app.show_toast(format!("创建集合失败：{e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn drop_mongo_collection(&mut self, collection: String, cx: &mut Context<Self>) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast("当前连接为只读模式，无法删除集合", cx);
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let payload = json!({ "op": "drop_collection", "collection": collection }).to_string();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res = rt
                    .spawn(async move { adapter.execute_sql(&payload, false).await })
                    .await;
                let _ = this.update_in(cx, |app, window, cx| {
                    if app.session_generation != session {
                        return;
                    }
                    match res {
                        Ok(Ok(_)) => {
                            let prev_active = app.data.active_tab_id.clone();
                            app.data.tabs.retain(|t| {
                                t.table_state
                                    .as_ref()
                                    .map(|ts| ts.table != collection)
                                    .unwrap_or(true)
                            });
                            app.purge_closed_table_tabs("", &collection);
                            app.sync_after_tab_close();
                            if !app
                                .data
                                .tabs
                                .iter()
                                .any(|t| t.id == app.data.active_tab_id)
                            {
                                app.data.active_tab_id = app
                                    .data
                                    .tabs
                                    .first()
                                    .map(|t| t.id.clone())
                                    .unwrap_or_default();
                            }
                            if app.data.active_tab_id != prev_active {
                                app.sync_inputs_for_active_tab(window, cx);
                            }
                            app.show_toast(format!("✓ 已删除集合 {collection}"), cx);
                            let sch = app.data.current_schema.clone();
                            app.refresh_schema(sch, cx);
                        }
                        Ok(Err(e)) => app.show_toast(format!("删除集合失败：{e}"), cx),
                        Err(e) => app.show_toast(format!("删除集合失败：{e}"), cx),
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    pub fn delete_mongo_doc(
        &mut self,
        collection: String,
        doc_id: String,
        cx: &mut Context<Self>,
    ) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast("当前连接为只读模式，无法删除文档", cx);
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let payload = json!({
            "op": "delete_one",
            "collection": collection,
            "id": doc_id,
        })
        .to_string();
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.execute_sql(&payload, false).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                match res {
                    Ok(Ok(_)) => {
                        app.data.active_modal = ActiveModal::None;
                        app.mongo_doc_state = None;
                        app.reload_active_table(cx);
                        app.show_toast(format!("已删除文档 {doc_id}"), cx);
                    }
                    Ok(Err(e)) => app.show_toast(format!("删除失败：{e}"), cx),
                    Err(e) => app.show_toast(format!("删除失败：{e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_mongo_doc(&mut self, cx: &mut Context<Self>) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast("当前连接为只读模式，无法保存文档", cx);
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let (collection, doc_id, raw_json) = {
            let Some(st) = self.mongo_doc_state.as_ref() else {
                return;
            };
            if st.busy || st.loading {
                return;
            }
            (
                st.collection.clone(),
                st.doc_id.clone(),
                st.editor.read(cx).text().to_string(),
            )
        };
        let parsed: Value = match serde_json::from_str(raw_json.trim()) {
            Ok(v @ Value::Object(_)) => v,
            Ok(_) => {
                if let Some(st) = self.mongo_doc_state.as_mut() {
                    st.error = Some("文档必须是一个合法的 JSON 对象 {...}".into());
                }
                cx.notify();
                return;
            }
            Err(e) => {
                if let Some(st) = self.mongo_doc_state.as_mut() {
                    st.error = Some(format!("JSON 解析失败：{e}"));
                }
                cx.notify();
                return;
            }
        };

        let payload = if let Some(id) = doc_id.clone() {
            json!({
                "op": "replace_one",
                "collection": collection,
                "id": id,
                "document": parsed,
            })
            .to_string()
        } else {
            json!({
                "op": "insert_one",
                "collection": collection,
                "document": parsed,
            })
            .to_string()
        };

        if let Some(st) = self.mongo_doc_state.as_mut() {
            st.busy = true;
            st.error = None;
        }
        cx.notify();

        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.execute_sql(&payload, false).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                if let Some(st) = app.mongo_doc_state.as_mut() {
                    st.busy = false;
                }
                match res {
                    Ok(Ok(_)) => {
                        app.data.active_modal = ActiveModal::None;
                        app.mongo_doc_state = None;
                        app.reload_active_table(cx);
                        app.show_toast(
                            if doc_id.is_some() {
                                "MongoDB 文档已更新"
                            } else {
                                "MongoDB 文档已插入"
                            },
                            cx,
                        );
                    }
                    Ok(Err(e)) => {
                        if let Some(st) = app.mongo_doc_state.as_mut() {
                            st.error = Some(format!("保存失败：{e}"));
                        }
                    }
                    Err(e) => {
                        if let Some(st) = app.mongo_doc_state.as_mut() {
                            st.error = Some(format!("保存失败：{e}"));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn modal_mongo_doc_editor(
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
                    .child(match &st.doc_id {
                        Some(id) => format!("集合：{} · _id: {}", st.collection, id),
                        None => format!("集合：{} · 插入新文档（未指定 _id 将自动生成 ObjectId）", st.collection),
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
                                        Err(e) => st.error = Some(format!("JSON 格式错误：{e}")),
                                    }
                                    cx.notify();
                                }
                            }))
                            .child("格式化 JSON"),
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
                    .child("正在拉取完整原始文档…")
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
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(6.0))
                        .bg(t.red_soft)
                        .text_color(t.red)
                        .text_size(t.fs_sm())
                        .child(err.clone()),
                )
            })
            .into_any_element();

        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(div().when_some(doc_id_del, |d, id| {
                d.child(
                    dialog_button("mongo-del-doc-btn", "删除此文档", false, t)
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
                        dialog_button("mongo-cancel-btn", "取消", false, t).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.data.active_modal = ActiveModal::None;
                                this.mongo_doc_state = None;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        dialog_button(
                            "mongo-save-btn",
                            if loading {
                                "读取中…"
                            } else if busy {
                                "保存中…"
                            } else if is_edit {
                                "保存文档"
                            } else {
                                "插入文档"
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
                "编辑 MongoDB 文档".into()
            } else {
                "新增 MongoDB 文档".into()
            },
            body,
            Some(footer),
            t,
            cx,
        )
    }
}
