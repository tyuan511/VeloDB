use super::*;

impl VeloDbApp {
    pub fn open_er_diagram_tab(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.active_driver().uses_json() {
            self.show_toast(
                tr(
                    "当前文档/键值数据库不支持关系型 ER 图",
                    "Relational ER diagrams are not supported for document/key-value databases",
                ),
                cx,
            );
            return;
        }
        if let Some(existing) = self.data.tabs.iter().find(|t| t.kind == TabKind::ErDiagram) {
            self.data.active_tab_id = existing.id.clone();
            self.data.show_home_tab = false;
            self.sync_terminal_telemetry_visibility(cx);
            cx.notify();
            return;
        }
        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("输入表名筛选…", "Filter tables…"))
        });
        cx.subscribe_in(&search_input, window, |this, _, ev: &InputEvent, window, cx| {
            match ev {
                InputEvent::Change => {
                    if let Some(st) = this.er_diagram_state.as_mut() {
                        st.picker_highlight = 0;
                    }
                    this.notify_workspace(cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.confirm_highlighted_er_picker_item(window, cx);
                }
                _ => {}
            }
        })
        .detach();

        let id = "tab-er-diagram".to_string();
        self.er_diagram_state = Some(ErDiagramState {
            nodes: Vec::new(),
            edges: Vec::new(),
            search_input,
            picker_highlight: 0,
            selected_node: None,
            hovered_node: None,
            has_custom_layout: false,
            only_related: false,
            infer_logical_fks: false,
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
            viewport_bounds: Rc::new(Cell::new((0.0, 0.0, 1000.0, 640.0))),
            route_rev: 1,
            route_cache: RefCell::new(ErRouteCache::default()),
            drag: None,
            loading: false,
            loaded_count: 0,
            total_count: 0,
            error: None,
            req_id: 0,
            load_abort: None,
        });
        self.data.tabs.push(TabItem {
            id: id.clone(),
            title: tr("ER 关系图", "ER Diagram").to_string(),
            kind: TabKind::ErDiagram,
            table_state: None,
            sql_state: None,
            ssh_resource_id: None,
            file_protocol: None,
            file_resource_id: None,
        });
        self.data.active_tab_id = id;
        self.data.show_home_tab = false;
        self.sync_terminal_telemetry_visibility(cx);
        self.refresh_er_diagram(cx);
    }

    pub fn refresh_er_diagram(&mut self, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let tables: Vec<(String, String)> = self
            .data
            .schema_objects
            .values()
            .flat_map(|v| v.iter())
            .filter(|o| o.object_type == SchemaObjectType::Table)
            .map(|o| (o.schema.clone(), o.name.clone()))
            .collect();

        let req_id = {
            let Some(st) = self.er_diagram_state.as_mut() else {
                return;
            };
            st.req_id = st.req_id.wrapping_add(1);
            st.loading = true;
            st.error = None;
            st.loaded_count = 0;
            st.total_count = tables.len();
            st.selected_node = None;
            st.hovered_node = None;
            st.drag = None;
            st.req_id
        };
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.notify();

        if tables.is_empty() {
            if let Some(st) = self.er_diagram_state.as_mut() {
                if let Some(prev) = st.load_abort.take() {
                    prev.abort();
                }
                st.loading = false;
                st.nodes.clear();
                st.edges.clear();
                st.route_rev = st.route_rev.wrapping_add(1);
            }
            cx.notify();
            return;
        }

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Option<TableStructure>>();
        let bg_rt = rt.clone();
        let abort_handle = rt
            .spawn(async move {
                let sem = Arc::new(tokio::sync::Semaphore::new(ER_LOAD_CONCURRENCY));
                let mut join_set = tokio::task::JoinSet::new();
                for (sch, tbl) in tables {
                    let Ok(permit) = Arc::clone(&sem).acquire_owned().await else {
                        break;
                    };
                    let adapter = Arc::clone(&adapter);
                    let tx = tx.clone();
                    join_set.spawn_on(
                        async move {
                            let _permit = permit;
                            let st = adapter.get_table_structure(&sch, &tbl).await.ok();
                            let _ = tx.send(st);
                        },
                        &bg_rt,
                    );
                }
                while join_set.join_next().await.is_some() {}
            })
            .abort_handle();
        if let Some(st) = self.er_diagram_state.as_mut() {
            if let Some(prev) = st.load_abort.replace(abort_handle) {
                prev.abort();
            }
        }

        cx.spawn(async move |this, cx| {
            let mut structures = Vec::new();
            let mut last_notify = std::time::Instant::now()
                .checked_sub(std::time::Duration::from_millis(100))
                .unwrap_or_else(std::time::Instant::now);
            while let Some(item) = rx.recv().await {
                if let Some(s) = item {
                    structures.push(s);
                }
                let count = structures.len();
                let should_notify = last_notify.elapsed() >= std::time::Duration::from_millis(50);
                if should_notify {
                    last_notify = std::time::Instant::now();
                }
                let keep = this
                    .update(cx, |app, cx| {
                        if app.session_generation != session {
                            return false;
                        }
                        let Some(st) = app.er_diagram_state.as_mut() else {
                            return false;
                        };
                        if st.req_id != req_id {
                            return false;
                        }
                        st.loaded_count = count;
                        if should_notify {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    return;
                }
            }

            structures.sort_by(|a, b| a.schema.cmp(&b.schema).then_with(|| a.table.cmp(&b.table)));
            let (mut nodes, edges) = build_er_graph(&structures);
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let scope_key = app.er_layout_scope_key();
                let saved = load_er_layout_map(&scope_key);
                let Some(st) = app.er_diagram_state.as_mut() else {
                    return;
                };
                if st.req_id != req_id {
                    return;
                }
                let mut all_edges = edges;
                if st.infer_logical_fks {
                    all_edges.extend(infer_logical_edges(&nodes, &all_edges));
                }
                if saved.is_empty() {
                    if st.infer_logical_fks {
                        layout_er_graph(&mut nodes, &all_edges);
                    }
                    st.has_custom_layout = false;
                } else {
                    apply_saved_er_layout(&mut nodes, &saved);
                    st.has_custom_layout = true;
                }
                st.loading = false;
                st.nodes = nodes;
                st.edges = all_edges;
                st.route_rev = st.route_rev.wrapping_add(1);
                app.frame_er_diagram_readable(cx);
            });
        })
        .detach();
    }

    pub(super) fn er_visible_indices(&self) -> Vec<usize> {
        let Some(st) = self.er_diagram_state.as_ref() else {
            return Vec::new();
        };
        if !st.only_related {
            return (0..st.nodes.len()).collect();
        }
        let mut related_indices: HashSet<usize> = HashSet::new();
        for e in &st.edges {
            related_indices.insert(e.from_idx);
            related_indices.insert(e.to_idx);
        }
        (0..st.nodes.len())
            .filter(|i| related_indices.contains(i))
            .collect()
    }

    pub(super) fn zoom_er_around_window_pos(
        &mut self,
        win_x: f32,
        win_y: f32,
        factor: f32,
        cx: &mut Context<Self>,
    ) {
        let Some(st) = self.er_diagram_state.as_mut() else {
            return;
        };
        let (vp_x, vp_y, _, _) = st.viewport_bounds.get();
        let anchor_x = win_x - vp_x;
        let anchor_y = win_y - vp_y;
        let (z, px_val, py_val) =
            zoom_at_point(st.zoom, st.pan_x, st.pan_y, anchor_x, anchor_y, factor);
        st.zoom = z;
        st.pan_x = px_val;
        st.pan_y = py_val;
        self.notify_workspace(cx);
    }

    pub(super) fn zoom_er_around_center(&mut self, factor: f32, cx: &mut Context<Self>) {
        let Some(st) = self.er_diagram_state.as_mut() else {
            return;
        };
        let (_, _, vp_w, vp_h) = st.viewport_bounds.get();
        let (z, px_val, py_val) =
            zoom_at_point(st.zoom, st.pan_x, st.pan_y, vp_w * 0.5, vp_h * 0.5, factor);
        st.zoom = z;
        st.pan_x = px_val;
        st.pan_y = py_val;
        self.notify_workspace(cx);
    }

    pub(super) fn fit_er_diagram_to_view(&mut self, cx: &mut Context<Self>) {
        let visible = self.er_visible_indices();
        let Some(st) = self.er_diagram_state.as_mut() else {
            return;
        };
        let (_, _, vp_w, vp_h) = st.viewport_bounds.get();
        if let Some((z, px_val, py_val)) = compute_fit_transform(&st.nodes, &visible, vp_w, vp_h) {
            st.zoom = z;
            st.pan_x = px_val;
            st.pan_y = py_val;
        } else {
            st.zoom = 1.0;
            st.pan_x = 0.0;
            st.pan_y = 0.0;
        }
        self.notify_workspace(cx);
    }

    /// Frames the visible ER graph at a comfortable readable zoom (so table columns remain
    /// crisp and visible), fitting everything if it stays above `ER_READABLE_MIN_ZOOM`.
    /// Returns `true` if the whole graph fit within the viewport without clamping zoom.
    pub(super) fn frame_er_diagram_readable(&mut self, cx: &mut Context<Self>) -> bool {
        let visible = self.er_visible_indices();
        let Some(st) = self.er_diagram_state.as_mut() else {
            return true;
        };
        let (_, _, vp_w, vp_h) = st.viewport_bounds.get();
        let fit = compute_fit_transform(&st.nodes, &visible, vp_w, vp_h);
        let fit_whole = fit.is_some_and(|(z, _, _)| z >= ER_READABLE_MIN_ZOOM);
        if let Some((z, px_val, py_val)) =
            compute_readable_frame_transform(&st.nodes, &visible, vp_w, vp_h)
        {
            st.zoom = z;
            st.pan_x = px_val;
            st.pan_y = py_val;
        } else {
            st.zoom = 1.0;
            st.pan_x = 0.0;
            st.pan_y = 0.0;
        }
        self.notify_workspace(cx);
        fit_whole
    }

    pub(super) fn focus_er_node(&mut self, node_idx: usize, cx: &mut Context<Self>) {
        let Some(st) = self.er_diagram_state.as_mut() else {
            return;
        };
        let Some(node) = st.nodes.get(node_idx) else {
            return;
        };
        let (_, _, vp_w, vp_h) = st.viewport_bounds.get();
        let target_zoom = st.zoom.clamp(0.85, 1.25);
        let h = node_height(node.columns.len());
        let center_x = node.x + CARD_WIDTH * 0.5;
        let center_y = node.y + h * 0.5;
        st.selected_node = Some(node_idx);
        st.hovered_node = None;
        st.zoom = target_zoom;
        st.pan_x = vp_w * 0.5 - center_x * target_zoom;
        st.pan_y = vp_h * 0.5 - center_y * target_zoom;
        self.notify_workspace(cx);
    }

    pub(super) fn er_picker_options(&self, cx: &gpui::App) -> Vec<usize> {
        let Some(st) = self.er_diagram_state.as_ref() else {
            return Vec::new();
        };
        let query = st.search_input.read(cx).value();
        if query.trim().is_empty() {
            let mut all: Vec<usize> = (0..st.nodes.len()).collect();
            all.sort_by(|&a, &b| {
                st.nodes[a]
                    .table
                    .cmp(&st.nodes[b].table)
                    .then_with(|| st.nodes[a].schema.cmp(&st.nodes[b].schema))
            });
            all
        } else {
            rank_er_search_matches(&st.nodes, None, &query)
        }
    }

    pub(super) fn select_er_picker_node(
        &mut self,
        node_idx: usize,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.data.open_dropdown = None;
        if let Some(st) = self.er_diagram_state.as_mut() {
            if st.only_related {
                let has_edge = st
                    .edges
                    .iter()
                    .any(|e| e.from_idx == node_idx || e.to_idx == node_idx);
                if !has_edge {
                    st.only_related = false;
                    st.route_rev = st.route_rev.wrapping_add(1);
                }
            }
        }
        self.focus_handle.focus(window, cx);
        self.focus_er_node(node_idx, cx);
    }

    pub(super) fn confirm_highlighted_er_picker_item(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.open_dropdown != Some(ER_TABLE_PICKER_ID) {
            return;
        }
        let options = self.er_picker_options(cx);
        if options.is_empty() {
            return;
        }
        let hi = self
            .er_diagram_state
            .as_ref()
            .map(|st| st.picker_highlight.min(options.len() - 1))
            .unwrap_or(0);
        let node_idx = options[hi];
        self.select_er_picker_node(node_idx, window, cx);
    }

    pub(in crate::ui) fn handle_er_picker_key(
        &mut self,
        key: &str,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.data.open_dropdown != Some(ER_TABLE_PICKER_ID) {
            return false;
        }
        match key {
            "down" => {
                let len = self.er_picker_options(cx).len();
                if len > 0 {
                    if let Some(st) = self.er_diagram_state.as_mut() {
                        st.picker_highlight = (st.picker_highlight + 1) % len;
                    }
                    cx.notify();
                }
                true
            }
            "up" => {
                let len = self.er_picker_options(cx).len();
                if len > 0 {
                    if let Some(st) = self.er_diagram_state.as_mut() {
                        st.picker_highlight = (st.picker_highlight + len - 1) % len;
                    }
                    cx.notify();
                }
                true
            }
            "enter" => {
                self.confirm_highlighted_er_picker_item(window, cx);
                true
            }
            "escape" => {
                self.data.open_dropdown = None;
                self.focus_handle.focus(window, cx);
                cx.notify();
                true
            }
            _ => false,
        }
    }

    pub(in crate::ui) fn handle_er_key_down(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if self.active_tab().map(|t| t.kind) != Some(TabKind::ErDiagram) {
            return false;
        }
        match key {
            "=" | "+" => {
                self.zoom_er_around_center(1.15, cx);
                true
            }
            "-" => {
                self.zoom_er_around_center(1.0 / 1.15, cx);
                true
            }
            "0" => {
                self.fit_er_diagram_to_view(cx);
                true
            }
            "1" => {
                if let Some(st) = self.er_diagram_state.as_mut() {
                    let (_, _, vp_w, vp_h) = st.viewport_bounds.get();
                    let factor = 1.0 / st.zoom;
                    let (z, px_val, py_val) =
                        zoom_at_point(st.zoom, st.pan_x, st.pan_y, vp_w * 0.5, vp_h * 0.5, factor);
                    st.zoom = z;
                    st.pan_x = px_val;
                    st.pan_y = py_val;
                }
                cx.notify();
                true
            }
            "escape" => {
                if let Some(st) = self.er_diagram_state.as_mut() {
                    if st.selected_node.is_some() {
                        st.selected_node = None;
                        cx.notify();
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }

    pub(in crate::ui) fn handle_er_mouse_move(
        &mut self,
        ev: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(st) = self.er_diagram_state.as_mut() else {
            return false;
        };
        let Some(drag) = st.drag else {
            return false;
        };
        let mx = f32::from(ev.position.x);
        let my = f32::from(ev.position.y);
        let dx = mx - drag.start_mouse_x;
        let dy = my - drag.start_mouse_y;
        match drag.mode {
            ErDragMode::Pan {
                orig_pan_x,
                orig_pan_y,
            } => {
                st.pan_x = orig_pan_x + dx;
                st.pan_y = orig_pan_y + dy;
            }
            ErDragMode::Node {
                node_idx,
                orig_x,
                orig_y,
            } => {
                if let Some(node) = st.nodes.get_mut(node_idx) {
                    node.x = orig_x + dx / st.zoom;
                    node.y = orig_y + dy / st.zoom;
                    st.route_rev = st.route_rev.wrapping_add(1);
                }
            }
        }
        self.notify_workspace(cx);
        true
    }

    pub(super) fn er_layout_scope_key(&self) -> String {
        let conn_id = self
            .data
            .active_conn
            .as_ref()
            .map(|c| c.id.as_str())
            .unwrap_or("default");
        format!("{}::{}::{}", conn_id, self.data.current_db, self.data.current_schema)
    }

    pub(super) fn persist_er_layout(&self) {
        if let Some(st) = self.er_diagram_state.as_ref() {
            if !st.nodes.is_empty() {
                save_er_layout_map(&self.er_layout_scope_key(), &st.nodes);
            }
        }
    }

    pub(in crate::ui) fn clear_er_drag(&mut self) -> bool {
        let drag = self.er_diagram_state.as_ref().and_then(|st| st.drag);
        let Some(drag) = drag else {
            return false;
        };
        let was_node_drag = matches!(drag.mode, ErDragMode::Node { .. });
        if let Some(st) = self.er_diagram_state.as_mut() {
            st.drag = None;
            if was_node_drag {
                st.has_custom_layout = true;
            }
        }
        if was_node_drag {
            self.persist_er_layout();
        }
        true
    }

}
