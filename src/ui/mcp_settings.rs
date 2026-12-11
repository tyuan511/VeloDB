use super::app::VeloDbApp;
use super::icons::hgi;
use super::settings_modal::{
    settings_card, settings_pill_badge, settings_row, settings_section, settings_segmented,
    SettingsPalette,
};
use super::state::{ActiveModal, SettingsCategory};
use super::theme::{with_alpha, VeloTheme};
use crate::config::save_settings;
use crate::i18n::tr;
use crate::tf;
use gpui::{
    div, prelude::*, px, AnyElement, ClipboardItem, Context, Div, FontWeight, SharedString,
};
use gpui_component::ActiveTheme as _;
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
            Self::ClaudeCode => tr(
                "在项目根目录运行以下命令，然后在 Claude Code 的 /mcp 中查看连接。",
                "Run this command in your project root, then check the connection in Claude Code via /mcp.",
            ),
            Self::ClaudeDesktop => tr(
                "将配置合并到 ~/Library/Application Support/Claude/claude_desktop_config.json，然后重启 Claude Desktop。",
                "Merge this into ~/Library/Application Support/Claude/claude_desktop_config.json, then restart Claude Desktop.",
            ),
            Self::Cursor => tr(
                "将配置合并到项目的 .cursor/mcp.json，或合并到用户的 ~/.cursor/mcp.json。",
                "Merge this into your project's .cursor/mcp.json or user ~/.cursor/mcp.json.",
            ),
            Self::Windsurf => tr(
                "将配置合并到 ~/.codeium/windsurf/mcp_config.json，然后刷新 MCP 服务。",
                "Merge this into ~/.codeium/windsurf/mcp_config.json, then refresh MCP servers.",
            ),
            Self::Zed => tr(
                "将配置合并到 ~/.config/zed/settings.json 的 context_servers 字段中。",
                "Merge this into the context_servers field of ~/.config/zed/settings.json.",
            ),
            Self::Cline => tr(
                "在 Cline / Roo Code 的 MCP Servers 设置（cline_mcp_settings.json）中粘贴以下配置。",
                "Paste this into Cline / Roo Code MCP Servers settings (cline_mcp_settings.json).",
            ),
            Self::Codex => tr(
                "将配置加入 ~/.codex/config.toml，然后重新加载 MCP 工具。",
                "Add this to ~/.codex/config.toml, then reload MCP tools.",
            ),
            Self::GeminiCli => tr(
                "将配置合并到 ~/.gemini/settings.json（或项目 .gemini/settings.json）。",
                "Merge this into ~/.gemini/settings.json (or project .gemini/settings.json).",
            ),
            Self::OpenCode => tr(
                "将配置合并到项目根目录的 opencode.jsonc。",
                "Merge this into opencode.jsonc in your project root.",
            ),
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
                    "claude mcp add --transport stdio velodeck -- {}",
                    words.join(" ")
                )
            }
            Self::Codex => format!(
                "[mcp_servers.velodeck]\ncommand = {}\nargs = {}",
                json!(command),
                json!(args)
            )
            .replace('\u{7f}', "\\u007F"),
            Self::ClaudeDesktop | Self::Cursor | Self::Windsurf | Self::Cline | Self::GeminiCli => {
                serde_json::to_string_pretty(&json!({
                    "mcpServers": {"velodeck": {"command": command, "args": args}}
                }))
                .expect("serializable MCP configuration")
            }
            Self::Zed => serde_json::to_string_pretty(&json!({
                "context_servers": {
                    "velodeck": {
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
                    "mcp": {"servers": {"velodeck": {"type": "local", "command": command}}}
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
        .text_color(t.text_3)
        .child(text.into())
}

fn card(p: &SettingsPalette, t: &VeloTheme) -> Div {
    settings_card(p, t)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .p(px(16.0))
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
            tr("MCP · 已关闭", "MCP · Off")
        }
    }

    pub(super) fn open_mcp_settings(&mut self, cx: &mut Context<Self>) {
        self.data.active_modal = ActiveModal::Settings;
        self.data.settings_cat = SettingsCategory::Mcp;
        self.data.open_dropdown = None;
        cx.notify();
    }

    pub(super) fn render_mcp_settings(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let p = SettingsPalette::from_theme(t);
        let enabled = self.data.settings.mcp_enabled;
        let read_only = self.data.settings.mcp_read_only;

        let switcher = settings_segmented(
            vec![
                (
                    tr("客户端接入", "Client Setup").into(),
                    !self.mcp_page.show_tools,
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.mcp_page.show_tools = false;
                        this.data.open_dropdown = None;
                        cx.notify();
                    })),
                ),
                (
                    tr("访问与工具", "Access & Tools").into(),
                    self.mcp_page.show_tools,
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.mcp_page.show_tools = true;
                        this.data.open_dropdown = None;
                        cx.notify();
                    })),
                ),
            ],
            "mcp-tab-seg",
            false,
            None,
            &p,
            t,
        );

        let status_strip = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(switcher)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(settings_pill_badge(
                        if enabled {
                            tr("stdio 已启用", "stdio Enabled")
                        } else {
                            tr("已暂停接入", "Paused")
                        },
                        if enabled { t.green_soft } else { t.surface_2 },
                        if enabled { t.green } else { t.text_3 },
                        t,
                    ))
                    .when(enabled, |d| {
                        d.child(settings_pill_badge(
                            if read_only {
                                tr("只读模式", "Read-Only")
                            } else {
                                tr("可写模式", "Read / Write")
                            },
                            if read_only { t.accent_soft } else { t.amber_soft },
                            if read_only { t.accent } else { t.amber },
                            t,
                        ))
                    }),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(status_strip)
            .child(if self.mcp_page.show_tools {
                self.mcp_tools(&p, t, cx)
            } else {
                self.mcp_connect(&p, t, cx)
            })
            .into_any_element()
    }

    fn mcp_connect(
        &self,
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = div().flex().flex_col().gap(px(18.0));
        if !self.data.settings.mcp_enabled {
            return body
                .child(
                    card(p, t)
                        .child(label(
                            tr("已暂停接入新客户端", "New Client Connections Paused"),
                            t,
                        ))
                        .child(note(
                            tr(
                                "在「访问与工具」中开启接入，再生成客户端配置。",
                                "Enable client access in \"Access & Tools\" to generate client configuration.",
                            ),
                            t,
                        )),
                )
                .into_any_element();
        }
        let Some(command) = env::current_exe()
            .ok()
            .and_then(|p| p.into_os_string().into_string().ok())
        else {
            return body
                .child(
                    card(p, t)
                        .child(label(
                            tr(
                                "无法读取 VeloDeck 可执行文件的路径",
                                "Unable to Read VeloDeck Executable Path",
                            ),
                            t,
                        ))
                        .child(note(
                            tr(
                                "请从应用程序目录重新打开 VeloDeck，再生成客户端配置。",
                                "Reopen VeloDeck from the Applications folder and try again.",
                            ),
                            t,
                        )),
                )
                .into_any_element();
        };
        let read_only = self.data.settings.mcp_read_only;
        let client = self.mcp_page.client;
        let client_name = Client::CHOICES
            .iter()
            .find(|(k, _)| *k == client)
            .map(|(_, n)| *n)
            .unwrap_or("MCP");

        let choices = div().flex().flex_wrap().gap(px(6.0)).children(
            Client::CHOICES
                .into_iter()
                .enumerate()
                .map(|(i, (kind, name))| {
                    let selected = kind == client;
                    div()
                        .id(("mcp-client", i))
                        .h(px(28.0))
                        .px(px(11.0))
                        .rounded(px(7.0))
                        .border_1()
                        .border_color(if selected { t.accent } else { p.card_border })
                        .bg(if selected { t.accent_soft } else { p.track_bg })
                        .text_size(t.fs_sm())
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if selected { t.accent } else { t.text_2 })
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .when(!selected, |d| d.hover(|s| s.border_color(t.border_strong).text_color(t.text_1)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.mcp_page.client = kind;
                            cx.notify();
                        }))
                        .child(name)
                }),
        );

        let intro = div()
            .px(px(16.0))
            .py(px(12.0))
            .rounded(px(11.0))
            .bg(t.accent_soft)
            .border_1()
            .border_color(with_alpha(t.accent, 0.22))
            .flex()
            .items_start()
            .gap(px(10.0))
            .child(div().pt(px(2.0)).child(hgi("plug", 15.0, t.accent)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(t.fs_md())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_1)
                            .child(tr("通过 stdio 按需启动接入", "On-Demand stdio Integration")),
                    )
                    .child(
                        div()
                            .text_size(t.fs_sm())
                            .text_color(t.text_2)
                            .child(tr(
                                "AI 客户端会自动将 VeloDeck 作为 MCP 服务启动，无需保持 VeloDeck 窗口打开即可查询已保存的连接。",
                                "AI clients launch VeloDeck on demand as an MCP server — VeloDeck does not need to stay open.",
                            )),
                    ),
            );

        let config = client.config(&command, read_only);
        let prompt = tf!(
            "请使用以下配置接入 VeloDeck 的 stdio MCP 服务。\n\n{config}\n\n接入后调用 list_connections 列出已保存的连接。根据我指定的连接调用 list_databases，然后用 connect_database 连接目标数据库。",
            "Use the following configuration to connect to VeloDeck's stdio MCP server.\n\n{config}\n\nAfter connecting, call list_connections to list saved connections, call list_databases for the connection I specify, then use connect_database to connect to the target database."
        );

        let code_box = div()
            .w_full()
            .rounded(px(9.0))
            .border_1()
            .border_color(p.card_border)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(p.code_header_bg)
                    .border_b_1()
                    .border_color(p.card_divider)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_3)
                            .child(client_name),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(self.mcp_copy(
                                "mcp-copy-config",
                                tr("复制配置", "Copy Config"),
                                tr("已复制配置", "Config copied"),
                                config.clone(),
                                true,
                                p,
                                t,
                                cx,
                            ))
                            .child(self.mcp_copy(
                                "mcp-copy-prompt",
                                tr("复制接入提示词", "Copy Prompt"),
                                tr("已复制接入提示词", "Setup prompt copied"),
                                prompt,
                                false,
                                p,
                                t,
                                cx,
                            )),
                    ),
            )
            .child(
                div()
                    .p(px(12.0))
                    .bg(p.code_bg)
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(t.fs_sm())
                    .text_color(t.text_1)
                    .child(config),
            );

        let setup = settings_section(
            tr("选择客户端并生成配置", "CLIENT CONFIGURATION"),
            card(p, t)
                .child(choices)
                .child(note(client.destination(), t))
                .child(code_box),
            t,
        );

        body.child(intro).child(setup).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn mcp_copy(
        &self,
        id: &'static str,
        title: &'static str,
        toast: &'static str,
        content: String,
        primary: bool,
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .h(px(25.0))
            .px(px(10.0))
            .flex()
            .items_center()
            .gap(px(5.0))
            .rounded(px(6.0))
            .bg(if primary { t.accent_soft } else { p.card_bg })
            .border_1()
            .border_color(if primary {
                with_alpha(t.accent, 0.26)
            } else {
                p.card_border
            })
            .text_color(if primary { t.accent } else { t.text_2 })
            .text_size(t.fs_xs())
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .hover(|d| {
                if primary {
                    d.bg(with_alpha(t.accent, 0.22))
                } else {
                    d.border_color(t.border_strong).text_color(t.text_1)
                }
            })
            .child(hgi("copy", 12.0, if primary { t.accent } else { t.text_3 }))
            .child(title)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(content.clone()));
                this.show_toast(toast, cx);
            }))
            .into_any_element()
    }

    fn mcp_tools(
        &self,
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let controls = settings_section(
            tr("访问控制", "ACCESS CONTROL"),
            settings_card(p, t)
                .child(settings_row(
                    tr("允许新客户端接入", "Allow New Clients"),
                    tr(
                        "关闭后，客户端启动 MCP 服务时会被拒绝；已运行的进程不受影响",
                        "When disabled, new MCP launches are rejected; running processes remain active",
                    ),
                    self.toggle_pill(
                        "mcp-enable",
                        self.data.settings.mcp_enabled,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.data.settings.mcp_enabled = !this.data.settings.mcp_enabled;
                            this.save_mcp_settings(cx);
                        }),
                    ),
                    false,
                    p,
                    t,
                ))
                .child(settings_row(
                    tr("只读访问", "Read-Only Access"),
                    tr(
                        "写入生成的配置。更改后需重新复制配置并在客户端重启 MCP 服务",
                        "Included in generated config. Re-copy config and restart client MCP server after changing",
                    ),
                    self.toggle_pill(
                        "mcp-readonly",
                        self.data.settings.mcp_read_only,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.data.settings.mcp_read_only = !this.data.settings.mcp_read_only;
                            this.save_mcp_settings(cx);
                        }),
                    ),
                    true,
                    p,
                    t,
                )),
            t,
        );
        let tools = [
            (
                "list_connections",
                tr(
                    "列出 VeloDeck 中已保存的数据库连接。",
                    "List saved database connections in VeloDeck.",
                ),
            ),
            (
                "list_databases",
                tr(
                    "查看指定连接上的数据库。",
                    "List databases available on a connection.",
                ),
            ),
            (
                "connect_database",
                tr(
                    "选择连接和数据库，供本次 MCP 会话后续查询使用。",
                    "Select a connection and database for subsequent queries in this MCP session.",
                ),
            ),
            (
                "list_schemas",
                tr(
                    "列出 schema，或指定 schema 查看其中的表和视图。",
                    "List schemas, or list tables and views within a schema.",
                ),
            ),
            (
                "search_objects",
                tr(
                    "跨 schema 按关键词模糊检索表、视图、函数等数据库对象。",
                    "Fuzzy-search tables, views, functions, and other objects across schemas.",
                ),
            ),
            (
                "describe_table",
                tr(
                    "读取一张表的字段、索引、约束和建表 DDL。",
                    "Inspect columns, indexes, constraints, and CREATE TABLE DDL.",
                ),
            ),
            (
                "sample_table_rows",
                tr(
                    "脱敏采样表数据：自动截断超长单元格并对密码、令牌、手机号、邮箱等敏感列做掩码。",
                    "Sample table rows safely: truncates long cells and masks sensitive columns (passwords, tokens, phones, emails).",
                ),
            ),
            (
                "get_server_health",
                tr(
                    "获取活跃慢查询、连接健康度、缓存命中率与最大表体积排行，辅助线上排障。",
                    "Fetch active slow queries, connection health, cache hit ratio, and largest tables for diagnostics.",
                ),
            ),
            (
                "run_read_query",
                tr(
                    "执行 SQL 并返回行与列。只读配置会启用查询语句检查。",
                    "Execute SQL and return rows and columns. Read-only mode enforces query validation.",
                ),
            ),
            (
                "explain_query",
                tr(
                    "查看数据库的执行计划。PostgreSQL 会实际执行分析查询。",
                    "Inspect the database execution plan. PostgreSQL runs EXPLAIN ANALYZE.",
                ),
            ),
            (
                "list_resources",
                tr(
                    "统一列出数据库、SSH 主机与对象存储资源。",
                    "List unified resources across databases, SSH hosts, and object storage.",
                ),
            ),
            (
                "list_hosts",
                tr(
                    "列出允许 MCP 访问的已保存 SSH 主机（不含密钥与密码）。",
                    "List saved SSH hosts with MCP access enabled (excluding secrets).",
                ),
            ),
            (
                "open_host_session",
                tr(
                    "打开到指定 SSH 主机的可复用会话，返回 session_id。",
                    "Open a reusable SSH session to a saved host and return session_id.",
                ),
            ),
            (
                "execute_command",
                tr(
                    "在已打开的 SSH 会话上执行命令（只读会话或只读主机拒绝执行）。",
                    "Execute a shell command on an open SSH session (rejected in read-only mode).",
                ),
            ),
            (
                "close_host_session",
                tr(
                    "关闭并断开指定 SSH 会话。",
                    "Disconnect and close an open SSH host session.",
                ),
            ),
            (
                "sftp_list",
                tr(
                    "通过 SFTP 列出远程目录内容。",
                    "List remote directory entries on an open SSH host via SFTP.",
                ),
            ),
            (
                "sftp_read",
                tr(
                    "通过 SFTP 读取远程文件内容（支持 utf8 / base64）。",
                    "Read remote file content via SFTP (utf8 or base64 encoding).",
                ),
            ),
            (
                "sftp_write",
                tr(
                    "通过 SFTP 写入远程文件（只读会话或只读主机拒绝写入）。",
                    "Write remote file content via SFTP (rejected in read-only mode).",
                ),
            ),
            (
                "list_object_storages",
                tr(
                    "列出允许 MCP 访问的 S3 / R2 / OSS / MinIO 对象存储资源（不含密钥）。",
                    "List saved S3 / R2 / OSS / MinIO object storages with MCP access enabled (excluding secrets).",
                ),
            ),
            (
                "s3_list",
                tr(
                    "按目录前缀与游标分页列出对象存储桶中的文件与目录。",
                    "List objects and prefixes in an S3 bucket with optional cursor pagination.",
                ),
            ),
            (
                "s3_read",
                tr(
                    "读取对象存储中的对象内容（支持 utf8 / base64）。",
                    "Read object content from S3 storage (utf8 or base64 encoding).",
                ),
            ),
            (
                "s3_write",
                tr(
                    "向对象存储写入或覆盖对象（只读会话或只读存储拒绝写入）。",
                    "Write object content to S3 storage (rejected in read-only mode).",
                ),
            ),
            (
                "s3_metadata",
                tr(
                    "查看对象的 HEAD 元数据（Content-Type、ETag、存储类型与自定义头）。",
                    "Inspect object HEAD metadata (content type, ETag, storage class, custom headers).",
                ),
            ),
        ];
        let total = tools.len();
        let catalog = settings_section(
            tr("可用 MCP 工具（23 项）", "AVAILABLE MCP TOOLS (23)"),
            settings_card(p, t).children(tools.into_iter().enumerate().map(|(i, (name, desc))| {
                let is_last = i + 1 == total;
                div()
                    .px(px(16.0))
                    .py(px(11.0))
                    .when(!is_last, |d| d.border_b_1().border_color(p.card_divider))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .px(px(7.0))
                                    .py(px(2.0))
                                    .rounded(px(5.0))
                                    .bg(p.track_bg)
                                    .border_1()
                                    .border_color(p.card_border)
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_size(t.fs_xs())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.accent)
                                    .child(name),
                            ),
                    )
                    .child(note(desc, t))
            })),
            t,
        );
        div()
            .flex()
            .flex_col()
            .gap(px(20.0))
            .child(controls)
            .child(catalog)
            .into_any_element()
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
            cursor["mcpServers"]["velodeck"],
            json!({"command":command, "args":["--mcp-stdio", "--read-only"]})
        );
        let open: serde_json::Value =
            serde_json::from_str(&Client::OpenCode.config(command, false)).unwrap();
        assert_eq!(
            open["mcp"]["servers"]["velodeck"]["command"],
            json!([command, "--mcp-stdio"])
        );
        let zed: serde_json::Value =
            serde_json::from_str(&Client::Zed.config(command, true)).unwrap();
        assert_eq!(zed["context_servers"]["velodeck"]["command"], command);
        for c in [
            Client::ClaudeDesktop,
            Client::Windsurf,
            Client::Cline,
            Client::GeminiCli,
        ] {
            let parsed: serde_json::Value = serde_json::from_str(&c.config(command, true)).unwrap();
            assert_eq!(parsed["mcpServers"]["velodeck"]["command"], command);
        }
        assert_eq!(Client::Codex.config(command, true), "[mcp_servers.velodeck]\ncommand = \"/Applications/Dev Tools/velo'db\"\nargs = [\"--mcp-stdio\",\"--read-only\"]");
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
                "velodeck",
                "--",
                command,
                "--mcp-stdio",
                "--read-only"
            ]
        );
    }
}
