use crate::adapter::{ConnectionConfig, DbDriver};
use crate::i18n::{display_env_label, tr};
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::icons::{app_icon, db_driver_icon, hgi};
use crate::ui::kit::badge_pill;
use crate::ui::sidebar::{
    build_sidebar_tooltip, matches_search_query, search_match_rank, SIDEBAR_TOOLTIP_DELAY,
};
use crate::ui::state::{
    ActiveModal, LauncherGroupFilter, LauncherResourceFilter, LauncherViewMode, SettingsCategory,
};
use crate::ui::theme::{parse_hex, with_alpha, VeloTheme};
use gpui::{
    div, img, prelude::*, px, Anchor, AnyElement, Context, ElementId, Hsla, InteractiveElement,
    ParentElement, SharedString, Styled, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_component::scroll::ScrollableElement;
use velodeck_core::resource::{ObjectStorageConfig, SshResourceConfig};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LauncherSection {
    pub key: String,
    pub title: String,
    pub is_pinned: bool,
    pub is_ungrouped: bool,
    pub group_name: Option<String>,
    pub indices: Vec<usize>,
}

pub(crate) fn matches_connection_query(conn: &ConnectionConfig, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    let host_display = conn.display_host();
    let driver_name = conn.driver.display_name();
    let driver_category = conn.driver.profile().category;
    let group_name = conn.normalized_group().unwrap_or("");
    let fields = [
        conn.name.as_str(),
        host_display.as_str(),
        conn.host.as_str(),
        conn.database.as_str(),
        conn.label.as_str(),
        display_env_label(&conn.label),
        driver_name,
        driver_category,
        group_name,
    ];
    q.split_whitespace().all(|tok| {
        fields
            .iter()
            .any(|field| !field.is_empty() && matches_search_query("", field, tok))
    })
}

pub(crate) fn matches_ssh_query(host: &SshResourceConfig, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    let addr_port = format!("{}@{}:{}", host.username, host.address, host.port);
    let group_name = host.normalized_group().unwrap_or("");
    let fields = [
        host.name.as_str(),
        host.address.as_str(),
        host.username.as_str(),
        addr_port.as_str(),
        host.label.as_str(),
        display_env_label(&host.label),
        group_name,
        "ssh",
    ];
    q.split_whitespace().all(|tok| {
        fields
            .iter()
            .any(|field| !field.is_empty() && matches_search_query("", field, tok))
            || host
                .tags
                .iter()
                .any(|tag| !tag.is_empty() && matches_search_query("", tag, tok))
    })
}

pub(crate) fn filter_ssh_indices(
    hosts: &[SshResourceConfig],
    filter: &LauncherGroupFilter,
    query: &str,
) -> Vec<usize> {
    let mut indices: Vec<usize> = hosts
        .iter()
        .enumerate()
        .filter(|(_, h)| {
            let in_scope = match filter {
                LauncherGroupFilter::RecentQuick => false,
                LauncherGroupFilter::All => true,
                LauncherGroupFilter::Pinned => h.pinned,
                LauncherGroupFilter::Ungrouped => h.normalized_group().is_none(),
                LauncherGroupFilter::Group(g) => h.normalized_group() == Some(g.as_str()),
            };
            in_scope && matches_ssh_query(h, query)
        })
        .map(|(i, _)| i)
        .collect();
    indices.sort_by_key(|&idx| {
        (
            !hosts[idx].pinned,
            search_match_rank("", hosts[idx].display_title(), query),
            idx,
        )
    });
    indices
}

pub(crate) fn matches_s3_query(store: &ObjectStorageConfig, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    let prov = store.provider.display_name();
    let grp = store.normalized_group().unwrap_or("");
    let env_lbl = display_env_label(&store.env);
    let summary = store.endpoint_summary();
    q.split_whitespace().all(|tok| {
        matches_search_query("", store.display_title(), tok)
            || matches_search_query("", &store.bucket, tok)
            || matches_search_query("", &store.endpoint, tok)
            || matches_search_query("", &store.region, tok)
            || matches_search_query("", &store.prefix, tok)
            || matches_search_query("", &summary, tok)
            || matches_search_query("", prov, tok)
            || (!grp.is_empty() && matches_search_query("", grp, tok))
            || (!env_lbl.is_empty() && matches_search_query("", env_lbl, tok))
            || store
                .tags
                .iter()
                .any(|tag| !tag.is_empty() && matches_search_query("", tag, tok))
    })
}

pub(crate) fn filter_s3_indices(
    stores: &[ObjectStorageConfig],
    filter: &LauncherGroupFilter,
    query: &str,
) -> Vec<usize> {
    let mut indices: Vec<usize> = stores
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            let in_scope = match filter {
                LauncherGroupFilter::RecentQuick => false,
                LauncherGroupFilter::All => true,
                LauncherGroupFilter::Pinned => s.pinned,
                LauncherGroupFilter::Ungrouped => s.normalized_group().is_none(),
                LauncherGroupFilter::Group(g) => s.normalized_group() == Some(g.as_str()),
            };
            in_scope && matches_s3_query(s, query)
        })
        .map(|(i, _)| i)
        .collect();
    indices.sort_by_key(|&idx| {
        (
            !stores[idx].pinned,
            std::cmp::Reverse(stores[idx].last_connected_at.unwrap_or(0)),
            search_match_rank("", stores[idx].display_title(), query),
            idx,
        )
    });
    indices
}

fn sort_pinned_first(indices: &mut [usize], connections: &[ConnectionConfig], query: &str) {
    // Pinned first, then most precise name match (exact -> prefix -> substring -> fuzzy),
    // then original order. With an empty query every rank is 0, keeping the natural order.
    indices.sort_by_key(|&idx| {
        (
            !connections[idx].pinned,
            search_match_rank("", &connections[idx].name, query),
            idx,
        )
    });
}

pub(crate) fn build_launcher_sections(
    connections: &[ConnectionConfig],
    groups: &[String],
    filter: &LauncherGroupFilter,
    driver_filter: Option<DbDriver>,
    query: &str,
) -> Vec<LauncherSection> {
    let matches_common = |conn: &ConnectionConfig| {
        driver_filter.is_none_or(|drv| conn.driver == drv) && matches_connection_query(conn, query)
    };

    match filter {
        LauncherGroupFilter::RecentQuick => Vec::new(),
        LauncherGroupFilter::Pinned => {
            let mut indices: Vec<usize> = connections
                .iter()
                .enumerate()
                .filter(|(_, c)| c.pinned && matches_common(c))
                .map(|(i, _)| i)
                .collect();
            if indices.is_empty() {
                Vec::new()
            } else {
                sort_pinned_first(&mut indices, connections, query);
                vec![LauncherSection {
                    key: "__pinned_view__".to_string(),
                    title: String::new(),
                    is_pinned: true,
                    is_ungrouped: false,
                    group_name: None,
                    indices,
                }]
            }
        }
        LauncherGroupFilter::Ungrouped => {
            let mut indices: Vec<usize> = connections
                .iter()
                .enumerate()
                .filter(|(_, c)| c.normalized_group().is_none() && matches_common(c))
                .map(|(i, _)| i)
                .collect();
            if indices.is_empty() {
                Vec::new()
            } else {
                sort_pinned_first(&mut indices, connections, query);
                vec![LauncherSection {
                    key: "__ungrouped_view__".to_string(),
                    title: String::new(),
                    is_pinned: false,
                    is_ungrouped: true,
                    group_name: None,
                    indices,
                }]
            }
        }
        LauncherGroupFilter::Group(target) => {
            let mut indices: Vec<usize> = connections
                .iter()
                .enumerate()
                .filter(|(_, c)| c.normalized_group() == Some(target.as_str()) && matches_common(c))
                .map(|(i, _)| i)
                .collect();
            if indices.is_empty() {
                Vec::new()
            } else {
                sort_pinned_first(&mut indices, connections, query);
                vec![LauncherSection {
                    key: format!("view:{target}"),
                    title: String::new(),
                    is_pinned: false,
                    is_ungrouped: false,
                    group_name: Some(target.clone()),
                    indices,
                }]
            }
        }
        LauncherGroupFilter::All => {
            let matching: Vec<usize> = connections
                .iter()
                .enumerate()
                .filter(|(_, c)| matches_common(c))
                .map(|(i, _)| i)
                .collect();
            if matching.is_empty() {
                return Vec::new();
            }

            let mut pinned: Vec<usize> = matching
                .iter()
                .copied()
                .filter(|&i| connections[i].pinned)
                .collect();
            sort_pinned_first(&mut pinned, connections, query);

            // When no custom groups exist, avoid redundant headings or duplicate cards.
            if groups.is_empty() {
                if pinned.is_empty() || pinned.len() == matching.len() {
                    let mut flat = matching;
                    sort_pinned_first(&mut flat, connections, query);
                    return vec![LauncherSection {
                        key: "__flat__".to_string(),
                        title: String::new(),
                        is_pinned: false,
                        is_ungrouped: false,
                        group_name: None,
                        indices: flat,
                    }];
                }
                let mut others: Vec<usize> = matching
                    .iter()
                    .copied()
                    .filter(|&i| !connections[i].pinned)
                    .collect();
                sort_pinned_first(&mut others, connections, query);
                return vec![
                    LauncherSection {
                        key: "__pinned__".to_string(),
                        title: tr("星标置顶", "Pinned").to_string(),
                        is_pinned: true,
                        is_ungrouped: false,
                        group_name: None,
                        indices: pinned,
                    },
                    LauncherSection {
                        key: "__others__".to_string(),
                        title: tr("其他连接", "Other Connections").to_string(),
                        is_pinned: false,
                        is_ungrouped: true,
                        group_name: None,
                        indices: others,
                    },
                ];
            }

            let mut sections = Vec::new();
            if !pinned.is_empty() {
                sections.push(LauncherSection {
                    key: "__pinned__".to_string(),
                    title: tr("星标置顶", "Pinned").to_string(),
                    is_pinned: true,
                    is_ungrouped: false,
                    group_name: None,
                    indices: pinned,
                });
            }

            for g in groups {
                let mut group_indices: Vec<usize> = matching
                    .iter()
                    .copied()
                    .filter(|&i| connections[i].normalized_group() == Some(g.as_str()))
                    .collect();
                if !group_indices.is_empty() {
                    sort_pinned_first(&mut group_indices, connections, query);
                    sections.push(LauncherSection {
                        key: format!("group:{g}"),
                        title: g.clone(),
                        is_pinned: false,
                        is_ungrouped: false,
                        group_name: Some(g.clone()),
                        indices: group_indices,
                    });
                }
            }

            let mut ungrouped: Vec<usize> = matching
                .iter()
                .copied()
                .filter(|&i| connections[i].normalized_group().is_none())
                .collect();
            if !ungrouped.is_empty() {
                sort_pinned_first(&mut ungrouped, connections, query);
                sections.push(LauncherSection {
                    key: "__ungrouped__".to_string(),
                    title: tr("未分组", "Ungrouped").to_string(),
                    is_pinned: false,
                    is_ungrouped: true,
                    group_name: None,
                    indices: ungrouped,
                });
            }

            sections
        }
    }
}


mod cards;
mod empty_state;
mod main_pane;
mod sidebar;
#[cfg(test)]
mod tests;
