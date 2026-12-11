use super::*;

impl VeloDbApp {
    pub(super) fn render_settings_terminal(
        &self,
        p: &SettingsPalette,
        t: &VeloTheme,
        _window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let s = &self.data.settings;
        let term_fs = s.terminal_font_size.clamp(10, 24);
        let term_fs_ctrl = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .px(px(7.0))
                    .py(px(3.0))
                    .rounded(px(6.0))
                    .bg(t.accent_soft)
                    .text_size(t.fs_xs())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.accent)
                    .child(format!("{term_fs}px")),
            )
            .child(settings_segmented(
                [11u16, 12, 13, 14, 15, 16, 18]
                    .into_iter()
                    .map(|sz| {
                        (
                            SharedString::from(sz.to_string()),
                            term_fs == sz,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.settings.terminal_font_size = sz;
                                save_settings(&this.data.settings);
                                this.sync_terminal_settings(window, cx);
                                this.maybe_auto_push_sync(cx);
                                cx.notify();
                            }))
                                as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
                        )
                    })
                    .collect(),
                "set-term-fs-seg",
                false,
                None,
                p,
                t,
            ))
            .into_any_element();

        let cursor_style_ctrl = settings_segmented(
            [
                ("block", tr("方块 Block", "Block")),
                ("bar", tr("竖线 Bar", "Bar")),
                ("underline", tr("下划线 Underline", "Underline")),
            ]
            .into_iter()
            .map(|(val, label)| {
                let active = s.terminal_cursor_style.eq_ignore_ascii_case(val);
                (
                    SharedString::from(label),
                    active,
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.data.settings.terminal_cursor_style = val.to_string();
                        save_settings(&this.data.settings);
                        this.sync_terminal_settings(window, cx);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    })) as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
                )
            })
            .collect(),
            "set-term-cursor-style",
            false,
            None,
            p,
            t,
        );

        let scrollback_ctrl = settings_segmented(
            [2000usize, 5000, 10_000, 50_000]
                .into_iter()
                .map(|lines| {
                    let label = if lines >= 10_000 {
                        format!("{}k", lines / 1000)
                    } else {
                        lines.to_string()
                    };
                    (
                        SharedString::from(label),
                        s.terminal_scrollback == lines,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.settings.terminal_scrollback = lines;
                            save_settings(&this.data.settings);
                            this.sync_terminal_settings(window, cx);
                            this.maybe_auto_push_sync(cx);
                            cx.notify();
                        }))
                            as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
                    )
                })
                .collect(),
            "set-term-scrollback",
            false,
            None,
            p,
            t,
        );

        let current_shell = s.terminal_shell.trim();
        let shell_ctrl = settings_segmented(
            [
                ("", tr("自动", "Auto")),
                ("/bin/zsh", "zsh"),
                ("/bin/bash", "bash"),
                ("/opt/homebrew/bin/fish", "fish"),
            ]
            .into_iter()
            .map(|(val, label)| {
                let active = current_shell == val;
                (
                    SharedString::from(label),
                    active,
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.data.settings.terminal_shell = val.to_string();
                        save_settings(&this.data.settings);
                        this.sync_terminal_settings(window, cx);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    }))
                        as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
                )
            })
            .collect(),
            "set-term-shell",
            false,
            None,
            p,
            t,
        );

        div()
            .flex()
            .flex_col()
            .gap(px(22.0))
            .child(settings_section(
                tr("外观与光标", "APPEARANCE & CURSOR"),
                settings_card(p, t)
                    .child(settings_row(
                        tr("终端字号", "Terminal Font Size"),
                        tr(
                            "单独控制本地终端与 SSH 会话的字号大小",
                            "Font size used in local terminal and SSH panes",
                        ),
                        term_fs_ctrl,
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("光标形状", "Cursor Style"),
                        tr(
                            "终端光标显示的几何形状（实时同步已打开会话）",
                            "Cursor glyph rendered in terminal panes (updates live)",
                        ),
                        cursor_style_ctrl,
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("光标闪烁", "Cursor Blink"),
                        tr(
                            "空闲时是否周期性闪烁终端光标",
                            "Blink the terminal cursor while focused",
                        ),
                        self.toggle_pill(
                            "set-term-blink",
                            s.terminal_cursor_blink,
                            t,
                            cx.listener(|this, _, window, cx| {
                                this.data.settings.terminal_cursor_blink =
                                    !this.data.settings.terminal_cursor_blink;
                                save_settings(&this.data.settings);
                                this.sync_terminal_settings(window, cx);
                                this.maybe_auto_push_sync(cx);
                                cx.notify();
                            }),
                        ),
                        true,
                        p,
                        t,
                    )),
                t,
            ))
            .child(settings_section(
                tr("SHELL 与交互", "SHELL & INTERACTION"),
                settings_card(p, t)
                    .child(settings_row(
                        tr("默认本地 Shell", "Default Local Shell"),
                        tr(
                            "新建本地终端时启动的程序；选「自动」使用系统 $SHELL",
                            "Shell binary for new local terminal tabs; Auto uses system $SHELL",
                        ),
                        shell_ctrl,
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("历史回溯行数", "Scrollback Buffer"),
                        tr(
                            "每个终端窗格内存中保留的最大输出历史行数",
                            "Maximum number of scrollback lines kept per terminal pane",
                        ),
                        scrollback_ctrl,
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("Option 键作为 Meta/Esc", "Option as Meta Key"),
                        tr(
                            "macOS 下将 Option 组合键转发为 ESC 前缀，方便 vim / readline / tmux",
                            "Send ESC prefix for Option shortcuts on macOS (useful for vim, readline, and tmux)",
                        ),
                        self.toggle_pill(
                            "set-term-meta",
                            s.terminal_option_as_meta,
                            t,
                            cx.listener(|this, _, window, cx| {
                                this.data.settings.terminal_option_as_meta =
                                    !this.data.settings.terminal_option_as_meta;
                                save_settings(&this.data.settings);
                                this.sync_terminal_settings(window, cx);
                                this.maybe_auto_push_sync(cx);
                                cx.notify();
                            }),
                        ),
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("选中即复制", "Copy on Select"),
                        tr(
                            "鼠标拖拽选区松开后自动复制到系统剪贴板",
                            "Automatically copy selected terminal text to the clipboard on mouse release",
                        ),
                        self.toggle_pill(
                            "set-term-copy",
                            s.terminal_copy_on_select,
                            t,
                            cx.listener(|this, _, window, cx| {
                                this.data.settings.terminal_copy_on_select =
                                    !this.data.settings.terminal_copy_on_select;
                                save_settings(&this.data.settings);
                                this.sync_terminal_settings(window, cx);
                                this.maybe_auto_push_sync(cx);
                                cx.notify();
                            }),
                        ),
                        true,
                        p,
                        t,
                    )),
                t,
            ))
            .into_any_element()
    }
}
