use std::path::PathBuf;

use gpui::{AppContext as _, Context, Entity, Focusable as _, Window};
use velodeck_core::i18n::tr;
use velodeck_core::resource::{ObjectStorageConfig, SshResourceConfig};
use velodeck_files::FileSessionTarget;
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

    pub fn active_file_manager_view(&self) -> Option<&Entity<FileManagerView>> {
        self.file_manager_tabs.get(&self.data.active_tab_id)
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
        let fm_view = cx.new(|cx| {
            FileManagerView::new(
                target,
                FileManagerMode::Full,
                reusable,
                initial_path,
                settings,
                window,
                cx,
            )
        });

        let tab_id_sub = id.clone();
        let sub = cx.subscribe(&fm_view, move |this, _, ev: &FileManagerEvent, cx| {
            if let FileManagerEvent::TitleChanged(new_title) = ev {
                if let Some(tab) = this.data.tabs.iter_mut().find(|t| t.id == tab_id_sub) {
                    tab.title = new_title.clone();
                    cx.notify();
                }
            }
        });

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
                    fm.update(cx, |view, cx| {
                        view.switch_target(target, reusable, initial_path, cx);
                    });
                    if let Some(tab) = self.data.tabs.iter_mut().find(|t| t.id == active_id) {
                        tab.title = title;
                        tab.file_protocol = Some(proto);
                        tab.file_resource_id = Some(res_id);
                    }
                    self.data.show_home_tab = false;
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
        let target = FileSessionTarget::S3 {
            store: Box::new(store),
        };
        self.open_file_manager_tab(target, None, window, cx);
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
