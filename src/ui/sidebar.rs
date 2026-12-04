use crate::adapter::{SchemaObject, SchemaObjectType};
use crate::i18n::{schema_group_label, tr};
use crate::tf;
use crate::ui::app::{ConnectionLoadKind, VeloDbApp};
use crate::ui::icons::hgi;
use crate::ui::state::{TabKind, TableDangerAction, TableSubview};
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    deferred, div, prelude::*, px, uniform_list, AnyElement, AnyView, App, Context, Focusable,
    InteractiveElement, MouseButton, ParentElement, Styled, Window,
};
use gpui_component::input::Input;
use gpui_component::scroll::{ScrollableElement, Scrollbar};
use gpui_component::tooltip::Tooltip;
use gpui_component::InteractiveElementExt;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

pub(crate) const SIDEBAR_TOOLTIP_DELAY: Duration = Duration::from_millis(250);
pub(crate) const FAVORITES_GROUP_NAME: &str = "收藏";

#[derive(Clone)]
struct DraggedTab {
    tab_id: String,
    from_idx: usize,
    title: String,
    icon: &'static str,
    theme: VeloTheme,
}

struct DraggedTabView {
    title: String,
    icon: &'static str,
    theme: VeloTheme,
}

impl gpui::Render for DraggedTabView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        div()
            .h(t.control_h())
            .max_w(px(200.0))
            .px(px(10.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .gap(px(7.0))
            .text_size(t.fs_md())
            .bg(t.panel_bg)
            .border_1()
            .border_color(t.accent)
            .text_color(t.text_1)
            .font_weight(gpui::FontWeight::MEDIUM)
            .shadow_md()
            .opacity(0.92)
            .child(
                div()
                    .flex_shrink_0()
                    .opacity(0.85)
                    .child(hgi(self.icon, 13.0, t.text_1)),
            )
            .child(div().min_w_0().truncate().child(self.title.clone()))
    }
}

/// Case-insensitive multi-token & fuzzy subsequence matcher for database objects.
/// Every whitespace-separated token in `query` must match either as a substring
/// or an ordered subsequence of `name` or `schema.name`.
pub(crate) fn matches_search_query(schema: &str, name: &str, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    let name_lower = name.to_lowercase();
    let full_lower = if schema.is_empty() {
        name_lower.clone()
    } else {
        format!("{}.{name_lower}", schema.to_lowercase())
    };
    q.split_whitespace().all(|raw_tok| {
        let tok = raw_tok.to_lowercase();
        name_lower.contains(&tok)
            || full_lower.contains(&tok)
            || is_subsequence(&tok, &full_lower)
    })
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut h_chars = haystack.chars();
    for nc in needle.chars() {
        if !h_chars.any(|hc| hc == nc) {
            return false;
        }
    }
    true
}

pub(crate) fn build_sidebar_tooltip(
    text: String,
    t: VeloTheme,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    Tooltip::new(text)
        .bg(t.panel_bg)
        .text_color(t.text_1)
        .border_color(t.border_strong)
        .text_size(t.fs_sm())
        .px(px(8.0))
        .py(px(4.0))
        .rounded(px(6.0))
        .whitespace_nowrap()
        .build(window, cx)
}

type ObjectGroups = BTreeMap<String, Vec<SchemaObject>>;

enum TreeGroupSource {
    /// References a group in `catalog` directly (optionally filtered by index).
    Catalog { filtered: Option<Vec<usize>> },
    /// Synthetic "收藏" group referencing `(catalog_group_name, index_in_group)`.
    Favorites(Vec<(String, usize)>),
}

struct TreeGroup {
    name: String,
    start: usize,
    count: usize,
    is_favorites: bool,
    source: TreeGroupSource,
}

enum TreeRow<'a> {
    Header(&'a TreeGroup),
    Object(&'a TreeGroup, usize, &'a SchemaObject),
}

pub(super) struct SidebarTree {
    catalog: Arc<ObjectGroups>,
    filter: String,
    collapsed: HashSet<String>,
    favorites_only: bool,
    groups: Vec<TreeGroup>,
    rows: usize,
    pub(super) total_objects: usize,
    pub(super) matched_objects: usize,
}

impl SidebarTree {
    fn new(
        catalog: Arc<ObjectGroups>,
        filter: &str,
        collapsed: &HashSet<String>,
        favorites: &HashSet<(String, String)>,
        favorites_only: bool,
    ) -> Self {
        let trimmed = filter.trim();
        let has_query = !trimmed.is_empty();
        let mut groups = Vec::with_capacity(catalog.len() + 1);
        let mut rows = 0;
        let mut total_objects = 0;
        let mut matched_objects = 0;

        // Collect favorited items in catalog order for the pinned "收藏" group.
        let mut fav_refs: Vec<(String, usize)> = Vec::new();
        for (gname, objects) in catalog.iter() {
            total_objects += objects.len();
            for (i, obj) in objects.iter().enumerate() {
                if favorites.contains(&(obj.schema.clone(), obj.name.clone()))
                    && matches_search_query(&obj.schema, &obj.name, trimmed)
                {
                    fav_refs.push((gname.clone(), i));
                }
            }
        }

        if !fav_refs.is_empty() {
            let count = fav_refs.len();
            groups.push(TreeGroup {
                name: FAVORITES_GROUP_NAME.to_string(),
                start: rows,
                count,
                is_favorites: true,
                source: TreeGroupSource::Favorites(fav_refs),
            });
            rows += 1;
            if has_query || favorites_only || !collapsed.contains(FAVORITES_GROUP_NAME) {
                rows += count;
            }
            if favorites_only {
                matched_objects = count;
            }
        }

        if !favorites_only {
            for (name, objects) in catalog.iter() {
                let filtered: Option<Vec<usize>> = has_query.then(|| {
                    objects
                        .iter()
                        .enumerate()
                        .filter_map(|(i, obj)| {
                            matches_search_query(&obj.schema, &obj.name, trimmed).then_some(i)
                        })
                        .collect()
                });
                let count = filtered.as_ref().map_or(objects.len(), Vec::len);
                matched_objects += count;
                if count == 0 {
                    continue;
                }
                groups.push(TreeGroup {
                    name: name.clone(),
                    start: rows,
                    count,
                    is_favorites: false,
                    source: TreeGroupSource::Catalog { filtered },
                });
                rows += 1;
                // Auto-expand groups when searching so matches are immediately visible.
                if has_query || !collapsed.contains(name) {
                    rows += count;
                }
            }
        }

        Self {
            catalog,
            filter: filter.to_owned(),
            collapsed: collapsed.clone(),
            favorites_only,
            groups,
            rows,
            total_objects,
            matched_objects,
        }
    }

    fn row(&self, index: usize) -> Option<TreeRow<'_>> {
        if index >= self.rows {
            return None;
        }
        let group = &self.groups[self.groups.partition_point(|group| group.start <= index) - 1];
        let offset = index - group.start;
        if offset == 0 {
            return Some(TreeRow::Header(group));
        }
        let offset = offset - 1;
        match &group.source {
            TreeGroupSource::Catalog { filtered } => {
                let item = filtered.as_ref().map_or(offset, |indices| indices[offset]);
                Some(TreeRow::Object(group, item, &self.catalog[&group.name][item]))
            }
            TreeGroupSource::Favorites(refs) => {
                let (ref gname, item) = refs[offset];
                Some(TreeRow::Object(group, offset, &self.catalog[gname][item]))
            }
        }
    }

    fn first_openable(&self) -> Option<(String, String)> {
        for i in 0..self.rows {
            if let Some(TreeRow::Object(_, _, obj)) = self.row(i) {
                if matches!(
                    obj.object_type,
                    SchemaObjectType::Table
                        | SchemaObjectType::View
                        | SchemaObjectType::MaterializedView
                ) {
                    return Some((obj.schema.clone(), obj.name.clone()));
                }
            }
        }
        None
    }
}

impl VeloDbApp {
    pub(crate) fn first_matching_openable_object(&self) -> Option<(String, String)> {
        if let Some(tree) = self.sidebar_tree.as_ref() {
            return tree.first_openable();
        }
        let favs = self.current_schema_favorites();
        let tree = SidebarTree::new(
            Arc::clone(&self.data.schema_objects),
            &self.data.sidebar_filter,
            &self.data.collapsed_groups,
            &favs,
            self.data.sidebar_favorites_only,
        );
        tree.first_openable()
    }

    fn render_tree_group(
        &self,
        group: &TreeGroup,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let gname = group.name.clone();
        let is_collapsed = self.data.sidebar_filter.trim().is_empty()
            && !(self.data.sidebar_favorites_only && group.is_favorites)
            && self.data.collapsed_groups.contains(&gname);
        let chevron = if is_collapsed { "arrow-right" } else { "arrow-down" };
        let display_group_name = if group.is_favorites {
            tr("收藏", "Favorites").to_string()
        } else {
            schema_group_label(&group.name).into_owned()
        };
        div()
            .id(gpui::SharedString::from(format!("sb-grp-{gname}")))
            .w_full()
            .px(px(8.0))
            .h(t.control_h())
            .rounded(px(4.0))
            .flex()
            .items_center()
            .justify_between()
            .text_size(t.fs_xs())
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(if group.is_favorites { t.amber } else { t.text_3 })
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_1).text_color(if group.is_favorites { t.amber } else { t.text_2 }))
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.data.collapsed_groups.contains(&gname) {
                    this.data.collapsed_groups.remove(&gname);
                } else {
                    this.data.collapsed_groups.insert(gname.clone());
                }
                this.notify_sidebar(cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(hgi(
                        chevron,
                        10.0,
                        if group.is_favorites { t.amber } else { t.text_3 },
                    ))
                    .when(group.is_favorites, |d| {
                        d.child(hgi("star-filled", 11.0, t.amber))
                    })
                    .child(display_group_name),
            )
            .child(group.count.to_string())
            .into_any_element()
    }

    fn render_tree_object(
        &self,
        group_name: &str,
        idx: usize,
        obj: &SchemaObject,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_active = self
            .active_tab()
            .and_then(|tab| tab.table_state.as_ref())
            .is_some_and(|ts| ts.schema == obj.schema && ts.table == obj.name);
        let is_fav = self.is_favorite(&obj.schema, &obj.name);
        let obj_type = obj.object_type;
        let icon = match obj_type {
            SchemaObjectType::Table => "table",
            SchemaObjectType::View | SchemaObjectType::MaterializedView => "view",
            SchemaObjectType::Function => "func",
            SchemaObjectType::Sequence => "columns",
            SchemaObjectType::Enum => "tag",
            SchemaObjectType::Extension => "puzzle",
        };
        let icon_color = if is_active { t.accent } else { t.text_2 };
        let schema = gpui::SharedString::from(obj.schema.clone());
        let name = gpui::SharedString::from(obj.name.clone());
        let display_name = name.clone();
        let r_schema = schema.clone();
        let r_name = name.clone();
        let fav_schema = schema.clone();
        let fav_name = name.clone();
        let tooltip_name = name.clone();
        let tooltip_theme = *t;
        let star_tip_theme = *t;
        let can_open = matches!(
            obj_type,
            SchemaObjectType::Table | SchemaObjectType::View | SchemaObjectType::MaterializedView
        );
        div()
            .id(gpui::SharedString::from(format!(
                "sb-obj-{group_name}-{}-{idx}",
                obj.name
            )))
            .group("sidebar-object-row")
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(8.0))
            .h(t.control_h())
            .rounded(px(6.0))
            .cursor_pointer()
            .bg(if is_active {
                t.accent_soft
            } else {
                gpui::transparent_black()
            })
            .text_color(if is_active { t.accent } else { t.text_2 })
            .font_weight(if is_active {
                gpui::FontWeight::MEDIUM
            } else {
                gpui::FontWeight::NORMAL
            })
            .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
            .tooltip(move |window, cx| {
                build_sidebar_tooltip(tooltip_name.to_string(), tooltip_theme, window, cx)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if can_open {
                    this.open_table_tab(&schema, &name, None, window, cx);
                } else {
                    this.show_toast(tf!("对象: {schema}.{name}", "Object: {schema}.{name}"), cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.data.ctx_menu.open = false;
                    this.data.header_ctx_menu.open = false;
                    this.data.tab_ctx_menu.open = false;
                    this.data.sidebar_ctx_menu.open = true;
                    this.data.sidebar_ctx_menu.x = f32::from(ev.position.x);
                    this.data.sidebar_ctx_menu.y = f32::from(ev.position.y);
                    this.data.sidebar_ctx_menu.schema = r_schema.to_string();
                    this.data.sidebar_ctx_menu.name = r_name.to_string();
                    this.data.sidebar_ctx_menu.object_type = obj_type;
                    this.data.sidebar_ctx_menu.can_open = can_open;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .opacity(0.75)
                    .child(hgi(icon, 14.0, icon_color)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(t.fs_md())
                    .child(display_name),
            )
            .child(
                div()
                    .id(gpui::SharedString::from(format!(
                        "sb-fav-{group_name}-{}-{idx}",
                        obj.name
                    )))
                    .flex_shrink_0()
                    .w(px(20.0))
                    .h(px(20.0))
                    .rounded(px(4.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .invisible()
                    .group_hover("sidebar-object-row", |s| s.visible())
                    .hover(|s| s.bg(t.surface_3))
                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                    .tooltip(move |window, cx| {
                        build_sidebar_tooltip(
                            if is_fav {
                                tr("取消收藏", "Remove from Favorites").to_string()
                            } else {
                                tr("收藏", "Add to Favorites").to_string()
                            },
                            star_tip_theme,
                            window,
                            cx,
                        )
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_favorite(&fav_schema, &fav_name, cx);
                    }))
                    .child(hgi(
                        if is_fav { "star-filled" } else { "star" },
                        12.0,
                        if is_fav { t.amber } else { t.text_3 },
                    )),
            )
            .into_any_element()
    }

    fn ensure_sidebar_tree(&mut self) -> Rc<SidebarTree> {
        let catalog = &self.data.schema_objects;
        let filter = &self.data.sidebar_filter;
        let collapsed = &self.data.collapsed_groups;
        let favorites_only = self.data.sidebar_favorites_only;

        let reset = self.sidebar_tree.as_ref().is_none_or(|tree| {
            !Arc::ptr_eq(&tree.catalog, catalog)
                || tree.filter != *filter
                || tree.favorites_only != favorites_only
        });
        let needs_rebuild = reset
            || self
                .sidebar_tree
                .as_ref()
                .is_some_and(|tree| tree.collapsed != *collapsed);
        if needs_rebuild {
            // Only compute schema favorites when actually rebuilding the tree (all
            // favorite mutations invalidate `self.sidebar_tree = None`).
            let current_favs = self.current_schema_favorites();
            self.sidebar_tree = Some(Rc::new(SidebarTree::new(
                Arc::clone(catalog),
                filter,
                collapsed,
                &current_favs,
                favorites_only,
            )));
            if reset {
                self.sidebar_scroll
                    .scroll_to_item_strict(0, gpui::ScrollStrategy::Top);
            }
        }
        Rc::clone(self.sidebar_tree.as_ref().unwrap())
    }

    fn render_object_tree(&mut self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let tree = self.ensure_sidebar_tree();
        if tree.rows == 0 {
            let empty_msg = if self.data.sidebar_favorites_only
                && self.data.sidebar_filter.trim().is_empty()
            {
                tr("当前暂无收藏的表或对象", "No favorited tables or objects yet")
            } else {
                tr("没有匹配的数据库对象", "No matching database objects")
            };
            return div()
                .p(px(16.0))
                .text_center()
                .text_size(t.fs_sm())
                .text_color(t.text_3)
                .child(empty_msg)
                .into_any_element();
        }
        let theme = *t;
        let list = uniform_list(
            "schema-tree",
            tree.rows,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|index| {
                        Some(match tree.row(index)? {
                            TreeRow::Header(group) => this.render_tree_group(group, &theme, cx),
                            TreeRow::Object(group, idx, obj) => {
                                this.render_tree_object(&group.name, idx, obj, &theme, cx)
                            }
                        })
                    })
                    .collect()
            }),
        )
        .size_full()
        .pl(px(6.0))
        .pr(px(10.0))
        .py(px(6.0))
        .track_scroll(&self.sidebar_scroll);
        div()
            .size_full()
            .relative()
            .child(list)
            .child(
                div().absolute().inset_0().child(
                    Scrollbar::vertical(&self.sidebar_scroll)
                        .id("schema-tree-scrollbar")
                        .viewport_from_layout()
                        .styles(|styles| styles.thumb(|thumb| thumb.inset(px(0.0)))),
                ),
            )
            .into_any_element()
    }

    pub fn render_sidebar(&mut self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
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

        div()
            .w(px(sidebar_w))
            .h_full()
            .flex_shrink_0()
            .bg(t.sidebar_bg)
            .border_r_1()
            .border_color(t.border)
            .flex()
            .flex_col()
            .min_h_0()
            .relative()
            // Sidebar top: database switcher + (PG schema switcher) + refresh + filter
            .child(
                div()
                    .p(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .border_b_1()
                    .border_color(t.border)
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
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(if is_switching_db {
                                        t.accent_soft
                                    } else {
                                        t.surface_2
                                    })
                                    .border_1()
                                    .border_color(if self.data.db_dropdown_open || is_switching_db {
                                        t.accent
                                    } else {
                                        t.border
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
                                            t.surface_3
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
                                            .rounded(px(6.0))
                                            .bg(t.surface_2)
                                            .border_1()
                                            .border_color(t.border)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.surface_3))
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
                                                .rounded(px(6.0))
                                                .bg(t.surface_2)
                                                .border_1()
                                                .border_color(t.border)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.surface_3))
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
                                    .rounded(px(6.0))
                                    .bg(if is_refreshing_meta {
                                        t.accent_soft
                                    } else {
                                        t.surface_2
                                    })
                                    .border_1()
                                    .border_color(if is_refreshing_meta {
                                        t.accent
                                    } else {
                                        t.border
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(if is_refreshing_meta {
                                            t.accent_soft
                                        } else {
                                            t.surface_3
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
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .bg(if is_switching_schema {
                                    t.accent_soft
                                } else {
                                    t.surface_1
                                })
                                .border_1()
                                .border_color(
                                    if self.data.schema_dropdown_open || is_switching_schema {
                                        t.accent
                                    } else {
                                        t.border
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
                                        s.bg(t.surface_2).text_color(t.text_1)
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
                                    .rounded(px(6.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(if !self.data.sidebar_filter.trim().is_empty() {
                                        t.accent
                                    } else {
                                        t.border
                                    })
                                    .px(px(8.0))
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
                                    .rounded(px(6.0))
                                    .bg(if fav_only { t.amber_soft } else { t.surface_2 })
                                    .border_1()
                                    .border_color(if fav_only { t.amber } else { t.border })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(if fav_only {
                                            t.amber_soft
                                        } else {
                                            t.surface_3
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
            )
            // Database Dropdown Popover (rendered on top via deferred + absolute outer container)
            .when(self.data.db_dropdown_open, |d| {
                let db_query = self.db_search_input.read(cx).value();
                let filtered_dbs: Vec<&String> = self
                    .data
                    .databases
                    .iter()
                    .filter(|db| matches_search_query("", db, &db_query))
                    .collect();
                let total_dbs = self.data.databases.len();
                d.child(
                    deferred(
                        div()
                            .id("db-dropdown-overlay")
                            .absolute()
                            .top(t.control_h() + px(14.0))
                            .left(px(10.0))
                            .right(px(10.0))
                            .flex()
                            .flex_col()
                            .occlude()
                            .rounded(px(8.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border_strong)
                            .shadow_lg()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .when(total_dbs > 0, |pop| {
                                pop.child(
                                    div()
                                        .px(px(8.0))
                                        .py(px(6.0))
                                        .border_b_1()
                                        .border_color(t.border)
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(hgi("search", 12.0, t.text_3))
                                        .child(
                                            div().flex_1().min_w_0().child(
                                                Input::new(&self.db_search_input)
                                                    .appearance(false)
                                                    .cleanable(true)
                                                    .px_0()
                                                    .py_0()
                                                    .h(px(22.0))
                                                    .text_size(t.fs_sm()),
                                            ),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .id("db-dropdown-scroll")
                                    .w_full()
                                    .h_auto()
                                    .min_w_0()
                                    .max_h(px(260.0))
                                    .overflow_y_scrollbar()
                                    .p(px(4.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .when(total_dbs == 0, |d| {
                                        d.child(
                                            div()
                                                .px(px(8.0))
                                                .py(px(10.0))
                                                .text_center()
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_3)
                                                .child(tr("暂无可选数据库", "No databases available")),
                                        )
                                    })
                                    .when(total_dbs > 0 && filtered_dbs.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .px(px(8.0))
                                                .py(px(10.0))
                                                .text_center()
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_3)
                                                .child(tr("没有匹配的数据库", "No matching databases")),
                                        )
                                    })
                                    .children(filtered_dbs.into_iter().enumerate().map(
                                        |(i, db_name)| {
                                            let is_cur = db_name == &self.data.current_db;
                                            let target_db = db_name.clone();
                                            div()
                                                .id(("db-opt", i))
                                                .w_full()
                                                .min_w_0()
                                                .px(px(8.0))
                                                .py(px(6.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(6.0))
                                                .text_size(t.fs_md())
                                                .cursor_pointer()
                                                .bg(if is_cur {
                                                    t.accent_soft
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .text_color(if is_cur {
                                                    t.accent
                                                } else {
                                                    t.text_1
                                                })
                                                .font_weight(if is_cur {
                                                    gpui::FontWeight::SEMIBOLD
                                                } else {
                                                    gpui::FontWeight::NORMAL
                                                })
                                                .hover(|s| s.bg(t.surface_2))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.switch_database(
                                                            target_db.clone(),
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                                .tooltip({
                                                    let db_tip = db_name.clone();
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
                                                        .gap(px(6.0))
                                                        .child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .child(hgi(
                                                                    "database",
                                                                    12.0,
                                                                    if is_cur {
                                                                        t.accent
                                                                    } else {
                                                                        t.text_3
                                                                    },
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .truncate()
                                                                .child(db_name.clone()),
                                                        ),
                                                )
                                                .when(is_cur, |d| {
                                                    d.child(
                                                        div()
                                                            .text_size(t.fs_xs())
                                                            .flex_shrink_0()
                                                            .child(tr("当前", "Current")),
                                                    )
                                                })
                                        },
                                    )),
                            )
                            .when(!self.active_driver().uses_json(), |d| {
                                let can_create_db = self.active_driver().supports_ddl()
                                    && self.active_driver().can_switch_database()
                                    && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only);
                                d.child(div().h(px(1.0)).bg(t.border).mx(px(4.0))).child(
                                    div()
                                        .p(px(4.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .when(can_create_db, |col| {
                                            col.child(
                                                div()
                                                    .id("sb-create-database")
                                                    .px(px(8.0))
                                                    .py(px(6.0))
                                                    .rounded(px(5.0))
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .text_size(t.fs_md())
                                                    .text_color(t.accent)
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(t.surface_2))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            this.open_create_database_modal(
                                                                window, cx,
                                                            );
                                                        }),
                                                    )
                                                    .child(hgi("plus", 12.0, t.accent))
                                                    .child(tr("新建数据库…", "New Database…")),
                                            )
                                        })
                                        .child(
                                            div()
                                                .id("sb-dump-export")
                                                .px(px(8.0))
                                                .py(px(6.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_1)
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.surface_2))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.open_db_dump_modal(
                                                            super::state::DbDumpMode::Export,
                                                            window,
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .child(hgi("download", 12.0, t.text_2))
                                                .child(tr("备份导出 (.sql)…", "Export Dump (.sql)…")),
                                        )
                                        .child(
                                            div()
                                                .id("sb-dump-import")
                                                .px(px(8.0))
                                                .py(px(6.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_1)
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.surface_2))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.open_db_dump_modal(
                                                            super::state::DbDumpMode::ImportScript,
                                                            window,
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .child(hgi("upload", 12.0, t.text_2))
                                                .child(tr("导入 SQL 脚本…", "Import SQL Script…")),
                                        ),
                                )
                            }),
                    )
                    .with_priority(10),
                )
            })
            // Schema Dropdown Popover (PostgreSQL)
            .when(self.data.schema_dropdown_open && has_schema_picker, |d| {
                let sch_query = self.schema_search_input.read(cx).value();
                let filtered_schemas: Vec<&String> = self
                    .data
                    .schemas
                    .iter()
                    .filter(|sch| matches_search_query("", sch, &sch_query))
                    .collect();
                d.child(
                    deferred(
                        div()
                            .id("schema-dropdown-overlay")
                            .absolute()
                            .top(t.control_h() + t.control_h() + px(22.0))
                            .left(px(10.0))
                            .right(px(10.0))
                            .flex()
                            .flex_col()
                            .occlude()
                            .rounded(px(8.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border_strong)
                            .shadow_lg()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .border_b_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(hgi("search", 12.0, t.text_3))
                                    .child(
                                        div().flex_1().min_w_0().child(
                                            Input::new(&self.schema_search_input)
                                                .appearance(false)
                                                .cleanable(true)
                                                .px_0()
                                                .py_0()
                                                .h(px(22.0))
                                                .text_size(t.fs_sm()),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .id("schema-dropdown-scroll")
                                    .w_full()
                                    .h_auto()
                                    .min_w_0()
                                    .max_h(px(240.0))
                                    .overflow_y_scrollbar()
                                    .p(px(4.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .when(filtered_schemas.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .px(px(8.0))
                                                .py(px(10.0))
                                                .text_center()
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_3)
                                                .child(tr("没有匹配的 Schema", "No matching schemas")),
                                        )
                                    })
                                    .children(filtered_schemas.into_iter().enumerate().map(
                                        |(i, sch_name)| {
                                            let is_cur = sch_name == &self.data.current_schema;
                                            let target_sch = sch_name.clone();
                                            div()
                                                .id(("sch-opt", i))
                                                .w_full()
                                                .min_w_0()
                                                .px(px(8.0))
                                                .py(px(6.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(6.0))
                                                .text_size(t.fs_md())
                                                .cursor_pointer()
                                                .bg(if is_cur {
                                                    t.accent_soft
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .text_color(if is_cur {
                                                    t.accent
                                                } else {
                                                    t.text_1
                                                })
                                                .font_weight(if is_cur {
                                                    gpui::FontWeight::SEMIBOLD
                                                } else {
                                                    gpui::FontWeight::NORMAL
                                                })
                                                .hover(|s| s.bg(t.surface_2))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.refresh_schema(
                                                            target_sch.clone(),
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                                .tooltip({
                                                    let sch_tip = sch_name.clone();
                                                    let tip_theme = *t;
                                                    move |window, cx| {
                                                        build_sidebar_tooltip(
                                                            sch_tip.clone(),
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
                                                        .truncate()
                                                        .child(sch_name.clone()),
                                                )
                                                .when(is_cur, |d| {
                                                    d.child(
                                                        div()
                                                            .text_size(t.fs_xs())
                                                            .flex_shrink_0()
                                                            .child(tr("当前", "Current")),
                                                    )
                                                })
                                        },
                                    )),
                            )
                    )
                    .with_priority(10),
                )
            })
            // Right-edge draggable resize handle
            .child(
                div()
                    .id("sidebar-resize-handle")
                    .absolute()
                    .top_0()
                    .bottom_0()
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

    pub fn render_tabbar(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let tab_count = self.data.tabs.len();
        let can_drag = tab_count > 1;
        let tabs_els: Vec<AnyElement> = self
            .data
            .tabs
            .iter()
            .enumerate()
            .map(|(idx, tab)| {
                let active = tab.id == self.data.active_tab_id;
                let tab_id = tab.id.clone();
                let mid_close_id = tab.id.clone();
                let ctx_tab_id = tab.id.clone();
                let close_id = tab.id.clone();
                let drag_over_tab_id = tab.id.clone();
                let display_title = match tab.kind {
                    TabKind::Monitor => tr("服务监控", "Server Monitor").to_string(),
                    TabKind::ErDiagram => tr("ER 关系图", "ER Diagram").to_string(),
                    _ => tab.title.clone(),
                };
                let tip_title = display_title.clone();
                let tip_theme = *t;
                let ico = match tab.kind {
                    TabKind::Table => "table",
                    TabKind::Monitor => "activity",
                    TabKind::ErDiagram => "layers",
                    TabKind::Sql => "code",
                };
                let ico_color = if active { t.text_1 } else { t.text_2 };
                let drag_payload = DraggedTab {
                    tab_id: tab.id.clone(),
                    from_idx: idx,
                    title: display_title.clone(),
                    icon: ico,
                    theme: *t,
                };
                let accent = t.accent;
                let hover_bg = t.surface_2;
                let item_id = gpui::SharedString::from(format!("tab-item-{}", tab.id));
                let close_btn_id = gpui::SharedString::from(format!("close-tab-{}", tab.id));

                div()
                    .id(item_id)
                    .h(t.control_h())
                    .max_w(px(200.0))
                    .flex_shrink_0()
                    .px(px(10.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .text_size(t.fs_md())
                    .cursor_pointer()
                    .bg(if active {
                        t.panel_bg
                    } else {
                        gpui::transparent_black()
                    })
                    .border_1()
                    .border_color(if active {
                        t.border
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(if active { t.text_1 } else { t.text_2 })
                    .font_weight(if active {
                        gpui::FontWeight::MEDIUM
                    } else {
                        gpui::FontWeight::NORMAL
                    })
                    .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                    .tooltip(move |window, cx| {
                        build_sidebar_tooltip(tip_title.clone(), tip_theme, window, cx)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.activate_tab(tab_id.clone(), window, cx);
                    }))
                    .when(can_drag, |d| {
                        d.on_drag(drag_payload, |drag, _, _, cx| {
                            cx.stop_propagation();
                            cx.new(|_| DraggedTabView {
                                title: drag.title.clone(),
                                icon: drag.icon,
                                theme: drag.theme,
                            })
                        })
                        .drag_over::<DraggedTab>(move |style, drag, _, _| {
                            if drag.tab_id == drag_over_tab_id {
                                return style;
                            }
                            if drag.from_idx < idx {
                                style
                                    .rounded_r(px(0.0))
                                    .border_t_0()
                                    .border_b_0()
                                    .border_l_0()
                                    .border_r_2()
                                    .border_color(accent)
                                    .bg(hover_bg)
                            } else {
                                style
                                    .rounded_l(px(0.0))
                                    .border_t_0()
                                    .border_b_0()
                                    .border_r_0()
                                    .border_l_2()
                                    .border_color(accent)
                                    .bg(hover_bg)
                            }
                        })
                        .on_drop(cx.listener(move |this, drag: &DraggedTab, _, cx| {
                            this.reorder_tab(&drag.tab_id, idx, cx);
                        }))
                    })
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(&mid_close_id, window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.data.ctx_menu.open = false;
                            this.data.header_ctx_menu.open = false;
                            this.data.sidebar_ctx_menu.open = false;
                            this.data.tab_ctx_menu.open = true;
                            this.data.tab_ctx_menu.x = f32::from(ev.position.x);
                            this.data.tab_ctx_menu.y = f32::from(ev.position.y);
                            this.data.tab_ctx_menu.tab_id = ctx_tab_id.clone();
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .opacity(0.8)
                            .child(hgi(ico, 13.0, ico_color)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(display_title),
                    )
                    .child(
                        div()
                            .id(close_btn_id)
                            .flex_shrink_0()
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(t.surface_3))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_tab(&close_id, window, cx);
                            }))
                            .child(hgi("cancel", 10.0, t.text_3)),
                    )
                    .into_any_element()
            })
            .collect();

        let empty_accent = t.accent;
        let new_sql_tip_theme = *t;
        div()
            .h(px(38.0))
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(10.0))
            .border_b_1()
            .border_color(t.border)
            .bg(t.surface_1)
            .child(
                div()
                    .id("tabbar-scroll")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .lock_scroll_axis()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .children(tabs_els)
                    .when(can_drag, |d| {
                        d.child(
                            div()
                                .id("tab-bar-empty-space")
                                .h(t.control_h())
                                .flex_1()
                                .min_w(px(24.0))
                                .drag_over::<DraggedTab>(move |style, drag, _, _| {
                                    if drag.from_idx + 1 < tab_count {
                                        style.border_l_2().border_color(empty_accent)
                                    } else {
                                        style
                                    }
                                })
                                .on_drop(cx.listener(move |this, drag: &DraggedTab, _, cx| {
                                    let last = this.data.tabs.len().saturating_sub(1);
                                    this.reorder_tab(&drag.tab_id, last, cx);
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .id("new-sql-tab-btn")
                    .h(t.control_h())
                    .flex_shrink_0()
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .text_size(t.fs_sm())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.text_2)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                    .tooltip(move |window, cx| {
                        build_sidebar_tooltip(
                            tr("新建 SQL 查询 (⌘T)", "New SQL Query (⌘T)").to_string(),
                            new_sql_tip_theme,
                            window,
                            cx,
                        )
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.add_sql_tab(window, cx);
                    }))
                    .child(hgi("plus", 13.0, t.text_2))
                    .child(tr("新建 SQL", "New SQL")),
            )
            .into_any_element()
    }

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
                                    super::state::DmlTemplateKind::Insert,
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
                                    super::state::DmlTemplateKind::Update,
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
                d.when(self.active_driver().supports_ddl(), |d| d.child(menu_item(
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
                )))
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
            .rounded(px(9.0))
            .bg(t.panel_bg)
            .border_1()
            .border_color(t.border_strong)
            .shadow_lg()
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
            .rounded(px(9.0))
            .bg(t.panel_bg)
            .border_1()
            .border_color(t.border_strong)
            .shadow_lg()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_objects(names: &[&str]) -> Vec<SchemaObject> {
        names
            .iter()
            .map(|name| SchemaObject {
                name: name.to_string(),
                schema: "public".into(),
                object_type: SchemaObjectType::Table,
                meta: String::new(),
            })
            .collect()
    }

    #[test]
    fn tree_ranges_preserve_group_counts_and_original_object_indices() {
        let catalog = Arc::new(BTreeMap::from([
            ("A".into(), sample_objects(&["hidden", "Find_1", "Find_2"])),
            ("B".into(), sample_objects(&["search", "FIND_3"])),
            ("C".into(), sample_objects(&[])),
        ]));
        let empty_favs = HashSet::new();
        // When searching, collapsed groups auto-expand so matches are visible.
        let tree = SidebarTree::new(
            Arc::clone(&catalog),
            " find ",
            &HashSet::from(["A".into()]),
            &empty_favs,
            false,
        );
        assert_eq!(tree.rows, 5);
        assert_eq!(tree.matched_objects, 3);
        assert_eq!(tree.total_objects, 5);
        assert!(matches!(tree.row(0), Some(TreeRow::Header(g)) if g.name == "A" && g.count == 2));
        assert!(matches!(tree.row(1), Some(TreeRow::Object(_, 1, obj)) if obj.name == "Find_1"));
        assert!(matches!(tree.row(2), Some(TreeRow::Object(_, 2, obj)) if obj.name == "Find_2"));
        assert!(matches!(tree.row(3), Some(TreeRow::Header(g)) if g.name == "B" && g.count == 1));
        assert!(matches!(tree.row(4), Some(TreeRow::Object(_, 1, obj)) if obj.name == "FIND_3"));
        assert!(tree.row(5).is_none());

        // When not searching, collapsed groups stay collapsed.
        let collapsed_tree = SidebarTree::new(
            Arc::clone(&catalog),
            "",
            &HashSet::from(["A".into()]),
            &empty_favs,
            false,
        );
        assert_eq!(collapsed_tree.rows, 4);
        assert!(matches!(collapsed_tree.row(0), Some(TreeRow::Header(g)) if g.name == "A" && g.count == 3));
        assert!(matches!(collapsed_tree.row(1), Some(TreeRow::Header(g)) if g.name == "B" && g.count == 2));

        let all = SidebarTree::new(Arc::clone(&catalog), "", &HashSet::new(), &empty_favs, false);
        assert_eq!(all.rows, 7);
        assert!(matches!(all.row(6), Some(TreeRow::Object(_, 1, obj)) if obj.name == "FIND_3"));
        assert!(SidebarTree::new(catalog, "absent", &HashSet::new(), &empty_favs, false)
            .row(0)
            .is_none());
    }

    #[test]
    fn tree_pins_favorites_and_supports_favorites_only_and_fuzzy_search() {
        let catalog = Arc::new(BTreeMap::from([(
            "数据表".into(),
            sample_objects(&["users", "user_orders", "audit_logs"]),
        )]));
        let favs = HashSet::from([("public".to_string(), "user_orders".to_string())]);

        let tree = SidebarTree::new(Arc::clone(&catalog), "", &HashSet::new(), &favs, false);
        // Header(收藏) + user_orders + Header(数据表) + 3 tables = 6 rows
        assert_eq!(tree.rows, 6);
        assert!(matches!(tree.row(0), Some(TreeRow::Header(g)) if g.is_favorites && g.count == 1));
        assert!(matches!(tree.row(1), Some(TreeRow::Object(_, _, obj)) if obj.name == "user_orders"));
        assert_eq!(
            tree.first_openable(),
            Some(("public".to_string(), "user_orders".to_string()))
        );

        let fav_only = SidebarTree::new(Arc::clone(&catalog), "", &HashSet::new(), &favs, true);
        assert_eq!(fav_only.rows, 2);
        assert_eq!(fav_only.matched_objects, 1);

        // Multi-token + fuzzy subsequence search
        assert!(matches_search_query("public", "user_orders", "usr ord"));
        assert!(matches_search_query("public", "user_orders", "pub.user"));
        assert!(matches_search_query("public", "user_orders", "uo"));
        assert!(!matches_search_query("public", "user_orders", "xyz"));
    }
}
