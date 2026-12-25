use crate::adapter::postgres::format_sql;
use crate::adapter::DbDriver;
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::code_editor::{render_code_editor_box, CodeEditorBoxOptions};
use crate::ui::icons::hgi;
use crate::ui::state::{StructTab, TableSubview, TableTabState};
use crate::ui::theme::VeloTheme;
use gpui::{
    div, prelude::*, px, AnyElement, Context, InteractiveElement, ParentElement, Styled,
};
use gpui_component::scroll::ScrollableElement;


mod ddl_fmt;
pub use ddl_fmt::format_ddl;

impl TableTabState {
    pub(in crate::ui) fn sync_ddl_editor(
        &mut self,
        tab_size: u8,
        show_line_numbers: bool,
        uses_json: bool,
        window: &mut gpui::Window,
        cx: &mut Context<VeloDbApp>,
    ) {
        if self.subview != TableSubview::Structure || self.struct_tab != StructTab::Ddl {
            return;
        }
        let editor = self.ddl_editor.get_or_insert_with(|| {
            crate::ui::code_editor::new_code_editor_state(
                crate::ui::code_editor::CodeEditorOptions::json(show_line_numbers)
                    .language(if uses_json { "json" } else { "sql" })
                    .soft_wrap(self.ddl_soft_wrap),
                window,
                cx,
            )
        });
        if !self.ddl_needs_update {
            return;
        }
        let Some(st) = &self.structure else {
            return;
        };
        let text = if self.ddl_formatted {
            format_ddl(&st.ddl, tab_size)
        } else {
            st.ddl.clone()
        };
        editor.update(cx, |ed, cx| ed.set_value(text, window, cx));
        self.ddl_needs_update = false;
    }
}

impl VeloDbApp {
    pub fn render_structure_view(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(ts) = self.active_tab().and_then(|tab| tab.table_state.as_ref()) else {
            return div().into_any_element();
        };
        let s_tab = ts.struct_tab;
        let ddl_formatted = ts.ddl_formatted;
        let ddl_soft_wrap = ts.ddl_soft_wrap;
        let idx_count = ts
            .structure
            .as_ref()
            .map(|s| s.indexes.len())
            .unwrap_or(0);
        let has_ddl = ts
            .structure
            .as_ref()
            .is_some_and(|s| !s.ddl.is_empty());
        let can_alter = self.active_driver().supports_ddl()
            && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only);
        let target_full_table = if ts.schema.is_empty() {
            ts.table.clone()
        } else {
            format!("{}.{}", ts.schema, ts.table)
        };

        let seg_btn = |id: &'static str, label: String, target: StructTab| {
            let active = s_tab == target;
            div()
                .id(id)
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .text_size(t.fs_sm())
                .font_weight(gpui::FontWeight::MEDIUM)
                .cursor_pointer()
                .bg(if active {
                    t.panel_bg
                } else {
                    gpui::transparent_black()
                })
                .text_color(if active { t.text_1 } else { t.text_2 })
                .on_click(cx.listener(move |this, _, window, cx| {
                    let tab_size = this.data.settings.tab_size;
                    let show_lines = this.data.settings.show_line_numbers;
                    let uses_json = this.active_driver().uses_json();
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        ts.struct_tab = target;
                        ts.sync_ddl_editor(tab_size, show_lines, uses_json, window, cx);
                    }
                    cx.notify();
                }))
                .child(label)
        };

        let body: AnyElement = match (&ts.structure, s_tab) {
            (Some(st), StructTab::Columns) => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                // Sticky columns header
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .bg(t.titlebar_bg)
                        .border_b_1()
                        .border_color(t.border_strong)
                        .px(px(10.0))
                        .py(px(7.0))
                        .text_size(t.fs_md())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(div().w(px(180.0)).flex_shrink_0().child(tr("字段名", "Column")))
                        .child(div().w(px(150.0)).flex_shrink_0().child(tr("数据类型", "Type")))
                        .child(div().w(px(80.0)).flex_shrink_0().child(tr("可空", "Nullable")))
                        .child(div().w(px(180.0)).flex_shrink_0().child(tr("默认值", "Default")))
                        .child(div().flex_1().min_w_0().child(tr("备注", "Comment")))
                        .when(can_alter, |d| d.child(div().w(px(116.0)).flex_shrink_0())),
                )
                .child(
                    div()
                        .flex_1()
                        .overflow_y_scrollbar()
                        .flex()
                        .flex_col()
                        .children(st.columns.iter().enumerate().map(|(ci, c)| {
                            let is_pk = c.is_pk;
                            let is_fk = c.fk_table.is_some();
                            let col_name = c.name.clone();
                            let col_type = c.data_type.clone();
                            let col_nullable = c.nullable;
                            let col_default = c.default_expr.clone().unwrap_or_default();
                            let drop_col_name = col_name.clone();
                            div()
                                .flex()
                                .items_center()
                                .px(px(10.0))
                                .py(px(7.0))
                                .border_b_1()
                                .border_color(t.border)
                                .hover(|s| s.bg(t.row_hover))
                                .text_size(t.fs_md())
                                .child(
                                    div()
                                        .w(px(180.0))
                                        .flex_shrink_0()
                                        .pr(px(8.0))
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .when(is_pk, |d| {
                                            d.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .child(hgi("key", 12.0, t.amber)),
                                            )
                                        })
                                        .when(!is_pk && is_fk, |d| {
                                            d.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .child(hgi("link-up", 12.0, t.accent)),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .child(c.name.clone()),
                                        ),
                                )
                                .child(
                                    div().w(px(150.0)).flex_shrink_0().pr(px(8.0)).child(
                                        div()
                                            .max_w_full()
                                            .px(px(5.0))
                                            .py(px(1.0))
                                            .rounded(px(4.0))
                                            .bg(t.surface_2)
                                            .text_color(t.text_2)
                                            .text_size(t.fs_xs())
                                            .truncate()
                                            .child(c.data_type.clone()),
                                    ),
                                )
                                .child(
                                    div()
                                        .w(px(80.0))
                                        .flex_shrink_0()
                                        .text_color(t.text_2)
                                        .child(if c.nullable { "YES" } else { "NO" }),
                                )
                                .child(
                                    div()
                                        .w(px(180.0))
                                        .flex_shrink_0()
                                        .pr(px(8.0))
                                        .truncate()
                                        .text_color(t.text_2)
                                        .child(
                                            c.default_expr
                                                .clone()
                                                .unwrap_or_else(|| "-".into()),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(t.text_3)
                                        .child(c.comment.clone().unwrap_or_default()),
                                )
                                .when(can_alter, |row| {
                                    let drv = self.active_driver();
                                    let supports_col_comment = drv == DbDriver::Clickhouse
                                        || drv.is_postgres()
                                        || drv.is_mysql_family();
                                    let comment_col_name = col_name.clone();
                                    let comment_col_type = col_type.clone();
                                    let comment_init = c.comment.clone().unwrap_or_default();
                                    row.child(
                                        div()
                                            .w(px(116.0))
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .justify_end()
                                            .gap(px(4.0))
                                            .when(supports_col_comment, |btns| {
                                                btns.child(
                                                    div()
                                                        .id(("struct-comment-col", ci))
                                                        .px(px(5.0))
                                                        .py(px(2.0))
                                                        .rounded(px(4.0))
                                                        .bg(t.surface_2)
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.text_2)
                                                        .cursor_pointer()
                                                        .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                                        .on_click(cx.listener(move |this, _, window, cx| {
                                                            this.open_alter_structure_modal(
                                                                crate::ui::state::AlterStructureMode::AlterColumnComment {
                                                                    column_name: comment_col_name.clone(),
                                                                },
                                                                Some((
                                                                    comment_col_name.clone(),
                                                                    comment_col_type.clone(),
                                                                    col_nullable,
                                                                    comment_init.clone(),
                                                                )),
                                                                window,
                                                                cx,
                                                            );
                                                        }))
                                                        .child(tr("注", "Note")),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .id(("struct-edit-col", ci))
                                                    .px(px(6.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(t.surface_2)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_2)
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                                    .on_click(cx.listener(move |this, _, window, cx| {
                                                        this.open_alter_structure_modal(
                                                            crate::ui::state::AlterStructureMode::ModifyColumn {
                                                                original_name: col_name.clone(),
                                                            },
                                                            Some((
                                                                col_name.clone(),
                                                                col_type.clone(),
                                                                col_nullable,
                                                                col_default.clone(),
                                                            )),
                                                            window,
                                                            cx,
                                                        );
                                                    }))
                                                    .child(tr("改", "Edit")),
                                            )
                                            .child(
                                                div()
                                                    .id(("struct-drop-col", ci))
                                                    .px(px(6.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(t.surface_2)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.red)
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(t.red_soft))
                                                    .on_click(cx.listener(move |this, _, window, cx| {
                                                        this.open_alter_structure_modal(
                                                            crate::ui::state::AlterStructureMode::DropColumn {
                                                                column_name: drop_col_name.clone(),
                                                            },
                                                            None,
                                                            window,
                                                            cx,
                                                        );
                                                    }))
                                                    .child(tr("删", "Del")),
                                            ),
                                    )
                                })
                        })),
                )
                .into_any_element(),

            (Some(st), StructTab::Indexes) => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                // Sticky indexes header
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .bg(t.titlebar_bg)
                        .border_b_1()
                        .border_color(t.border_strong)
                        .px(px(10.0))
                        .py(px(7.0))
                        .text_size(t.fs_md())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(div().w(px(210.0)).flex_shrink_0().child(tr("索引名", "Index")))
                        .child(div().w(px(160.0)).flex_shrink_0().child(tr("字段", "Columns")))
                        .child(div().w(px(90.0)).flex_shrink_0().child(tr("类型", "Method")))
                        .child(div().w(px(70.0)).flex_shrink_0().child(tr("唯一", "Unique")))
                        .child(div().w(px(90.0)).flex_shrink_0().child(tr("体积", "Size")))
                        .child(div().flex_1().min_w_0().child(tr("扫描次数", "Scans")))
                        .when(can_alter, |d| d.child(div().w(px(52.0)).flex_shrink_0())),
                )
                .child(
                    div()
                        .flex_1()
                        .overflow_y_scrollbar()
                        .flex()
                        .flex_col()
                        .children(st.indexes.iter().enumerate().map(|(ii, x)| {
                            let idx_name = x.name.clone();
                            let can_drop_idx = can_alter && !idx_name.eq_ignore_ascii_case("PRIMARY");
                            div()
                                .flex()
                                .items_center()
                                .px(px(10.0))
                                .py(px(7.0))
                                .border_b_1()
                                .border_color(t.border)
                                .hover(|s| s.bg(t.row_hover))
                                .text_size(t.fs_md())
                                .child(
                                    div()
                                        .w(px(210.0))
                                        .flex_shrink_0()
                                        .pr(px(8.0))
                                        .truncate()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child(x.name.clone()),
                                )
                                .child(
                                    div()
                                        .w(px(160.0))
                                        .flex_shrink_0()
                                        .pr(px(8.0))
                                        .truncate()
                                        .child(x.columns.clone()),
                                )
                                .child(
                                    div()
                                        .w(px(90.0))
                                        .flex_shrink_0()
                                        .text_color(t.text_2)
                                        .child(x.method.clone()),
                                )
                                .child(
                                    div()
                                        .w(px(70.0))
                                        .flex_shrink_0()
                                        .child(if x.is_unique { "YES" } else { "NO" }),
                                )
                                .child(div().w(px(90.0)).flex_shrink_0().child(x.size.clone()))
                                .child(div().flex_1().min_w_0().text_color(t.green).child(x.scans.clone()))
                                .when(can_alter, |row| {
                                    row.child(
                                        div()
                                            .w(px(52.0))
                                            .flex_shrink_0()
                                            .flex()
                                            .justify_end()
                                            .when(can_drop_idx, |cell| {
                                                cell.child(
                                                    div()
                                                        .id(("struct-drop-idx", ii))
                                                        .px(px(6.0))
                                                        .py(px(2.0))
                                                        .rounded(px(4.0))
                                                        .bg(t.surface_2)
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.red)
                                                        .cursor_pointer()
                                                        .hover(|s| s.bg(t.red_soft))
                                                        .on_click(cx.listener(move |this, _, window, cx| {
                                                            this.open_alter_structure_modal(
                                                                crate::ui::state::AlterStructureMode::DropIndex {
                                                                    index_name: idx_name.clone(),
                                                                },
                                                                None,
                                                                window,
                                                                cx,
                                                            );
                                                        }))
                                                        .child(tr("删", "Del")),
                                                )
                                            }),
                                    )
                                })
                        })),
                )
                .into_any_element(),

            (Some(st), StructTab::Constraints) => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                // Sticky constraints header
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .bg(t.titlebar_bg)
                        .border_b_1()
                        .border_color(t.border_strong)
                        .px(px(10.0))
                        .py(px(7.0))
                        .text_size(t.fs_md())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(div().w(px(210.0)).flex_shrink_0().child(tr("约束名", "Constraint")))
                        .child(div().w(px(130.0)).flex_shrink_0().child(tr("类型", "Type")))
                        .child(div().flex_1().min_w_0().child(tr("定义", "Definition"))),
                )
                .child(
                    div()
                        .flex_1()
                        .overflow_y_scrollbar()
                        .flex()
                        .flex_col()
                        .children(st.constraints.iter().map(|c| {
                            div()
                                .flex()
                                .items_center()
                                .px(px(10.0))
                                .py(px(7.0))
                                .border_b_1()
                                .border_color(t.border)
                                .hover(|s| s.bg(t.row_hover))
                                .text_size(t.fs_md())
                                .child(
                                    div()
                                        .w(px(210.0))
                                        .flex_shrink_0()
                                        .pr(px(8.0))
                                        .truncate()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child(c.name.clone()),
                                )
                                .child(
                                    div()
                                        .w(px(130.0))
                                        .flex_shrink_0()
                                        .text_color(t.accent)
                                        .child(c.constraint_type.clone()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(t.text_2)
                                        .child(c.definition.clone()),
                                )
                        })),
                )
                .into_any_element(),

            (Some(_), StructTab::Ddl) => div()
                .flex_1()
                .min_h_0()
                .p(px(12.0))
                .when_some(ts.ddl_editor.as_ref(), |d, editor| {
                    d.child(render_code_editor_box(
                        editor,
                        CodeEditorBoxOptions::from_theme(t)
                            .bg(t.panel_bg)
                            .radius(px(8.0))
                            .readonly(true),
                    ))
                })
                .into_any_element(),

            (None, _) => div()
                .p(px(20.0))
                .text_color(t.text_3)
                .child(if ts.structure_error.is_some() {
                    tr("未能加载表结构", "Failed to load table structure")
                } else {
                    tr("正在加载表结构...", "Loading table structure…")
                })
                .into_any_element(),
        };

        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .child(
                div()
                    .px(px(12.0))
                    .py(px(7.0))
                    .border_b_1()
                    .border_color(t.border)
                    .bg(t.surface_1)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .p(px(2.0))
                            .rounded(px(6.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .child(seg_btn(
                                "st-cols",
                                tr("字段", "Columns").into(),
                                StructTab::Columns,
                            ))
                            .child(seg_btn(
                                "st-idxs",
                                tf!("索引 ({idx_count})", "Indexes ({idx_count})"),
                                StructTab::Indexes,
                            ))
                            .child(seg_btn(
                                "st-cons",
                                tr("约束与外键", "Constraints").into(),
                                StructTab::Constraints,
                            ))
                            .when(self.active_driver().supports_ddl(), |d| d.child(seg_btn("st-ddl", "DDL".into(), StructTab::Ddl))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(s_tab == StructTab::Ddl && has_ddl, |d| {
                                d.child(
                                    div()
                                        .id("ddl-format-toggle")
                                        .h(px(28.0))
                                        .px(px(10.0))
                                        .rounded(px(6.0))
                                        .bg(if ddl_formatted { t.accent_soft } else { t.surface_2 })
                                        .border_1()
                                        .border_color(if ddl_formatted { t.accent } else { t.border })
                                        .text_color(if ddl_formatted { t.accent } else { t.text_2 })
                                        .text_size(t.fs_md())
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(if ddl_formatted { t.accent_soft } else { t.surface_3 }))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            let tab_size = this.data.settings.tab_size;
                                            let show_lines = this.data.settings.show_line_numbers;
                                            let uses_json = this.active_driver().uses_json();
                                            let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) else {
                                                return;
                                            };
                                            ts.ddl_formatted = !ts.ddl_formatted;
                                            ts.ddl_needs_update = true;
                                            ts.sync_ddl_editor(tab_size, show_lines, uses_json, window, cx);
                                            cx.notify();
                                        }))
                                        .child(hgi("magic", 12.0, if ddl_formatted { t.accent } else { t.text_2 }))
                                        .child(if ddl_formatted {
                                            tr("已格式化", "Formatted")
                                        } else {
                                            tr("原始 DDL", "Raw DDL")
                                        }),
                                )
                                .child(
                                    div()
                                        .id("ddl-wrap-toggle")
                                        .h(px(28.0))
                                        .px(px(10.0))
                                        .rounded(px(6.0))
                                        .bg(if ddl_soft_wrap { t.accent_soft } else { t.surface_2 })
                                        .border_1()
                                        .border_color(if ddl_soft_wrap { t.accent } else { t.border })
                                        .text_color(if ddl_soft_wrap { t.accent } else { t.text_2 })
                                        .text_size(t.fs_md())
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(if ddl_soft_wrap { t.accent_soft } else { t.surface_3 }))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) else {
                                                return;
                                            };
                                            ts.ddl_soft_wrap = !ts.ddl_soft_wrap;
                                            let wrap = ts.ddl_soft_wrap;
                                            if let Some(ed) = ts.ddl_editor.as_ref() {
                                                ed.update(cx, |ed, cx| {
                                                    ed.set_soft_wrap(wrap, window, cx);
                                                });
                                            }
                                            cx.notify();
                                        }))
                                        .child(tr("换行", "Wrap")),
                                )
                                .child(
                                    div()
                                        .id("copy-ddl-btn")
                                        .h(px(28.0))
                                        .px(px(10.0))
                                        .rounded(px(6.0))
                                        .bg(t.surface_2)
                                        .border_1()
                                        .border_color(t.border)
                                        .text_color(t.text_1)
                                        .text_size(t.fs_md())
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.surface_3))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let Some(ts) = this.active_tab().and_then(|tab| tab.table_state.as_ref()) else {
                                                return;
                                            };
                                            let ddl = ts
                                                .ddl_editor
                                                .as_ref()
                                                .map(|ed| ed.read(cx).text().to_string())
                                                .or_else(|| ts.structure.as_ref().map(|s| s.ddl.clone()))
                                                .unwrap_or_default();
                                            if ddl.is_empty() {
                                                return;
                                            }
                                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(ddl));
                                            this.show_toast(
                                                tr(
                                                    "DDL 已复制到剪贴板",
                                                    "DDL copied to clipboard",
                                                ),
                                                cx,
                                            );
                                        }))
                                        .child(tr("复制 DDL", "Copy DDL")),
                                )
                            })
                            .when(s_tab == StructTab::Indexes && can_alter && self.active_driver() != crate::adapter::DbDriver::Clickhouse, |d| {
                                d.child(
                                    div()
                                        .id("create-index-btn")
                                        .h(px(28.0))
                                        .px(px(10.0))
                                        .rounded(px(6.0))
                                        .bg(t.accent)
                                        .text_color(gpui::white())
                                        .text_size(t.fs_md())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_alter_structure_modal(
                                                crate::ui::state::AlterStructureMode::CreateIndex,
                                                None,
                                                window,
                                                cx,
                                            );
                                        }))
                                        .child(hgi("plus", 13.0, gpui::white()))
                                        .child(tr("新建索引", "New Index")),
                                )
                            })
                            .when(
                                can_alter
                                    && s_tab == StructTab::Columns
                                    && (self.active_driver() == DbDriver::Clickhouse
                                        || self.active_driver().is_postgres()
                                        || self.active_driver().is_mysql_family()
                                        || self.active_driver() == DbDriver::Sqlserver),
                                |d| {
                                    d.child(self.toolbar_btn(
                                        "alter-table-comment-btn",
                                        tr("表注释", "Comment"),
                                        t,
                                        cx.listener(|this, _, window, cx| {
                                            this.open_alter_structure_modal(
                                                crate::ui::state::AlterStructureMode::AlterTableComment,
                                                None,
                                                window,
                                                cx,
                                            );
                                        }),
                                    ))
                                },
                            )
                            .when(can_alter && s_tab == StructTab::Constraints, |d| {
                                let drv = self.active_driver();
                                let supports_check = drv != DbDriver::Sqlite;
                                let supports_trigger = drv.is_postgres()
                                    || drv.is_mysql_family()
                                    || drv == DbDriver::Sqlite
                                    || drv == DbDriver::Sqlserver;
                                let supports_partition =
                                    drv.is_postgres() || drv.is_mysql_family();
                                d.when(supports_check, |b| {
                                    b.child(self.toolbar_btn(
                                        "add-check-constraint-btn",
                                        tr("+ CHECK", "+ CHECK"),
                                        t,
                                        cx.listener(|this, _, window, cx| {
                                            this.open_alter_structure_modal(
                                                crate::ui::state::AlterStructureMode::AddCheckConstraint,
                                                None,
                                                window,
                                                cx,
                                            );
                                        }),
                                    ))
                                })
                                .when(supports_trigger, |b| {
                                    b.child(self.toolbar_btn(
                                        "create-trigger-btn",
                                        tr("+ 触发器", "+ Trigger"),
                                        t,
                                        cx.listener(|this, _, window, cx| {
                                            this.open_alter_structure_modal(
                                                crate::ui::state::AlterStructureMode::CreateTrigger,
                                                Some(("INSERT".into(), "AFTER".into(), true, String::new())),
                                                window,
                                                cx,
                                            );
                                        }),
                                    ))
                                })
                                .when(supports_partition, |b| {
                                    b.child(self.toolbar_btn(
                                        "add-partition-btn",
                                        tr("+ 分区", "+ Partition"),
                                        t,
                                        cx.listener(|this, _, window, cx| {
                                            this.open_alter_structure_modal(
                                                crate::ui::state::AlterStructureMode::AddPartition,
                                                None,
                                                window,
                                                cx,
                                            );
                                        }),
                                    ))
                                })
                            })
                            .when(s_tab != StructTab::Indexes, |d| {
                                d.child(
                                    div()
                                        .id("add-col-draft-btn")
                                        .h(px(28.0))
                                        .px(px(10.0))
                                        .rounded(px(6.0))
                                        .bg(t.accent)
                                        .text_color(gpui::white())
                                        .text_size(t.fs_md())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if can_alter {
                                                this.open_alter_structure_modal(
                                                    crate::ui::state::AlterStructureMode::AddColumn,
                                                    None,
                                                    window,
                                                    cx,
                                                );
                                            } else {
                                                let draft = format!(
                                                    "ALTER TABLE {target_full_table} ADD COLUMN new_column VARCHAR(255);"
                                                );
                                                this.add_sql_tab_with_sql(draft, window, cx);
                                                this.show_toast(
                                                    tr(
                                                        "已在 SQL 标签页打开 ALTER TABLE 草稿",
                                                        "Opened ALTER TABLE draft in SQL tab",
                                                    ),
                                                    cx,
                                                );
                                            }
                                        }))
                                        .child(hgi("plus", 13.0, gpui::white()))
                                        .child(tr("新增字段", "Add Column")),
                                )
                            }),
                    ),
            )
            .child(body)
            .into_any_element()
    }
}


#[cfg(test)]
mod tests;
