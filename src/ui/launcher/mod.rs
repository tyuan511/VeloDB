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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LauncherItem {
    Database(usize),
    Ssh(usize),
    ObjectStorage(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LauncherSection {
    pub key: String,
    pub title: String,
    pub is_pinned: bool,
    pub is_ungrouped: bool,
    pub group_name: Option<String>,
    pub items: Vec<LauncherItem>,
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

pub(crate) fn in_group_scope(
    group: Option<&str>,
    pinned: bool,
    filter: &LauncherGroupFilter,
) -> bool {
    match filter {
        LauncherGroupFilter::RecentQuick => false,
        LauncherGroupFilter::All => true,
        LauncherGroupFilter::Pinned => pinned,
        LauncherGroupFilter::Ungrouped => group.is_none(),
        LauncherGroupFilter::Group(target) => group == Some(target.as_str()),
    }
}

fn item_pinned(
    item: LauncherItem,
    connections: &[ConnectionConfig],
    ssh_resources: &[SshResourceConfig],
    object_storage_resources: &[ObjectStorageConfig],
) -> bool {
    match item {
        LauncherItem::Database(i) => connections[i].pinned,
        LauncherItem::Ssh(i) => ssh_resources[i].pinned,
        LauncherItem::ObjectStorage(i) => object_storage_resources[i].pinned,
    }
}

fn item_group<'a>(
    item: LauncherItem,
    connections: &'a [ConnectionConfig],
    ssh_resources: &'a [SshResourceConfig],
    object_storage_resources: &'a [ObjectStorageConfig],
) -> Option<&'a str> {
    match item {
        LauncherItem::Database(i) => connections[i].normalized_group(),
        LauncherItem::Ssh(i) => ssh_resources[i].normalized_group(),
        LauncherItem::ObjectStorage(i) => object_storage_resources[i].normalized_group(),
    }
}

fn sort_unified_items(
    items: &mut [LauncherItem],
    connections: &[ConnectionConfig],
    ssh_resources: &[SshResourceConfig],
    object_storage_resources: &[ObjectStorageConfig],
    query: &str,
) {
    // Pinned first, then most precise name match (exact -> prefix -> substring -> fuzzy),
    // then resource kind tie-break, then original index.
    items.sort_by_key(|&item| match item {
        LauncherItem::Database(idx) => (
            !connections[idx].pinned,
            search_match_rank("", &connections[idx].name, query),
            0u8,
            idx,
        ),
        LauncherItem::Ssh(idx) => (
            !ssh_resources[idx].pinned,
            search_match_rank("", ssh_resources[idx].display_title(), query),
            1u8,
            idx,
        ),
        LauncherItem::ObjectStorage(idx) => (
            !object_storage_resources[idx].pinned,
            search_match_rank("", object_storage_resources[idx].display_title(), query),
            2u8,
            idx,
        ),
    });
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_unified_launcher_sections(
    connections: &[ConnectionConfig],
    ssh_resources: &[SshResourceConfig],
    object_storage_resources: &[ObjectStorageConfig],
    groups: &[String],
    filter: &LauncherGroupFilter,
    resource_filter: LauncherResourceFilter,
    driver_filter: Option<DbDriver>,
    query: &str,
) -> Vec<LauncherSection> {
    if *filter == LauncherGroupFilter::RecentQuick {
        return Vec::new();
    }

    let include_db = matches!(
        resource_filter,
        LauncherResourceFilter::All | LauncherResourceFilter::Database
    );
    let include_ssh = matches!(
        resource_filter,
        LauncherResourceFilter::All | LauncherResourceFilter::Ssh
    );
    let include_s3 = matches!(
        resource_filter,
        LauncherResourceFilter::All | LauncherResourceFilter::ObjectStorage
    );
    let eff_driver = if resource_filter == LauncherResourceFilter::Database {
        driver_filter
    } else {
        None
    };

    let mut matching: Vec<LauncherItem> = Vec::new();
    if include_db {
        for (i, conn) in connections.iter().enumerate() {
            if eff_driver.is_none_or(|drv| conn.driver == drv)
                && in_group_scope(conn.normalized_group(), conn.pinned, filter)
                && matches_connection_query(conn, query)
            {
                matching.push(LauncherItem::Database(i));
            }
        }
    }
    if include_ssh {
        for (i, host) in ssh_resources.iter().enumerate() {
            if in_group_scope(host.normalized_group(), host.pinned, filter)
                && matches_ssh_query(host, query)
            {
                matching.push(LauncherItem::Ssh(i));
            }
        }
    }
    if include_s3 {
        for (i, store) in object_storage_resources.iter().enumerate() {
            if in_group_scope(store.normalized_group(), store.pinned, filter)
                && matches_s3_query(store, query)
            {
                matching.push(LauncherItem::ObjectStorage(i));
            }
        }
    }

    if matching.is_empty() {
        return Vec::new();
    }

    match filter {
        LauncherGroupFilter::RecentQuick => Vec::new(),
        LauncherGroupFilter::Pinned => {
            sort_unified_items(
                &mut matching,
                connections,
                ssh_resources,
                object_storage_resources,
                query,
            );
            vec![LauncherSection {
                key: "__pinned_view__".to_string(),
                title: String::new(),
                is_pinned: true,
                is_ungrouped: false,
                group_name: None,
                items: matching,
            }]
        }
        LauncherGroupFilter::Ungrouped => {
            sort_unified_items(
                &mut matching,
                connections,
                ssh_resources,
                object_storage_resources,
                query,
            );
            vec![LauncherSection {
                key: "__ungrouped_view__".to_string(),
                title: String::new(),
                is_pinned: false,
                is_ungrouped: true,
                group_name: None,
                items: matching,
            }]
        }
        LauncherGroupFilter::Group(target) => {
            sort_unified_items(
                &mut matching,
                connections,
                ssh_resources,
                object_storage_resources,
                query,
            );
            vec![LauncherSection {
                key: format!("view:{target}"),
                title: String::new(),
                is_pinned: false,
                is_ungrouped: false,
                group_name: Some(target.clone()),
                items: matching,
            }]
        }
        LauncherGroupFilter::All => {
            let mut pinned: Vec<LauncherItem> = matching
                .iter()
                .copied()
                .filter(|&it| {
                    item_pinned(it, connections, ssh_resources, object_storage_resources)
                })
                .collect();
            sort_unified_items(
                &mut pinned,
                connections,
                ssh_resources,
                object_storage_resources,
                query,
            );

            // When no custom groups exist, avoid redundant headings or duplicate cards.
            if groups.is_empty() {
                if pinned.is_empty() || pinned.len() == matching.len() {
                    sort_unified_items(
                        &mut matching,
                        connections,
                        ssh_resources,
                        object_storage_resources,
                        query,
                    );
                    return vec![LauncherSection {
                        key: "__flat__".to_string(),
                        title: String::new(),
                        is_pinned: false,
                        is_ungrouped: false,
                        group_name: None,
                        items: matching,
                    }];
                }
                let mut others: Vec<LauncherItem> = matching
                    .into_iter()
                    .filter(|&it| {
                        !item_pinned(it, connections, ssh_resources, object_storage_resources)
                    })
                    .collect();
                sort_unified_items(
                    &mut others,
                    connections,
                    ssh_resources,
                    object_storage_resources,
                    query,
                );
                return vec![
                    LauncherSection {
                        key: "__pinned__".to_string(),
                        title: tr("星标置顶", "Pinned").to_string(),
                        is_pinned: true,
                        is_ungrouped: false,
                        group_name: None,
                        items: pinned,
                    },
                    LauncherSection {
                        key: "__others__".to_string(),
                        title: tr("其他资源", "Other Resources").to_string(),
                        is_pinned: false,
                        is_ungrouped: true,
                        group_name: None,
                        items: others,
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
                    items: pinned,
                });
            }

            for g in groups {
                let mut group_items: Vec<LauncherItem> = matching
                    .iter()
                    .copied()
                    .filter(|&it| {
                        item_group(it, connections, ssh_resources, object_storage_resources)
                            == Some(g.as_str())
                    })
                    .collect();
                if !group_items.is_empty() {
                    sort_unified_items(
                        &mut group_items,
                        connections,
                        ssh_resources,
                        object_storage_resources,
                        query,
                    );
                    sections.push(LauncherSection {
                        key: format!("group:{g}"),
                        title: g.clone(),
                        is_pinned: false,
                        is_ungrouped: false,
                        group_name: Some(g.clone()),
                        items: group_items,
                    });
                }
            }

            let mut ungrouped: Vec<LauncherItem> = matching
                .into_iter()
                .filter(|&it| {
                    item_group(it, connections, ssh_resources, object_storage_resources).is_none()
                })
                .collect();
            if !ungrouped.is_empty() {
                sort_unified_items(
                    &mut ungrouped,
                    connections,
                    ssh_resources,
                    object_storage_resources,
                    query,
                );
                sections.push(LauncherSection {
                    key: "__ungrouped__".to_string(),
                    title: tr("未分组", "Ungrouped").to_string(),
                    is_pinned: false,
                    is_ungrouped: true,
                    group_name: None,
                    items: ungrouped,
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
