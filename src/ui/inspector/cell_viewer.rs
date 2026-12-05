use super::*;

impl VeloDbApp {
    pub(super) fn render_inspector_cell_status_and_viewer(
        &self,
        inspector_editor: &gpui::Entity<gpui_component::input::EditorState>,
        view_mode: InspectorViewMode,
        content_state: &InspectorContentState,
        can_stage: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement) {
            let status_bar = match content_state {
                InspectorContentState::Null => div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(t.fs_sm())
                    .text_color(t.text_3)
                    .child(tr("当前值为 SQL NULL", "Value is SQL NULL"))
                    .into_any_element(),
                InspectorContentState::ValidJson {
                    summary, byte_len, ..
                } => div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .text_size(t.fs_sm())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(t.green)
                            .child(tf!("✓ 合法 JSON · {summary}", "✓ Valid JSON · {summary}")),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(t.text_3)
                            .child(format_byte_size(*byte_len)),
                    )
                    .into_any_element(),
                InspectorContentState::InvalidJson {
                    line,
                    col,
                    message,
                    byte_len,
                } => {
                    let tip = message.clone();
                    let tip_theme = *t;
                    div()
                        .id("insp-json-err-status")
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .px(px(7.0))
                        .py(px(3.0))
                        .rounded(px(5.0))
                        .bg(t.red_soft)
                        .text_size(t.fs_sm())
                        .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                        .tooltip(move |window, cx| {
                            build_sidebar_tooltip(tip.clone(), tip_theme, window, cx)
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(t.red)
                                .child(tf!(
                                    "✗ JSON 错误 (L{line}:C{col}): {message}",
                                    "✗ JSON Error (L{line}:C{col}): {message}"
                                )),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(t.text_3)
                                .child(format_byte_size(*byte_len)),
                        )
                        .into_any_element()
                }
                InspectorContentState::PlainText { chars, lines } => div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(t.fs_sm())
                    .text_color(t.text_3)
                    .child(tf!(
                        "纯文本 · {chars} 字符 · {lines} 行",
                        "Plain text · {chars} chars · {lines} lines"
                    ))
                    .into_any_element(),
            };

            let main_viewer: AnyElement = match (view_mode, content_state) {
                (InspectorViewMode::Tree, InspectorContentState::ValidJson { value, .. }) => {
                    let layout = self.inspector_tree.rows(value);
                    let truncated = layout.truncated;
                    let root = Rc::clone(value);
                    let theme = *t;
                    let list = gpui::uniform_list(
                        "inspector-tree",
                        layout.rows.len(),
                        cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                            range.map(|ix| Self::render_tree_row(&layout.rows[ix], ix, &root, &theme, cx))
                                .collect()
                        }),
                    )
                    .size_full()
                    .track_scroll(&self.inspector_tree.scroll);
                    div()
                        .flex_1()
                        .min_h(px(160.0))
                        .rounded(px(9.0))
                        .bg(t.panel_bg)
                        .border_1()
                        .border_color(t.border)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(
                            div().flex_1().min_h_0().relative().py(px(6.0)).px(px(6.0))
                                .child(list)
                                .child(
                                    div().absolute().inset_0().child(
                                        Scrollbar::vertical(&self.inspector_tree.scroll).viewport_from_layout(),
                                    ),
                                ),
                        )
                        .when(truncated, |d| {
                            d.child(
                                div().px(px(8.0)).py(px(6.0))
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_3)
                                    .child(tr(
                                        "仅展示前 800 个节点，请折叠节点或切换到源码查看全部",
                                        "Showing first 800 nodes; collapse nodes or switch to Source to view all",
                                    )),
                            )
                        })
                        .into_any_element()
                }
                _ => render_code_editor_box(
                    inspector_editor,
                    CodeEditorBoxOptions::from_theme(t)
                        .bg(t.panel_bg)
                        .border_color(if matches!(
                            content_state,
                            InspectorContentState::InvalidJson { .. }
                        ) {
                            t.red
                        } else {
                            t.border
                        })
                        .radius(px(9.0))
                        .readonly(!can_stage)
                        .min_height(px(160.0)),
                ),
            };
        (status_bar, main_viewer)
    }
}
