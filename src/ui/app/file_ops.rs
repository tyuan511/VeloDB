use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use gpui::{AppContext as _, Context, Entity, Focusable as _, WeakEntity, Window};
use velodeck_core::i18n::tr;
use velodeck_core::resource::{ObjectStorageConfig, SshResourceConfig};
use velodeck_core::storage::next_transfer_id;
use velodeck_files::{
    copy_entries_between_targets, download_remote_file_to_local, FileSessionTarget,
};
use velodeck_ssh::ssh::SshControl;

use crate::ui::app::VeloDbApp;
use crate::ui::file_manager::{FileManagerEvent, FileManagerMode, FileManagerView};
use crate::ui::state::{TabItem, TabKind};

impl VeloDbApp {
    pub fn has_file_manager_tabs(&self) -> bool {
        !self.file_manager_tabs.is_empty()
    }

    pub fn has_workspace_sessions(&self) -> bool {
        self.data.is_connected || self.has_terminal_tabs() || self.has_file_manager_tabs()
    }

    pub fn is_home_view(&self) -> bool {
        !self.has_workspace_sessions() || self.data.show_home_tab
    }

    pub fn effective_sidebar_mode(&self) -> crate::ui::state::ResolvedSidebarMode {
        resolve_sidebar_mode(
            self.data.sidebar_mode,
            self.data.is_connected,
            self.is_home_view(),
            self.active_tab()
                .is_some_and(|tab| tab.kind.is_non_db_workspace()),
        )
    }

    pub fn focus_or_connect_db(
        &mut self,
        conn: crate::adapter::ConnectionConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.is_connected
            && self
                .data
                .active_conn
                .as_ref()
                .is_some_and(|active| active.id == conn.id)
        {
            if let Some(first_db_id) = self
                .data
                .tabs
                .iter()
                .find(|tab| !tab.kind.is_non_db_workspace())
                .map(|tab| tab.id.clone())
            {
                self.activate_tab(first_db_id, window, cx);
            } else {
                self.add_sql_tab(window, cx);
                self.notify_sidebar(cx);
            }
        } else {
            self.connect_with_config(conn, cx);
        }
    }

    pub fn active_file_manager_view(&self) -> Option<&Entity<FileManagerView>> {
        self.file_manager_tabs.get(&self.data.active_tab_id)
    }

    pub fn all_file_copy_targets(&self) -> Vec<FileSessionTarget> {
        let mut out = vec![FileSessionTarget::Local {
            id: "local-home".into(),
            name: tr("本地文件", "Local Files").to_owned(),
            initial_dir: velodeck_files::default_local_dir(),
            read_only: false,
        }];
        for host in &self.data.ssh_resources {
            out.push(FileSessionTarget::Sftp {
                host: Box::new(host.clone()),
                all_hosts: self.data.ssh_resources.clone(),
            });
        }
        for store in &self.data.object_storage_resources {
            out.push(FileSessionTarget::S3 {
                store: Box::new(store.clone()),
            });
        }
        out
    }

    pub fn sync_file_manager_copy_targets(&mut self, cx: &mut Context<Self>) {
        let targets = self.all_file_copy_targets();
        for fm in self.file_manager_tabs.values() {
            let targets_clone = targets.clone();
            fm.update(cx, |view, _| view.set_copy_targets(targets_clone));
        }
    }

    fn subscribe_file_manager_tab(
        &self,
        tab_id: String,
        fm_view: &Entity<FileManagerView>,
        cx: &mut Context<Self>,
    ) -> gpui::Subscription {
        let fm_weak: WeakEntity<FileManagerView> = fm_view.downgrade();
        cx.subscribe(fm_view, move |this, _, ev: &FileManagerEvent, cx| match ev {
            FileManagerEvent::TitleChanged(new_title) => {
                if let Some(tab) = this.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.title = new_title.clone();
                    cx.notify();
                }
            }
            FileManagerEvent::CopyToTarget {
                src_target,
                items,
                dst_target,
                dst_dir,
            } => {
                this.start_cross_protocol_copy(
                    &fm_weak,
                    src_target.clone(),
                    items.clone(),
                    dst_target.clone(),
                    dst_dir.clone(),
                    cx,
                );
            }
            FileManagerEvent::ImportToDatabase {
                target,
                remote_path,
                file_name,
            } => {
                this.start_import_from_file_manager(
                    target.clone(),
                    remote_path.clone(),
                    file_name.clone(),
                    cx,
                );
            }
            FileManagerEvent::PopOutTab { .. } => {}
        })
    }

    pub fn start_import_from_file_manager(
        &mut self,
        target: FileSessionTarget,
        remote_path: String,
        file_name: String,
        cx: &mut Context<Self>,
    ) {
        if !self.data.is_connected {
            self.show_toast(
                tr(
                    "请先连接目标数据库后再导入文件",
                    "Connect to a target database first",
                ),
                cx,
            );
            return;
        }
        self.open_import_modal(cx);
        if matches!(target, FileSessionTarget::Local { .. }) {
            self.load_import_from_path(PathBuf::from(remote_path), 0, cx);
            return;
        }

        let src_ssh = match &target {
            FileSessionTarget::Sftp { host, .. } => self.find_reusable_ssh_control(&host.id, cx),
            _ => None,
        };
        let safe_name: String = file_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let tmp_name = if safe_name.is_empty() {
            format!("velodeck-import-{}.csv", uuid::Uuid::new_v4().simple())
        } else {
            format!("velodeck-import-{}-{safe_name}", uuid::Uuid::new_v4().simple())
        };
        let local_path = std::env::temp_dir().join(tmp_name);

        self.data.import_state.busy = true;
        self.data.import_state.source_name = file_name;
        self.data.import_state.error = None;
        cx.notify();

        let rt = self.rt.clone();
        let session = self.session_generation;
        cx.spawn(async move |this, cx| {
            let dl_res = rt
                .spawn(async move {
                    download_remote_file_to_local(target, src_ssh, &remote_path, &local_path)
                        .await
                        .map(|_| local_path)
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                match dl_res {
                    Ok(Ok(path)) => app.load_import_from_path(path, 0, cx),
                    Ok(Err(e)) => {
                        app.data.import_state.busy = false;
                        app.data.import_state.error = Some(e);
                        cx.notify();
                    }
                    Err(e) => {
                        app.data.import_state.busy = false;
                        app.data.import_state.error = Some(e.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn start_cross_protocol_copy(
        &mut self,
        fm_weak: &WeakEntity<FileManagerView>,
        src_target: FileSessionTarget,
        items: Vec<(String, bool)>,
        dst_target: FileSessionTarget,
        dst_dir: String,
        cx: &mut Context<Self>,
    ) {
        let src_ssh = match &src_target {
            FileSessionTarget::Sftp { host, .. } => self.find_reusable_ssh_control(&host.id, cx),
            _ => None,
        };
        let dst_ssh = match &dst_target {
            FileSessionTarget::Sftp { host, .. } => self.find_reusable_ssh_control(&host.id, cx),
            _ => None,
        };
        let transfer_id = next_transfer_id();
        let cancel = Arc::new(AtomicBool::new(false));
        let _ = fm_weak.update(cx, |view, _| {
            view.register_external_cancel(transfer_id, Arc::clone(&cancel));
        });

        let (prog_tx, prog_rx) = async_channel::unbounded();
        let (done_tx, done_rx) = async_channel::bounded(1);
        let dst_proto = dst_target.protocol();
        let dst_id = dst_target.target_id().to_owned();

        self.rt.spawn(async move {
            let res = copy_entries_between_targets(
                src_target,
                src_ssh,
                items,
                dst_target,
                dst_ssh,
                dst_dir,
                transfer_id,
                cancel,
                prog_tx,
            )
            .await
            .map_err(|e| e.to_string());
            let _ = done_tx.send(res).await;
        });

        let fm_weak_ui = fm_weak.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(prog) = prog_rx.recv().await {
                let _ = fm_weak_ui.update(cx, |view, cx| {
                    view.push_transfer_progress(prog, cx);
                });
            }
            if let Ok(res) = done_rx.recv().await {
                let _ = this.update(cx, |app, cx| match res {
                    Ok(copied) => {
                        app.show_toast(
                            tr("跨协议复制完成", "Cross-protocol copy completed"),
                            cx,
                        );
                        let _ = copied;
                        for fm in app.file_manager_tabs.values() {
                            let matches_dst = fm.read(cx).target_matches_id(dst_proto, &dst_id);
                            if matches_dst {
                                fm.update(cx, |view, cx| view.refresh(cx));
                            }
                        }
                    }
                    Err(err) => {
                        app.show_toast(err, cx);
                    }
                });
            }
        })
        .detach();
    }

    pub fn find_reusable_ssh_control(&self, host_id: &str, cx: &gpui::App) -> Option<SshControl> {
        for tv in self.terminal_tabs.values() {
            let view = tv.read(cx);
            if let crate::ui::terminal::session::TerminalTarget::Ssh { host, .. } = &view.target {
                if host.id == host_id {
                    if let Some(ctrl) = view.active_ssh_control(cx) {
                        return Some(ctrl);
                    }
                }
            }
        }
        None
    }

    pub fn has_live_ssh_control(&self, host_id: &str, cx: &gpui::App) -> bool {
        self.find_reusable_ssh_control(host_id, cx).is_some()
    }

    fn touch_s3_last_connected(&mut self, store_id: &str) {
        let now = chrono::Utc::now().timestamp().max(0) as u64;
        if let Some(slot) = self
            .data
            .object_storage_resources
            .iter_mut()
            .find(|s| s.id == store_id)
        {
            slot.last_connected_at = Some(now);
            velodeck_config::save_object_storage_resources(&self.data.object_storage_resources);
        }
    }

    pub fn open_file_manager_tab(
        &mut self,
        target: FileSessionTarget,
        initial_path: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_active_tab_inputs(cx);
        let proto = target.protocol();
        let res_id = target.target_id().to_owned();

        if initial_path.is_none() {
            if let Some(existing_id) = self
                .data
                .tabs
                .iter()
                .find(|t| {
                    t.kind == TabKind::FileManager
                        && t.file_protocol == Some(proto)
                        && t.file_resource_id.as_deref() == Some(res_id.as_str())
                })
                .map(|t| t.id.clone())
            {
                self.data.active_tab_id = existing_id.clone();
                self.data.show_home_tab = false;
                self.data.sidebar_open = true;
                self.sync_terminal_telemetry_visibility(cx);
                if let Some(fm) = self.file_manager_tabs.get(&existing_id) {
                    fm.focus_handle(cx).focus(window, cx);
                }
                self.notify_all_views(cx);
                return;
            }
        }

        let reusable = match &target {
            FileSessionTarget::Sftp { host, .. } => self.find_reusable_ssh_control(&host.id, cx),
            _ => None,
        };
        if let FileSessionTarget::S3 { store } = &target {
            self.touch_s3_last_connected(&store.id);
        }

        let id = format!("files-{}", uuid::Uuid::new_v4());
        let title = target.title();
        let settings = self.data.settings.clone();
        let copy_targets = self.all_file_copy_targets();
        let fm_view = cx.new(|cx| {
            let mut view = FileManagerView::new(
                target,
                FileManagerMode::Full,
                reusable,
                initial_path,
                settings,
                window,
                cx,
            );
            view.set_copy_targets(copy_targets);
            view
        });

        let sub = self.subscribe_file_manager_tab(id.clone(), &fm_view, cx);

        self.file_manager_tabs.insert(id.clone(), fm_view.clone());
        self.file_manager_tab_subs.insert(id.clone(), sub);
        self.data.tabs.push(TabItem {
            id: id.clone(),
            title,
            kind: TabKind::FileManager,
            table_state: None,
            sql_state: None,
            ssh_resource_id: None,
            file_protocol: Some(proto),
            file_resource_id: Some(res_id),
        });
        self.data.active_tab_id = id;
        self.data.show_home_tab = false;
        self.data.sidebar_open = true;
        self.sync_terminal_telemetry_visibility(cx);
        fm_view.focus_handle(cx).focus(window, cx);
        self.persist_workspace_session(cx);
        self.notify_all_views(cx);
    }

    pub fn switch_active_or_open_file_manager(
        &mut self,
        target: FileSessionTarget,
        initial_path: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(active) = self.active_tab() {
            if active.kind == TabKind::FileManager {
                let active_id = active.id.clone();
                if let Some(fm) = self.file_manager_tabs.get(&active_id).cloned() {
                    let reusable = match &target {
                        FileSessionTarget::Sftp { host, .. } => {
                            self.find_reusable_ssh_control(&host.id, cx)
                        }
                        _ => None,
                    };
                    if let FileSessionTarget::S3 { store } = &target {
                        self.touch_s3_last_connected(&store.id);
                    }
                    let title = target.title();
                    let proto = target.protocol();
                    let res_id = target.target_id().to_owned();
                    let copy_targets = self.all_file_copy_targets();
                    fm.update(cx, |view, cx| {
                        view.set_copy_targets(copy_targets);
                        view.switch_target(target, reusable, initial_path, cx);
                    });
                    if let Some(tab) = self.data.tabs.iter_mut().find(|t| t.id == active_id) {
                        tab.title = title;
                        tab.file_protocol = Some(proto);
                        tab.file_resource_id = Some(res_id);
                    }
                    self.data.show_home_tab = false;
                    self.persist_workspace_session(cx);
                    self.notify_all_views(cx);
                    return;
                }
            }
        }
        self.open_file_manager_tab(target, initial_path, window, cx);
    }

    pub fn open_local_files_tab(
        &mut self,
        initial_dir: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = initial_dir.unwrap_or_else(velodeck_files::default_local_dir);
        let target = FileSessionTarget::Local {
            id: "local-home".into(),
            name: tr("本地文件", "Local Files").to_owned(),
            initial_dir: dir,
            read_only: false,
        };
        self.open_file_manager_tab(target, None, window, cx);
    }

    pub fn switch_or_open_local_files(
        &mut self,
        bookmark_id: &str,
        title: &str,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = FileSessionTarget::Local {
            id: bookmark_id.to_owned(),
            name: title.to_owned(),
            initial_dir: dir,
            read_only: false,
        };
        self.switch_active_or_open_file_manager(target, None, window, cx);
    }

    pub fn open_sftp_files_tab(
        &mut self,
        host: SshResourceConfig,
        initial_path: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = FileSessionTarget::Sftp {
            host: Box::new(host),
            all_hosts: self.data.ssh_resources.clone(),
        };
        self.open_file_manager_tab(target, initial_path, window, cx);
    }

    pub fn switch_or_open_sftp_files(
        &mut self,
        host: SshResourceConfig,
        initial_path: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = FileSessionTarget::Sftp {
            host: Box::new(host),
            all_hosts: self.data.ssh_resources.clone(),
        };
        self.switch_active_or_open_file_manager(target, initial_path, window, cx);
    }

    pub fn open_s3_files_tab(
        &mut self,
        store: ObjectStorageConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_s3_files_tab_at(store, None, window, cx);
    }

    pub fn open_s3_files_tab_at(
        &mut self,
        store: ObjectStorageConfig,
        initial_path: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = FileSessionTarget::S3 {
            store: Box::new(store),
        };
        self.open_file_manager_tab(target, initial_path, window, cx);
    }

    pub fn switch_or_open_s3_files(
        &mut self,
        store: ObjectStorageConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = FileSessionTarget::S3 {
            store: Box::new(store),
        };
        self.switch_active_or_open_file_manager(target, None, window, cx);
    }

    pub fn refresh_active_file_manager(&mut self, cx: &mut Context<Self>) {
        if let Some(fm) = self.active_file_manager_view().cloned() {
            fm.update(cx, |view, cx| view.refresh(cx));
        }
    }
}

pub(crate) fn resolve_sidebar_mode(
    mode: crate::ui::state::SidebarPaneMode,
    is_connected: bool,
    is_home_view: bool,
    active_is_non_db: bool,
) -> crate::ui::state::ResolvedSidebarMode {
    use crate::ui::state::{ResolvedSidebarMode, SidebarPaneMode};
    if !is_connected {
        return ResolvedSidebarMode::Resources;
    }
    match mode {
        SidebarPaneMode::Resources => ResolvedSidebarMode::Resources,
        SidebarPaneMode::Outline => ResolvedSidebarMode::Outline,
        SidebarPaneMode::Auto => {
            if is_home_view || active_is_non_db {
                ResolvedSidebarMode::Resources
            } else {
                ResolvedSidebarMode::Outline
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_sidebar_mode;
    use crate::ui::state::{ResolvedSidebarMode, SidebarPaneMode};

    #[test]
    fn resolve_sidebar_mode_disconnected_always_shows_resources() {
        for mode in [
            SidebarPaneMode::Auto,
            SidebarPaneMode::Resources,
            SidebarPaneMode::Outline,
        ] {
            for is_home in [false, true] {
                for is_non_db in [false, true] {
                    assert!(matches!(
                        resolve_sidebar_mode(mode, false, is_home, is_non_db),
                        ResolvedSidebarMode::Resources
                    ));
                }
            }
        }
    }

    #[test]
    fn resolve_sidebar_mode_auto_adapts_to_active_context() {
        assert!(matches!(
            resolve_sidebar_mode(SidebarPaneMode::Auto, true, false, false),
            ResolvedSidebarMode::Outline
        ));
        assert!(matches!(
            resolve_sidebar_mode(SidebarPaneMode::Auto, true, true, false),
            ResolvedSidebarMode::Resources
        ));
        assert!(matches!(
            resolve_sidebar_mode(SidebarPaneMode::Auto, true, false, true),
            ResolvedSidebarMode::Resources
        ));
    }

    #[test]
    fn resolve_sidebar_mode_honors_manual_overrides_when_connected() {
        assert!(matches!(
            resolve_sidebar_mode(SidebarPaneMode::Resources, true, false, false),
            ResolvedSidebarMode::Resources
        ));
        assert!(matches!(
            resolve_sidebar_mode(SidebarPaneMode::Outline, true, true, true),
            ResolvedSidebarMode::Outline
        ));
    }
}
