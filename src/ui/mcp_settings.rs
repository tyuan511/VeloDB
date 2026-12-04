use super::app::VeloDbApp;
use super::icons::hgi;
use super::state::{ActiveModal, SettingsCategory};
use super::theme::VeloTheme;
use crate::config::save_settings;
use gpui::{
    div, prelude::*, px, AnyElement, ClipboardItem, Context, Div, FontWeight, SharedString,
};
use serde_json::json;
use std::env;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Client {
    #[default]
    ClaudeCode,
    ClaudeDesktop,
    Cursor,
    Windsurf,
    Zed,
    Cline,
    Codex,
    GeminiCli,
    OpenCode,
}

impl Client {
    const CHOICES: [(Self, &'static str); 9] = [
        (Self::ClaudeCode, "Claude Code"),
        (Self::ClaudeDesktop, "Claude Desktop"),
        (Self::Cursor, "Cursor"),
        (Self::Windsurf, "Windsurf"),
        (Self::Zed, "Zed"),
        (Self::Cline, "Cline / Roo"),
        (Self::Codex, "Codex"),
        (Self::GeminiCli, "Gemini CLI"),
        (Self::OpenCode, "OpenCode 2"),
    ];

    fn destination(self) -> &'static str {
        match self {
            Self::ClaudeCode => "在项目根目录运行以下命令，然后在 Claude Code 的 /mcp 中查看连接。",
            Self::ClaudeDesktop => {
                "将配置合并到 ~/Library/Application Support/Claude/claude_desktop_config.json，然后重启 Claude Desktop。"
            }
            Self::Cursor => {
                "将配置合并到项目的 .cursor/mcp.json，或合并到用户的 ~/.cursor/mcp.json。"
            }
            Self::Windsurf => "将配置合并到 ~/.codeium/windsurf/mcp_config.json，然后刷新 MCP 服务。",
            Self::Zed => "将配置合并到 ~/.config/zed/settings.json 的 context_servers 字段中。",
            Self::Cline => "在 Cline / Roo Code 的 MCP Servers 设置（cline_mcp_settings.json）中粘贴以下配置。",
            Self::Codex => "将配置加入 ~/.codex/config.toml，然后重新加载 MCP 工具。",
            Self::GeminiCli => "将配置合并到 ~/.gemini/settings.json（或项目 .gemini/settings.json）。",
            Self::OpenCode => "将配置合并到项目根目录的 opencode.jsonc。",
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
            Self::ClaudeDesktop | Self::Cursor | Self::Windsurf | Self::Cline | Self::GeminiCli => {
                serde_json::to_string_pretty(&json!({
                    "mcpServers": {"velodb": {"command": command, "args": args}}
                }))
                .expect("serializable MCP configuration")
            }
            Self::Zed => serde_json::to_string_pretty(&json!({
                "context_servers": {
                    "velodb": {
                        "source": "custom",
                        "command": command,
                        "args": args
                    }
                }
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

pub(super) struct McpPage {
    client: Client,
    show_tools: bool,
}

impl McpPage {
    pub(super) fn new() -> Self {
        Self {
            client: Client::default(),
            show_tools: false,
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
    fn save_mcp_settings(&mut self, cx: &mut Context<Self>) {
        save_settings(&self.data.settings);
        self.maybe_auto_push_sync(cx);
        cx.notify();
    }

    pub(super) fn mcp_status_label(&self, _cx: &Context<Self>) -> &'static str {
        if self.data.settings.mcp_enabled {
            "MCP · stdio"
        } else {
            "MCP · 已关闭"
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
        let switcher = div()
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
        let Some(command) = env::current_exe()
            .ok()
            .and_then(|p| p.into_os_string().into_string().ok())
        else {
            return body
                .child(
                    card(t)
                        .child(label("无法读取 VeloDB 可执行文件的路径", t))
                        .child(note("请从应用程序目录重新打开 VeloDB，再生成客户端配置。", t)),
                )
                .into_any_element();
        };
        let read_only = self.data.settings.mcp_read_only;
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
        let intro = card(t)
            .child(label("通过 stdio 接入", t))
            .child(note(
                "客户端会把 VeloDB 作为 MCP 服务启动。VeloDB 不需要保持运行，退出应用后客户端仍然可以连接。",
                t,
            ));
        let setup = card(t)
            .child(label("客户端配置", t))
            .child(choices)
            .child(note(client.destination(), t))
            .child(note(
                "客户端接入后可以列出已保存的连接，再选择要访问的数据库。",
                t,
            ));
        let config = client.config(&command, read_only);
        let prompt = format!("请使用以下配置接入 VeloDB 的 stdio MCP 服务。\n\n{config}\n\n接入后调用 list_connections 列出已保存的连接。根据我指定的连接调用 list_databases，然后用 connect_database 连接目标数据库。");
        let actions = div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .child(self.mcp_copy("mcp-copy-config", "复制配置", config.clone(), t, cx))
            .child(self.mcp_copy("mcp-copy-prompt", "复制接入提示词", prompt, t, cx));
        body.child(intro)
            .child(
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
                "关闭后，客户端启动 MCP 服务时会被拒绝。已经启动的 MCP 进程不受影响，可在客户端中结束。",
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
                "写入生成的配置。更改后需重新复制配置，并在客户端中重启 MCP 服务。",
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
                "列出 VeloDB 中已保存的数据库连接。",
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
            (
                "search_objects",
                "跨 schema 按关键词模糊检索表、视图、函数等数据库对象。",
            ),
            ("describe_table", "读取一张表的字段、索引、约束和建表 DDL。"),
            (
                "sample_table_rows",
                "脱敏采样表数据：自动截断超长单元格并对密码、令牌、手机号、邮箱等敏感列做掩码。",
            ),
            (
                "get_server_health",
                "获取活跃慢查询、连接健康度、缓存命中率与最大表体积排行，辅助线上排障。",
            ),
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
        let zed: serde_json::Value =
            serde_json::from_str(&Client::Zed.config(command, true)).unwrap();
        assert_eq!(zed["context_servers"]["velodb"]["command"], command);
        for c in [
            Client::ClaudeDesktop,
            Client::Windsurf,
            Client::Cline,
            Client::GeminiCli,
        ] {
            let parsed: serde_json::Value = serde_json::from_str(&c.config(command, true)).unwrap();
            assert_eq!(parsed["mcpServers"]["velodb"]["command"], command);
        }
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
