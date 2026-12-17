use super::*;

type ObjectGroups = BTreeMap<String, Vec<SchemaObject>>;

pub(super) enum TreeGroupSource {
    /// References a group in `catalog` directly (optionally filtered by index).
    Catalog { filtered: Option<Vec<usize>> },
    /// Synthetic "收藏" group referencing `(catalog_group_name, index_in_group)`.
    Favorites(Vec<(String, usize)>),
}

pub(super) struct TreeGroup {
    pub(super) name: String,
    pub(super) start: usize,
    pub(super) count: usize,
    pub(super) is_favorites: bool,
    pub(super) source: TreeGroupSource,
}

pub(super) enum TreeRow<'a> {
    Header(&'a TreeGroup),
    Object(&'a TreeGroup, usize, &'a SchemaObject),
}

pub(in crate::ui) struct SidebarTree {
    catalog: Arc<ObjectGroups>,
    filter: String,
    collapsed: HashSet<String>,
    favorites_only: bool,
    groups: Vec<TreeGroup>,
    pub(super) rows: usize,
    pub(super) total_objects: usize,
    pub(super) matched_objects: usize,
}

impl SidebarTree {
    pub(super) fn new(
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

        // Collect favorited items in catalog order for the pinned "收藏" group,
        // ranked best-match-first when searching.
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
        if has_query && fav_refs.len() > 1 {
            let mut ranked: Vec<(u8, usize)> = fav_refs
                .iter()
                .enumerate()
                .map(|(pos, (gname, i))| {
                    let obj = &catalog[gname][*i];
                    (search_match_rank(&obj.schema, &obj.name, trimmed), pos)
                })
                .collect();
            ranked.sort_by_key(|&(rank, pos)| (rank, pos));
            fav_refs = ranked.into_iter().map(|(_, pos)| fav_refs[pos].clone()).collect();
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
            // When searching, matches inside each group are ordered by precision
            // (exact -> prefix -> substring -> fuzzy, stable otherwise), and groups
            // are ordered by their best match so exact hits surface on top.
            let mut entries: Vec<(&str, &Vec<SchemaObject>, Option<Vec<usize>>, u8)> =
                Vec::with_capacity(catalog.len());
            for (name, objects) in catalog.iter() {
                let filtered: Option<Vec<usize>> = has_query.then(|| {
                    let mut hits: Vec<(u8, usize)> = objects
                        .iter()
                        .enumerate()
                        .filter(|(_, obj)| matches_search_query(&obj.schema, &obj.name, trimmed))
                        .map(|(i, obj)| (search_match_rank(&obj.schema, &obj.name, trimmed), i))
                        .collect();
                    hits.sort_by_key(|&(rank, i)| (rank, i));
                    hits.into_iter().map(|(_, i)| i).collect()
                });
                let count = filtered.as_ref().map_or(objects.len(), Vec::len);
                if count == 0 {
                    continue;
                }
                let best_rank = filtered
                    .as_ref()
                    .and_then(|idxs| idxs.first())
                    .map_or(0, |&i| {
                        search_match_rank(&objects[i].schema, &objects[i].name, trimmed)
                    });
                entries.push((name.as_str(), objects, filtered, best_rank));
            }
            if has_query {
                entries.sort_by_key(|entry| entry.3);
            }
            for (name, objects, filtered, _) in entries {
                let count = filtered.as_ref().map_or(objects.len(), Vec::len);
                matched_objects += count;
                groups.push(TreeGroup {
                    name: name.to_string(),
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

    pub(super) fn row(&self, index: usize) -> Option<TreeRow<'_>> {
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

    pub(super) fn first_openable(&self) -> Option<(String, String)> {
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
            .px(px(9.0))
            .h(t.control_h())
            .rounded(px(9.0))
            .border_1()
            .border_color(if is_active {
                t.glass_rim_strong()
            } else {
                gpui::transparent_black()
            })
            .when(is_active && !t.is_dark, |d| d.shadow_sm())
            .cursor_pointer()
            .bg(if is_active {
                t.glass_active_pill()
            } else {
                gpui::transparent_black()
            })
            .text_color(if is_active { t.text_1 } else { t.text_2 })
            .font_weight(if is_active {
                gpui::FontWeight::MEDIUM
            } else {
                gpui::FontWeight::NORMAL
            })
            .hover(|s| {
                if is_active {
                    s
                } else {
                    s.bg(t.glass_hover_pill()).text_color(t.text_1)
                }
            })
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

    pub(super) fn ensure_sidebar_tree(&mut self) -> Rc<SidebarTree> {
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

    pub(super) fn render_object_tree(&mut self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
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

}
