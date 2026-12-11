pub mod drawers;
pub mod ime;
pub mod pane_tree;
pub mod session;
pub mod sidebar;

use std::collections::HashMap;
use std::path::PathBuf;

use gpui::{
    div, prelude::*, AnyElement, Context, Entity, EventEmitter, Focusable, ParentElement, Styled,
    Subscription, Window,
};
use velodeck_config::AppSettings;
use velodeck_core::i18n::tr;
use velodeck_core::resource::SshResourceConfig;
use velodeck_files::FileSessionTarget;
use velodeck_ssh::ssh::{ServerTelemetry, SshControl};

use drawers::{render_pane_tree, subscribe_pane_events};
use pane_tree::{PaneId, PaneNode, SplitAxis};
use session::{TerminalPaneEvent, TerminalPaneView, TerminalStatus, TerminalTarget};
use crate::ui::file_manager::{FileManagerEvent, FileManagerMode, FileManagerView};

#[derive(Clone, Debug)]
pub enum TerminalTabEvent {
    TitleChanged(String),
    StateChanged,
    PopOutFileManager {
        target: FileSessionTarget,
        current_path: String,
    },
    ImportToDatabase {
        target: FileSessionTarget,
        remote_path: String,
        file_name: String,
    },
    UserInput {
        source_pane_id: PaneId,
        bytes: Vec<u8>,
    },
}

pub struct TerminalTabView {
    pub target: TerminalTarget,
    pub tree: PaneNode,
    pub panes: HashMap<PaneId, Entity<TerminalPaneView>>,
    pub focused_pane: PaneId,
    next_pane_id: PaneId,
    pub file_manager: Entity<FileManagerView>,
    settings: AppSettings,
    is_dark: bool,
    subscriptions: HashMap<PaneId, Subscription>,
}

impl EventEmitter<TerminalTabEvent> for TerminalTabView {}

impl TerminalTabView {
    pub fn new_local(
        working_dir: Option<PathBuf>,
        settings: AppSettings,
        is_dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::create(TerminalTarget::Local { working_dir }, settings, is_dark, window, cx)
    }

    pub fn new_ssh(
        host: SshResourceConfig,
        all_hosts: Vec<SshResourceConfig>,
        settings: AppSettings,
        is_dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::create(
            TerminalTarget::Ssh { host, all_hosts },
            settings,
            is_dark,
            window,
            cx,
        )
    }

    fn create(
        target: TerminalTarget,
        settings: AppSettings,
        is_dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_id: PaneId = 1;
        let pane = cx.new(|cx| {
            TerminalPaneView::new(
                initial_id,
                target.clone(),
                settings.clone(),
                is_dark,
                true,
                window,
                cx,
            )
        });
        let sub = subscribe_pane_events(&pane, initial_id, cx);
        let mut panes = HashMap::new();
        panes.insert(initial_id, pane);
        let mut subscriptions = HashMap::new();
        subscriptions.insert(initial_id, sub);

        let (fm_target, fm_initial_dir) = match &target {
            TerminalTarget::Ssh { host, all_hosts } => (
                FileSessionTarget::Sftp {
                    host: Box::new(host.clone()),
                    all_hosts: all_hosts.clone(),
                },
                None,
            ),
            TerminalTarget::Local { working_dir } => {
                let dir = working_dir
                    .clone()
                    .unwrap_or_else(velodeck_files::default_local_dir);
                (
                    FileSessionTarget::Local {
                        id: "local-terminal".into(),
                        name: tr("本地目录", "Local Files").to_owned(),
                        initial_dir: dir.clone(),
                        read_only: false,
                    },
                    Some(dir.to_string_lossy().into_owned()),
                )
            }
        };
        let file_manager = cx.new(|cx| {
            FileManagerView::new(
                fm_target,
                FileManagerMode::CompactDrawer,
                None,
                fm_initial_dir,
                settings.clone(),
                window,
                cx,
            )
        });
        cx.subscribe(&file_manager, |_, _, ev: &FileManagerEvent, cx| match ev {
            FileManagerEvent::PopOutTab {
                target,
                current_path,
            } => {
                cx.emit(TerminalTabEvent::PopOutFileManager {
                    target: target.clone(),
                    current_path: current_path.clone(),
                });
            }
            FileManagerEvent::ImportToDatabase {
                target,
                remote_path,
                file_name,
            } => {
                cx.emit(TerminalTabEvent::ImportToDatabase {
                    target: target.clone(),
                    remote_path: remote_path.clone(),
                    file_name: file_name.clone(),
                });
            }
            FileManagerEvent::CopyToTarget { .. } | FileManagerEvent::TitleChanged(_) => {}
        })
        .detach();

        Self {
            target,
            tree: PaneNode::leaf(initial_id),
            panes,
            focused_pane: initial_id,
            next_pane_id: initial_id + 1,
            file_manager,
            settings,
            is_dark,
            subscriptions,
        }
    }

    pub fn pane_count(&self) -> usize {
        self.tree.len()
    }

    pub fn focused_pane(&self) -> Option<&Entity<TerminalPaneView>> {
        self.panes.get(&self.focused_pane)
    }

    pub fn focus_active_pane(&self, window: &mut Window, cx: &mut gpui::App) {
        if let Some(handle) = self.focused_pane().map(|p| p.read(cx).focus_handle(cx)) {
            handle.focus(window, cx);
        }
    }

    pub fn write_to_focused(&self, data: &[u8], cx: &mut gpui::App) {
        if let Some(pane) = self.focused_pane().cloned() {
            pane.update(cx, |p, cx| p.write_bytes(data, cx));
        }
    }

    pub fn write_broadcast_bytes(
        &mut self,
        skip_pane_id: Option<PaneId>,
        bytes: &[u8],
        cx: &mut Context<Self>,
    ) {
        let panes: Vec<(PaneId, Entity<TerminalPaneView>)> =
            self.panes.iter().map(|(&id, p)| (id, p.clone())).collect();
        for (id, pane) in panes {
            if skip_pane_id == Some(id) {
                continue;
            }
            if !pane.read(cx).is_connected() {
                continue;
            }
            pane.update(cx, |p, cx| p.write_bytes_direct(bytes, cx));
        }
    }

    pub fn connected_pane_count(&self, cx: &gpui::App) -> usize {
        self.panes
            .values()
            .filter(|pane| pane.read(cx).is_connected())
            .count()
    }

    pub fn export_focused_log_text(&self, cx: &gpui::App) -> String {
        self.focused_pane()
            .map(|pane| pane.read(cx).export_log_text(cx))
            .unwrap_or_default()
    }

    pub fn split_focused(
        &mut self,
        axis: SplitAxis,
        settings: &AppSettings,
        is_dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let new_id = self.next_pane_id;
        self.next_pane_id += 1;
        if !self.tree.split(self.focused_pane, axis, new_id) {
            return;
        }
        let target = self.target.clone();
        let pane = cx.new(|cx| {
            TerminalPaneView::new(new_id, target, settings.clone(), is_dark, false, window, cx)
        });
        let sub = subscribe_pane_events(&pane, new_id, cx);
        self.panes.insert(new_id, pane);
        self.subscriptions.insert(new_id, sub);
        self.focused_pane = new_id;
        self.sync_pane_focus_flags(cx);
        self.focus_active_pane(window, cx);
        cx.notify();
    }

    /// Closes the focused split pane. Returns `false` if only 1 pane exists (caller should close the tab).
    pub fn close_focused_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let target = self.focused_pane;
        let Some(next_focus) = self.tree.remove(target) else {
            return false;
        };
        if let Some(removed) = self.panes.remove(&target) {
            removed.update(cx, |pane, cx| pane.terminate(cx));
        }
        self.subscriptions.remove(&target);
        self.focused_pane = next_focus;
        self.sync_pane_focus_flags(cx);
        self.focus_active_pane(window, cx);
        cx.notify();
        true
    }

    pub fn cycle_focus(&mut self, reverse: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(next_id) = self.tree.next_pane(self.focused_pane, reverse) {
            self.focused_pane = next_id;
            self.sync_pane_focus_flags(cx);
            self.focus_active_pane(window, cx);
            cx.notify();
        }
    }

    pub fn toggle_search_focused(&self, window: &mut Window, cx: &mut gpui::App) {
        if let Some(pane) = self.focused_pane().cloned() {
            pane.update(cx, |p, cx| p.toggle_search(window, cx));
        }
    }

    pub fn reconnect_focused(&self, window: &mut Window, cx: &mut gpui::App) {
        if let Some(pane) = self.focused_pane().cloned() {
            pane.update(cx, |p, cx| p.reconnect(window, cx));
        }
    }

    pub fn set_telemetry_active(&self, active: bool, cx: &mut gpui::App) {
        for (&id, pane) in &self.panes {
            let enable = active && id == self.focused_pane;
            pane.update(cx, |p, _| p.set_telemetry_active(enable));
        }
    }

    pub fn apply_settings(&mut self, settings: &AppSettings, is_dark: bool, cx: &mut Context<Self>) {
        self.settings = settings.clone();
        self.is_dark = is_dark;
        for pane in self.panes.values() {
            pane.update(cx, |p, cx| p.apply_settings(settings, is_dark, cx));
        }
        self.file_manager
            .update(cx, |fm, cx| fm.apply_settings(settings.clone(), cx));
        cx.notify();
    }

    pub fn terminate_all(&mut self, cx: &mut gpui::App) {
        self.file_manager.update(cx, |fm, _| fm.close_session());
        for pane in self.panes.values() {
            pane.update(cx, |p, cx| p.terminate(cx));
        }
        self.panes.clear();
        self.subscriptions.clear();
    }

    pub fn active_ssh_control(&self, cx: &gpui::App) -> Option<SshControl> {
        self.focused_pane()
            .and_then(|p| p.read(cx).ssh_control.clone())
            .or_else(|| self.panes.values().find_map(|p| p.read(cx).ssh_control.clone()))
    }

    pub fn ensure_files_connected(&self, cx: &mut gpui::App) {
        let ctrl = self.active_ssh_control(cx);
        self.file_manager
            .update(cx, |fm, cx| fm.ensure_connected(ctrl, cx));
    }

    pub fn active_telemetry(&self, cx: &gpui::App) -> Option<ServerTelemetry> {
        self.focused_pane()
            .and_then(|p| p.read(cx).telemetry.clone())
    }

    pub fn active_status(&self, cx: &gpui::App) -> Option<TerminalStatus> {
        self.focused_pane().map(|p| p.read(cx).status.clone())
    }

    pub fn active_cwd(&self, cx: &gpui::App) -> Option<String> {
        self.focused_pane().and_then(|p| p.read(cx).cwd.clone())
    }

    pub fn active_title(&self, cx: &gpui::App) -> String {
        self.focused_pane()
            .map(|p| p.read(cx).title.clone())
            .unwrap_or_else(|| self.target.default_title())
    }

    pub(crate) fn handle_pane_event(
        &mut self,
        pane_id: PaneId,
        event: &TerminalPaneEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            TerminalPaneEvent::Focused => {
                if self.focused_pane != pane_id {
                    self.focused_pane = pane_id;
                    self.sync_pane_focus_flags(cx);
                    cx.notify();
                }
            }
            TerminalPaneEvent::TitleChanged(title) if pane_id == self.focused_pane => {
                cx.emit(TerminalTabEvent::TitleChanged(title.clone()));
            }
            TerminalPaneEvent::Telemetry(_) | TerminalPaneEvent::StateChanged | TerminalPaneEvent::CwdChanged(_) => {
                cx.emit(TerminalTabEvent::StateChanged);
            }
            TerminalPaneEvent::UserInput(bytes) => {
                cx.emit(TerminalTabEvent::UserInput {
                    source_pane_id: pane_id,
                    bytes: bytes.clone(),
                });
            }
            _ => {}
        }
    }

    fn sync_pane_focus_flags(&self, cx: &mut gpui::App) {
        let multi = self.tree.len() > 1;
        let focused = self.focused_pane;
        for (&id, pane) in &self.panes {
            pane.update(cx, |p, cx| {
                p.is_focused_in_split = id == focused;
                p.show_split_border = multi;
                cx.notify();
            });
        }
    }
}

impl gpui::Render for TerminalTabView {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let is_dark = match self.settings.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => matches!(
                window.appearance(),
                gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
            ),
        };
        let t = crate::ui::theme::VeloTheme::from_mode(
            is_dark,
            self.settings.vibrancy,
            None,
            self.settings.font_size.into(),
        );
        let body: AnyElement = render_pane_tree(&self.tree, &self.panes, &t);

        div()
            .key_context("TerminalPane")
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(body)
    }
}
