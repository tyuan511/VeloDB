use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    canvas, div, prelude::*, px, AnyElement, ClipboardItem, Context, ElementInputHandler,
    Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, KeyDownEvent, MouseButton,
    ParentElement, Styled, Subscription, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_terminal::{
    ExitReport, GridSize, PtyCommand, PtyTransport, TerminalBuilder, TerminalCursorStyle,
    TerminalEvent, TerminalPalette, TerminalStyle, TerminalView, Transport,
};
use velodeck_config::AppSettings;
use velodeck_core::i18n::tr;
use velodeck_core::resource::SshResourceConfig;
use velodeck_ssh::ssh::{ServerTelemetry, SshControl, SshPrompt, SshPromptKind, SshTransport, SshUiEvent};

use super::ime::Composition;
use crate::ui::icons::hgi;
use crate::ui::kit::small_action_btn;
use crate::ui::theme::{with_alpha, VeloTheme};

pub enum SessionTransport {
    Local(PtyTransport),
    Ssh(SshTransport),
}

impl Transport for SessionTransport {
    fn write(&mut self, bytes: &[u8]) -> gpui_terminal::Result<()> {
        match self {
            Self::Local(t) => t.write(bytes),
            Self::Ssh(t) => t.write(bytes),
        }
    }

    fn resize(&mut self, size: GridSize) -> gpui_terminal::Result<()> {
        match self {
            Self::Local(t) => t.resize(size),
            Self::Ssh(t) => t.resize(size),
        }
    }

    fn terminate(&mut self) -> gpui_terminal::Result<()> {
        match self {
            Self::Local(t) => t.terminate(),
            Self::Ssh(t) => t.terminate(),
        }
    }

    fn process_id(&self) -> Option<u32> {
        match self {
            Self::Local(t) => t.process_id(),
            Self::Ssh(t) => t.process_id(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum TerminalTarget {
    Local {
        working_dir: Option<PathBuf>,
    },
    Ssh {
        host: SshResourceConfig,
        all_hosts: Vec<SshResourceConfig>,
    },
}

impl TerminalTarget {
    pub fn is_ssh(&self) -> bool {
        matches!(self, Self::Ssh { .. })
    }

    pub fn ssh_host(&self) -> Option<&SshResourceConfig> {
        match self {
            Self::Ssh { host, .. } => Some(host),
            Self::Local { .. } => None,
        }
    }

    pub fn default_title(&self) -> String {
        match self {
            Self::Local { working_dir } => working_dir
                .as_deref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| tr("本地终端", "Local Terminal").to_owned()),
            Self::Ssh { host, .. } => host.display_title().to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalStatus {
    Connecting(String),
    Connected,
    Exited(Option<i32>),
    Error(String),
}

#[derive(Clone, Debug)]
pub enum TerminalPaneEvent {
    TitleChanged(String),
    CwdChanged(String),
    Telemetry(ServerTelemetry),
    StateChanged,
    Focused,
    UserInput(Vec<u8>),
}

pub struct TerminalPaneView {
    pub id: u64,
    pub target: TerminalTarget,
    pub title: String,
    pub initial_title: String,
    pub cwd: Option<String>,
    pub terminal_view: Option<Entity<TerminalView<SessionTransport>>>,
    pub ssh_control: Option<SshControl>,
    pub telemetry: Option<ServerTelemetry>,
    telemetry_visible: bool,
    pub status: TerminalStatus,
    pub active_prompt: Option<SshPrompt>,
    prompt_needs_reset: bool,
    prompt_input: Entity<InputState>,
    pub search_open: bool,
    search_input: Entity<InputState>,
    pub search_match: Option<(usize, usize)>,
    pub copy_feedback: Option<String>,
    copy_seq: u64,
    pub(super) composition: Composition,
    fallback_focus: FocusHandle,
    settings: AppSettings,
    is_dark: bool,
    pub is_focused_in_split: bool,
    pub show_split_border: bool,
    _subscriptions: Vec<Subscription>,
    _pump_tasks: Vec<gpui::Task<()>>,
}

impl EventEmitter<TerminalPaneEvent> for TerminalPaneView {}

impl Focusable for TerminalPaneView {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        if let Some(view) = &self.terminal_view {
            return view.focus_handle(cx);
        }
        self.fallback_focus.clone()
    }
}

impl TerminalPaneView {
    pub fn new(
        id: u64,
        target: TerminalTarget,
        settings: AppSettings,
        is_dark: bool,
        telemetry_visible: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_title = target.default_title();
        let prompt_input = cx.new(|cx| InputState::new(window, cx));
        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("查找终端内容...", "Find in terminal..."))
        });

        let mut pane = Self {
            id,
            target,
            title: initial_title.clone(),
            initial_title,
            cwd: None,
            terminal_view: None,
            ssh_control: None,
            telemetry: None,
            telemetry_visible,
            status: TerminalStatus::Connecting(tr("正在启动...", "Starting...").to_owned()),
            active_prompt: None,
            prompt_needs_reset: false,
            prompt_input: prompt_input.clone(),
            search_open: false,
            search_input: search_input.clone(),
            search_match: None,
            copy_feedback: None,
            copy_seq: 0,
            composition: Composition::default(),
            fallback_focus: cx.focus_handle(),
            settings,
            is_dark,
            is_focused_in_split: true,
            show_split_border: false,
            _subscriptions: Vec::new(),
            _pump_tasks: Vec::new(),
        };

        let p_sub = cx.subscribe(&prompt_input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let value = input.read(cx).value().to_string();
                this.submit_prompt(Some(value), cx);
            }
        });
        let s_sub = cx.subscribe(&search_input, |this, input, event: &InputEvent, cx| {
            match event {
                InputEvent::Change => {
                    let query = input.read(cx).value().to_string();
                    this.run_search(&query, cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.step_search(false, cx);
                }
                _ => {}
            }
        });
        pane._subscriptions.push(p_sub);
        pane._subscriptions.push(s_sub);
        pane.connect(window, cx);
        pane
    }

    pub fn is_connected(&self) -> bool {
        matches!(self.status, TerminalStatus::Connected)
    }

    pub fn is_exited(&self) -> bool {
        if let TerminalStatus::Exited(_) = self.status {
            return true;
        }
        matches!(self.status, TerminalStatus::Error(_))
    }

    pub fn focus_terminal(&self, window: &mut Window, cx: &mut gpui::App) {
        if let Some(view) = &self.terminal_view {
            view.focus_handle(cx).focus(window, cx);
        } else {
            self.fallback_focus.focus(window, cx);
        }
    }

    pub fn write_bytes_direct(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        if let Some(view) = &self.terminal_view {
            let _ = view.read(cx).terminal().write(bytes);
        }
    }

    pub fn write_bytes(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        self.write_bytes_direct(bytes, cx);
        if !bytes.is_empty() {
            cx.emit(TerminalPaneEvent::UserInput(bytes.to_vec()));
        }
    }

    pub fn export_log_text(&self, cx: &gpui::App) -> String {
        self.terminal_view
            .as_ref()
            .map(|view| view.read(cx).terminal().with_grid(|g| g.dump_text()))
            .unwrap_or_default()
    }

    pub fn set_telemetry_active(&mut self, active: bool) {
        self.telemetry_visible = active;
        if let Some(ctrl) = &self.ssh_control {
            ctrl.set_telemetry_active(active);
        }
    }

    pub fn apply_settings(&mut self, settings: &AppSettings, is_dark: bool, cx: &mut Context<Self>) {
        self.settings = settings.clone();
        self.is_dark = is_dark;
        let style = build_terminal_style(settings, is_dark);
        let scrollback = settings.terminal_scrollback.clamp(500, 100_000);
        if let Some(view) = &self.terminal_view {
            view.update(cx, |tv, cx| {
                tv.terminal().set_scrollback(scrollback);
                tv.terminal().set_palette(style.palette);
                tv.set_style(style, cx);
            });
        }
        cx.notify();
    }

    pub fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_open = !self.search_open;
        if self.search_open {
            self.search_input.focus_handle(cx).focus(window, cx);
            let query = self.search_input.read(cx).value().to_string();
            if !query.is_empty() {
                self.run_search(&query, cx);
            }
        } else {
            if let Some(view) = &self.terminal_view {
                view.read(cx).terminal().clear_search_highlights();
            }
            self.search_match = None;
            self.focus_terminal(window, cx);
        }
        cx.notify();
    }

    pub fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.search_open {
            return;
        }
        self.search_open = false;
        if let Some(view) = &self.terminal_view {
            view.read(cx).terminal().clear_search_highlights();
        }
        self.search_match = None;
        self.focus_terminal(window, cx);
        cx.notify();
    }

    pub fn run_search(&mut self, query: &str, cx: &mut Context<Self>) {
        if let Some(view) = &self.terminal_view {
            if query.is_empty() {
                view.read(cx).terminal().clear_search_highlights();
                self.search_match = None;
            } else {
                self.search_match = view.read(cx).terminal().start_search(query);
            }
            cx.notify();
        }
    }

    pub fn step_search(&mut self, backwards: bool, cx: &mut Context<Self>) {
        if let Some(view) = &self.terminal_view {
            self.search_match = view.read(cx).terminal().step_search_match(backwards);
            cx.notify();
        }
    }

    pub fn submit_prompt(&mut self, answer: Option<String>, cx: &mut Context<Self>) {
        if let Some(prompt) = self.active_prompt.take() {
            prompt.respond(answer);
            self.prompt_needs_reset = true;
            cx.notify();
        }
    }

    pub fn terminate(&mut self, cx: &gpui::App) {
        if let Some(prompt) = self.active_prompt.take() {
            prompt.respond(None);
        }
        self.ssh_control = None;
        self._pump_tasks.clear();
        if let Some(view) = &self.terminal_view {
            let _ = view.read(cx).terminal().terminate();
        }
    }

    pub fn reconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.terminate(cx);
        self.connect(window, cx);
        self.focus_terminal(window, cx);
    }

    fn connect(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self._pump_tasks.clear();
        // Keep only the constructor prompt/search input subscriptions (first 2).
        self._subscriptions.truncate(2);
        self.active_prompt = None;
        self.ssh_control = None;
        self.telemetry = None;
        self.search_match = None;
        self.composition.clear();

        let style = build_terminal_style(&self.settings, self.is_dark);
        let builder = TerminalBuilder::new()
            .scrollback(self.settings.terminal_scrollback.clamp(500, 100_000));

        match &self.target {
            TerminalTarget::Local { working_dir } => {
                let cmd = build_local_shell_command(&self.settings, working_dir.as_deref());
                match builder.connect(|sink| PtyTransport::spawn(&cmd, sink).map(SessionTransport::Local)) {
                    Ok(terminal) => {
                        let tv = cx.new(|cx| TerminalView::new(terminal, style, cx));
                        self.attach_terminal_view(tv, cx);
                        self.status = TerminalStatus::Connected;
                    }
                    Err(err) => {
                        self.terminal_view = None;
                        self.status = TerminalStatus::Error(err.to_string());
                    }
                }
            }
            TerminalTarget::Ssh { host, all_hosts } => {
                let (events_tx, events_rx) = async_channel::unbounded::<SshUiEvent>();
                let host_cfg = host.clone();
                let hosts = all_hosts.clone();
                self.status = TerminalStatus::Connecting(host_cfg.endpoint());
                let mut captured_control: Option<SshControl> = None;

                match builder.connect(|sink| {
                    let (transport, ctrl) =
                        SshTransport::connect(host_cfg, hosts, sink, events_tx)?;
                    captured_control = Some(ctrl);
                    Ok::<_, gpui_terminal::Error>(SessionTransport::Ssh(transport))
                }) {
                    Ok(terminal) => {
                        if let Some(ctrl) = captured_control.take() {
                            ctrl.set_telemetry_active(self.telemetry_visible);
                            self.ssh_control = Some(ctrl);
                        }
                        let tv = cx.new(|cx| TerminalView::new(terminal, style, cx));
                        self.attach_terminal_view(tv, cx);

                        let pump = cx.spawn(async move |this, cx| {
                            while let Ok(ev) = events_rx.recv().await {
                                let keep_going = this
                                    .update(cx, |pane, cx| {
                                        pane.handle_ssh_event(ev, cx);
                                    })
                                    .is_ok();
                                if !keep_going {
                                    break;
                                }
                            }
                        });
                        self._pump_tasks.push(pump);
                    }
                    Err(err) => {
                        self.terminal_view = None;
                        self.status = TerminalStatus::Error(err.to_string());
                    }
                }
            }
        }
        cx.emit(TerminalPaneEvent::StateChanged);
        cx.notify();
    }

    fn attach_terminal_view(
        &mut self,
        tv: Entity<TerminalView<SessionTransport>>,
        cx: &mut Context<Self>,
    ) {
        let sub = cx.subscribe(&tv, |this, view, event: &TerminalEvent, cx| {
            this.handle_terminal_event(view, event, cx);
        });
        self._subscriptions.push(sub);
        self.terminal_view = Some(tv);
    }

    fn handle_ssh_event(&mut self, ev: SshUiEvent, cx: &mut Context<Self>) {
        match ev {
            SshUiEvent::Connecting(target) => {
                self.status = TerminalStatus::Connecting(target);
                cx.emit(TerminalPaneEvent::StateChanged);
            }
            SshUiEvent::Connected => {
                self.status = TerminalStatus::Connected;
                self.active_prompt = None;
                cx.emit(TerminalPaneEvent::StateChanged);
            }
            SshUiEvent::Telemetry(tele) => {
                self.telemetry = Some(tele.clone());
                cx.emit(TerminalPaneEvent::Telemetry(tele));
            }
            SshUiEvent::Prompt(prompt) => {
                self.active_prompt = Some(prompt);
                self.prompt_needs_reset = true;
            }
            SshUiEvent::Error(err) => {
                self.status = TerminalStatus::Error(err);
                self.active_prompt = None;
                cx.emit(TerminalPaneEvent::StateChanged);
            }
        }
        cx.notify();
    }

    fn handle_terminal_event(
        &mut self,
        view: Entity<TerminalView<SessionTransport>>,
        event: &TerminalEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            TerminalEvent::Exited(ExitReport { code, .. }) => {
                self.ssh_control = None;
                self.active_prompt = None;
                self.composition.clear();
                if matches!(self.status, TerminalStatus::Connecting(_) | TerminalStatus::Connected) {
                    self.status = TerminalStatus::Exited(*code);
                }
                cx.emit(TerminalPaneEvent::StateChanged);
                cx.notify();
            }
            TerminalEvent::TransportFailed(err) => {
                if view.read(cx).terminal().exit_report().is_none() {
                    self.status = TerminalStatus::Error(err.to_string());
                    cx.emit(TerminalPaneEvent::StateChanged);
                    cx.notify();
                }
            }
            TerminalEvent::Title(title) => {
                let clean: String = title.chars().filter(|c| !c.is_control()).take(128).collect();
                let next = if clean.trim().is_empty() {
                    self.initial_title.clone()
                } else {
                    clean
                };
                if self.title != next {
                    self.title = next.clone();
                    cx.emit(TerminalPaneEvent::TitleChanged(next));
                    cx.notify();
                }
            }
            TerminalEvent::ResetTitle => {
                if self.title != self.initial_title {
                    self.title = self.initial_title.clone();
                    cx.emit(TerminalPaneEvent::TitleChanged(self.title.clone()));
                    cx.notify();
                }
            }
            TerminalEvent::CwdChanged(cwd) => {
                if self.cwd.as_deref() != Some(cwd.as_str()) {
                    self.cwd = Some(cwd.clone());
                    cx.emit(TerminalPaneEvent::CwdChanged(cwd.clone()));
                    cx.notify();
                }
            }
            TerminalEvent::ClipboardStore(text) => {
                if !text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                }
            }
            TerminalEvent::SelectionCopied(count) => {
                self.copy_seq = self.copy_seq.wrapping_add(1);
                let seq = self.copy_seq;
                self.copy_feedback = Some(if crate::i18n::is_zh() {
                    format!("已复制 {count} 个字符")
                } else {
                    format!("Copied {count} chars")
                });
                cx.notify();
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(1600))
                        .await;
                    let _ = this.update(cx, |pane, cx| {
                        if pane.copy_seq == seq {
                            pane.copy_feedback = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            TerminalEvent::OpenUrl(uri) => {
                cx.open_url(uri);
            }
            TerminalEvent::UserInput(bytes) => {
                cx.emit(TerminalPaneEvent::UserInput(bytes.clone()));
            }
            _ => {}
        }
    }

    fn render_prompt_bar(&mut self, t: &VeloTheme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let prompt = self.active_prompt.as_ref()?;
        let kind = prompt.kind.clone();
        let is_host_key = matches!(kind, SshPromptKind::HostKey { .. });
        let is_secret = matches!(
            kind,
            SshPromptKind::Password { .. }
                | SshPromptKind::KeyPassphrase { .. }
                | SshPromptKind::RelayPassword { .. }
        ) || matches!(kind, SshPromptKind::KeyboardInteractive { echo: false, .. });

        if self.prompt_needs_reset {
            self.prompt_needs_reset = false;
            self.prompt_input.update(cx, |state, cx| {
                state.set_value("", window, cx);
                state.set_masked(is_secret, window, cx);
            });
            self.prompt_input.focus_handle(cx).focus(window, cx);
        }

        let (title, detail) = match &kind {
            SshPromptKind::HostKey {
                host,
                port,
                fingerprint,
                key_type,
            } => (
                tr("验证主机公钥", "Verify SSH Host Key").to_owned(),
                format!("{host}:{port} ({key_type}) {fingerprint}"),
            ),
            SshPromptKind::Password { username, endpoint } => (
                tr("需要 SSH 密码", "SSH Password Required").to_owned(),
                format!("{username}@{endpoint}"),
            ),
            SshPromptKind::KeyPassphrase { key_path, endpoint } => (
                tr("输入私钥密码", "Private Key Passphrase").to_owned(),
                format!("{key_path} -> {endpoint}"),
            ),
            SshPromptKind::KeyboardInteractive {
                prompt, endpoint, ..
            } => (
                prompt.clone(),
                endpoint.clone(),
            ),
            SshPromptKind::RelayPassword { command, endpoint } => (
                tr("跳板机验证", "Jump Relay Authentication").to_owned(),
                format!("{command} @ {endpoint}"),
            ),
        };

        Some(
            div()
                .mx(px(10.0))
                .mt(px(8.0))
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .bg(t.panel_bg)
                .border_1()
                .border_color(with_alpha(t.amber, 0.55))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(t.fs_sm())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.text_1)
                                .child(title),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child(detail),
                        ),
                )
                .when(!is_host_key, |row| {
                    row.child(
                        div()
                            .w(px(220.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border_strong)
                            .px(px(8.0))
                            .child(
                                Input::new(&self.prompt_input)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h(px(26.0))
                                    .text_size(t.fs_sm()),
                            ),
                    )
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            small_action_btn("ssh-prompt-cancel", tr("取消", "Cancel"), t)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit_prompt(None, cx);
                                    this.focus_terminal(window, cx);
                                })),
                        )
                        .child(
                            div()
                                .id("ssh-prompt-confirm")
                                .px(px(10.0))
                                .py(px(4.0))
                                .rounded(px(5.0))
                                .bg(t.accent)
                                .text_color(gpui::white())
                                .text_size(t.fs_xs())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let val = if is_host_key {
                                        "yes".to_owned()
                                    } else {
                                        this.prompt_input.read(cx).value().to_string()
                                    };
                                    this.submit_prompt(Some(val), cx);
                                    this.focus_terminal(window, cx);
                                }))
                                .child(if is_host_key {
                                    tr("信任并连接", "Trust & Connect")
                                } else {
                                    tr("确认", "Submit")
                                }),
                        ),
                )
                .into_any_element(),
        )
    }

    fn render_search_overlay(&self, t: &VeloTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.search_open {
            return None;
        }
        let match_text = match self.search_match {
            Some((cur, total)) if total > 0 => format!("{cur}/{total}"),
            _ => "0/0".to_owned(),
        };
        Some(
            div()
                .absolute()
                .top(px(8.0))
                .right(px(12.0))
                .occlude()
                .px(px(8.0))
                .py(px(5.0))
                .rounded(px(8.0))
                .bg(t.panel_bg)
                .border_1()
                .border_color(t.border_strong)
                .shadow_md()
                .flex()
                .items_center()
                .gap(px(6.0))
                .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                    if ev.keystroke.key == "escape" {
                        cx.stop_propagation();
                        this.close_search(window, cx);
                    }
                }))
                .child(hgi("search", 13.0, t.text_3))
                .child(
                    div().w(px(180.0)).child(
                        Input::new(&self.search_input)
                            .appearance(false)
                            .px_0()
                            .py_0()
                            .h(px(24.0))
                            .text_size(t.fs_sm()),
                    ),
                )
                .child(
                    div()
                        .text_size(t.fs_xs())
                        .text_color(t.text_3)
                        .min_w(px(34.0))
                        .child(match_text),
                )
                .child(
                    small_action_btn("term-find-prev", "↑", t)
                        .on_click(cx.listener(|this, _, _, cx| this.step_search(true, cx))),
                )
                .child(
                    small_action_btn("term-find-next", "↓", t)
                        .on_click(cx.listener(|this, _, _, cx| this.step_search(false, cx))),
                )
                .child(
                    div()
                        .id("term-find-close")
                        .w(px(20.0))
                        .h(px(20.0))
                        .rounded(px(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_2))
                        .on_click(cx.listener(|this, _, window, cx| this.close_search(window, cx)))
                        .child(hgi("cancel", 11.0, t.text_3)),
                )
                .into_any_element(),
        )
    }

    pub fn render_with_theme(
        &mut self,
        t: &VeloTheme,
        focused: bool,
        multi_pane: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut root = div()
            .id(("term-pane-root", self.id))
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb_u32_to_hsla(terminal_palette(t.is_dark).background))
            .border_1()
            .border_color(if multi_pane && focused {
                t.accent
            } else {
                gpui::transparent_black()
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.focus_terminal(window, cx);
                    cx.emit(TerminalPaneEvent::Focused);
                }),
            );

        if let Some(prompt_el) = self.render_prompt_bar(t, window, cx) {
            root = root.child(prompt_el);
        }

        if let TerminalStatus::Error(err) = &self.status {
            root = root.child(
                div()
                    .mx(px(10.0))
                    .mt(px(8.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(8.0))
                    .bg(t.red_soft)
                    .border_1()
                    .border_color(with_alpha(t.red, 0.4))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(t.fs_sm())
                            .text_color(t.text_1)
                            .child(err.clone()),
                    )
                    .child(
                        small_action_btn("term-reconnect-err", tr("重连", "Reconnect"), t)
                            .on_click(cx.listener(|this, _, window, cx| this.reconnect(window, cx))),
                    ),
            );
        } else if let TerminalStatus::Exited(code) = &self.status {
            let msg = match code {
                Some(c) => {
                    if crate::i18n::is_zh() {
                        format!("会话已结束（退出码 {c}）")
                    } else {
                        format!("Session exited (status {c})")
                    }
                }
                None => tr("会话已断开连接", "Session disconnected").to_owned(),
            };
            root = root.child(
                div()
                    .mx(px(10.0))
                    .mt(px(8.0))
                    .px(px(12.0))
                    .py(px(7.0))
                    .rounded(px(8.0))
                    .bg(t.surface_2)
                    .border_1()
                    .border_color(t.border_strong)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(div().text_size(t.fs_sm()).text_color(t.text_2).child(msg))
                    .child(
                        small_action_btn("term-reconnect-exit", tr("重新连接", "Reconnect"), t)
                            .on_click(cx.listener(|this, _, window, cx| this.reconnect(window, cx))),
                    ),
            );
        } else if let TerminalStatus::Connecting(msg) = &self.status {
            root = root.child(
                div()
                    .mx(px(10.0))
                    .mt(px(8.0))
                    .px(px(12.0))
                    .py(px(6.0))
                    .rounded(px(7.0))
                    .bg(t.surface_2)
                    .border_1()
                    .border_color(t.border)
                    .text_size(t.fs_xs())
                    .text_color(t.text_2)
                    .child(format!("Connecting: {msg}")),
            );
        }

        if let Some(view) = &self.terminal_view {
            let tv_focus = view.focus_handle(cx);
            let tv_ref = view.read(cx);
            let cell = tv_ref.cell_size(cx);
            let cursor_pos = tv_ref.terminal().with_grid(|g| g.cursor_in_view());
            let ime_overlay = self.composition.render_overlay(cursor_pos, cell, t);
            let ime_enabled = !self.search_open && self.active_prompt.is_none();

            let mut container = div()
                .relative()
                .flex_1()
                .w_full()
                .min_h_0()
                .overflow_hidden()
                .px(px(10.0))
                .py(px(8.0))
                .child(view.clone())
                .when(ime_enabled, |d| {
                    let weak_self = cx.entity().downgrade();
                    d.child(
                        canvas(
                            |bounds, _, _| bounds,
                            move |bounds, _, window, cx| {
                                if let Some(view) = weak_self.upgrade() {
                                    window.handle_input(
                                        &tv_focus,
                                        ElementInputHandler::new(bounds, view),
                                        cx,
                                    );
                                }
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                });

            if let Some(preedit) = ime_overlay {
                container = container.child(preedit);
            }
            if let Some(search_el) = self.render_search_overlay(t, cx) {
                container = container.child(search_el);
            }
            if let Some(feedback) = &self.copy_feedback {
                container = container.child(
                    div()
                        .absolute()
                        .bottom(px(10.0))
                        .right(px(12.0))
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(999.0))
                        .bg(t.panel_bg)
                        .border_1()
                        .border_color(t.border_strong)
                        .shadow_md()
                        .text_size(t.fs_xs())
                        .text_color(t.text_1)
                        .child(feedback.clone()),
                );
            }
            root = root.child(container);
        } else {
            root = root.track_focus(&self.fallback_focus).child(div().flex_1());
        }

        root.into_any_element()
    }
}

impl gpui::Render for TerminalPaneView {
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
        self.render_with_theme(
            &t,
            self.is_focused_in_split,
            self.show_split_border,
            window,
            cx,
        )
    }
}

fn default_terminal_font_family() -> &'static str {
    if cfg!(target_os = "macos") {
        "Menlo"
    } else if cfg!(windows) {
        "Consolas"
    } else {
        "DejaVu Sans Mono"
    }
}

pub fn build_terminal_style(settings: &AppSettings, is_dark: bool) -> TerminalStyle {
    let cursor_style = match settings.terminal_cursor_style.as_str() {
        "bar" => TerminalCursorStyle::Bar,
        "underline" => TerminalCursorStyle::Underline,
        _ => TerminalCursorStyle::Block,
    };
    TerminalStyle::new(
        default_terminal_font_family(),
        px(settings.effective_terminal_font_size()),
    )
    .palette(terminal_palette(is_dark))
    .cursor_style(cursor_style)
    .cursor_blink(settings.terminal_cursor_blink)
    .copy_on_select(settings.terminal_copy_on_select)
    .option_as_meta(settings.terminal_option_as_meta)
}

pub fn terminal_palette(is_dark: bool) -> TerminalPalette {
    if is_dark {
        TerminalPalette {
            foreground: 0xE6EDF3,
            background: 0x171A21,
            ansi: [
                0x1E222B, 0xF87171, 0x34D399, 0xFBBF24, 0x60A5FA, 0xC084FC, 0x22D3EE, 0xE5E7EB,
                0x6B7280, 0xFCA5A5, 0x6EE7B7, 0xFDE68A, 0x93C5FD, 0xD8B4FE, 0x67E8F9, 0xFFFFFF,
            ],
            cursor: Some(0x3B82F6),
            selection: Some(0x264F78),
        }
    } else {
        TerminalPalette {
            foreground: 0x0F172A,
            background: 0xFCFDFF,
            ansi: [
                0x1E293B, 0xDC2626, 0x059669, 0xD97706, 0x2563EB, 0x7C3AED, 0x0891B2, 0xE2E8F0,
                0x64748B, 0xEF4444, 0x10B981, 0xF59E0B, 0x3B82F6, 0x8B5CF6, 0x06B6D4, 0x0F172A,
            ],
            cursor: Some(0x2563EB),
            selection: Some(0xBFDBFE),
        }
    }
}

fn rgb_u32_to_hsla(color: u32) -> gpui::Hsla {
    gpui::rgb(color).into()
}

fn build_local_shell_command(settings: &AppSettings, working_dir: Option<&std::path::Path>) -> PtyCommand {
    let custom = settings.terminal_shell.trim();
    let mut cmd = if custom.is_empty() {
        let mut c = PtyCommand::user_shell();
        if cfg!(unix) {
            c = c.arg("-l");
        }
        c
    } else {
        let mut parts = custom.split_whitespace();
        if let Some(prog) = parts.next() {
            let mut c = PtyCommand::new(prog);
            for arg in parts {
                c = c.arg(arg);
            }
            c
        } else {
            PtyCommand::user_shell()
        }
    };

    if let Some(dir) = working_dir {
        cmd = cmd.cwd(dir);
    } else if let Some(home) = dirs::home_dir() {
        cmd = cmd.cwd(home);
    }

    cmd.env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .env("TERM_PROGRAM", "VeloDeck")
        .env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"))
}
