use super::*;

#[derive(Clone, Copy)]
pub enum RedisBtnTone {
    Neutral,
    Accent,
    Purple,
    Primary,
    Danger,
}

/// Shared pill button builder for the Redis detail pane so action buttons keep
/// uniform height, border, padding, and alignment across rows.
#[allow(clippy::too_many_arguments)]
pub fn redis_detail_btn(
    id: &'static str,
    label: &'static str,
    height: gpui::Pixels,
    radius: gpui::Pixels,
    font_size: gpui::Pixels,
    tone: RedisBtnTone,
    enabled: bool,
    t: &VeloTheme,
) -> gpui::Stateful<gpui::Div> {
    let (bg, border, text, hover_bg, hover_border, hover_text) = match tone {
        RedisBtnTone::Neutral => (
            t.surface_2,
            t.border,
            t.text_2,
            t.surface_3,
            t.border_strong,
            t.text_1,
        ),
        RedisBtnTone::Accent => (
            t.accent_soft,
            with_alpha(t.accent, 0.35),
            t.accent,
            with_alpha(t.accent, 0.18),
            with_alpha(t.accent, 0.45),
            t.accent,
        ),
        RedisBtnTone::Purple => (
            t.purple_soft,
            with_alpha(t.purple, 0.35),
            t.purple,
            with_alpha(t.purple, 0.18),
            with_alpha(t.purple, 0.45),
            t.purple,
        ),
        RedisBtnTone::Primary => (
            t.accent,
            t.accent,
            gpui::white(),
            with_alpha(t.accent, 0.88),
            t.accent,
            gpui::white(),
        ),
        RedisBtnTone::Danger => (
            t.red_soft,
            with_alpha(t.red, 0.3),
            t.red,
            with_alpha(t.red, 0.16),
            with_alpha(t.red, 0.45),
            t.red,
        ),
    };

    let mut d = div()
        .id(id)
        .flex_shrink_0()
        .h(height)
        .px(px(10.0))
        .rounded(radius)
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(font_size)
        .text_color(text)
        .flex()
        .items_center()
        .justify_center();

    if matches!(tone, RedisBtnTone::Primary) {
        d = d.font_weight(gpui::FontWeight::MEDIUM);
    }

    d.when(!enabled, |b| b.opacity(0.45).cursor_default())
        .when(enabled, |b| {
            b.cursor_pointer().hover(move |s| {
                s.bg(hover_bg)
                    .border_color(hover_border)
                    .text_color(hover_text)
            })
        })
        .child(label)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RedisTreeRow {
    Folder {
        depth: usize,
        prefix: String,
        label: String,
        count: usize,
        collapsed: bool,
    },
    Leaf {
        depth: usize,
        label: String,
        item: RedisKeyItem,
    },
}

#[derive(Default)]
pub struct PrefixNode {
    children: BTreeMap<String, PrefixNode>,
    leaves: Vec<(String, RedisKeyItem)>,
}

impl PrefixNode {
    fn total_count(&self) -> usize {
        self.leaves.len()
            + self
                .children
                .values()
                .map(PrefixNode::total_count)
                .sum::<usize>()
    }

    fn flatten(
        &self,
        depth: usize,
        parent_prefix: &str,
        collapsed_prefixes: &HashSet<String>,
        out: &mut Vec<RedisTreeRow>,
    ) {
        for (seg, child) in &self.children {
            let prefix = if parent_prefix.is_empty() {
                seg.clone()
            } else {
                format!("{parent_prefix}:{seg}")
            };
            let collapsed = collapsed_prefixes.contains(&prefix);
            out.push(RedisTreeRow::Folder {
                depth,
                prefix: prefix.clone(),
                label: seg.clone(),
                count: child.total_count(),
                collapsed,
            });
            if !collapsed {
                child.flatten(depth + 1, &prefix, collapsed_prefixes, out);
            }
        }
        for (label, item) in &self.leaves {
            out.push(RedisTreeRow::Leaf {
                depth,
                label: label.clone(),
                item: item.clone(),
            });
        }
    }
}

pub fn build_redis_key_tree(
    items: &[RedisKeyItem],
    collapsed_prefixes: &HashSet<String>,
) -> Vec<RedisTreeRow> {
    let mut root = PrefixNode::default();
    let mut sorted = items.to_vec();
    sorted.sort_by(|a, b| a.key.cmp(&b.key));
    for item in sorted {
        let parts: Vec<&str> = item.key.split(':').collect();
        if parts.len() <= 1 {
            root.leaves.push((item.key.clone(), item));
        } else {
            let mut cur = &mut root;
            for seg in &parts[..parts.len() - 1] {
                cur = cur.children.entry((*seg).to_string()).or_default();
            }
            let leaf_label = parts.last().copied().unwrap_or(&item.key).to_string();
            cur.leaves.push((leaf_label, item));
        }
    }
    let mut out = Vec::new();
    root.flatten(0, "", collapsed_prefixes, &mut out);
    out
}

pub fn redis_type_badge(ty: &str, t: &VeloTheme) -> (&'static str, Hsla, Hsla) {
    match ty {
        "string" => ("STR", t.cyan_soft, t.cyan),
        "hash" => ("HASH", t.purple_soft, t.purple),
        "list" => ("LIST", t.amber_soft, t.amber),
        "set" => ("SET", t.green_soft, t.green),
        "zset" => ("ZSET", t.accent_soft, t.accent),
        _ => ("KEY", t.surface_2, t.text_2),
    }
}

pub fn format_short_ttl(raw: &str) -> Option<String> {
    let secs = raw.trim().parse::<i64>().ok()?;
    if secs < 0 {
        return None;
    }
    if secs < 60 {
        Some(format!("{secs}s"))
    } else if secs < 3600 {
        Some(format!("{}m", secs / 60))
    } else if secs < 86400 {
        Some(format!("{}h", secs / 3600))
    } else {
        Some(format!("{}d", secs / 86400))
    }
}

pub fn populate_parsed_redis_structures(
    key_type: &str,
    formatted_json: &str,
    hash_out: &mut Vec<(String, String)>,
    list_out: &mut Vec<String>,
    zset_out: &mut Vec<(String, String)>,
) {
    hash_out.clear();
    list_out.clear();
    zset_out.clear();
    let Ok(val) = serde_json::from_str::<Value>(formatted_json) else {
        return;
    };
    match key_type {
        "hash" => {
            if let Value::Object(map) = val {
                for (k, v) in map {
                    let s = v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
                    hash_out.push((k, s));
                }
            }
        }
        "list" | "set" => {
            if let Value::Array(items) = val {
                for item in items {
                    let s = item
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| item.to_string());
                    list_out.push(s);
                }
            }
        }
        "zset" => {
            if let Value::Array(items) = val {
                for pair in items {
                    if let Value::Array(p) = pair {
                        if p.len() >= 2 {
                            let member = p[0]
                                .as_str()
                                .map(str::to_string)
                                .unwrap_or_else(|| p[0].to_string());
                            let score = p[1]
                                .as_str()
                                .map(str::to_string)
                                .unwrap_or_else(|| p[1].to_string());
                            zset_out.push((member, score));
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_redis_kv_table(
    col1: &'static str,
    col2: &'static str,
    key_name: &str,
    key_type: &'static str,
    row_count: usize,
    right_align_val: bool,
    writable: bool,
    scroll: &UniformListScrollHandle,
    t: &VeloTheme,
    cx: &mut Context<VeloDbApp>,
) -> AnyElement {
    let key_owned = key_name.to_string();
    let theme = *t;
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(30.0))
                .px(px(14.0))
                .bg(t.titlebar_bg)
                .border_b_1()
                .border_color(t.border_strong)
                .flex()
                .items_center()
                .gap(px(12.0))
                .text_size(t.fs_xs())
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.text_3)
                .child(div().w(px(40.0)).child("#"))
                .child(div().w(px(200.0)).child(col1))
                .child(
                    div()
                        .flex_1()
                        .when(right_align_val, |d| d.flex().justify_end())
                        .child(col2),
                )
                .when(writable, |d| d.child(div().w(px(28.0)))),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(
                    uniform_list(
                        ("redis-kv-rows", if right_align_val { 1usize } else { 0usize }),
                        row_count,
                        cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                            let rows = if right_align_val {
                                &this.redis_browser.parsed_zset
                            } else {
                                &this.redis_browser.parsed_hash
                            };
                            range
                                .filter_map(|i| {
                                    let (k, v) = rows.get(i)?;
                                    let copy_val = v.clone();
                                    let del_key = key_owned.clone();
                                    let del_member = k.clone();
                                    Some(
                                        div()
                                            .id(("rd-kv-row", i))
                                            .h(px(34.0))
                                            .px(px(14.0))
                                            .border_b_1()
                                            .border_color(theme.border)
                                            .bg(if i % 2 == 1 {
                                                theme.zebra_row
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .hover(move |s| s.bg(theme.row_hover))
                                            .flex()
                                            .items_center()
                                            .gap(px(12.0))
                                            .text_size(theme.fs_sm())
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.write_to_clipboard(
                                                    gpui::ClipboardItem::new_string(
                                                        copy_val.clone(),
                                                    ),
                                                );
                                                this.show_toast(
                                                    tr("已复制该字段值", "Field value copied"),
                                                    cx,
                                                );
                                            }))
                                            .child(
                                                div()
                                                    .w(px(40.0))
                                                    .text_color(theme.text_3)
                                                    .child((i + 1).to_string()),
                                            )
                                            .child(
                                                div()
                                                    .w(px(200.0))
                                                    .truncate()
                                                    .text_color(theme.accent)
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .child(k.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .when(right_align_val, |d| {
                                                        d.flex()
                                                            .justify_end()
                                                            .text_color(theme.amber)
                                                    })
                                                    .when(!right_align_val, |d| {
                                                        d.text_color(theme.text_1)
                                                    })
                                                    .child(v.clone()),
                                            )
                                            .when(writable, |d| {
                                                d.child(
                                                    div()
                                                        .id(("rd-kv-del", i))
                                                        .w(px(24.0))
                                                        .h(px(24.0))
                                                        .rounded(px(5.0))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .cursor_pointer()
                                                        .hover(move |s| s.bg(theme.red_soft))
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                cx.stop_propagation();
                                                                this.remove_redis_collection_item(
                                                                    del_key.clone(),
                                                                    key_type.to_string(),
                                                                    del_member.clone(),
                                                                    None,
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(hgi("trash", 12.0, theme.text_3)),
                                                )
                                            })
                                            .into_any_element(),
                                    )
                                })
                                .collect()
                        }),
                    )
                    .size_full()
                    .track_scroll(scroll),
                ),
        )
        .into_any_element()
}

pub fn render_redis_list_table(
    key_name: &str,
    is_list: bool,
    item_count: usize,
    writable: bool,
    scroll: &UniformListScrollHandle,
    t: &VeloTheme,
    cx: &mut Context<VeloDbApp>,
) -> AnyElement {
    let key_owned = key_name.to_string();
    let key_type = if is_list { "list" } else { "set" };
    let theme = *t;
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(30.0))
                .px(px(14.0))
                .bg(t.titlebar_bg)
                .border_b_1()
                .border_color(t.border_strong)
                .flex()
                .items_center()
                .gap(px(12.0))
                .text_size(t.fs_xs())
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.text_3)
                .child(div().w(px(56.0)).child(if is_list { "Index" } else { "#" }))
                .child(div().flex_1().child(if is_list { "Element" } else { "Member" }))
                .when(writable, |d| d.child(div().w(px(28.0)))),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(
                    uniform_list(
                        ("redis-list-rows", if is_list { 1usize } else { 0usize }),
                        item_count,
                        cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                            let items = &this.redis_browser.parsed_list;
                            range
                                .filter_map(|i| {
                                    let item = items.get(i)?;
                                    let copy_val = item.clone();
                                    let del_key = key_owned.clone();
                                    let del_member = item.clone();
                                    Some(
                                        div()
                                            .id(("rd-list-row", i))
                                            .h(px(34.0))
                                            .px(px(14.0))
                                            .border_b_1()
                                            .border_color(theme.border)
                                            .bg(if i % 2 == 1 {
                                                theme.zebra_row
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .hover(move |s| s.bg(theme.row_hover))
                                            .flex()
                                            .items_center()
                                            .gap(px(12.0))
                                            .text_size(theme.fs_sm())
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.write_to_clipboard(
                                                    gpui::ClipboardItem::new_string(
                                                        copy_val.clone(),
                                                    ),
                                                );
                                                this.show_toast(
                                                    tr("已复制元素值", "Element copied"),
                                                    cx,
                                                );
                                            }))
                                            .child(
                                                div()
                                                    .w(px(56.0))
                                                    .text_color(theme.text_3)
                                                    .child(if is_list {
                                                        format!("[{i}]")
                                                    } else {
                                                        (i + 1).to_string()
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_color(theme.text_1)
                                                    .child(item.clone()),
                                            )
                                            .when(writable, |d| {
                                                d.child(
                                                    div()
                                                        .id(("rd-list-del", i))
                                                        .w(px(24.0))
                                                        .h(px(24.0))
                                                        .rounded(px(5.0))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .cursor_pointer()
                                                        .hover(move |s| s.bg(theme.red_soft))
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                cx.stop_propagation();
                                                                this.remove_redis_collection_item(
                                                                    del_key.clone(),
                                                                    key_type.to_string(),
                                                                    del_member.clone(),
                                                                    is_list.then_some(i),
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(hgi("trash", 12.0, theme.text_3)),
                                                )
                                            })
                                            .into_any_element(),
                                    )
                                })
                                .collect()
                        }),
                    )
                    .size_full()
                    .track_scroll(scroll),
                ),
        )
        .into_any_element()
}

