use crate::adapter::{ColumnDef, DbDriver, IndexDef, TableStructure};
use crate::ui::app::VeloDbApp;
use crate::ui::icons::hgi;
use crate::ui::modals::dialog_button;
use crate::ui::sidebar::{build_sidebar_tooltip, matches_search_query, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::state::{ActiveModal, SchemaDiffItem, SchemaDiffKind, SchemaDiffState};
use crate::ui::theme::VeloTheme;
use gpui::{
    deferred, div, prelude::*, px, AnyElement, Context, Focusable, InteractiveElement,
    MouseButton, ParentElement, Styled,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use std::collections::BTreeMap;

const SCHEMA_DIFF_SOURCE_DROPDOWN: &str = "sd-source";
const SCHEMA_DIFF_TARGET_DROPDOWN: &str = "sd-target";

fn has_multiple_schemas(tables: &[(String, String)]) -> bool {
    let Some(first) = tables.first() else {
        return false;
    };
    tables.iter().any(|(schema, _)| schema != &first.0)
}

fn format_table_label(table: &(String, String), multi_schema: bool) -> String {
    if multi_schema && !table.0.is_empty() {
        format!("{}.{}", table.0, table.1)
    } else {
        table.1.clone()
    }
}

fn filter_tables(tables: &[(String, String)], query: &str) -> Vec<(String, String)> {
    tables
        .iter()
        .filter(|(schema, table)| matches_search_query(schema, table, query))
        .cloned()
        .collect()
}

pub(super) fn compute_schema_diff(
    source: &TableStructure,
    target: &TableStructure,
    driver: DbDriver,
) -> (Vec<SchemaDiffItem>, String) {
    let mut items = Vec::new();
    let mut sql_lines = Vec::new();
    let q_tbl = if target.schema.is_empty() || driver == DbDriver::Sqlite {
        driver.quote_ident(&target.table)
    } else {
        format!(
            "{}.{}",
            driver.quote_ident(&target.schema),
            driver.quote_ident(&target.table)
        )
    };

    let src_cols: BTreeMap<String, &ColumnDef> = source
        .columns
        .iter()
        .map(|c| (c.name.to_ascii_lowercase(), c))
        .collect();
    let dst_cols: BTreeMap<String, &ColumnDef> = target
        .columns
        .iter()
        .map(|c| (c.name.to_ascii_lowercase(), c))
        .collect();

    // 1. Added & modified columns
    for col in source.columns.iter() {
        let key = col.name.to_ascii_lowercase();
        let q_col = driver.quote_ident(&col.name);
        match dst_cols.get(&key) {
            None => {
                let null_sql = if col.nullable { "" } else { " NOT NULL" };
                let def_sql = col
                    .default_expr
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(|d| format!(" DEFAULT {d}"))
                    .unwrap_or_default();
                let stmt = format!(
                    "ALTER TABLE {q_tbl} ADD COLUMN {q_col} {}{null_sql}{def_sql};",
                    col.data_type
                );
                items.push(SchemaDiffItem {
                    kind: SchemaDiffKind::Added,
                    category: "列",
                    name: col.name.clone(),
                    detail: format!("{}{null_sql}{def_sql}", col.data_type),
                });
                sql_lines.push(stmt);
            }
            Some(dst) => {
                let mut diffs = Vec::new();
                if !col.data_type.eq_ignore_ascii_case(&dst.data_type) {
                    diffs.push(format!("类型: {} → {}", dst.data_type, col.data_type));
                }
                if col.nullable != dst.nullable {
                    diffs.push(format!(
                        "可空: {} → {}",
                        if dst.nullable { "NULL" } else { "NOT NULL" },
                        if col.nullable { "NULL" } else { "NOT NULL" }
                    ));
                }
                if col.default_expr != dst.default_expr {
                    diffs.push(format!(
                        "默认值: {} → {}",
                        dst.default_expr.as_deref().unwrap_or("无"),
                        col.default_expr.as_deref().unwrap_or("无")
                    ));
                }
                if !diffs.is_empty() {
                    items.push(SchemaDiffItem {
                        kind: SchemaDiffKind::Changed,
                        category: "列",
                        name: col.name.clone(),
                        detail: diffs.join(" · "),
                    });
                    let null_sql = if col.nullable { "NULL" } else { "NOT NULL" };
                    let def_sql = col
                        .default_expr
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .map(|d| format!(" DEFAULT {d}"))
                        .unwrap_or_default();
                    if driver.is_mysql_family() {
                        sql_lines.push(format!(
                            "ALTER TABLE {q_tbl} MODIFY COLUMN {q_col} {} {null_sql}{def_sql};",
                            col.data_type
                        ));
                    } else if driver.is_postgres() {
                        if !col.data_type.eq_ignore_ascii_case(&dst.data_type) {
                            sql_lines.push(format!(
                                "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} TYPE {};",
                                col.data_type
                            ));
                        }
                        if col.nullable != dst.nullable {
                            sql_lines.push(format!(
                                "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} {};",
                                if col.nullable {
                                    "DROP NOT NULL"
                                } else {
                                    "SET NOT NULL"
                                }
                            ));
                        }
                        if col.default_expr != dst.default_expr {
                            if let Some(d) = col
                                .default_expr
                                .as_deref()
                                .filter(|s| !s.trim().is_empty())
                            {
                                sql_lines.push(format!(
                                    "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} SET DEFAULT {d};"
                                ));
                            } else {
                                sql_lines.push(format!(
                                    "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} DROP DEFAULT;"
                                ));
                            }
                        }
                    } else {
                        sql_lines.push(format!(
                            "-- 请手动修改列 {}: {}",
                            col.name,
                            diffs.join(", ")
                        ));
                    }
                }
            }
        }
    }

    // 2. Dropped columns
    for dst in target.columns.iter() {
        let key = dst.name.to_ascii_lowercase();
        if !src_cols.contains_key(&key) {
            let q_col = driver.quote_ident(&dst.name);
            items.push(SchemaDiffItem {
                kind: SchemaDiffKind::Removed,
                category: "列",
                name: dst.name.clone(),
                detail: format!("目标表多余列 ({})", dst.data_type),
            });
            sql_lines.push(format!("ALTER TABLE {q_tbl} DROP COLUMN {q_col};"));
        }
    }

    // 3. Indexes diff (skip primary key constraint indexes like PRIMARY or *_pkey)
    let is_pk_index = |name: &str| -> bool {
        name.eq_ignore_ascii_case("PRIMARY") || name.to_ascii_lowercase().ends_with("_pkey")
    };
    let src_idx: BTreeMap<String, &IndexDef> = source
        .indexes
        .iter()
        .filter(|i| !is_pk_index(&i.name))
        .map(|i| (i.name.to_ascii_lowercase(), i))
        .collect();
    let dst_idx: BTreeMap<String, &IndexDef> = target
        .indexes
        .iter()
        .filter(|i| !is_pk_index(&i.name))
        .map(|i| (i.name.to_ascii_lowercase(), i))
        .collect();

    for idx in source.indexes.iter().filter(|i| !is_pk_index(&i.name)) {
        let key = idx.name.to_ascii_lowercase();
        if !dst_idx.contains_key(&key) {
            let uniq = if idx.is_unique { "UNIQUE " } else { "" };
            let q_idx = driver.quote_ident(&idx.name);
            items.push(SchemaDiffItem {
                kind: SchemaDiffKind::Added,
                category: "索引",
                name: idx.name.clone(),
                detail: format!("{uniq}({})", idx.columns),
            });
            sql_lines.push(format!(
                "CREATE {uniq}INDEX {q_idx} ON {q_tbl} ({});",
                idx.columns
            ));
        }
    }
    for idx in target.indexes.iter().filter(|i| !is_pk_index(&i.name)) {
        let key = idx.name.to_ascii_lowercase();
        if !src_idx.contains_key(&key) {
            let q_idx = driver.quote_ident(&idx.name);
            items.push(SchemaDiffItem {
                kind: SchemaDiffKind::Removed,
                category: "索引",
                name: idx.name.clone(),
                detail: format!("目标表多余索引 ({})", idx.columns),
            });
            if driver.is_mysql_family() {
                sql_lines.push(format!("DROP INDEX {q_idx} ON {q_tbl};"));
            } else {
                sql_lines.push(format!("DROP INDEX {q_idx};"));
            }
        }
    }

    (items, sql_lines.join("\n"))
}

impl VeloDbApp {
    pub fn open_schema_diff_modal(
        &mut self,
        initial_source: Option<(String, String)>,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let tables: Vec<(String, String)> = self
            .data
            .schema_objects
            .values()
            .flat_map(|v| v.iter())
            .filter(|o| o.object_type == crate::adapter::SchemaObjectType::Table)
            .map(|o| (o.schema.clone(), o.name.clone()))
            .collect();
        if tables.len() < 2 {
            self.show_toast("当前库中至少需要 2 张表才能进行结构对比", cx);
            return;
        }
        let source = initial_source.unwrap_or_else(|| tables[0].clone());
        let target = tables
            .iter()
            .find(|t| *t != &source)
            .cloned()
            .unwrap_or_else(|| tables[0].clone());
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索表名…"));
        cx.subscribe_in(&search_input, window, |this, _, ev: &InputEvent, _, cx| {
            match ev {
                InputEvent::Change => {
                    if let Some(st) = this.schema_diff_state.as_mut() {
                        st.picker_highlight = 0;
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.confirm_highlighted_schema_diff_table(cx);
                }
                _ => {}
            }
        })
        .detach();
        self.data.open_dropdown = None;
        self.schema_diff_state = Some(SchemaDiffState {
            tables,
            source,
            target,
            search_input,
            picker_highlight: 0,
            items: Vec::new(),
            migration_sql: String::new(),
            busy: false,
            compared: false,
            error: None,
            req_id: 0,
        });
        self.data.active_modal = ActiveModal::SchemaDiff;
        self.run_schema_diff(cx);
        cx.notify();
    }

    fn schema_diff_active_picker(&self) -> Option<bool> {
        if self.data.active_modal != ActiveModal::SchemaDiff {
            return None;
        }
        match self.data.open_dropdown {
            Some(SCHEMA_DIFF_SOURCE_DROPDOWN) => Some(true),
            Some(SCHEMA_DIFF_TARGET_DROPDOWN) => Some(false),
            _ => None,
        }
    }

    fn select_schema_diff_table(
        &mut self,
        is_source: bool,
        table: (String, String),
        cx: &mut Context<Self>,
    ) {
        self.data.open_dropdown = None;
        if let Some(st) = self.schema_diff_state.as_mut() {
            if is_source {
                st.source = table;
            } else {
                st.target = table;
            }
        }
        self.run_schema_diff(cx);
    }

    fn confirm_highlighted_schema_diff_table(&mut self, cx: &mut Context<Self>) {
        let Some(is_source) = self.schema_diff_active_picker() else {
            return;
        };
        let selected = self.schema_diff_state.as_ref().and_then(|st| {
            let query = st.search_input.read(cx).value();
            let filtered = filter_tables(&st.tables, &query);
            if filtered.is_empty() {
                None
            } else {
                let idx = st.picker_highlight.min(filtered.len() - 1);
                Some(filtered[idx].clone())
            }
        });
        if let Some(table) = selected {
            self.select_schema_diff_table(is_source, table, cx);
        }
    }

    pub(super) fn handle_schema_diff_picker_key(
        &mut self,
        key: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.schema_diff_active_picker().is_none() {
            return false;
        }
        match key {
            "down" => {
                if let Some(st) = self.schema_diff_state.as_ref() {
                    let query = st.search_input.read(cx).value();
                    let len = filter_tables(&st.tables, &query).len();
                    if len > 0 {
                        let next = (st.picker_highlight + 1) % len;
                        if let Some(st_mut) = self.schema_diff_state.as_mut() {
                            st_mut.picker_highlight = next;
                        }
                        cx.notify();
                    }
                }
                true
            }
            "up" => {
                if let Some(st) = self.schema_diff_state.as_ref() {
                    let query = st.search_input.read(cx).value();
                    let len = filter_tables(&st.tables, &query).len();
                    if len > 0 {
                        let next = (st.picker_highlight + len - 1) % len;
                        if let Some(st_mut) = self.schema_diff_state.as_mut() {
                            st_mut.picker_highlight = next;
                        }
                        cx.notify();
                    }
                }
                true
            }
            "enter" => {
                self.confirm_highlighted_schema_diff_table(cx);
                true
            }
            "escape" => {
                self.data.open_dropdown = None;
                cx.notify();
                true
            }
            _ => false,
        }
    }

    fn run_schema_diff(&mut self, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let (src, dst, req_id) = {
            let Some(st) = self.schema_diff_state.as_mut() else {
                return;
            };
            st.req_id = st.req_id.wrapping_add(1);
            st.busy = true;
            st.error = None;
            (st.source.clone(), st.target.clone(), st.req_id)
        };
        let driver = self.active_driver();
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let s = adapter.get_table_structure(&src.0, &src.1).await?;
                    let t = adapter.get_table_structure(&dst.0, &dst.1).await?;
                    Ok::<_, crate::adapter::AdapterError>((s, t))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let Some(st) = app.schema_diff_state.as_mut() else {
                    return;
                };
                if st.req_id != req_id {
                    return;
                }
                st.busy = false;
                match res {
                    Ok(Ok((s, t))) => {
                        let (items, sql) = compute_schema_diff(&s, &t, driver);
                        st.items = items;
                        st.migration_sql = sql;
                        st.compared = true;
                    }
                    Ok(Err(e)) => st.error = Some(format!("加载表结构失败：{e}")),
                    Err(e) => st.error = Some(format!("加载表结构失败：{e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn modal_schema_diff(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = self.schema_diff_state.as_ref() else {
            return div().into_any_element();
        };
        let sql_copy = st.migration_sql.clone();
        let sql_open = st.migration_sql.clone();
        let multi_schema = has_multiple_schemas(&st.tables);
        let search_query = st.search_input.read(cx).value();
        let filtered_tables = if self.data.open_dropdown.is_some() {
            filter_tables(&st.tables, &search_query)
        } else {
            Vec::new()
        };
        let highlighted_idx = if filtered_tables.is_empty() {
            0
        } else {
            st.picker_highlight.min(filtered_tables.len() - 1)
        };
        let swap_tip_theme = *t;

        let picker_row = |label: &'static str,
                          id: &'static str,
                          current: &(String, String),
                          other: &(String, String),
                          is_source: bool| {
            let is_open = self.data.open_dropdown == Some(id);
            let current_label = format_table_label(current, multi_schema);
            let other_tag = if is_source { "目标" } else { "基准" };
            let other_table = other.clone();
            let current_table = current.clone();
            let menu_id = gpui::SharedString::from(format!("{id}-menu"));
            let scroll_id = gpui::SharedString::from(format!("{id}-scroll"));

            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(div().text_size(t.fs_xs()).text_color(t.text_3).child(label))
                .child(
                    div()
                        .relative()
                        .w_full()
                        .child(
                            div()
                                .id(id)
                                .w_full()
                                .h(t.control_h())
                                .px(px(10.0))
                                .rounded(px(6.0))
                                .bg(t.surface_1)
                                .border_1()
                                .border_color(if is_open { t.accent } else { t.border })
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .text_size(t.fs_sm())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(t.text_1)
                                .cursor_pointer()
                                .hover(|s| s.border_color(t.border_strong))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        if this.data.open_dropdown == Some(id) {
                                            this.data.open_dropdown = None;
                                        } else {
                                            this.data.open_dropdown = Some(id);
                                            if let Some(st) = this.schema_diff_state.as_mut() {
                                                st.picker_highlight = 0;
                                                let search_inp = st.search_input.clone();
                                                search_inp
                                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                                search_inp.focus_handle(cx).focus(window, cx);
                                            }
                                        }
                                        cx.notify();
                                    }),
                                )
                                .on_click(|_, _, cx| cx.stop_propagation())
                                .child(div().flex_1().min_w_0().truncate().child(current_label))
                                .child(hgi("arrow-down", 12.0, t.text_3)),
                        )
                        .when(is_open, |d| {
                            d.child(
                                deferred(
                                    div()
                                        .id(menu_id)
                                        .absolute()
                                        .top(t.control_h() + px(4.0))
                                        .left_0()
                                        .right_0()
                                        .occlude()
                                        .rounded(px(8.0))
                                        .bg(t.panel_bg)
                                        .border_1()
                                        .border_color(t.border_strong)
                                        .shadow_lg()
                                        .flex()
                                        .flex_col()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(|_, _, cx| cx.stop_propagation())
                                        .child(
                                            div()
                                                .px(px(8.0))
                                                .py(px(6.0))
                                                .border_b_1()
                                                .border_color(t.border)
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(hgi("search", 13.0, t.text_3))
                                                .child(
                                                    div().flex_1().min_w_0().child(
                                                        Input::new(&st.search_input)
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
                                                .id(scroll_id)
                                                .max_h(px(240.0))
                                                .overflow_y_scrollbar()
                                                .p(px(4.0))
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.0))
                                                .when(filtered_tables.is_empty(), |d| {
                                                    d.child(
                                                        div()
                                                            .px(px(8.0))
                                                            .py(px(14.0))
                                                            .text_center()
                                                            .text_size(t.fs_sm())
                                                            .text_color(t.text_3)
                                                            .child("没有匹配的数据表"),
                                                    )
                                                })
                                                .children(
                                                    filtered_tables.iter().enumerate().map(
                                                        |(idx, tbl)| {
                                                            let active = tbl == &current_table;
                                                            let is_other = tbl == &other_table;
                                                            let highlighted = idx == highlighted_idx;
                                                            let opt_label =
                                                                format_table_label(tbl, multi_schema);
                                                            let opt_table = tbl.clone();
                                                            div()
                                                                .id(gpui::SharedString::from(
                                                                    format!("{id}-opt-{idx}"),
                                                                ))
                                                                .px(px(8.0))
                                                                .py(px(6.0))
                                                                .rounded(px(5.0))
                                                                .flex()
                                                                .items_center()
                                                                .justify_between()
                                                                .gap(px(8.0))
                                                                .text_size(t.fs_sm())
                                                                .cursor_pointer()
                                                                .bg(if active {
                                                                    t.accent_soft
                                                                } else if highlighted {
                                                                    t.surface_2
                                                                } else {
                                                                    gpui::transparent_black()
                                                                })
                                                                .text_color(if active {
                                                                    t.accent
                                                                } else {
                                                                    t.text_1
                                                                })
                                                                .font_weight(if active {
                                                                    gpui::FontWeight::SEMIBOLD
                                                                } else {
                                                                    gpui::FontWeight::NORMAL
                                                                })
                                                                .hover(|s| s.bg(t.surface_2))
                                                                .on_mouse_down(
                                                                    MouseButton::Left,
                                                                    cx.listener(
                                                                        move |this, _, _, cx| {
                                                                            cx.stop_propagation();
                                                                            this.select_schema_diff_table(
                                                                                is_source,
                                                                                opt_table.clone(),
                                                                                cx,
                                                                            );
                                                                        },
                                                                    ),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .flex_1()
                                                                        .min_w_0()
                                                                        .truncate()
                                                                        .child(opt_label),
                                                                )
                                                                .when(is_other && !active, |d| {
                                                                    d.child(
                                                                        div()
                                                                            .px(px(5.0))
                                                                            .py(px(1.0))
                                                                            .rounded(px(4.0))
                                                                            .bg(t.surface_2)
                                                                            .text_color(t.text_3)
                                                                            .text_size(t.fs_xs())
                                                                            .child(other_tag),
                                                                    )
                                                                })
                                                                .when(active, |d| {
                                                                    d.child(
                                                                        div()
                                                                            .text_size(t.fs_xs())
                                                                            .child("✓"),
                                                                    )
                                                                })
                                                        },
                                                    ),
                                                ),
                                        ),
                                )
                                .with_priority(20),
                            )
                        }),
                )
        };

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(8.0))
                    .child(picker_row(
                        "基准表 (Source)",
                        SCHEMA_DIFF_SOURCE_DROPDOWN,
                        &st.source,
                        &st.target,
                        true,
                    ))
                    .child(
                        div()
                            .id("sd-swap")
                            .h(t.control_h())
                            .px(px(6.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(t.text_3)
                            .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                            .tooltip(move |window, cx| {
                                build_sidebar_tooltip(
                                    "交换基准表与目标表".to_string(),
                                    swap_tip_theme,
                                    window,
                                    cx,
                                )
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.data.open_dropdown = None;
                                if let Some(st) = this.schema_diff_state.as_mut() {
                                    std::mem::swap(&mut st.source, &mut st.target);
                                }
                                this.run_schema_diff(cx);
                            }))
                            .child("→"),
                    )
                    .child(picker_row(
                        "目标表 (Target)",
                        SCHEMA_DIFF_TARGET_DROPDOWN,
                        &st.target,
                        &st.source,
                        false,
                    )),
            )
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
            .child(
                div()
                    .h(px(180.0))
                    .rounded(px(7.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .overflow_y_scrollbar()
                    .p(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .when(st.busy, |d| {
                        d.child(div().text_size(t.fs_sm()).text_color(t.text_3).child("正在对比表结构…"))
                    })
                    .when(!st.busy && st.compared && st.items.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(t.fs_sm())
                                .text_color(t.green)
                                .child("✓ 两张表的列与索引结构完全一致"),
                        )
                    })
                    .children(st.items.iter().enumerate().map(|(i, item)| {
                        let (badge, bg, fg) = match item.kind {
                            SchemaDiffKind::Added => ("+ 新增", t.green_soft, t.green),
                            SchemaDiffKind::Removed => ("- 删除", t.red_soft, t.red),
                            SchemaDiffKind::Changed => ("~ 变更", t.amber_soft, t.amber),
                        };
                        div()
                            .id(("sd-item", i))
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(5.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(t.fs_sm())
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(bg)
                                    .text_color(fg)
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(badge),
                            )
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(item.category),
                            )
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.text_1)
                                    .child(item.name.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_2)
                                    .child(item.detail.clone()),
                            )
                    })),
            )
            .when(!st.migration_sql.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child("生成的迁移 SQL（将目标表同步为基准表结构）"),
                        )
                        .child(
                            div()
                                .max_h(px(130.0))
                                .overflow_y_scrollbar()
                                .p(px(10.0))
                                .rounded(px(6.0))
                                .bg(t.surface_1)
                                .border_1()
                                .border_color(t.border)
                                .text_size(t.fs_xs())
                                .text_color(t.text_1)
                                .child(st.migration_sql.clone()),
                        ),
                )
            })
            .into_any_element();

        let has_sql = !st.migration_sql.is_empty();
        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(div().when(has_sql, |d| {
                d.child(
                    dialog_button("sd-copy-sql", "复制 SQL", false, t).on_click(cx.listener(
                        move |this, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                sql_copy.clone(),
                            ));
                            this.show_toast("已复制迁移 SQL", cx);
                        },
                    )),
                )
            }))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        dialog_button("sd-close", "关闭", false, t).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.data.open_dropdown = None;
                                this.data.active_modal = ActiveModal::None;
                                this.schema_diff_state = None;
                                cx.notify();
                            },
                        )),
                    )
                    .when(has_sql, |d| {
                        d.child(
                            dialog_button("sd-open-sql", "在 SQL 工作台打开", true, t).on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.data.open_dropdown = None;
                                    this.data.active_modal = ActiveModal::None;
                                    this.schema_diff_state = None;
                                    this.add_sql_tab_with_sql(
                                        sql_open.clone(),
                                        window,
                                        cx,
                                    );
                                }),
                            ),
                        )
                    }),
            )
            .into_any_element();

        self.modal_shell(
            "schema-diff-modal",
            680.0,
            "表结构差异对比 (Schema Diff)".into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(name: &str, data_type: &str, nullable: bool) -> ColumnDef {
        ColumnDef {
            name: name.into(),
            data_type: data_type.into(),
            is_pk: name == "id",
            fk_table: None,
            fk_column: None,
            nullable,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        }
    }

    #[test]
    fn computes_column_and_index_diff_with_alter_sql() {
        let src = TableStructure {
            schema: "public".into(),
            table: "users_v2".into(),
            columns: vec![
                col("id", "int8", false),
                col("email", "varchar(255)", false),
                col("phone", "varchar(32)", true),
            ]
            .into(),
            indexes: vec![IndexDef {
                name: "idx_users_phone".into(),
                columns: "phone".into(),
                is_unique: false,
                method: "btree".into(),
                size: String::new(),
                scans: String::new(),
            }],
            constraints: Vec::new(),
            ddl: String::new(),
        };
        let dst = TableStructure {
            schema: "public".into(),
            table: "users".into(),
            columns: vec![
                col("id", "int8", false),
                col("email", "varchar(128)", true),
                col("legacy", "text", true),
            ]
            .into(),
            indexes: Vec::new(),
            constraints: Vec::new(),
            ddl: String::new(),
        };
        let (items, sql) = compute_schema_diff(&src, &dst, DbDriver::Postgres);
        assert!(items.iter().any(|i| i.kind == SchemaDiffKind::Added && i.name == "phone"));
        assert!(items.iter().any(|i| i.kind == SchemaDiffKind::Changed && i.name == "email"));
        assert!(items.iter().any(|i| i.kind == SchemaDiffKind::Removed && i.name == "legacy"));
        assert!(sql.contains("ADD COLUMN \"phone\""));
        assert!(sql.contains("ALTER COLUMN \"email\" TYPE varchar(255)"));
        assert!(sql.contains("DROP COLUMN \"legacy\""));
        assert!(sql.contains("CREATE INDEX \"idx_users_phone\""));
    }

    #[test]
    fn filters_and_formats_schema_diff_tables() {
        let single_schema = vec![
            ("mtp".into(), "activity".into()),
            ("mtp".into(), "agent".into()),
            ("mtp".into(), "user_orders".into()),
        ];
        assert!(!has_multiple_schemas(&single_schema));
        assert_eq!(format_table_label(&single_schema[0], false), "activity");
        assert_eq!(
            filter_tables(&single_schema, "ag"),
            vec![("mtp".into(), "agent".into())]
        );
        assert_eq!(
            filter_tables(&single_schema, "uo"),
            vec![("mtp".into(), "user_orders".into())]
        );

        let multi_schema = vec![
            ("public".into(), "users".into()),
            ("analytics".into(), "users".into()),
        ];
        assert!(has_multiple_schemas(&multi_schema));
        assert_eq!(format_table_label(&multi_schema[1], true), "analytics.users");
        assert_eq!(
            filter_tables(&multi_schema, "ana users"),
            vec![("analytics".into(), "users".into())]
        );
    }
}
