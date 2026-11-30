use super::app::VeloDbApp;
use super::icons::hgi;
use super::state::{ActiveModal, SettingsCategory};
use super::theme::VeloTheme;
use crate::config::{save_settings, AppSettings};
use crate::mcp::http::{endpoint, ListenerStatus, LocalMcpService};
use gpui::{
    div, prelude::*, px, AnyElement, ClipboardItem, Context, Div, Entity, FontWeight, SharedString,
    Window,
};
use gpui_component::input::{Input, InputState};
use serde_json::json;
use std::env;
use tokio::runtime::Handle;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Client {
    #[default]
    ClaudeCode,
    Cursor,
    Codex,
    OpenCode,
}

impl Client {
    const CHOICES: [(Self, &'static str); 4] = [
        (Self::ClaudeCode, "Claude Code"),
        (Self::Cursor, "Cursor"),
        (Self::Codex, "Codex"),
        (Self::OpenCode, "OpenCode 2"),
    ];

    fn destination(self) -> &'static str {
        match self {
            Self::ClaudeCode => "在项目根目录运行以下命令，然后在 Claude Code 的 /mcp 中查看连接。",
            Self::Cursor => {
                "将配置合并到项目的 .cursor/mcp.json，或合并到用户的 ~/.cursor/mcp.json。"
            }
            Self::Codex => "将配置加入 ~/.codex/config.toml，然后重新加载 MCP 工具。",
            Self::OpenCode => "将配置合并到项目根目录的 opencode.jsonc。",
        }
    }

    fn http_config(self, port: u16) -> String {
        let url = endpoint(port);
        match self {
            Self::ClaudeCode => format!("claude mcp add --transport http velodb {url}"),
            Self::Codex => format!("[mcp_servers.velodb]\nurl = \"{url}\""),
            Self::Cursor => serde_json::to_string_pretty(&json!({
                "mcpServers": {"velodb": {"url": url}}
            }))
            .expect("serializable MCP configuration"),
            Self::OpenCode => serde_json::to_string_pretty(&json!({
                "mcp": {"servers": {"velodb": {"type": "remote", "url": url}}}
            }))
            .expect("serializable MCP configuration"),
        }
    }

    fn config(self, command: &str, read_only: bool) -> String {
        let mut args = vec!["--mcp-stdio"];
        if read_only {
            args.push("--read-only");
        }
        match self {
            Self::ClaudeCode => {
                let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
                let words = std::iter::once(command)
                    .chain(args)
                    .map(quote)
                    .collect::<Vec<_>>();
                format!(
                    "claude mcp add --transport stdio velodb -- {}",
                    words.join(" ")
                )
            }
            Self::Codex => format!(
                "[mcp_servers.velodb]\ncommand = {}\nargs = {}",
                json!(command),
                json!(args)
            )
            .replace('\u{7f}', "\\u007F"),
            Self::Cursor => serde_json::to_string_pretty(&json!({
                "mcpServers": {"velodb": {"command": command, "args": args}}
            }))
            .expect("serializable MCP configuration"),
            Self::OpenCode => {
                let command: Vec<_> = std::iter::once(command).chain(args).collect();
                serde_json::to_string_pretty(&json!({
                    "mcp": {"servers": {"velodb": {"type": "local", "command": command}}}
                }))
                .expect("serializable MCP configuration")
            }
        }
    }
}

impl gpui::Global for LocalMcpService {}

pub(super) struct McpPage {
    client: Client,
    show_tools: bool,
    port: Entity<InputState>,
    _observe_status: gpui::Task<()>,
}

impl McpPage {
    pub(super) fn new(
        settings: &AppSettings,
        rt: &Handle,
        window: &mut Window,
        cx: &mut Context<VeloDbApp>,
    ) -> Self {
        if !cx.has_global::<LocalMcpService>() {
            cx.set_global(LocalMcpService::new(rt));
        }
        let service = cx.global::<LocalMcpService>();
        service.configure(settings);
        let mut status = service.status.clone();
        Self {
            client: Client::default(),
            show_tools: false,
            port: cx
                .new(|cx| InputState::new(window, cx).default_value(settings.mcp_port.to_string())),
            _observe_status: cx.spawn(async move |this, cx| {
                while status.changed().await.is_ok() {
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }),
        }
    }
}

fn label(text: impl Into<SharedString>, t: &VeloTheme) -> Div {
    div()
        .text_size(t.fs_md())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.text_1)
        .child(text.into())
}

fn note(text: impl Into<SharedString>, t: &VeloTheme) -> Div {
    div()
        .text_size(t.fs_sm())
        .text_color(t.text_2)
        .child(text.into())
}

fn card(t: &VeloTheme) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .p(px(12.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(t.border)
        .bg(t.surface_1)
}

impl VeloDbApp {
    pub(super) fn reload_mcp_settings(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.global::<LocalMcpService>()
            .configure(&self.data.settings);
        self.mcp_page.port.update(cx, |s, cx| {
            s.set_value(self.data.settings.mcp_port.to_string(), window, cx)
        });
    }

    fn save_mcp_settings(&mut self, cx: &mut Context<Self>) {
        save_settings(&self.data.settings);
        cx.global::<LocalMcpService>()
            .configure(&self.data.settings);
        self.maybe_auto_push_sync(cx);
        cx.notify();
    }

    pub(super) fn mcp_status_label(&self, cx: &Context<Self>) -> &'static str {
        let settings = &self.data.settings;
        if !settings.mcp_enabled {
            return "MCP · 已关闭";
        }
        if settings.mcp_transport != "http" {
            return "MCP · stdio";
        }
        match &*cx.global::<LocalMcpService>().status.borrow() {
            ListenerStatus::Listening(port) if *port == settings.mcp_port => "MCP · 监听中",
            ListenerStatus::Failed(_) => "MCP · 监听失败",
            _ => "MCP · 启动中",
        }
    }

    pub(super) fn open_mcp_settings(&mut self, cx: &mut Context<Self>) {
        self.data.active_modal = ActiveModal::Settings;
        self.data.settings_cat = SettingsCategory::Mcp;
        self.data.open_dropdown = None;
        cx.notify();
    }

    pub(super) fn render_mcp_settings(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let tabs = [(false, "客户端接入"), (true, "访问与工具")];
        let switcher =
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .children(tabs.into_iter().enumerate().map(|(i, (tools, title))| {
                    let active = tools == self.mcp_page.show_tools;
                    div()
                        .id(("mcp-tab", i))
                        .px(px(12.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .bg(if active {
                            t.accent_soft
                        } else {
                            gpui::transparent_black()
                        })
                        .text_color(if active { t.accent } else { t.text_2 })
                        .text_size(t.fs_md())
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .hover(|d| d.bg(t.surface_2))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.mcp_page.show_tools = tools;
                            this.data.open_dropdown = None;
                            cx.notify();
                        }))
                        .child(title)
                }));
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(switcher)
            .child(if self.mcp_page.show_tools {
                self.mcp_tools(t, cx)
            } else {
                self.mcp_connect(t, cx)
            })
            .into_any_element()
    }

    fn mcp_connect(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let body = div().flex().flex_col().gap(px(12.0));
        if !self.data.settings.mcp_enabled {
            return body
                .child(
                    card(t)
                        .child(label("已暂停接入新客户端", t))
                        .child(note("在「访问与工具」中开启接入，再生成客户端配置。", t)),
                )
                .into_any_element();
        }
        let settings = &self.data.settings;
        let http = settings.mcp_transport == "http";
        let mode = card(t).child(self.mcp_control(
            "HTTP 本地监听",
            "开启后由 VeloDB 提供本机地址。关闭后可复制 stdio 配置，由客户端启动服务。",
            self.toggle_pill(
                "mcp-http",
                http,
                t,
                cx.listener(|this, _, _, cx| {
                    this.data.settings.mcp_transport =
                        if this.data.settings.mcp_transport == "http" {
                            "stdio"
                        } else {
                            "http"
                        }
                        .into();
                    this.save_mcp_settings(cx);
                }),
            ),
            t,
        ));
        let mode = if http {
            let status = cx.global::<LocalMcpService>().status.borrow().clone();
            let address = endpoint(settings.mcp_port);
            let listening = status == ListenerStatus::Listening(settings.mcp_port);
            let message = match status {
                ListenerStatus::Listening(_) if listening => format!("正在监听 {address}"),
                ListenerStatus::Failed(err) => format!("监听失败 · {err}"),
                _ => format!("正在启动 {address}"),
            };
            let port_row = div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(note("端口", t))
                .child(
                    div()
                        .w(px(84.))
                        .child(Input::new(&self.mcp_page.port).h(px(28.))),
                )
                .child(
                    div()
                        .id("mcp-apply-port")
                        .px(px(9.))
                        .py(px(4.))
                        .rounded(px(5.))
                        .bg(t.accent_soft)
                        .text_color(t.accent)
                        .text_size(t.fs_md())
                        .cursor_pointer()
                        .child("应用")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let value = this.mcp_page.port.read(cx).value();
                            match value.trim().parse::<u16>() {
                                Ok(port @ 1024..=u16::MAX) => {
                                    this.data.settings.mcp_port = port;
                                    this.save_mcp_settings(cx);
                                }
                                _ => this.show_toast("请输入 1024 到 65535 之间的端口", cx),
                            }
                        })),
                )
                .when(listening, |row| {
                    row.child(self.mcp_copy("mcp-copy-url", "复制地址", address, t, cx))
                });
            let mode = mode.child(port_row).child(note(message, t));
            if !listening {
                return body.child(mode).into_any_element();
            }
            mode
        } else {
            mode
        };
        let body = body.child(mode);
        let client = self.mcp_page.client;
        let choices = div().flex().flex_wrap().gap(px(5.0)).children(
            Client::CHOICES
                .into_iter()
                .enumerate()
                .map(|(i, (kind, name))| {
                    let selected = kind == client;
                    div()
                        .id(("mcp-client", i))
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(if selected { t.accent } else { t.border })
                        .bg(if selected { t.accent_soft } else { t.panel_bg })
                        .text_size(t.fs_md())
                        .text_color(if selected { t.accent } else { t.text_2 })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.mcp_page.client = kind;
                            cx.notify();
                        }))
                        .child(name)
                }),
        );
        let setup = card(t)
            .child(label("客户端配置", t))
            .child(choices)
            .child(note(client.destination(), t))
            .child(note(
                "客户端接入后可以列出已保存的连接，再选择要访问的数据库。",
                t,
            ));
        let config = if http {
            client.http_config(settings.mcp_port)
        } else if let Some(command) = env::current_exe()
            .ok()
            .and_then(|p| p.into_os_string().into_string().ok())
        {
            client.config(&command, settings.mcp_read_only)
        } else {
            return body
                .child(setup.child(note(
                    "无法读取 VeloDB 可执行文件的路径，请从应用程序目录重新打开。",
                    t,
                )))
                .into_any_element();
        };
        let transport = if http { "Streamable HTTP" } else { "stdio" };
        let prompt = format!("请使用以下配置接入 VeloDB 的本地 {transport} 服务。\n\n{config}\n\n接入后调用 list_connections 列出已保存的连接。根据我指定的连接调用 list_databases，然后用 connect_database 连接目标数据库。");
        let actions = div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .child(self.mcp_copy("mcp-copy-config", "复制配置", config.clone(), t, cx))
            .child(self.mcp_copy("mcp-copy-prompt", "复制接入提示词", prompt, t, cx));
        body.child(
            setup
                .child(
                    div()
                        .p(px(10.0))
                        .rounded(px(6.0))
                        .bg(t.panel_bg)
                        .font_family(self.data.settings.font_family.clone())
                        .text_size(t.fs_sm())
                        .text_color(t.text_1)
                        .child(config),
                )
                .child(actions),
        )
        .into_any_element()
    }

    fn mcp_copy(
        &self,
        id: &'static str,
        title: &'static str,
        content: String,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .h(px(28.0))
            .px(px(10.0))
            .flex()
            .items_center()
            .gap(px(5.0))
            .rounded(px(5.0))
            .bg(t.accent_soft)
            .text_color(t.accent)
            .text_size(t.fs_md())
            .cursor_pointer()
            .hover(|d| d.bg(t.surface_2))
            .child(hgi("copy", 13.0, t.accent))
            .child(title)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(content.clone()));
                this.show_toast(format!("已{title}"), cx);
            }))
            .into_any_element()
    }

    fn mcp_tools(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let controls = card(t)
            .child(self.mcp_control(
                "允许新客户端接入",
                "关闭后会停止 HTTP 监听并断开 HTTP 会话。已启动的 stdio 进程可在客户端中结束。",
                self.toggle_pill(
                    "mcp-enable",
                    self.data.settings.mcp_enabled,
                    t,
                    cx.listener(|this, _, _, cx| {
                        this.data.settings.mcp_enabled = !this.data.settings.mcp_enabled;
                        this.save_mcp_settings(cx);
                    }),
                ),
                t,
            ))
            .child(self.mcp_control(
                "只读访问",
                "更改后 HTTP 客户端需重新连接。stdio 客户端需重新复制配置并重启服务。",
                self.toggle_pill(
                    "mcp-readonly",
                    self.data.settings.mcp_read_only,
                    t,
                    cx.listener(|this, _, _, cx| {
                        this.data.settings.mcp_read_only = !this.data.settings.mcp_read_only;
                        this.save_mcp_settings(cx);
                    }),
                ),
                t,
            ));
        let tools = [
            (
                "list_connections",
                "列出 VeloDB 中已保存的 PostgreSQL 和 MySQL 连接。",
            ),
            ("list_databases", "查看指定连接上的数据库。"),
            (
                "connect_database",
                "选择连接和数据库，供本次 MCP 会话后续查询使用。",
            ),
            (
                "list_schemas",
                "列出 schema，或指定 schema 查看其中的表和视图。",
            ),
            ("describe_table", "读取一张表的字段、索引、约束和建表 DDL。"),
            (
                "run_read_query",
                "执行 SQL 并返回行与列。只读配置会启用查询语句检查。",
            ),
            (
                "explain_query",
                "查看数据库的执行计划。PostgreSQL 会实际执行分析查询。",
            ),
        ];
        let catalog = card(t)
            .child(label("可用工具", t))
            .children(tools.map(|(name, desc)| {
                div()
                    .border_t_1()
                    .border_color(t.border)
                    .pt(px(7.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .font_family(self.data.settings.font_family.clone())
                            .text_size(t.fs_sm())
                            .text_color(t.text_1)
                            .child(name),
                    )
                    .child(note(desc, t))
            }));
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(controls)
            .child(catalog)
            .into_any_element()
    }

    fn mcp_control(
        &self,
        title: &'static str,
        detail: &'static str,
        toggle: AnyElement,
        t: &VeloTheme,
    ) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(label(title, t))
                    .child(note(detail, t)),
            )
            .child(toggle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_templates_work_without_a_connection() {
        let command = "/Applications/Dev Tools/velo'db";
        let cursor: serde_json::Value =
            serde_json::from_str(&Client::Cursor.config(command, true)).unwrap();
        assert_eq!(
            cursor["mcpServers"]["velodb"],
            json!({"command":command, "args":["--mcp-stdio", "--read-only"]})
        );
        let open: serde_json::Value =
            serde_json::from_str(&Client::OpenCode.config(command, false)).unwrap();
        assert_eq!(
            open["mcp"]["servers"]["velodb"]["command"],
            json!([command, "--mcp-stdio"])
        );
        assert_eq!(Client::Codex.config(command, true), "[mcp_servers.velodb]\ncommand = \"/Applications/Dev Tools/velo'db\"\nargs = [\"--mcp-stdio\",\"--read-only\"]");
        // Let the shell parse the arguments the same way a pasted Claude Code command does.
        let script = format!(
            "claude() {{ printf '%s\\n' \"$@\"; }}\n{}",
            Client::ClaudeCode.config(command, true)
        );
        let parsed = std::process::Command::new("sh")
            .args(["-c", &script])
            .output()
            .unwrap();
        assert!(parsed.status.success());
        assert_eq!(
            String::from_utf8(parsed.stdout)
                .unwrap()
                .lines()
                .collect::<Vec<_>>(),
            [
                "mcp",
                "add",
                "--transport",
                "stdio",
                "velodb",
                "--",
                command,
                "--mcp-stdio",
                "--read-only"
            ]
        );
    }
}
