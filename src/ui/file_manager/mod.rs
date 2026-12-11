pub mod sidebar;

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gpui::{
    div, prelude::*, px, AnyElement, Context, Entity, EventEmitter, ExternalPaths, FocusHandle,
    Focusable, Hsla, KeyDownEvent, Modifiers, MouseButton, MouseMoveEvent, ParentElement,
    PathPromptOptions, SharedString, Styled, Window,
};
use gpui_component::input::{EditorState, Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use gpui_component::ActiveTheme as _;
use velodeck_core::i18n::tr;
use velodeck_core::storage::{
    join_storage_path, parent_storage_path, FileProtocol, ObjectMetadata, StorageEntry,
    TransferKind, TransferProgress, TransferState,
};
use velodeck_files::{FileSessionClient, FileSessionEvent, FileSessionTarget};
use velodeck_ssh::ssh::{supports_sftp, SshControl, SshPrompt, SshPromptKind};

use crate::config::AppSettings;
use crate::ui::code_editor::{
    new_code_editor_state, render_code_editor_box, CodeEditorBoxOptions, CodeEditorOptions,
};
use crate::ui::icons::hgi;
use crate::ui::kit::{
    badge_pill, icon_action_btn, mini_progress_bar, small_action_btn, toggle_chip,
};
use crate::ui::theme::{with_alpha, VeloTheme};

const PREVIEW_MAX_BYTES: usize = 64 * 1024;
const EDIT_MAX_BYTES: usize = 512 * 1024;
const PREVIEW_MAX_LINES: usize = 400;
const MAX_HISTORY_ENTRIES: usize = 50;
const MAX_TRANSFER_HISTORY: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileManagerMode {
    Full,
    CompactDrawer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileSortField {
    Name,
    Size,
    Modified,
}

#[derive(Clone)]
pub enum FileManagerEvent {
    PopOutTab {
        target: FileSessionTarget,
        current_path: String,
    },
    CopyToTarget {
        src_target: FileSessionTarget,
        items: Vec<(String, bool)>,
        dst_target: FileSessionTarget,
        dst_dir: String,
    },
    ImportToDatabase {
        target: FileSessionTarget,
        remote_path: String,
        file_name: String,
    },
    TitleChanged(String),
}

fn is_db_importable_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        ".csv", ".tsv", ".json", ".ndjson", ".jsonl", ".xlsx", ".xls", ".xlsm", ".ods",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext))
}

#[derive(Clone, Debug)]
enum PreviewBody {
    Text(String),
    Binary(usize),
}

#[derive(Clone, Debug)]
struct FilePreviewState {
    entry: StorageEntry,
    loading: bool,
    truncated: bool,
    body: Option<PreviewBody>,
    error: Option<String>,
}

pub struct FileManagerView {
    mode: FileManagerMode,
    target: FileSessionTarget,
    supported: bool,
    shared_ssh: bool,
    settings: AppSettings,
    session: Option<FileSessionClient>,
    session_gen: u64,
    connected: bool,
    connecting: bool,
    loading: bool,
    loading_more: bool,
    initial_path: String,
    pending_initial_path: Option<String>,
    current_path: String,
    history_back: Vec<String>,
    history_forward: Vec<String>,
    entries: Vec<StorageEntry>,
    next_cursor: Option<String>,
    filter_query: String,
    show_hidden: bool,
    sort_field: FileSortField,
    sort_asc: bool,
    selected_path: Option<String>,
    selected_paths: BTreeSet<String>,
    selection_anchor: Option<String>,
    preview: Option<FilePreviewState>,
    preview_open: bool,
    preview_width: f32,
    preview_resizing: Option<(f32, f32)>,
    pretty_json: bool,
    s3_metadata: Option<(String, ObjectMetadata)>,
    presign_ttl_secs: u64,
    presigned_url: Option<(String, String, u64)>,
    editor_state: Entity<EditorState>,
    editing_path: Option<String>,
    edit_dirty: bool,
    edit_saving: bool,
    pending_edit_open: bool,
    pending_editor_sync: Option<(String, &'static str)>,
    transfers: Vec<TransferProgress>,
    transfer_panel_open: bool,
    external_cancels: HashMap<u64, Arc<AtomicBool>>,
    copy_targets: Vec<FileSessionTarget>,
    copy_picker_open: bool,
    copy_dest_idx: usize,
    copy_dest_dir_input: Entity<InputState>,
    error: Option<String>,
    status: Option<String>,
    path_edit_open: bool,
    mkdir_open: bool,
    rename_target: Option<StorageEntry>,
    armed_delete_path: Option<String>,
    armed_batch_delete: bool,
    active_prompt: Option<SshPrompt>,
    prompt_needs_reset: bool,
    focus_handle: FocusHandle,
    path_input: Entity<InputState>,
    filter_input: Entity<InputState>,
    mkdir_input: Entity<InputState>,
    rename_input: Entity<InputState>,
    prompt_input: Entity<InputState>,
}

impl EventEmitter<FileManagerEvent> for FileManagerView {}

impl Focusable for FileManagerView {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl FileManagerView {
    pub fn new(
        mut target: FileSessionTarget,
        mode: FileManagerMode,
        reusable_ssh: Option<SshControl>,
        initial_path: Option<String>,
        settings: AppSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        if let (Some(override_dir), FileSessionTarget::Local { initial_dir, .. }) =
            (initial_path.as_ref(), &mut target)
        {
            if !override_dir.trim().is_empty() {
                *initial_dir = PathBuf::from(override_dir);
            }
        }

        let supported = target_supported(&target);
        let default_path = default_display_path(&target);
        let current_path = initial_path
            .as_ref()
            .filter(|p| !p.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| default_path.clone());
        let show_hidden = target.protocol() != FileProtocol::Local;

        let path_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr("输入目录路径后回车…", "Enter path and press Enter…"))
        });
        let filter_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("筛选文件名…", "Filter files…"))
        });
        let mkdir_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("新目录名称…", "New folder name…"))
        });
        let rename_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("输入新名称…", "New name…"))
        });
        let prompt_input = cx.new(|cx| InputState::new(window, cx));
        let copy_dest_dir_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("目标目录路径…", "Destination directory…"))
        });
        let editor_state = new_code_editor_state(
            CodeEditorOptions::json(settings.show_line_numbers)
                .language("text")
                .soft_wrap(false)
                .placeholder(tr("文件内容…", "File contents…")),
            window,
            cx,
        );

        cx.subscribe_in(&editor_state, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) && this.editing_path.is_some() {
                this.edit_dirty = true;
                cx.notify();
            }
        })
        .detach();

        cx.subscribe_in(&path_input, window, |this, input, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                let raw = input.read(cx).value().trim().to_owned();
                this.path_edit_open = false;
                this.focus_handle.focus(window, cx);
                if !raw.is_empty() {
                    this.navigate_to(&raw, cx);
                } else {
                    cx.notify();
                }
            }
        })
        .detach();

        cx.subscribe(&filter_input, |this, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.filter_query = input.read(cx).value().to_string();
                cx.notify();
            }
        })
        .detach();

        cx.subscribe_in(&mkdir_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.submit_mkdir(cx);
                this.focus_handle.focus(window, cx);
            }
        })
        .detach();

        cx.subscribe_in(&rename_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.submit_rename(cx);
                this.focus_handle.focus(window, cx);
            }
        })
        .detach();

        cx.subscribe_in(&prompt_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.submit_prompt(cx);
                this.focus_handle.focus(window, cx);
            }
        })
        .detach();

        let mut view = Self {
            mode,
            target,
            supported,
            shared_ssh: false,
            settings,
            session: None,
            session_gen: 0,
            connected: false,
            connecting: false,
            loading: false,
            loading_more: false,
            initial_path: default_path,
            pending_initial_path: initial_path,
            current_path,
            history_back: Vec::new(),
            history_forward: Vec::new(),
            entries: Vec::new(),
            next_cursor: None,
            filter_query: String::new(),
            show_hidden,
            sort_field: FileSortField::Name,
            sort_asc: true,
            selected_path: None,
            selected_paths: BTreeSet::new(),
            selection_anchor: None,
            preview: None,
            preview_open: true,
            preview_width: 340.0,
            preview_resizing: None,
            pretty_json: true,
            s3_metadata: None,
            presign_ttl_secs: 3600,
            presigned_url: None,
            editor_state,
            editing_path: None,
            edit_dirty: false,
            edit_saving: false,
            pending_edit_open: false,
            pending_editor_sync: None,
            transfers: Vec::new(),
            transfer_panel_open: false,
            external_cancels: HashMap::new(),
            copy_targets: Vec::new(),
            copy_picker_open: false,
            copy_dest_idx: 0,
            copy_dest_dir_input,
            error: None,
            status: None,
            path_edit_open: false,
            mkdir_open: false,
            rename_target: None,
            armed_delete_path: None,
            armed_batch_delete: false,
            active_prompt: None,
            prompt_needs_reset: true,
            focus_handle: cx.focus_handle(),
            path_input,
            filter_input,
            mkdir_input,
            rename_input,
            prompt_input,
        };

        if mode == FileManagerMode::Full && view.supported {
            view.start_session(reusable_ssh, cx);
        }

        view
    }

    pub fn target(&self) -> &FileSessionTarget {
        &self.target
    }

    pub fn protocol(&self) -> FileProtocol {
        self.target.protocol()
    }

    pub fn current_path(&self) -> &str {
        &self.current_path
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn shared_ssh(&self) -> bool {
        self.shared_ssh
    }

    pub fn connected(&self) -> bool {
        self.connected
    }

    pub fn read_only(&self) -> bool {
        self.target.read_only()
    }

    pub fn set_copy_targets(&mut self, targets: Vec<FileSessionTarget>) {
        self.copy_targets = targets;
        let writable_len = self.writable_copy_targets().len();
        if self.copy_dest_idx >= writable_len {
            self.copy_dest_idx = 0;
        }
    }

    pub fn target_matches_id(&self, protocol: FileProtocol, target_id: &str) -> bool {
        self.target.protocol() == protocol && self.target.target_id() == target_id
    }

    pub fn register_external_cancel(&mut self, transfer_id: u64, cancel: Arc<AtomicBool>) {
        self.external_cancels.insert(transfer_id, cancel);
    }

    pub fn push_transfer_progress(&mut self, prog: TransferProgress, cx: &mut Context<Self>) {
        let was_new = !self.transfers.iter().any(|t| t.id == prog.id);
        let is_running = matches!(prog.state, TransferState::Running | TransferState::Queued);
        if prog.is_terminal() {
            self.external_cancels.remove(&prog.id);
        }
        upsert_transfer_progress(&mut self.transfers, prog);
        if was_new && is_running {
            self.transfer_panel_open = true;
        }
        cx.notify();
    }

    fn writable_copy_targets(&self) -> Vec<FileSessionTarget> {
        let mut out: Vec<FileSessionTarget> = self
            .copy_targets
            .iter()
            .filter(|t| !t.read_only())
            .filter(|t| {
                !(t.protocol() == self.target.protocol() && t.target_id() == self.target.target_id())
            })
            .cloned()
            .collect();
        if out.is_empty() && !self.target.read_only() {
            out.push(self.target.clone());
        }
        out
    }

    pub fn apply_settings(&mut self, settings: AppSettings, cx: &mut Context<Self>) {
        self.settings = settings;
        cx.notify();
    }

    pub fn ensure_connected(&mut self, reusable_ssh: Option<SshControl>, cx: &mut Context<Self>) {
        if self.connected || self.connecting || !self.supported {
            return;
        }
        self.start_session(reusable_ssh, cx);
    }

    pub fn switch_target(
        &mut self,
        mut target: FileSessionTarget,
        reusable_ssh: Option<SshControl>,
        initial_path: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.close_session();
        if let (Some(override_dir), FileSessionTarget::Local { initial_dir, .. }) =
            (initial_path.as_ref(), &mut target)
        {
            if !override_dir.trim().is_empty() {
                *initial_dir = PathBuf::from(override_dir);
            }
        }
        self.supported = target_supported(&target);
        let default_path = default_display_path(&target);
        self.show_hidden = target.protocol() != FileProtocol::Local;
        self.target = target;
        self.shared_ssh = false;
        self.connected = false;
        self.connecting = false;
        self.loading = false;
        self.loading_more = false;
        self.initial_path = default_path.clone();
        self.pending_initial_path = initial_path.clone();
        self.current_path = initial_path
            .filter(|p| !p.trim().is_empty())
            .unwrap_or(default_path);
        self.history_back.clear();
        self.history_forward.clear();
        self.entries.clear();
        self.next_cursor = None;
        self.filter_query.clear();
        self.selected_path = None;
        self.selected_paths.clear();
        self.selection_anchor = None;
        self.preview = None;
        self.preview_resizing = None;
        self.s3_metadata = None;
        self.presigned_url = None;
        self.editing_path = None;
        self.edit_dirty = false;
        self.edit_saving = false;
        self.pending_edit_open = false;
        self.pending_editor_sync = None;
        self.copy_picker_open = false;
        self.error = None;
        self.status = None;
        self.path_edit_open = false;
        self.mkdir_open = false;
        self.rename_target = None;
        self.armed_delete_path = None;
        self.armed_batch_delete = false;
        self.active_prompt = None;
        self.prompt_needs_reset = true;

        cx.emit(FileManagerEvent::TitleChanged(self.target.title()));
        if self.supported {
            self.start_session(reusable_ssh, cx);
        } else {
            cx.notify();
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.supported {
            return;
        }
        if let Some(session) = &self.session {
            self.loading = true;
            self.error = None;
            session.list_dir(&self.current_path);
            cx.notify();
        } else {
            self.ensure_connected(None, cx);
        }
    }

    pub fn close_session(&mut self) {
        self.session_gen = self.session_gen.wrapping_add(1);
        if let Some(prompt) = self.active_prompt.take() {
            prompt.respond(None);
        }
        if let Some(session) = self.session.take() {
            session.close();
        }
        self.connected = false;
        self.connecting = false;
        self.loading = false;
    }

    fn any_child_input_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        if self.editor_state.focus_handle(cx).is_focused(window) {
            return true;
        }
        [
            &self.path_input,
            &self.filter_input,
            &self.mkdir_input,
            &self.rename_input,
            &self.prompt_input,
            &self.copy_dest_dir_input,
        ]
        .into_iter()
        .any(|inp| inp.focus_handle(cx).is_focused(window))
    }

    fn start_session(&mut self, reusable_ssh: Option<SshControl>, cx: &mut Context<Self>) {
        self.session_gen = self.session_gen.wrapping_add(1);
        let gen = self.session_gen;
        self.connecting = true;
        self.loading = true;
        self.error = None;
        self.status = Some(
            tr("正在连接文件会话...", "Connecting file session...").to_owned(),
        );

        let (client, rx) = FileSessionClient::connect(self.target.clone(), reusable_ssh);
        self.session = Some(client);

        cx.spawn(async move |this, cx| {
            while let Ok(ev) = rx.recv().await {
                let mut should_stop = false;
                let ok = this.update(cx, |view, cx| {
                    if view.session_gen != gen {
                        should_stop = true;
                        return;
                    }
                    view.handle_session_event(ev, cx);
                });
                if ok.is_err() || should_stop {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn handle_session_event(&mut self, ev: FileSessionEvent, cx: &mut Context<Self>) {
        match ev {
            FileSessionEvent::Connecting(msg) => {
                self.connecting = true;
                self.loading = true;
                self.status = Some(msg);
            }
            FileSessionEvent::Prompt(prompt) => {
                self.active_prompt = Some(prompt);
                self.prompt_needs_reset = true;
            }
            FileSessionEvent::Ready {
                path,
                entries,
                next_cursor,
                shared_ssh,
                ..
            } => {
                self.connected = true;
                self.connecting = false;
                self.loading_more = false;
                self.shared_ssh = shared_ssh;
                self.initial_path = path.clone();
                self.status = None;
                self.error = None;

                if let Some(override_path) = self
                    .pending_initial_path
                    .take()
                    .filter(|p| !p.trim().is_empty() && p != &path)
                {
                    self.current_path = override_path.clone();
                    self.loading = true;
                    if let Some(session) = &self.session {
                        session.list_dir(override_path);
                    }
                } else {
                    self.loading = false;
                    self.current_path = path;
                    self.entries = entries;
                    self.next_cursor = next_cursor;
                }
                cx.emit(FileManagerEvent::TitleChanged(self.target.title()));
            }
            FileSessionEvent::Listed {
                path,
                entries,
                next_cursor,
            } => {
                self.loading = false;
                self.loading_more = false;
                self.error = None;
                self.current_path = path;
                self.entries = entries;
                self.next_cursor = next_cursor;
                self.armed_delete_path = None;
                self.armed_batch_delete = false;
                self.selected_paths
                    .retain(|p| self.entries.iter().any(|e| &e.path == p));
                if let Some(sel) = &self.selected_path {
                    if !self.entries.iter().any(|e| &e.path == sel) {
                        self.selected_path = None;
                        self.preview = None;
                        self.editing_path = None;
                        self.edit_dirty = false;
                    }
                }
            }
            FileSessionEvent::PageAppended {
                path,
                entries,
                next_cursor,
            } => {
                if self.current_path == path {
                    self.loading = false;
                    self.loading_more = false;
                    for entry in entries {
                        if !self.entries.iter().any(|e| e.path == entry.path) {
                            self.entries.push(entry);
                        }
                    }
                    self.next_cursor = next_cursor;
                }
            }
            FileSessionEvent::PreviewReady {
                path,
                bytes,
                truncated,
            } => {
                let decoded = decode_preview_bytes(&bytes);
                let wants_edit =
                    self.pending_edit_open && self.selected_path.as_deref() == Some(path.as_str());
                if wants_edit {
                    self.pending_edit_open = false;
                }
                if let Some(preview) = self.preview.as_mut() {
                    if preview.entry.path == path {
                        preview.loading = false;
                        preview.truncated = truncated;
                        preview.error = None;
                        preview.body = Some(decoded.clone());
                        if wants_edit {
                            match &decoded {
                                PreviewBody::Text(raw) => {
                                    let lang = editor_language_for_name(&preview.entry.name);
                                    self.editing_path = Some(path.clone());
                                    self.edit_dirty = false;
                                    self.edit_saving = false;
                                    self.pending_editor_sync = Some((raw.clone(), lang));
                                    if truncated {
                                        self.status = Some(
                                            tr(
                                                "文件超过 512 KB 限制，暂不支持在线编辑（请下载后编辑）",
                                                "File exceeds 512 KB edit limit (download to edit)",
                                            )
                                            .to_owned(),
                                        );
                                        self.editing_path = None;
                                        self.pending_editor_sync = None;
                                    }
                                }
                                PreviewBody::Binary(_) => {
                                    self.status = Some(
                                        tr("二进制文件不支持文本编辑", "Binary file cannot be edited")
                                            .to_owned(),
                                    );
                                }
                            }
                        }
                    }
                }
            }
            FileSessionEvent::Saved { path, size } => {
                self.edit_saving = false;
                if self.editing_path.as_deref() == Some(path.as_str()) {
                    self.edit_dirty = false;
                    let saved_text = self.editor_state.read(cx).text().to_string();
                    if let Some(preview) = self.preview.as_mut() {
                        if preview.entry.path == path {
                            preview.body = Some(PreviewBody::Text(saved_text));
                            preview.entry.size = size;
                            preview.truncated = false;
                        }
                    }
                }
                self.status = Some(format!(
                    "{} ({})",
                    tr("已保存文件", "Saved file"),
                    format_bytes(size)
                ));
            }
            FileSessionEvent::MetadataReady { path, metadata } => {
                self.s3_metadata = Some((path, metadata));
            }
            FileSessionEvent::PresignedUrlReady {
                path,
                url,
                expires_secs,
            } => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(url.clone()));
                self.presigned_url = Some((path, url, expires_secs));
                self.status = Some(
                    tr("已生成预签名链接并复制到剪贴板", "Presigned URL copied to clipboard")
                        .to_owned(),
                );
            }
            FileSessionEvent::Transfer(prog) => {
                let was_new = !self.transfers.iter().any(|t| t.id == prog.id);
                let is_running =
                    matches!(prog.state, TransferState::Running | TransferState::Queued);
                upsert_transfer_progress(&mut self.transfers, prog);
                if was_new && is_running {
                    self.transfer_panel_open = true;
                }
            }
            FileSessionEvent::Status(msg) => {
                self.loading = false;
                self.status = Some(msg);
            }
            FileSessionEvent::Error(err) => {
                self.connecting = false;
                self.loading = false;
                self.loading_more = false;
                self.edit_saving = false;
                self.pending_edit_open = false;
                self.error = Some(err.clone());
                if let Some(preview) = self.preview.as_mut() {
                    if preview.loading {
                        preview.loading = false;
                        preview.error = Some(err);
                    }
                }
            }
            FileSessionEvent::Disconnected => {
                self.connected = false;
                self.connecting = false;
                self.loading = false;
                self.loading_more = false;
                self.status = Some(tr("文件会话已断开", "Session disconnected").to_owned());
            }
        }
        cx.notify();
    }

    fn navigate_to(&mut self, path: &str, cx: &mut Context<Self>) {
        self.navigate_to_internal(path, true, cx);
    }

    fn navigate_to_internal(&mut self, path: &str, record_history: bool, cx: &mut Context<Self>) {
        let Some(session) = &self.session else {
            return;
        };
        if record_history && !self.current_path.trim().is_empty() && path != self.current_path {
            self.history_back.push(self.current_path.clone());
            if self.history_back.len() > MAX_HISTORY_ENTRIES {
                let overflow = self.history_back.len() - MAX_HISTORY_ENTRIES;
                self.history_back.drain(0..overflow);
            }
            self.history_forward.clear();
        }
        self.loading = true;
        self.loading_more = false;
        self.error = None;
        self.armed_delete_path = None;
        self.armed_batch_delete = false;
        self.selected_path = None;
        self.selected_paths.clear();
        self.selection_anchor = None;
        self.preview = None;
        self.s3_metadata = None;
        self.presigned_url = None;
        self.editing_path = None;
        self.edit_dirty = false;
        self.edit_saving = false;
        self.pending_edit_open = false;
        self.pending_editor_sync = None;
        self.next_cursor = None;
        session.list_dir(path);
        cx.notify();
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        let Some(prev) = self.history_back.pop() else {
            return;
        };
        if !self.current_path.trim().is_empty() {
            self.history_forward.push(self.current_path.clone());
        }
        self.navigate_to_internal(&prev, false, cx);
    }

    fn go_forward(&mut self, cx: &mut Context<Self>) {
        let Some(next) = self.history_forward.pop() else {
            return;
        };
        if !self.current_path.trim().is_empty() {
            self.history_back.push(self.current_path.clone());
        }
        self.navigate_to_internal(&next, false, cx);
    }

    fn go_up(&mut self, cx: &mut Context<Self>) {
        if self.current_path == "/" || self.current_path.trim().is_empty() {
            return;
        }
        let parent = parent_storage_path(&self.current_path);
        self.navigate_to(&parent, cx);
    }

    fn go_home(&mut self, cx: &mut Context<Self>) {
        let target = self.initial_path.clone();
        self.navigate_to(&target, cx);
    }

    fn highlight_entry(&mut self, entry: &StorageEntry, cx: &mut Context<Self>) {
        self.selected_path = Some(entry.path.clone());
        self.editing_path = None;
        self.edit_dirty = false;
        self.edit_saving = false;
        self.pending_edit_open = false;
        self.pending_editor_sync = None;
        self.presigned_url = None;
        self.s3_metadata = None;

        if entry.is_dir {
            self.preview = None;
            cx.notify();
            return;
        }
        if self.mode == FileManagerMode::Full && self.preview_open {
            self.preview = Some(FilePreviewState {
                entry: entry.clone(),
                loading: true,
                truncated: false,
                body: None,
                error: None,
            });
            if let Some(session) = &self.session {
                session.read_preview(&entry.path, PREVIEW_MAX_BYTES);
                if self.protocol() == FileProtocol::S3 {
                    session.fetch_metadata(&entry.path);
                }
            }
        }
        cx.notify();
    }

    fn handle_row_click(
        &mut self,
        entry: &StorageEntry,
        mods: Modifiers,
        cx: &mut Context<Self>,
    ) {
        let toggle_mod = mods.platform || mods.control;
        if mods.shift {
            let visible = self.visible_entries();
            let paths: Vec<String> = visible.into_iter().map(|e| e.path).collect();
            let anchor = self
                .selection_anchor
                .as_deref()
                .or(self.selected_path.as_deref())
                .unwrap_or(&entry.path);
            let range = range_selection_paths(&paths, anchor, &entry.path);
            if !toggle_mod {
                self.selected_paths.clear();
            }
            for p in range {
                self.selected_paths.insert(p);
            }
            self.selected_path = Some(entry.path.clone());
            self.armed_batch_delete = false;
            cx.notify();
            return;
        }

        if toggle_mod {
            if self.selected_paths.contains(&entry.path) {
                self.selected_paths.remove(&entry.path);
                if self.selected_path.as_deref() == Some(entry.path.as_str()) {
                    self.selected_path = self.selected_paths.iter().next().cloned();
                }
            } else {
                self.selected_paths.insert(entry.path.clone());
                self.selected_path = Some(entry.path.clone());
                self.selection_anchor = Some(entry.path.clone());
            }
            self.armed_batch_delete = false;
            cx.notify();
            return;
        }

        if entry.is_dir {
            self.navigate_to(&entry.path, cx);
            return;
        }
        self.selected_paths.clear();
        self.selected_paths.insert(entry.path.clone());
        self.selection_anchor = Some(entry.path.clone());
        self.highlight_entry(entry, cx);
    }

    fn begin_edit_active_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only() || !self.connected {
            return;
        }
        let Some(preview) = self.preview.clone() else {
            return;
        };
        if preview.loading {
            return;
        }
        if preview.truncated {
            self.pending_edit_open = true;
            if let Some(p) = self.preview.as_mut() {
                p.loading = true;
            }
            if let Some(session) = &self.session {
                session.read_preview(&preview.entry.path, EDIT_MAX_BYTES);
            }
            cx.notify();
            return;
        }
        if let Some(PreviewBody::Text(raw)) = preview.body {
            let lang = editor_language_for_name(&preview.entry.name);
            self.editing_path = Some(preview.entry.path);
            self.edit_dirty = false;
            self.edit_saving = false;
            self.pending_editor_sync = None;
            self.editor_state.update(cx, |ed, cx| {
                ed.set_value(raw, window, cx);
                ed.set_highlighter(lang, cx);
            });
            self.editor_state.focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    fn save_active_edit(&mut self, cx: &mut Context<Self>) {
        if self.read_only() || self.edit_saving {
            return;
        }
        let Some(path) = self.editing_path.clone() else {
            return;
        };
        let Some(session) = &self.session else {
            return;
        };
        let text = self.editor_state.read(cx).text().to_string();
        self.edit_saving = true;
        self.error = None;
        session.write_file(path, text.into_bytes(), self.current_path.clone());
        cx.notify();
    }

    fn action_selected_entries(&self) -> Vec<StorageEntry> {
        if !self.selected_paths.is_empty() {
            let out: Vec<StorageEntry> = self
                .entries
                .iter()
                .filter(|e| self.selected_paths.contains(&e.path))
                .cloned()
                .collect();
            if !out.is_empty() {
                return out;
            }
        }
        self.selected_entry().cloned().into_iter().collect()
    }

    fn open_copy_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.connected || self.action_selected_entries().is_empty() {
            return;
        }
        let targets = self.writable_copy_targets();
        if targets.is_empty() {
            self.status = Some(
                tr("没有可写入的目标资源", "No writable destination resource available")
                    .to_owned(),
            );
            cx.notify();
            return;
        }
        if self.copy_dest_idx >= targets.len() {
            self.copy_dest_idx = 0;
        }
        let default_dir = default_display_path(&targets[self.copy_dest_idx]);
        self.copy_dest_dir_input
            .update(cx, |s, cx| s.set_value(default_dir, window, cx));
        self.copy_picker_open = true;
        self.mkdir_open = false;
        self.rename_target = None;
        cx.notify();
    }

    fn submit_copy_to_target(&mut self, cx: &mut Context<Self>) {
        let items: Vec<(String, bool)> = self
            .action_selected_entries()
            .into_iter()
            .map(|e| (e.path, e.is_dir))
            .collect();
        if items.is_empty() {
            self.copy_picker_open = false;
            cx.notify();
            return;
        }
        let targets = self.writable_copy_targets();
        let Some(dst_target) = targets.get(self.copy_dest_idx).cloned() else {
            self.copy_picker_open = false;
            cx.notify();
            return;
        };
        let raw_dir = self.copy_dest_dir_input.read(cx).value().trim().to_owned();
        let dst_dir = if raw_dir.is_empty() {
            default_display_path(&dst_target)
        } else {
            raw_dir
        };
        self.copy_picker_open = false;
        self.transfer_panel_open = true;
        cx.emit(FileManagerEvent::CopyToTarget {
            src_target: self.target.clone(),
            items,
            dst_target,
            dst_dir,
        });
        cx.notify();
    }

    fn start_batch_download(&mut self, cx: &mut Context<Self>) {
        if !self.connected {
            return;
        }
        let selected: Vec<(String, bool)> = self
            .action_selected_entries()
            .into_iter()
            .map(|e| (e.path, e.is_dir))
            .collect();
        if selected.is_empty() {
            return;
        }
        if selected.len() == 1 && !selected[0].1 {
            if let Some(entry) = self.action_selected_entries().into_iter().next() {
                self.start_download(&entry, cx);
                return;
            }
        }
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr("选择批量下载保存目录", "Select folder to save downloaded items").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picker.await else {
                return;
            };
            let Some(local_dir) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                if let Some(session) = &view.session {
                    view.status = Some(
                        tr("正在添加到下载队列…", "Queued batch download…").to_owned(),
                    );
                    view.transfer_panel_open = true;
                    session.download_many(selected, local_dir);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn batch_delete_or_arm(&mut self, cx: &mut Context<Self>) {
        if self.read_only() || !self.connected {
            return;
        }
        let items: Vec<(String, bool)> = self
            .action_selected_entries()
            .into_iter()
            .map(|e| (e.path, e.is_dir))
            .collect();
        if items.is_empty() {
            return;
        }
        if self.armed_batch_delete {
            self.armed_batch_delete = false;
            if let Some(session) = &self.session {
                self.loading = true;
                self.error = None;
                session.remove_many(items, self.current_path.clone());
            }
        } else {
            self.armed_batch_delete = true;
        }
        cx.notify();
    }

    fn cancel_transfer(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(flag) = self.external_cancels.get(&id) {
            flag.store(true, Ordering::Relaxed);
        }
        if let Some(session) = &self.session {
            session.cancel_transfer(id);
        }
        if let Some(item) = self.transfers.iter_mut().find(|t| t.id == id) {
            if !item.is_terminal() {
                item.state = TransferState::Cancelled;
            }
        }
        cx.notify();
    }

    fn trigger_presign(&mut self, path: &str) {
        if self.protocol() != FileProtocol::S3 {
            return;
        }
        if let Some(session) = &self.session {
            session.presign_url(path, self.presign_ttl_secs);
        }
    }

    fn load_more_entries(&mut self, cx: &mut Context<Self>) {
        if self.loading_more {
            return;
        }
        let Some(cursor) = self.next_cursor.clone() else {
            return;
        };
        if let Some(session) = &self.session {
            self.loading_more = true;
            session.load_more(&self.current_path, cursor);
            cx.notify();
        }
    }

    fn trigger_preview(&mut self, entry: &StorageEntry, cx: &mut Context<Self>) {
        if entry.is_dir {
            return;
        }
        self.preview_open = true;
        self.selected_path = Some(entry.path.clone());
        self.preview = Some(FilePreviewState {
            entry: entry.clone(),
            loading: true,
            truncated: false,
            body: None,
            error: None,
        });
        if let Some(session) = &self.session {
            session.read_preview(&entry.path, PREVIEW_MAX_BYTES);
        }
        cx.notify();
    }

    fn visible_entries(&self) -> Vec<StorageEntry> {
        sort_and_filter_entries(
            &self.entries,
            &self.filter_query,
            self.show_hidden,
            self.sort_field,
            self.sort_asc,
        )
    }

    fn selected_entry(&self) -> Option<&StorageEntry> {
        let sel = self.selected_path.as_deref()?;
        self.entries.iter().find(|e| e.path == sel)
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let cmd_or_ctrl = (ks.modifiers.platform || ks.modifiers.control)
            && !ks.modifiers.alt
            && !ks.modifiers.shift;

        if self.editing_path.is_some() && cmd_or_ctrl && ks.key.eq_ignore_ascii_case("s") {
            self.save_active_edit(cx);
            cx.stop_propagation();
            return;
        }

        if self.any_child_input_focused(window, cx) {
            if ks.key.as_str() == "escape" {
                self.path_edit_open = false;
                self.mkdir_open = false;
                self.rename_target = None;
                self.copy_picker_open = false;
                if let Some(p) = self.active_prompt.take() {
                    p.respond(None);
                }
                self.prompt_needs_reset = true;
                self.focus_handle.focus(window, cx);
                cx.stop_propagation();
                cx.notify();
            } else {
                cx.propagate();
            }
            return;
        }

        if cmd_or_ctrl && ks.key.eq_ignore_ascii_case("a") {
            let list = self.visible_entries();
            if !list.is_empty() {
                self.selected_paths = list.iter().map(|e| e.path.clone()).collect();
                self.selected_path = list.first().map(|e| e.path.clone());
                self.selection_anchor = self.selected_path.clone();
                self.armed_batch_delete = false;
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }

        if cmd_or_ctrl && ks.key.eq_ignore_ascii_case("l") {
            let cur = self.current_path.clone();
            self.path_edit_open = true;
            self.path_input.update(cx, |s, cx| s.set_value(cur, window, cx));
            self.path_input.focus_handle(cx).focus(window, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if cmd_or_ctrl
            && ks.key.eq_ignore_ascii_case("f")
            && self.mode == FileManagerMode::Full
        {
            self.filter_input.focus_handle(cx).focus(window, cx);
            cx.stop_propagation();
            return;
        }

        match ks.key.as_str() {
            "down" | "up" => {
                let list = self.visible_entries();
                if list.is_empty() {
                    return;
                }
                let next_idx = match self
                    .selected_path
                    .as_deref()
                    .and_then(|sel| list.iter().position(|e| e.path == sel))
                {
                    Some(cur) => {
                        if ks.key.as_str() == "down" {
                            (cur + 1).min(list.len() - 1)
                        } else {
                            cur.saturating_sub(1)
                        }
                    }
                    None => {
                        if ks.key.as_str() == "down" {
                            0
                        } else {
                            list.len() - 1
                        }
                    }
                };
                let entry = list[next_idx].clone();
                self.selected_paths.clear();
                self.selected_paths.insert(entry.path.clone());
                self.selection_anchor = Some(entry.path.clone());
                self.highlight_entry(&entry, cx);
                cx.stop_propagation();
            }
            "enter" => {
                if let Some(entry) = self.selected_entry().cloned() {
                    if entry.is_dir {
                        self.navigate_to(&entry.path, cx);
                    } else if self.mode == FileManagerMode::Full {
                        self.trigger_preview(&entry, cx);
                    }
                    cx.stop_propagation();
                }
            }
            "backspace" => {
                if !ks.modifiers.platform && !ks.modifiers.control && !ks.modifiers.alt {
                    self.go_up(cx);
                    cx.stop_propagation();
                }
            }
            "escape" => {
                let mut changed = false;
                if self.armed_delete_path.take().is_some() {
                    changed = true;
                }
                if self.armed_batch_delete {
                    self.armed_batch_delete = false;
                    changed = true;
                }
                if self.selected_paths.len() > 1 {
                    self.selected_paths.clear();
                    if let Some(sel) = &self.selected_path {
                        self.selected_paths.insert(sel.clone());
                    }
                    changed = true;
                }
                if self.mkdir_open {
                    self.mkdir_open = false;
                    changed = true;
                }
                if self.rename_target.take().is_some() {
                    changed = true;
                }
                if self.copy_picker_open {
                    self.copy_picker_open = false;
                    changed = true;
                }
                if self.path_edit_open {
                    self.path_edit_open = false;
                    changed = true;
                }
                if self.error.take().is_some() {
                    changed = true;
                }
                if changed {
                    cx.stop_propagation();
                    cx.notify();
                }
            }
            _ => {
                cx.propagate();
            }
        }
    }

    fn handle_external_drop(&mut self, dropped: &[PathBuf], cx: &mut Context<Self>) {
        if self.read_only() || !self.connected || dropped.is_empty() {
            return;
        }
        let items: Vec<PathBuf> = dropped
            .iter()
            .filter(|p| p.is_file() || p.is_dir())
            .cloned()
            .collect();
        if items.is_empty() {
            return;
        }
        let count = items.len();
        if let Some(session) = &self.session {
            self.status = Some(format!(
                "{} ({count})",
                tr("正在上传拖拽项目...", "Uploading dropped items...")
            ));
            self.transfer_panel_open = true;
            session.upload_files(items, self.current_path.clone());
            cx.notify();
        }
    }

    fn submit_mkdir(&mut self, cx: &mut Context<Self>) {
        if self.read_only() {
            return;
        }
        let name = self.mkdir_input.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return;
        }
        self.mkdir_open = false;
        let full = join_storage_path(&self.current_path, &name);
        if let Some(session) = &self.session {
            self.loading = true;
            self.error = None;
            session.mkdir(full, self.current_path.clone());
        }
        cx.notify();
    }

    fn begin_rename(&mut self, entry: StorageEntry, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only() {
            return;
        }
        let current_name = entry.name.clone();
        self.mkdir_open = false;
        self.rename_target = Some(entry);
        self.rename_input
            .update(cx, |s, cx| s.set_value(current_name, window, cx));
        self.rename_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn submit_rename(&mut self, cx: &mut Context<Self>) {
        if self.read_only() {
            return;
        }
        let Some(entry) = self.rename_target.clone() else {
            return;
        };
        let new_name = self.rename_input.read(cx).value().trim().to_owned();
        if new_name.is_empty() || new_name == entry.name {
            self.rename_target = None;
            cx.notify();
            return;
        }
        let parent = parent_storage_path(&entry.path);
        let to = join_storage_path(&parent, &new_name);
        self.rename_target = None;
        if let Some(session) = &self.session {
            self.loading = true;
            self.error = None;
            session.rename(entry.path, to, self.current_path.clone());
        }
        cx.notify();
    }

    fn start_upload(&mut self, cx: &mut Context<Self>) {
        if self.read_only() || !self.connected {
            return;
        }
        let target_dir = self.current_path.clone();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some(
                tr(
                    "选择要上传的本地文件或文件夹",
                    "Select local files or folders to upload",
                )
                .into(),
            ),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picker.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let _ = this.update(cx, |view, cx| {
                if let Some(session) = &view.session {
                    view.status = Some(tr("正在上传文件...", "Uploading files...").to_owned());
                    view.transfer_panel_open = true;
                    session.upload_files(paths, target_dir);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn start_download(&mut self, entry: &StorageEntry, cx: &mut Context<Self>) {
        if entry.is_dir || !self.connected {
            return;
        }
        let remote_path = entry.path.clone();
        let start_dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let picker = cx.prompt_for_new_path(&start_dir, Some(&entry.name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(dest))) = picker.await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                if let Some(session) = &view.session {
                    view.status = Some(tr("正在下载文件...", "Downloading file...").to_owned());
                    view.loading = true;
                    session.download(remote_path, dest);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn delete_or_arm(&mut self, entry: &StorageEntry, cx: &mut Context<Self>) {
        if self.read_only() {
            return;
        }
        if self.armed_delete_path.as_deref() == Some(entry.path.as_str()) {
            self.armed_delete_path = None;
            if let Some(session) = &self.session {
                self.loading = true;
                self.error = None;
                session.remove(&entry.path, entry.is_dir, self.current_path.clone());
            }
        } else {
            self.armed_delete_path = Some(entry.path.clone());
        }
        cx.notify();
    }

    fn submit_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.active_prompt.take() else {
            return;
        };
        let is_host_key = matches!(prompt.kind, SshPromptKind::HostKey { .. });
        let val = if is_host_key {
            "yes".to_owned()
        } else {
            self.prompt_input.read(cx).value().to_string()
        };
        prompt.respond(Some(val));
        self.prompt_needs_reset = true;
        cx.notify();
    }

    fn toggle_sort(&mut self, field: FileSortField, cx: &mut Context<Self>) {
        if self.sort_field == field {
            self.sort_asc = !self.sort_asc;
        } else {
            self.sort_field = field;
            self.sort_asc = true;
        }
        cx.notify();
    }

    fn protocol_colors(proto: FileProtocol, t: &VeloTheme) -> (Hsla, Hsla) {
        match proto {
            FileProtocol::Local => (t.green, t.green_soft),
            FileProtocol::Sftp => (t.cyan, with_alpha(t.cyan, 0.14)),
            FileProtocol::S3 => (t.amber, t.amber_soft),
        }
    }

    fn render_prompt_banner(
        &mut self,
        t: &VeloTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let prompt = self.active_prompt.as_ref()?;
        let is_host_key = matches!(prompt.kind, SshPromptKind::HostKey { .. });
        if self.prompt_needs_reset {
            self.prompt_needs_reset = false;
            self.prompt_input.update(cx, |s, cx| {
                s.set_value("", window, cx);
                s.set_masked(!is_host_key, window, cx);
            });
            self.prompt_input.focus_handle(cx).focus(window, cx);
        }
        let prompt_msg = match &prompt.kind {
            SshPromptKind::HostKey {
                host,
                port,
                fingerprint,
                ..
            } => format!("Trust host {host}:{port} ({fingerprint})?"),
            SshPromptKind::Password { username, endpoint } => {
                format!("Password for {username}@{endpoint}")
            }
            SshPromptKind::KeyPassphrase { key_path, .. } => {
                format!("Passphrase for {key_path}")
            }
            SshPromptKind::KeyboardInteractive { prompt, .. } => prompt.clone(),
            SshPromptKind::RelayPassword { command, .. } => {
                format!("Relay password: {command}")
            }
        };

        Some(
            div()
                .px(px(10.0))
                .py(px(6.0))
                .bg(with_alpha(t.amber, 0.14))
                .border_b_1()
                .border_color(t.border)
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(t.fs_xs())
                        .text_color(t.text_1)
                        .child(prompt_msg),
                )
                .when(!is_host_key, |row| {
                    row.child(
                        div()
                            .w(px(180.0))
                            .rounded(px(5.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border_strong)
                            .px(px(6.0))
                            .child(
                                Input::new(&self.prompt_input)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h(px(22.0))
                                    .text_size(t.fs_xs()),
                            ),
                    )
                })
                .child(
                    small_action_btn("fm-prompt-cancel", tr("取消", "Cancel"), t).on_click(
                        cx.listener(|this, _, _, cx| {
                            if let Some(p) = this.active_prompt.take() {
                                p.respond(None);
                            }
                            this.prompt_needs_reset = true;
                            cx.notify();
                        }),
                    ),
                )
                .child(
                    small_action_btn("fm-prompt-ok", tr("确认", "Confirm"), t).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.submit_prompt(cx);
                        }),
                    ),
                )
                .into_any_element(),
        )
    }

    fn render_toolbar(
        &mut self,
        t: &VeloTheme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let proto = self.protocol();
        let (proto_fg, proto_bg) = Self::protocol_colors(proto, t);
        let read_only = self.read_only();
        let is_compact = self.mode == FileManagerMode::CompactDrawer;
        let can_back = !self.history_back.is_empty();
        let can_forward = !self.history_forward.is_empty();
        let can_up = self.current_path != "/" && !self.current_path.trim().is_empty();
        let crumbs = build_breadcrumbs(&self.current_path);
        let crumb_len = crumbs.len();
        let hidden_count = self.entries.iter().filter(|e| e.name.starts_with('.')).count();

        let nav_cluster = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(3.0))
            .child(
                icon_action_btn(
                    "fm-back-btn",
                    "arrow-left",
                    12.0,
                    if can_back { t.text_1 } else { t.text_3 },
                    tr("后退", "Back"),
                    false,
                    t,
                )
                .when(!can_back, |b| b.opacity(0.45))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.focus_handle.focus(window, cx);
                    this.go_back(cx);
                })),
            )
            .child(
                icon_action_btn(
                    "fm-fwd-btn",
                    "arrow-right",
                    12.0,
                    if can_forward { t.text_1 } else { t.text_3 },
                    tr("前进", "Forward"),
                    false,
                    t,
                )
                .when(!can_forward, |b| b.opacity(0.45))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.focus_handle.focus(window, cx);
                    this.go_forward(cx);
                })),
            )
            .child(
                icon_action_btn(
                    "fm-up-btn",
                    "chevron-up",
                    12.0,
                    if can_up { t.text_1 } else { t.text_3 },
                    tr("上一级目录 (Backspace)", "Up Directory (Backspace)"),
                    false,
                    t,
                )
                .when(!can_up, |b| b.opacity(0.45))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.focus_handle.focus(window, cx);
                    this.go_up(cx);
                })),
            )
            .child(
                icon_action_btn(
                    "fm-home-btn",
                    "home",
                    12.0,
                    t.text_2,
                    tr("回到初始目录", "Home Directory"),
                    false,
                    t,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.focus_handle.focus(window, cx);
                    this.go_home(cx);
                })),
            );

        div()
            .px(px(10.0))
            .py(px(6.0))
            .bg(t.surface_1)
            .border_b_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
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
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(hgi(proto.icon_name(), 13.0, proto_fg))
                            .child(badge_pill(proto.short_badge(), proto_bg, proto_fg, t)),
                    )
                    .child(nav_cluster)
                    .child(if self.path_edit_open {
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .rounded(px(6.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.accent)
                                    .px(px(8.0))
                                    .child(
                                        Input::new(&self.path_input)
                                            .appearance(false)
                                            .px_0()
                                            .py_0()
                                            .h(px(24.0))
                                            .text_size(t.fs_xs()),
                                    ),
                            )
                            .child(
                                small_action_btn("fm-path-cancel", tr("取消", "Cancel"), t)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.path_edit_open = false;
                                        this.focus_handle.focus(window, cx);
                                        cx.notify();
                                    })),
                            )
                            .into_any_element()
                    } else {
                        let edit_path_val = self.current_path.clone();
                        let edit_path_box = self.current_path.clone();
                        div()
                            .id("fm-breadcrumbs")
                            .flex_1()
                            .min_w_0()
                            .h(px(26.0))
                            .px(px(6.0))
                            .rounded(px(6.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .hover(|s| s.border_color(t.border_strong))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.path_edit_open = true;
                                let cur = edit_path_box.clone();
                                this.path_input
                                    .update(cx, |s, cx| s.set_value(cur, window, cx));
                                this.path_input.focus_handle(cx).focus(window, cx);
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .children(crumbs.into_iter().enumerate().map(|(i, (label, path))| {
                                        let nav = path.clone();
                                        let is_last = i + 1 == crumb_len;
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(2.0))
                                            .when(i > 0, |row| {
                                                row.child(hgi("arrow-right", 10.0, t.text_3))
                                            })
                                            .child(
                                                div()
                                                    .id(("fm-crumb", i))
                                                    .px(px(5.0))
                                                    .py(px(1.5))
                                                    .rounded(px(4.0))
                                                    .cursor_pointer()
                                                    .text_size(t.fs_xs())
                                                    .font_weight(if is_last {
                                                        gpui::FontWeight::SEMIBOLD
                                                    } else {
                                                        gpui::FontWeight::NORMAL
                                                    })
                                                    .text_color(if is_last {
                                                        t.text_1
                                                    } else {
                                                        t.text_2
                                                    })
                                                    .hover(|s| {
                                                        s.bg(t.surface_2).text_color(t.accent)
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            this.focus_handle.focus(window, cx);
                                                            this.navigate_to(&nav, cx);
                                                        },
                                                    ))
                                                    .child(if i == 0 {
                                                        SharedString::from("/")
                                                    } else {
                                                        SharedString::from(label)
                                                    }),
                                            )
                                    })),
                            )
                            .child(
                                div()
                                    .id("fm-edit-path")
                                    .w(px(20.0))
                                    .h(px(20.0))
                                    .rounded(px(4.0))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.path_edit_open = true;
                                        let cur = edit_path_val.clone();
                                        this.path_input
                                            .update(cx, |s, cx| s.set_value(cur, window, cx));
                                        this.path_input.focus_handle(cx).focus(window, cx);
                                        cx.notify();
                                    }))
                                    .child(hgi("edit", 10.5, t.text_3)),
                            )
                            .into_any_element()
                    })
                    .when(self.shared_ssh, |row| {
                        row.child(badge_pill(
                            tr("复用 SSH", "Shared SSH"),
                            t.green_soft,
                            t.green,
                            t,
                        ))
                    })
                    .when(read_only, |row| {
                        row.child(badge_pill(tr("只读", "Read-only"), t.amber_soft, t.amber, t))
                    }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .when(!is_compact, |row| {
                        row.child(
                            div()
                                .w(px(164.0))
                                .h(px(26.0))
                                .px(px(7.0))
                                .rounded(px(6.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(hgi("search", 11.5, t.text_3))
                                .child(
                                    div().flex_1().min_w_0().child(
                                        Input::new(&self.filter_input)
                                            .appearance(false)
                                            .px_0()
                                            .py_0()
                                            .h(px(22.0))
                                            .text_size(t.fs_xs()),
                                    ),
                                )
                                .when(!self.filter_query.is_empty(), |box_d| {
                                    box_d.child(
                                        div()
                                            .id("fm-filter-clear")
                                            .w(px(16.0))
                                            .h(px(16.0))
                                            .rounded(px(4.0))
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.surface_2))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.filter_query.clear();
                                                this.filter_input.update(cx, |s, cx| {
                                                    s.set_value("", window, cx);
                                                });
                                                cx.notify();
                                            }))
                                            .child(hgi("cancel", 10.0, t.text_3)),
                                    )
                                }),
                        )
                    })
                    .child({
                        let hidden_label = if !self.show_hidden && hidden_count > 0 {
                            format!(".files ({hidden_count})")
                        } else {
                            ".files".to_owned()
                        };
                        toggle_chip("fm-hidden-toggle", hidden_label, self.show_hidden, t)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_hidden = !this.show_hidden;
                                cx.notify();
                            }))
                    })
                    .when(!read_only && self.connected, |row| {
                        row.child(
                            icon_action_btn(
                                "fm-upload",
                                "upload",
                                12.5,
                                t.text_2,
                                tr("上传文件（支持拖拽）", "Upload Files (or Drag & Drop)"),
                                false,
                                t,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.start_upload(cx))),
                        )
                        .child(
                            icon_action_btn(
                                "fm-mkdir",
                                "folder-plus",
                                12.5,
                                t.amber,
                                tr("新建目录", "New Folder"),
                                self.mkdir_open,
                                t,
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.rename_target = None;
                                this.mkdir_open = !this.mkdir_open;
                                if this.mkdir_open {
                                    this.mkdir_input
                                        .update(cx, |s, cx| s.set_value("", window, cx));
                                    this.mkdir_input.focus_handle(cx).focus(window, cx);
                                }
                                cx.notify();
                            })),
                        )
                    })
                    .child(
                        icon_action_btn(
                            "fm-refresh",
                            "refresh",
                            12.0,
                            t.text_2,
                            tr("刷新 (⌘R)", "Refresh (⌘R)"),
                            false,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    )
                    .when(!self.transfers.is_empty() || !is_compact, |row| {
                        let active_xfers = self
                            .transfers
                            .iter()
                            .filter(|x| matches!(x.state, TransferState::Running | TransferState::Queued))
                            .count();
                        let xfer_label = if active_xfers > 0 {
                            format!("{} {active_xfers}", tr("传输中", "Transfers"))
                        } else if !self.transfers.is_empty() {
                            format!("{} ({})", tr("传输", "Transfers"), self.transfers.len())
                        } else {
                            tr("传输", "Transfers").to_owned()
                        };
                        row.child(
                            toggle_chip(
                                "fm-toggle-transfers",
                                xfer_label,
                                self.transfer_panel_open,
                                t,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.transfer_panel_open = !this.transfer_panel_open;
                                cx.notify();
                            })),
                        )
                    })
                    .when(!is_compact, |row| {
                        row.child(
                            icon_action_btn(
                                "fm-toggle-preview",
                                "sidebar-right",
                                12.5,
                                if self.preview_open { t.accent } else { t.text_2 },
                                tr("切换右侧预览面板", "Toggle Inspector & Preview Pane"),
                                self.preview_open,
                                t,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.preview_open = !this.preview_open;
                                cx.notify();
                            })),
                        )
                    })
                    .when(is_compact, |row| {
                        let target = self.target.clone();
                        let current_path = self.current_path.clone();
                        row.child(
                            div()
                                .id("fm-popout-btn")
                                .h(px(26.0))
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .bg(t.accent_soft)
                                .border_1()
                                .border_color(with_alpha(t.accent, 0.3))
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .cursor_pointer()
                                .text_size(t.fs_xs())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(t.accent)
                                .hover(|s| s.border_color(t.accent))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(FileManagerEvent::PopOutTab {
                                        target: target.clone(),
                                        current_path: current_path.clone(),
                                    });
                                }))
                                .child(hgi("new-window", 11.0, t.accent))
                                .child(tr("在文件管理中打开", "Open Tab")),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_inline_bars(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .when(self.mkdir_open, |d| {
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .border_b_1()
                        .border_color(t.border)
                        .bg(t.surface_1)
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(hgi("folder-plus", 13.0, t.amber))
                        .child(
                            div()
                                .flex_1()
                                .rounded(px(6.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border_strong)
                                .px(px(8.0))
                                .child(
                                    Input::new(&self.mkdir_input)
                                        .appearance(false)
                                        .px_0()
                                        .py_0()
                                        .h(px(24.0))
                                        .text_size(t.fs_sm()),
                                ),
                        )
                        .child(
                            small_action_btn("fm-mkdir-go", tr("创建", "Create"), t)
                                .on_click(cx.listener(|this, _, _, cx| this.submit_mkdir(cx))),
                        )
                        .child(
                            small_action_btn("fm-mkdir-cancel", tr("取消", "Cancel"), t)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.mkdir_open = false;
                                    this.focus_handle.focus(window, cx);
                                    cx.notify();
                                })),
                        ),
                )
            })
            .when_some(self.rename_target.as_ref(), |d, entry| {
                let orig = entry.name.clone();
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .border_b_1()
                        .border_color(t.border)
                        .bg(t.surface_1)
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(hgi("edit", 13.0, t.accent))
                        .child(
                            div()
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child(format!("{orig} →")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .rounded(px(6.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border_strong)
                                .px(px(8.0))
                                .child(
                                    Input::new(&self.rename_input)
                                        .appearance(false)
                                        .px_0()
                                        .py_0()
                                        .h(px(24.0))
                                        .text_size(t.fs_sm()),
                                ),
                        )
                        .child(
                            small_action_btn("fm-rename-go", tr("重命名", "Rename"), t)
                                .on_click(cx.listener(|this, _, _, cx| this.submit_rename(cx))),
                        )
                        .child(
                            small_action_btn("fm-rename-cancel", tr("取消", "Cancel"), t)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.rename_target = None;
                                    this.focus_handle.focus(window, cx);
                                    cx.notify();
                                })),
                        ),
                )
            })
            .when(self.selected_paths.len() > 1, |d| {
                let count = self.selected_paths.len();
                let read_only = self.read_only();
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(5.0))
                        .border_b_1()
                        .border_color(t.border)
                        .bg(with_alpha(t.accent, 0.08))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(badge_pill(
                                    format!("{} {count} {}", tr("已选", "Selected"), tr("项", "items")),
                                    t.accent_soft,
                                    t.accent,
                                    t,
                                ))
                                .child(
                                    div()
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child(tr("⌘A 全选 · Esc 清除", "⌘A all · Esc clear")),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    small_action_btn("fm-batch-dl", tr("批量下载", "Download"), t)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.start_batch_download(cx);
                                        })),
                                )
                                .when(!self.writable_copy_targets().is_empty(), |row| {
                                    row.child(
                                        small_action_btn(
                                            "fm-batch-copy",
                                            tr("复制到…", "Copy To…"),
                                            t,
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_copy_picker(window, cx);
                                        })),
                                    )
                                })
                                .when(!read_only, |row| {
                                    row.child(
                                        div()
                                            .id("fm-batch-del")
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(px(5.0))
                                            .cursor_pointer()
                                            .text_size(t.fs_xs())
                                            .bg(if self.armed_batch_delete {
                                                t.red_soft
                                            } else {
                                                t.panel_bg
                                            })
                                            .border_1()
                                            .border_color(if self.armed_batch_delete {
                                                t.red
                                            } else {
                                                t.border
                                            })
                                            .text_color(if self.armed_batch_delete {
                                                t.red
                                            } else {
                                                t.text_2
                                            })
                                            .hover(|s| s.bg(t.red_soft).text_color(t.red))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.batch_delete_or_arm(cx);
                                            }))
                                            .child(if self.armed_batch_delete {
                                                tr("确认批量删除", "Confirm Delete")
                                            } else {
                                                tr("批量删除", "Delete")
                                            }),
                                    )
                                })
                                .child(
                                    small_action_btn("fm-batch-clear", tr("清除", "Clear"), t)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.selected_paths.clear();
                                            this.armed_batch_delete = false;
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
            })
            .when(self.copy_picker_open, |d| {
                let targets = self.writable_copy_targets();
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .border_b_1()
                        .border_color(t.border)
                        .bg(t.surface_1)
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(hgi("link-up", 13.0, t.cyan))
                        .child(
                            div()
                                .text_size(t.fs_xs())
                                .text_color(t.text_2)
                                .child(tr("复制到目标:", "Copy to:")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(4.0))
                                .children(targets.iter().enumerate().map(|(ti, tgt)| {
                                    let active = ti == self.copy_dest_idx;
                                    let next_dir = default_display_path(tgt);
                                    div()
                                        .id(("fm-copy-tgt", ti))
                                        .px(px(7.0))
                                        .py(px(2.5))
                                        .rounded(px(5.0))
                                        .border_1()
                                        .border_color(if active { t.accent } else { t.border })
                                        .bg(if active { t.accent_soft } else { t.panel_bg })
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .text_size(t.fs_xs())
                                        .text_color(if active { t.accent } else { t.text_2 })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.copy_dest_idx = ti;
                                            let dir = next_dir.clone();
                                            this.copy_dest_dir_input
                                                .update(cx, |s, cx| s.set_value(dir, window, cx));
                                            cx.notify();
                                        }))
                                        .child(tgt.protocol().short_badge())
                                        .child(tgt.title())
                                })),
                        )
                        .child(
                            div()
                                .w(px(170.0))
                                .rounded(px(6.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border_strong)
                                .px(px(8.0))
                                .child(
                                    Input::new(&self.copy_dest_dir_input)
                                        .appearance(false)
                                        .px_0()
                                        .py_0()
                                        .h(px(24.0))
                                        .text_size(t.fs_xs()),
                                ),
                        )
                        .child(
                            small_action_btn("fm-copy-go", tr("开始复制", "Copy"), t).on_click(
                                cx.listener(|this, _, _, cx| this.submit_copy_to_target(cx)),
                            ),
                        )
                        .child(
                            small_action_btn("fm-copy-cancel", tr("取消", "Cancel"), t).on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.copy_picker_open = false;
                                    this.focus_handle.focus(window, cx);
                                    cx.notify();
                                }),
                            ),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_file_table(
        &self,
        entries: &[StorageEntry],
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let proto = self.protocol();
        let show_perms = proto.supports_permissions();
        let show_etag = proto.supports_etag();
        let read_only = self.read_only();
        let is_full = self.mode == FileManagerMode::Full;
        let mono_font = cx.theme().mono_font_family.clone();
        let can_drop = !read_only && self.connected;
        let drop_accent = t.accent;
        let drop_bg = with_alpha(t.accent, 0.08);
        let has_hidden_only =
            entries.is_empty() && !self.entries.is_empty() && !self.show_hidden && self.filter_query.trim().is_empty();

        let sort_indicator = |field: FileSortField| -> &'static str {
            if self.sort_field == field {
                if self.sort_asc { " ↑" } else { " ↓" }
            } else {
                ""
            }
        };

        let table_header = div()
            .h(px(28.0))
            .px(px(12.0))
            .border_b_1()
            .border_color(t.border)
            .bg(t.surface_1)
            .flex()
            .items_center()
            .gap(px(8.0))
            .text_size(t.fs_xs())
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(t.text_3)
            .child(
                div()
                    .id("fm-sort-name")
                    .flex_1()
                    .min_w_0()
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.text_1))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_sort(FileSortField::Name, cx);
                    }))
                    .child(format!(
                        "{}{}",
                        tr("名称", "Name"),
                        sort_indicator(FileSortField::Name)
                    )),
            )
            .child(
                div()
                    .id("fm-sort-size")
                    .w(px(78.0))
                    .flex_shrink_0()
                    .text_right()
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.text_1))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_sort(FileSortField::Size, cx);
                    }))
                    .child(format!(
                        "{}{}",
                        tr("大小", "Size"),
                        sort_indicator(FileSortField::Size)
                    )),
            )
            .when(is_full, |hdr| {
                hdr.child(
                    div()
                        .id("fm-sort-mod")
                        .w(px(126.0))
                        .flex_shrink_0()
                        .text_right()
                        .cursor_pointer()
                        .hover(|s| s.text_color(t.text_1))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toggle_sort(FileSortField::Modified, cx);
                        }))
                        .child(format!(
                            "{}{}",
                            tr("修改时间", "Modified"),
                            sort_indicator(FileSortField::Modified)
                        )),
                )
            })
            .when(is_full && (show_perms || show_etag), |hdr| {
                hdr.child(
                    div()
                        .w(px(96.0))
                        .flex_shrink_0()
                        .text_right()
                        .child(if show_etag { "ETag" } else { tr("权限", "Perms") }),
                )
            })
            .child(div().w(px(if is_full { 142.0 } else { 116.0 })).flex_shrink_0());

        let mut list = div()
            .id("file-manager-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .px(px(6.0))
            .py(px(4.0))
            .flex()
            .flex_col()
            .gap(px(1.5))
            .when(can_drop, |d| {
                d.drag_over::<ExternalPaths>(move |s, _, _, _| {
                    s.border_2().border_color(drop_accent).bg(drop_bg)
                })
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                    this.handle_external_drop(paths.paths(), cx);
                }))
            });

        if self.current_path != "/" && !self.current_path.trim().is_empty() {
            list = list.child(
                div()
                    .id("fm-entry-parent")
                    .h(px(30.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.row_hover))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.focus_handle.focus(window, cx);
                        this.go_up(cx);
                    }))
                    .child(hgi("folder", 14.0, t.amber))
                    .child(div().text_size(t.fs_sm()).text_color(t.text_1).child("..")),
            );
        }

        if entries.is_empty() && !self.loading {
            list = list.child(
                div()
                    .py(px(36.0))
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .w(px(42.0))
                            .h(px(42.0))
                            .rounded(px(12.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(hgi("folder", 18.0, t.text_3)),
                    )
                    .child(
                        div()
                            .text_size(t.fs_sm())
                            .text_color(t.text_2)
                            .child(if has_hidden_only {
                                tr("当前仅包含隐藏文件 (.files)", "Only hidden dotfiles in directory")
                            } else if !self.filter_query.trim().is_empty() {
                                tr("没有匹配的文件或目录", "No matching files or folders")
                            } else {
                                tr("当前目录为空", "Directory is empty")
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(has_hidden_only, |row| {
                                row.child(
                                    small_action_btn(
                                        "fm-empty-show-hidden",
                                        tr("显示隐藏文件", "Show .files"),
                                        t,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_hidden = true;
                                        cx.notify();
                                    })),
                                )
                            })
                            .when(!self.filter_query.trim().is_empty(), |row| {
                                row.child(
                                    small_action_btn(
                                        "fm-empty-clear-filter",
                                        tr("清除筛选", "Clear Filter"),
                                        t,
                                    )
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.filter_query.clear();
                                        this.filter_input.update(cx, |s, cx| {
                                            s.set_value("", window, cx);
                                        });
                                        cx.notify();
                                    })),
                                )
                            })
                            .when(!read_only && self.connected && self.filter_query.trim().is_empty(), |row| {
                                row.child(
                                    small_action_btn("fm-empty-upload", tr("上传文件", "Upload"), t)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.start_upload(cx);
                                        })),
                                )
                                .child(
                                    small_action_btn(
                                        "fm-empty-mkdir",
                                        tr("新建目录", "New Folder"),
                                        t,
                                    )
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.mkdir_open = true;
                                        this.mkdir_input
                                            .update(cx, |s, cx| s.set_value("", window, cx));
                                        this.mkdir_input.focus_handle(cx).focus(window, cx);
                                        cx.notify();
                                    })),
                                )
                            }),
                    ),
            );
        }

        for (idx, entry) in entries.iter().enumerate() {
            let entry_click = entry.clone();
            let entry_dl = entry.clone();
            let entry_rename = entry.clone();
            let entry_del = entry.clone();
            let copy_path = entry.path.clone();
            let is_selected = self.selected_paths.contains(&entry.path)
                || self.selected_path.as_deref() == Some(entry.path.as_str());
            let is_armed = self.armed_delete_path.as_deref() == Some(entry.path.as_str());
            let (icon_name, icon_color) = file_icon_and_color(&entry.name, entry.is_dir, t);
            let row_group = SharedString::from(format!("fm-row-grp-{idx}"));
            let row_bg = if is_selected {
                t.row_selected
            } else if idx % 2 == 1 {
                t.zebra_row
            } else {
                gpui::transparent_black()
            };
            let size_text = if entry.is_dir {
                "—".to_owned()
            } else {
                format_bytes(entry.size)
            };
            let mod_text = entry
                .modified_at
                .map(format_modified_ts)
                .unwrap_or_else(|| "—".to_owned());
            let extra_text = if show_etag {
                entry.etag.clone().unwrap_or_else(|| "—".to_owned())
            } else {
                entry.permissions.clone().unwrap_or_else(|| "—".to_owned())
            };

            list = list.child(
                div()
                    .id(("fm-row", idx))
                    .group(row_group.clone())
                    .relative()
                    .h(px(30.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .bg(row_bg)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .hover(|s| {
                        if is_selected {
                            s
                        } else {
                            s.bg(t.row_hover)
                        }
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.focus_handle.focus(window, cx);
                        let mods = window.modifiers();
                        this.handle_row_click(&entry_click, mods, cx);
                    }))
                    .when(is_selected, |row| {
                        row.child(
                            div()
                                .absolute()
                                .left(px(1.5))
                                .top(px(5.0))
                                .bottom(px(5.0))
                                .w(px(2.5))
                                .rounded_full()
                                .bg(t.accent),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(7.5))
                            .child(hgi(icon_name, 14.0, icon_color))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(t.fs_sm())
                                    .font_weight(if entry.is_dir {
                                        gpui::FontWeight::MEDIUM
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .text_color(t.text_1)
                                    .child(entry.name.clone()),
                            ),
                    )
                    .child(
                        div()
                            .w(px(78.0))
                            .flex_shrink_0()
                            .text_right()
                            .font_family(mono_font.clone())
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child(size_text),
                    )
                    .when(is_full, |row| {
                        row.child(
                            div()
                                .w(px(126.0))
                                .flex_shrink_0()
                                .text_right()
                                .truncate()
                                .font_family(mono_font.clone())
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child(mod_text),
                        )
                    })
                    .when(is_full && (show_perms || show_etag), |row| {
                        row.child(
                            div()
                                .w(px(96.0))
                                .flex_shrink_0()
                                .text_right()
                                .truncate()
                                .font_family(mono_font.clone())
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child(extra_text),
                        )
                    })
                    .child(
                        div()
                            .w(px(if is_full { 142.0 } else { 116.0 }))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(3.0))
                            .when(!is_armed, |acts| {
                                acts.invisible().group_hover(row_group, |s| s.visible())
                            })
                            .when(!entry.is_dir, |acts| {
                                acts.child(
                                    div()
                                        .id(("fm-dl", idx))
                                        .w(px(22.0))
                                        .h(px(22.0))
                                        .rounded(px(4.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.surface_2))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.start_download(&entry_dl, cx);
                                        }))
                                        .child(hgi("download", 11.5, t.text_2)),
                                )
                            })
                            .child(
                                div()
                                    .id(("fm-copy-p", idx))
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            copy_path.clone(),
                                        ));
                                        this.status = Some(
                                            tr("已复制路径", "Path copied").to_owned(),
                                        );
                                        cx.notify();
                                    }))
                                    .child(hgi("copy", 11.0, t.text_3)),
                            )
                            .when(!read_only, |acts| {
                                acts.child(
                                    div()
                                        .id(("fm-ren", idx))
                                        .w(px(22.0))
                                        .h(px(22.0))
                                        .rounded(px(4.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.surface_2))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.begin_rename(entry_rename.clone(), window, cx);
                                        }))
                                        .child(hgi("edit", 11.0, t.text_2)),
                                )
                                .child(
                                    div()
                                        .id(("fm-del", idx))
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .text_size(t.fs_xs())
                                        .bg(if is_armed {
                                            t.red_soft
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .text_color(if is_armed { t.red } else { t.text_3 })
                                        .hover(|s| s.bg(t.red_soft).text_color(t.red))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.delete_or_arm(&entry_del, cx);
                                        }))
                                        .child(if is_armed {
                                            tr("确认", "Confirm")
                                        } else {
                                            tr("删除", "Delete")
                                        }),
                                )
                            }),
                    ),
            );
        }

        if let Some(cursor) = self.next_cursor.as_ref() {
            let _ = cursor;
            list = list.child(
                div()
                    .pt(px(8.0))
                    .pb(px(12.0))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("fm-load-more-btn")
                            .px(px(12.0))
                            .py(px(5.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border_strong)
                            .cursor_pointer()
                            .text_size(t.fs_xs())
                            .text_color(t.text_1)
                            .hover(|s| s.border_color(t.accent).bg(t.accent_soft))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.load_more_entries(cx);
                            }))
                            .child(if self.loading_more {
                                tr("正在加载更多对象…", "Loading more objects…")
                            } else {
                                tr("加载更多对象…", "Load More Objects…")
                            }),
                    ),
            );
        }

        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(table_header)
            .when(self.loading, |d| {
                d.child(div().h(px(2.0)).w_full().bg(with_alpha(t.accent, 0.75)))
            })
            .child(list)
            .into_any_element()
    }

    fn render_preview_pane(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let proto = self.protocol();
        let (proto_fg, proto_bg) = Self::protocol_colors(proto, t);
        let read_only = self.read_only();
        let pane_w = self.preview_width.clamp(260.0, 580.0);
        let resizing = self.preview_resizing.is_some();
        let mono_font = cx.theme().mono_font_family.clone();

        let body = if let Some(preview) = &self.preview {
            let entry = preview.entry.clone();
            let entry_dl = entry.clone();
            let entry_ren = entry.clone();
            let entry_reload = entry.clone();
            let entry_presign_path = entry.path.clone();
            let copy_path = entry.path.clone();
            let is_editing_here = self.editing_path.as_deref() == Some(entry.path.as_str());
            let is_s3 = proto == FileProtocol::S3;
            let is_text_preview = matches!(&preview.body, Some(PreviewBody::Text(_)));
            let is_json = entry.name.to_ascii_lowercase().ends_with(".json");
            let (icon_name, icon_color) = file_icon_and_color(&entry.name, entry.is_dir, t);
            let copy_body_text = match &preview.body {
                Some(PreviewBody::Text(raw)) => Some(if is_json && self.pretty_json {
                    format_pretty_json_preview(raw).unwrap_or_else(|| raw.clone())
                } else {
                    raw.clone()
                }),
                _ => None,
            };

            let mut meta_rows: Vec<(String, String)> = vec![
                (tr("协议", "Protocol").to_owned(), proto.display_name().to_owned()),
                (tr("大小", "Size").to_owned(), format_bytes(entry.size)),
            ];
            if let Some(ts) = entry.modified_at {
                meta_rows.push((tr("修改时间", "Modified").to_owned(), format_modified_ts(ts)));
            }
            if let Some(perm) = &entry.permissions {
                meta_rows.push((tr("权限", "Permissions").to_owned(), perm.clone()));
            }
            if let Some(etag) = &entry.etag {
                meta_rows.push(("ETag".to_owned(), etag.clone()));
            }
            if is_s3 {
                if let Some((meta_path, meta)) = &self.s3_metadata {
                    if meta_path == &entry.path {
                        if let Some(ct) = &meta.content_type {
                            meta_rows.push(("Content-Type".to_owned(), ct.clone()));
                        }
                        if let Some(sc) = &meta.storage_class {
                            meta_rows.push(("Storage-Class".to_owned(), sc.clone()));
                        }
                        if let Some(cc) = &meta.cache_control {
                            meta_rows.push(("Cache-Control".to_owned(), cc.clone()));
                        }
                        for (mk, mv) in &meta.custom {
                            meta_rows.push((format!("meta:{mk}"), mv.clone()));
                        }
                    }
                }
            }
            let active_presigned = self
                .presigned_url
                .as_ref()
                .filter(|(p, _, _)| p == &entry.path)
                .map(|(_, url, exp)| (url.clone(), *exp));

            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .p(px(12.0))
                        .border_b_1()
                        .border_color(t.border)
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(hgi(icon_name, 16.0, icon_color))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(t.fs_md())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.text_1)
                                        .child(entry.name.clone()),
                                )
                                .child(badge_pill(proto.short_badge(), proto_bg, proto_fg, t)),
                        )
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(5.0))
                                .rounded(px(6.0))
                                .bg(t.surface_1)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_family(mono_font.clone())
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_2)
                                        .child(entry.path.clone()),
                                )
                                .child(
                                    div()
                                        .id("fm-prev-copy")
                                        .w(px(20.0))
                                        .h(px(20.0))
                                        .rounded(px(4.0))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.surface_2))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.write_to_clipboard(
                                                gpui::ClipboardItem::new_string(copy_path.clone()),
                                            );
                                            this.status = Some(
                                                tr("已复制路径", "Path copied").to_owned(),
                                            );
                                            cx.notify();
                                        }))
                                        .child(hgi("copy", 11.0, t.text_2)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .children(meta_rows.into_iter().map(|(k, v)| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .text_size(t.fs_xs())
                                        .child(div().text_color(t.text_3).child(k))
                                        .child(
                                            div()
                                                .truncate()
                                                .font_family(mono_font.clone())
                                                .text_color(t.text_2)
                                                .child(v),
                                        )
                                })),
                        )
                        .child(
                            div()
                                .pt(px(2.0))
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    small_action_btn("fm-prev-dl", tr("下载", "Download"), t)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.start_download(&entry_dl, cx);
                                        })),
                                )
                                .child(
                                    small_action_btn("fm-prev-re", tr("重载", "Reload"), t)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.trigger_preview(&entry_reload, cx);
                                        })),
                                )
                                .when_some(copy_body_text.clone(), |row, txt| {
                                    row.child(
                                        small_action_btn(
                                            "fm-prev-copy-body",
                                            tr("复制内容", "Copy"),
                                            t,
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.write_to_clipboard(
                                                gpui::ClipboardItem::new_string(txt.clone()),
                                            );
                                            this.status = Some(
                                                tr("已复制文件内容", "Copied file content")
                                                    .to_owned(),
                                            );
                                            cx.notify();
                                        })),
                                    )
                                })
                                .when(is_json, |row| {
                                    row.child(
                                        toggle_chip("fm-prev-pretty-json", "JSON", self.pretty_json, t)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.pretty_json = !this.pretty_json;
                                                cx.notify();
                                            })),
                                    )
                                })
                                .when(!read_only && is_text_preview && !is_editing_here, |row| {
                                    row.child(
                                        small_action_btn("fm-prev-edit", tr("编辑", "Edit"), t)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.begin_edit_active_preview(window, cx);
                                            })),
                                    )
                                })
                                .when(is_editing_here, |row| {
                                    row.child(
                                        div()
                                            .id("fm-prev-save")
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(px(5.0))
                                            .bg(t.accent)
                                            .cursor_pointer()
                                            .text_size(t.fs_xs())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(gpui::white())
                                            .hover(|s| s.opacity(0.9))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.save_active_edit(cx);
                                            }))
                                            .child(if self.edit_saving {
                                                tr("保存中…", "Saving…")
                                            } else {
                                                tr("保存 (⌘S)", "Save (⌘S)")
                                            }),
                                    )
                                    .child(
                                        small_action_btn(
                                            "fm-prev-edit-cancel",
                                            tr("退出编辑", "Close Editor"),
                                            t,
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.editing_path = None;
                                            this.edit_dirty = false;
                                            this.focus_handle.focus(window, cx);
                                            cx.notify();
                                        })),
                                    )
                                    .when(self.edit_dirty, |r| {
                                        r.child(badge_pill(
                                            tr("未保存", "Unsaved"),
                                            t.amber_soft,
                                            t.amber,
                                            t,
                                        ))
                                    })
                                })
                                .when(!self.writable_copy_targets().is_empty(), |row| {
                                    row.child(
                                        small_action_btn("fm-prev-copy-tgt", tr("复制到…", "Copy To…"), t)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_copy_picker(window, cx);
                                            })),
                                    )
                                })
                                .when(!entry.is_dir && is_db_importable_file(&entry.name), |row| {
                                    let import_path = entry.path.clone();
                                    let import_name = entry.name.clone();
                                    row.child(
                                        small_action_btn(
                                            "fm-prev-import-db",
                                            tr("导入数据库", "Import to DB"),
                                            t,
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.emit(FileManagerEvent::ImportToDatabase {
                                                target: this.target.clone(),
                                                remote_path: import_path.clone(),
                                                file_name: import_name.clone(),
                                            });
                                        })),
                                    )
                                })
                                .when(!read_only && !is_editing_here, |row| {
                                    row.child(
                                        small_action_btn("fm-prev-ren", tr("重命名", "Rename"), t)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.begin_rename(entry_ren.clone(), window, cx);
                                            })),
                                    )
                                }),
                        )
                        .when(is_s3, |box_d| {
                            box_d.child(
                                div()
                                    .pt(px(4.0))
                                    .border_t_1()
                                    .border_color(t.border)
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .children(
                                                        [
                                                            ("15m", 900_u64),
                                                            ("1h", 3600_u64),
                                                            ("24h", 86_400_u64),
                                                        ]
                                                        .into_iter()
                                                        .map(|(lbl, secs)| {
                                                            let active = self.presign_ttl_secs == secs;
                                                            div()
                                                                .id(("fm-ttl", secs as usize))
                                                                .px(px(6.0))
                                                                .py(px(1.5))
                                                                .rounded(px(4.0))
                                                                .border_1()
                                                                .border_color(if active {
                                                                    t.accent
                                                                } else {
                                                                    t.border
                                                                })
                                                                .bg(if active {
                                                                    t.accent_soft
                                                                } else {
                                                                    t.surface_1
                                                                })
                                                                .text_size(t.fs_xs())
                                                                .text_color(if active {
                                                                    t.accent
                                                                } else {
                                                                    t.text_3
                                                                })
                                                                .cursor_pointer()
                                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                                    this.presign_ttl_secs = secs;
                                                                    cx.notify();
                                                                }))
                                                                .child(lbl)
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                small_action_btn(
                                                    "fm-presign-go",
                                                    tr("临时链接", "Presign URL"),
                                                    t,
                                                )
                                                .on_click(cx.listener(move |this, _, _, _| {
                                                    this.trigger_presign(&entry_presign_path);
                                                })),
                                            ),
                                    )
                                    .when_some(active_presigned, |col, (url, exp)| {
                                        let copy_url = url.clone();
                                        col.child(
                                            div()
                                                .px(px(8.0))
                                                .py(px(5.0))
                                                .rounded(px(6.0))
                                                .bg(t.surface_1)
                                                .border_1()
                                                .border_color(t.border)
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .font_family(mono_font.clone())
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.cyan)
                                                        .child(format!("({}s) {url}", exp)),
                                                )
                                                .child(
                                                    small_action_btn(
                                                        "fm-presign-copy",
                                                        tr("复制", "Copy"),
                                                        t,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.write_to_clipboard(
                                                            gpui::ClipboardItem::new_string(
                                                                copy_url.clone(),
                                                            ),
                                                        );
                                                        this.status = Some(
                                                            tr(
                                                                "已复制预签名链接",
                                                                "Presigned URL copied",
                                                            )
                                                            .to_owned(),
                                                        );
                                                        cx.notify();
                                                    })),
                                                ),
                                        )
                                    }),
                            )
                        }),
                )
                .child(
                    div()
                        .id("fm-preview-body")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .p(px(12.0))
                        .flex()
                        .flex_col()
                        .child(if is_editing_here {
                            render_code_editor_box(
                                &self.editor_state,
                                CodeEditorBoxOptions::from_theme(t)
                                    .border_color(t.accent)
                                    .min_height(px(260.0)),
                            )
                        } else if preview.loading {
                            div()
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child(tr("正在加载预览…", "Loading preview…"))
                                .into_any_element()
                        } else if let Some(err) = &preview.error {
                            div()
                                .p(px(10.0))
                                .rounded(px(6.0))
                                .bg(t.red_soft)
                                .text_size(t.fs_xs())
                                .text_color(t.red)
                                .child(err.clone())
                                .into_any_element()
                        } else {
                            match &preview.body {
                                Some(PreviewBody::Text(raw)) => {
                                    let display_text = if is_json && self.pretty_json {
                                        format_pretty_json_preview(raw)
                                            .unwrap_or_else(|| raw.clone())
                                    } else {
                                        raw.clone()
                                    };
                                    let all_lines: Vec<&str> = display_text.lines().collect();
                                    let total_lines = all_lines.len();
                                    let lines_truncated = total_lines > PREVIEW_MAX_LINES;
                                    let shown_lines: Vec<String> = all_lines
                                        .into_iter()
                                        .take(PREVIEW_MAX_LINES)
                                        .map(str::to_owned)
                                        .collect();

                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(badge_pill(
                                                    format!(
                                                        "{} {}",
                                                        total_lines,
                                                        tr("行", "lines")
                                                    ),
                                                    t.surface_2,
                                                    t.text_2,
                                                    t,
                                                ))
                                                .when(preview.truncated || lines_truncated, |d| {
                                                    d.child(badge_pill(
                                                        tr(
                                                            "内容已截断预览",
                                                            "Truncated preview",
                                                        ),
                                                        t.amber_soft,
                                                        t.amber,
                                                        t,
                                                    ))
                                                }),
                                        )
                                        .child(
                                            div()
                                                .p(px(8.0))
                                                .rounded(px(7.0))
                                                .bg(t.surface_1)
                                                .border_1()
                                                .border_color(t.border)
                                                .font_family(mono_font.clone())
                                                .text_size(t.fs_xs())
                                                .flex()
                                                .flex_col()
                                                .gap(px(1.5))
                                                .when(display_text.is_empty(), |box_d| {
                                                    box_d.child(
                                                        div()
                                                            .text_color(t.text_3)
                                                            .child(tr("（空文件）", "(Empty file)")),
                                                    )
                                                })
                                                .children(shown_lines.into_iter().enumerate().map(
                                                    |(li, line)| {
                                                        div()
                                                            .flex()
                                                            .items_start()
                                                            .gap(px(8.0))
                                                            .child(
                                                                div()
                                                                    .w(px(30.0))
                                                                    .flex_shrink_0()
                                                                    .text_right()
                                                                    .text_color(t.text_3)
                                                                    .child(format!("{}", li + 1)),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .text_color(t.text_1)
                                                                    .child(line),
                                                            )
                                                    },
                                                )),
                                        )
                                        .into_any_element()
                                }
                                Some(PreviewBody::Binary(len)) => div()
                                    .p(px(12.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(format!(
                                        "{} ({})",
                                        tr(
                                            "二进制文件，暂不支持文本预览",
                                            "Binary file preview unavailable"
                                        ),
                                        format_bytes(*len as u64)
                                    ))
                                    .into_any_element(),
                                None => div().into_any_element(),
                            }
                        }),
                )
                .into_any_element()
        } else if let Some(dir_entry) = self.selected_entry().filter(|e| e.is_dir).cloned() {
            let enter_path = dir_entry.path.clone();
            let copy_dir_path = dir_entry.path.clone();
            div()
                .flex_1()
                .p(px(16.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(hgi("folder", 18.0, t.amber))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(t.fs_md())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.text_1)
                                .child(dir_entry.name),
                        )
                        .child(badge_pill(proto.short_badge(), proto_bg, proto_fg, t)),
                )
                .child(
                    div()
                        .p(px(8.0))
                        .rounded(px(6.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border)
                        .font_family(mono_font)
                        .text_size(t.fs_xs())
                        .text_color(t.text_2)
                        .child(dir_entry.path),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            small_action_btn("fm-prev-enter-dir", tr("进入目录", "Open Folder"), t)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.navigate_to(&enter_path, cx);
                                })),
                        )
                        .child(
                            small_action_btn("fm-prev-copy-dir", tr("复制路径", "Copy Path"), t)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        copy_dir_path.clone(),
                                    ));
                                    this.status = Some(tr("已复制路径", "Path copied").to_owned());
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element()
        } else {
            div()
                .flex_1()
                .p(px(20.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .child(
                    div()
                        .w(px(42.0))
                        .h(px(42.0))
                        .rounded(px(12.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(hgi("view", 18.0, t.text_3)),
                )
                .child(
                    div()
                        .text_size(t.fs_sm())
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(t.text_2)
                        .child(tr("选择文件查看预览与详情", "Select a file to inspect")),
                )
                .child(
                    div()
                        .text_center()
                        .text_size(t.fs_xs())
                        .text_color(t.text_3)
                        .child(tr(
                            "支持 ↑/↓ 选中、Enter 预览、Backspace 上级目录，以及直接拖拽本地文件上传。",
                            "Use ↑/↓ to select, Enter to open, Backspace for parent, or drag local files to upload.",
                        )),
                )
                .into_any_element()
        };

        div()
            .relative()
            .w(px(pane_w))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .bg(t.panel_bg)
            .border_l_1()
            .border_color(t.border)
            .flex()
            .flex_col()
            .child(body)
            .child(
                div()
                    .id("fm-preview-resize-handle")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(-3.0))
                    .w(px(6.0))
                    .cursor_col_resize()
                    .bg(if resizing {
                        t.accent
                    } else {
                        gpui::transparent_black()
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &gpui::MouseDownEvent, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.preview_resizing =
                                Some((f32::from(ev.position.x), this.preview_width));
                            cx.notify();
                        }),
                    ),
            )
            .into_any_element()
    }

    fn render_transfer_drawer(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let mono_font = cx.theme().mono_font_family.clone();
        let active_count = self
            .transfers
            .iter()
            .filter(|x| matches!(x.state, TransferState::Running | TransferState::Queued))
            .count();

        div()
            .h(px(148.0))
            .w_full()
            .flex_shrink_0()
            .border_t_1()
            .border_color(t.border_strong)
            .bg(t.panel_bg)
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(28.0))
                    .px(px(12.0))
                    .border_b_1()
                    .border_color(t.border)
                    .bg(t.surface_1)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(t.fs_xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_1)
                            .child(hgi("upload", 12.0, t.accent))
                            .child(tr("传输队列", "Transfer Queue"))
                            .when(active_count > 0, |r| {
                                r.child(badge_pill(
                                    format!("{active_count} {}", tr("进行中", "active")),
                                    t.accent_soft,
                                    t.accent,
                                    t,
                                ))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(!self.transfers.is_empty(), |r| {
                                r.child(
                                    small_action_btn(
                                        "fm-xfer-clear",
                                        tr("清理已完成", "Clear Finished"),
                                        t,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.transfers.retain(|x| !x.is_terminal());
                                        cx.notify();
                                    })),
                                )
                            })
                            .child(
                                small_action_btn("fm-xfer-hide", tr("收起", "Hide"), t)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.transfer_panel_open = false;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .id("fm-xfer-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .when(self.transfers.is_empty(), |d| {
                        d.child(
                            div()
                                .py(px(20.0))
                                .w_full()
                                .flex()
                                .justify_center()
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child(tr("暂无传输任务", "No transfer jobs yet")),
                        )
                    })
                    .children(self.transfers.iter().enumerate().map(|(i, xfer)| {
                        let xfer_id = xfer.id;
                        let is_running = matches!(
                            xfer.state,
                            TransferState::Running | TransferState::Queued
                        );
                        let (kind_icon, kind_color) = match xfer.kind {
                            TransferKind::Upload => ("upload", t.cyan),
                            TransferKind::Download => ("download", t.amber),
                            TransferKind::Copy => ("copy", t.purple),
                        };
                        let state_text = match &xfer.state {
                            TransferState::Queued => tr("排队中", "Queued").to_owned(),
                            TransferState::Running => {
                                if let Some(tot) = xfer.total_bytes {
                                    format!(
                                        "{} / {}",
                                        format_bytes(xfer.transferred_bytes),
                                        format_bytes(tot)
                                    )
                                } else {
                                    format_bytes(xfer.transferred_bytes)
                                }
                            }
                            TransferState::Completed => format!(
                                "{} ({})",
                                tr("已完成", "Done"),
                                format_bytes(xfer.transferred_bytes)
                            ),
                            TransferState::Cancelled => tr("已取消", "Cancelled").to_owned(),
                            TransferState::Failed(err) => {
                                format!("{}: {err}", tr("失败", "Failed"))
                            }
                        };
                        div()
                            .id(("fm-xfer-row", i))
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(hgi(kind_icon, 13.0, kind_color))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(t.fs_xs())
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(t.text_1)
                                                    .child(format!(
                                                        "{} → {}",
                                                        xfer.label, xfer.destination
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .font_family(mono_font.clone())
                                                    .text_size(t.fs_xs())
                                                    .text_color(match &xfer.state {
                                                        TransferState::Failed(_) => t.red,
                                                        TransferState::Completed => t.green,
                                                        _ => t.text_3,
                                                    })
                                                    .child(state_text),
                                            ),
                                    )
                                    .child(mini_progress_bar(xfer.percent(), t)),
                            )
                            .when(is_running, |row| {
                                row.child(
                                    small_action_btn(("fm-xfer-cancel", i), tr("取消", "Cancel"), t)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.cancel_transfer(xfer_id, cx);
                                        })),
                                )
                            })
                    })),
            )
            .into_any_element()
    }

    pub fn render_with_theme(
        &mut self,
        t: &VeloTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some((text, lang)) = self.pending_editor_sync.take() {
            self.editor_state.update(cx, |ed, cx| {
                ed.set_value(text, window, cx);
                ed.set_highlighter(lang, cx);
            });
            self.editor_state.focus_handle(cx).focus(window, cx);
        }

        if !self.supported {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(px(20.0))
                .text_size(t.fs_sm())
                .text_color(t.text_3)
                .child(tr(
                    "当前 SSH 主机使用交互式跳板机 Relay 命令，无法开启独立 SFTP 通道。",
                    "SFTP is unavailable because this SSH host connects through an interactive jump relay.",
                ))
                .into_any_element();
        }

        let prompt_banner = self.render_prompt_banner(t, window, cx);
        let toolbar = self.render_toolbar(t, window, cx);
        let inline_bars = self.render_inline_bars(t, cx);
        let visible_entries = self.visible_entries();
        let file_table = self.render_file_table(&visible_entries, t, cx);
        let show_preview = self.mode == FileManagerMode::Full && self.preview_open;

        div()
            .id("file-manager-root")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if let Some((start_x, start_w)) = this.preview_resizing {
                    if !ev.dragging() {
                        this.preview_resizing = None;
                        cx.notify();
                        return;
                    }
                    let new_w = (start_w + (start_x - f32::from(ev.position.x))).clamp(260.0, 580.0);
                    if (new_w - this.preview_width).abs() > 0.5 {
                        this.preview_width = new_w;
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.preview_resizing.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .child(toolbar)
            .child(inline_bars)
            .when_some(prompt_banner, |d, banner| d.child(banner))
            .when_some(self.error.clone(), |d, err| {
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(5.0))
                        .bg(t.red_soft)
                        .border_b_1()
                        .border_color(with_alpha(t.red, 0.25))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(t.fs_xs())
                                .text_color(t.red)
                                .child(err),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    small_action_btn("fm-err-retry", tr("重试", "Retry"), t)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.refresh(cx);
                                        })),
                                )
                                .child(
                                    small_action_btn("fm-err-dismiss", "×", t).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.error = None;
                                            cx.notify();
                                        }),
                                    ),
                                ),
                        ),
                )
            })
            .when_some(self.status.clone(), |d, text| {
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(3.5))
                        .bg(with_alpha(t.accent, 0.08))
                        .border_b_1()
                        .border_color(t.border)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(t.fs_xs())
                                .text_color(t.text_2)
                                .child(text),
                        )
                        .when(!self.loading, |row| {
                            row.child(
                                small_action_btn("fm-status-dismiss", "×", t).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.status = None;
                                        cx.notify();
                                    }),
                                ),
                            )
                        }),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(file_table)
                    .when(show_preview, |row| row.child(self.render_preview_pane(t, cx))),
            )
            .when(self.transfer_panel_open, |d| {
                d.child(self.render_transfer_drawer(t, cx))
            })
            .into_any_element()
    }
}

impl gpui::Render for FileManagerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_dark = match self.settings.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => matches!(
                window.appearance(),
                gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
            ),
        };
        let t = VeloTheme::from_mode(
            is_dark,
            self.settings.vibrancy,
            None,
            self.settings.font_size.into(),
        );
        self.render_with_theme(&t, window, cx)
    }
}

fn target_supported(target: &FileSessionTarget) -> bool {
    match target {
        FileSessionTarget::Sftp { host, all_hosts } => supports_sftp(host, all_hosts),
        FileSessionTarget::Local { .. } | FileSessionTarget::S3 { .. } => true,
    }
}

fn default_display_path(target: &FileSessionTarget) -> String {
    match target {
        FileSessionTarget::Local { initial_dir, .. } => {
            initial_dir.to_string_lossy().into_owned()
        }
        FileSessionTarget::Sftp { host, .. } => host
            .default_dir
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("/")
            .to_owned(),
        FileSessionTarget::S3 { store } => {
            let trimmed = store.prefix.trim().trim_matches('/');
            if trimmed.is_empty() {
                "/".to_owned()
            } else {
                format!("/{trimmed}")
            }
        }
    }
}

fn build_breadcrumbs(path: &str) -> Vec<(String, String)> {
    let mut out = vec![("/".to_owned(), "/".to_owned())];
    let mut accum = String::new();
    for seg in path.split('/').filter(|s| !s.is_empty()) {
        accum.push('/');
        accum.push_str(seg);
        out.push((seg.to_owned(), accum.clone()));
    }
    out
}

fn sort_and_filter_entries(
    entries: &[StorageEntry],
    filter_query: &str,
    show_hidden: bool,
    sort_field: FileSortField,
    sort_asc: bool,
) -> Vec<StorageEntry> {
    let q = filter_query.trim().to_ascii_lowercase();
    let mut out: Vec<StorageEntry> = entries
        .iter()
        .filter(|e| {
            let hidden_ok = show_hidden || !e.name.starts_with('.');
            let query_ok = q.is_empty() || e.name.to_ascii_lowercase().contains(&q);
            hidden_ok && query_ok
        })
        .cloned()
        .collect();

    out.sort_by(|a, b| {
        if a.is_dir != b.is_dir {
            return b.is_dir.cmp(&a.is_dir);
        }
        let cmp = match sort_field {
            FileSortField::Name => a
                .name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase()),
            FileSortField::Size => a
                .size
                .cmp(&b.size)
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())),
            FileSortField::Modified => a
                .modified_at
                .unwrap_or(0)
                .cmp(&b.modified_at.unwrap_or(0))
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())),
        };
        if sort_asc {
            cmp
        } else {
            cmp.reverse()
        }
    });
    out
}

fn file_icon_and_color(name: &str, is_dir: bool, t: &VeloTheme) -> (&'static str, Hsla) {
    if is_dir {
        return ("folder", t.amber);
    }
    let lower = name.to_ascii_lowercase();
    if lower == ".env" || lower.starts_with(".env.") {
        return ("key", t.red);
    }
    let ext = lower.rsplit('.').next().unwrap_or("");
    match ext {
        "json" | "yaml" | "yml" | "toml" | "xml" | "ini" | "conf" => ("file-code", t.cyan),
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "sql" | "sh" | "zsh" | "bash" => {
            ("file-code", t.purple)
        }
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "ico" => ("view", t.green),
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" => ("inbox", t.amber),
        "pem" | "key" | "crt" | "pub" | "p12" => ("key", t.red),
        _ => ("file", t.text_2),
    }
}

fn editor_language_for_name(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".json") {
        "json"
    } else if lower.ends_with(".sql") {
        "sql"
    } else {
        "text"
    }
}

fn range_selection_paths(paths: &[String], anchor: &str, target: &str) -> Vec<String> {
    let a = paths.iter().position(|p| p == anchor);
    let b = paths.iter().position(|p| p == target);
    match (a, b) {
        (Some(i), Some(j)) => {
            let (lo, hi) = if i <= j { (i, j) } else { (j, i) };
            paths[lo..=hi].to_vec()
        }
        _ => vec![target.to_owned()],
    }
}

fn upsert_transfer_progress(list: &mut Vec<TransferProgress>, prog: TransferProgress) {
    if let Some(slot) = list.iter_mut().find(|item| item.id == prog.id) {
        *slot = prog;
    } else {
        list.insert(0, prog);
        if list.len() > MAX_TRANSFER_HISTORY {
            list.truncate(MAX_TRANSFER_HISTORY);
        }
    }
}

fn format_pretty_json_preview(raw: &str) -> Option<String> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    serde_json::to_string_pretty(&val).ok()
}

fn decode_preview_bytes(bytes: &[u8]) -> PreviewBody {
    let sample_len = bytes.len().min(1024);
    if bytes[..sample_len].contains(&0) {
        return PreviewBody::Binary(bytes.len());
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => PreviewBody::Text(s.to_owned()),
        Err(_) => PreviewBody::Binary(bytes.len()),
    }
}

fn format_modified_ts(ts: u64) -> String {
    chrono::DateTime::from_timestamp(ts as i64, 0)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| ts.to_string())
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_entry(name: &str, is_dir: bool, size: u64, modified_at: Option<u64>) -> StorageEntry {
        StorageEntry {
            name: name.into(),
            path: format!("/{name}"),
            is_dir,
            size,
            modified_at,
            permissions: None,
            etag: None,
        }
    }

    #[test]
    fn builds_breadcrumbs_across_root_and_nested_paths() {
        assert_eq!(build_breadcrumbs("/"), vec![("/".into(), "/".into())]);
        assert_eq!(
            build_breadcrumbs("/var/log/nginx"),
            vec![
                ("/".into(), "/".into()),
                ("var".into(), "/var".into()),
                ("log".into(), "/var/log".into()),
                ("nginx".into(), "/var/log/nginx".into()),
            ]
        );
    }

    #[test]
    fn sort_and_filter_keeps_directories_first() {
        let entries = vec![
            mk_entry("b.txt", false, 20, Some(2)),
            mk_entry("logs", true, 0, Some(1)),
            mk_entry("a.txt", false, 100, Some(3)),
        ];

        let by_size_desc =
            sort_and_filter_entries(&entries, "", true, FileSortField::Size, false);
        assert_eq!(
            by_size_desc
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>(),
            vec!["logs", "a.txt", "b.txt"]
        );

        let filtered = sort_and_filter_entries(&entries, "A.", true, FileSortField::Name, true);
        assert_eq!(
            filtered.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            vec!["a.txt"]
        );
    }

    #[test]
    fn filters_dotfiles_only_when_show_hidden_is_false() {
        let entries = vec![
            mk_entry(".git", true, 0, None),
            mk_entry(".env", false, 12, None),
            mk_entry("README.md", false, 50, None),
        ];
        let hidden_off = sort_and_filter_entries(&entries, "", false, FileSortField::Name, true);
        assert_eq!(
            hidden_off
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>(),
            vec!["README.md"]
        );
        let hidden_on = sort_and_filter_entries(&entries, "", true, FileSortField::Name, true);
        assert_eq!(hidden_on.len(), 3);
    }

    #[test]
    fn maps_file_extensions_to_semantic_icons() {
        let t = VeloTheme::from_mode(true, false, None, 12.0);
        assert_eq!(file_icon_and_color("src", true, &t).0, "folder");
        assert_eq!(file_icon_and_color("config.json", false, &t).0, "file-code");
        assert_eq!(file_icon_and_color("main.rs", false, &t).0, "file-code");
        assert_eq!(file_icon_and_color("logo.png", false, &t).0, "view");
        assert_eq!(file_icon_and_color("bundle.tar.gz", false, &t).0, "inbox");
        assert_eq!(file_icon_and_color("id_ed25519.pem", false, &t).0, "key");
        assert_eq!(file_icon_and_color(".env.local", false, &t).0, "key");
        assert_eq!(file_icon_and_color("notes.txt", false, &t).0, "file");
    }

    #[test]
    fn pretty_formats_valid_json_and_falls_back_cleanly() {
        assert_eq!(
            format_pretty_json_preview(r#"{"a":1,"b":[2,3]}"#).unwrap(),
            "{\n  \"a\": 1,\n  \"b\": [\n    2,\n    3\n  ]\n}"
        );
        assert!(format_pretty_json_preview("{not json").is_none());
    }

    #[test]
    fn editor_language_and_range_selection_and_transfer_upsert_work() {
        assert_eq!(editor_language_for_name("users.json"), "json");
        assert_eq!(editor_language_for_name("MIGRATION.SQL"), "sql");
        assert_eq!(editor_language_for_name("nginx.conf"), "text");

        let ordered = vec![
            "/a".into(),
            "/b".into(),
            "/c".into(),
            "/d".into(),
        ];
        assert_eq!(
            range_selection_paths(&ordered, "/c", "/a"),
            vec!["/a".to_owned(), "/b".to_owned(), "/c".to_owned()]
        );

        let mut list = Vec::new();
        let tid = velodeck_core::storage::next_transfer_id();
        upsert_transfer_progress(
            &mut list,
            TransferProgress {
                id: tid,
                kind: TransferKind::Upload,
                label: "a.bin".into(),
                source: "/tmp/a.bin".into(),
                destination: "/a.bin".into(),
                transferred_bytes: 50,
                total_bytes: Some(100),
                state: TransferState::Running,
            },
        );
        upsert_transfer_progress(
            &mut list,
            TransferProgress {
                id: tid,
                kind: TransferKind::Upload,
                label: "a.bin".into(),
                source: "/tmp/a.bin".into(),
                destination: "/a.bin".into(),
                transferred_bytes: 100,
                total_bytes: Some(100),
                state: TransferState::Completed,
            },
        );
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].percent(), 100.0);
    }
}
