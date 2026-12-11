use super::*;

impl VeloDbApp {
    pub(super) fn render_settings_grid(
        &self,
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = &self.data.settings;

        let mono_font = cx.theme().mono_font_family.to_string();

        let limit_ctrl = settings_segmented(
            [50usize, 100, 500, 1000]
                .into_iter()
                .map(|lim| {
                    (
                        SharedString::from(lim.to_string()),
                        s.default_limit == lim,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.settings.default_limit = lim;
                            save_settings(&this.data.settings);
                            this.maybe_auto_push_sync(cx);
                            cx.notify();
                        }))
                            as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
                    )
                })
                .collect(),
            "set-limit-seg",
            true,
            Some(&mono_font),
            p,
            t,
        );

        let null_ctrl = settings_segmented(
            ["NULL", "∅", "(null)"]
                .into_iter()
                .map(|lbl| {
                    (
                        SharedString::from(lbl),
                        s.null_label == lbl,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.settings.null_label = lbl.into();
                            save_settings(&this.data.settings);
                            this.maybe_auto_push_sync(cx);
                            cx.notify();
                        }))
                            as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
                    )
                })
                .collect(),
            "set-null-seg",
            true,
            Some(&mono_font),
            p,
            t,
        );

        let tz_ctrl = settings_segmented(
            vec![
                (
                    "UTC".into(),
                    s.timezone != "Local",
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.settings.timezone = "UTC".into();
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    })),
                ),
                (
                    tr("本地时区", "Local").into(),
                    s.timezone == "Local",
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.settings.timezone = "Local".into();
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    })),
                ),
            ],
            "set-tz-seg",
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
                tr("数据加载与导航", "LOADING & NAVIGATION"),
                settings_card(p, t)
                    .child(settings_row(
                        tr("默认分页 LIMIT", "Default Page LIMIT"),
                        tr(
                            "打开数据表时默认单页拉取的行数上限",
                            "Number of rows fetched per page when opening a table",
                        ),
                        limit_ctrl,
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("外键快捷跳转", "Foreign Key Jump"),
                        tr(
                            "在外键单元格展示跳转指示，一键定位关联表记录",
                            "Show jump icons on foreign key cells to inspect referenced rows",
                        ),
                        self.toggle_pill(
                            "set-fk-jump",
                            s.show_fk_jump,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.data.settings.show_fk_jump =
                                    !this.data.settings.show_fk_jump;
                                save_settings(&this.data.settings);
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
                tr("值格式化", "VALUE FORMATTING"),
                settings_card(p, t)
                    .child(settings_row(
                        tr("NULL 空值占位符", "NULL Placeholder"),
                        tr(
                            "空值单元格中显示的视觉占位文案",
                            "Visual placeholder rendered for NULL cell values",
                        ),
                        null_ctrl,
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("时间戳时区", "Timestamp Timezone"),
                        tr(
                            "快速填充当前时间（NOW）时使用的基准时区",
                            "Timezone used when inserting current timestamps",
                        ),
                        tz_ctrl,
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("数值千分位分隔符", "Thousands Separator"),
                        tr(
                            "为 int4 / int8 整数列启用千分位逗号（如 1,234,567）",
                            "Format int4 / int8 numeric columns with commas (e.g. 1,234,567)",
                        ),
                        self.toggle_pill(
                            "set-thousand",
                            s.thousand_sep,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.data.settings.thousand_sep =
                                    !this.data.settings.thousand_sep;
                                save_settings(&this.data.settings);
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

    pub(super) fn render_settings_editor(
        &self,
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = &self.data.settings;

        let tab_ctrl = settings_segmented(
            vec![
                (
                    tr("2 空格", "2 Spaces").into(),
                    s.tab_size <= 2,
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.settings.tab_size = 2;
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    })),
                ),
                (
                    tr("4 空格", "4 Spaces").into(),
                    s.tab_size > 2,
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.settings.tab_size = 4;
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    })),
                ),
            ],
            "set-tab-seg",
            false,
            None,
            p,
            t,
        );

        let run_ctrl = settings_segmented(
            vec![
                (
                    tr("光标所在语句", "At Cursor").into(),
                    s.run_behavior != "all",
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.settings.run_behavior = "statement".into();
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    })),
                ),
                (
                    tr("全部语句", "All Statements").into(),
                    s.run_behavior == "all",
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.settings.run_behavior = "all".into();
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    })),
                ),
            ],
            "set-run-seg",
            false,
            None,
            p,
            t,
        );

        let editor_font_size = s.editor_font_size.clamp(MIN_FONT_SIZE, MAX_EDITOR_FONT_SIZE);
        let editor_fs_ctrl = div()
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
                    .child(format!("{}px", editor_font_size)),
            )
            .child(settings_segmented(
                [11u16, 12, 13, 14, 15, 16, 18]
                    .into_iter()
                    .map(|sz| {
                        (
                            SharedString::from(sz.to_string()),
                            editor_font_size == sz,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.settings.editor_font_size = sz;
                                this.sync_component_theme(window, cx);
                                save_settings(&this.data.settings);
                                this.maybe_auto_push_sync(cx);
                                this.notify_all_views(cx);
                            }))
                                as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
                        )
                    })
                    .collect(),
                "set-ed-fs-seg",
                false,
                None,
                p,
                t,
            ))
            .into_any_element();

        div()
            .flex()
            .flex_col()
            .gap(px(22.0))
            .child(settings_section(
                tr("显示与格式化", "DISPLAY & FORMATTING"),
                settings_card(p, t)
                    .child(settings_row(
                        tr("编辑器字号", "Editor Font Size"),
                        tr(
                            "单独调整 SQL、JSON 与文档编辑器的代码字号",
                            "Adjust code font size for SQL, JSON, and document editors",
                        ),
                        editor_fs_ctrl,
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("显示行号", "Show Line Numbers"),
                        tr(
                            "在 SQL、JSON 与文档编辑器左侧显示行号槽",
                            "Display line numbers in SQL, JSON, and document editors",
                        ),
                        self.toggle_pill(
                            "set-line-nums",
                            s.show_line_numbers,
                            t,
                            cx.listener(|this, _, window, cx| {
                                this.data.settings.show_line_numbers =
                                    !this.data.settings.show_line_numbers;
                                this.sync_all_editor_line_numbers(window, cx);
                                save_settings(&this.data.settings);
                                this.maybe_auto_push_sync(cx);
                                cx.notify();
                            }),
                        ),
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("缩进宽度", "Indent Width"),
                        tr(
                            "格式化 SQL 与建表 DDL 时使用的空格缩进数",
                            "Number of spaces used when formatting SQL and DDL",
                        ),
                        tab_ctrl,
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("关键字自动大写", "Uppercase Keywords"),
                        tr(
                            "格式化 SQL 时自动将 SELECT / WHERE 等关键字转为大写",
                            "Automatically uppercase SQL keywords when formatting",
                        ),
                        self.toggle_pill(
                            "set-upper",
                            s.auto_uppercase,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.data.settings.auto_uppercase =
                                    !this.data.settings.auto_uppercase;
                                save_settings(&this.data.settings);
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
                tr("执行行为", "EXECUTION"),
                settings_card(p, t).child(settings_row(
                    tr("默认执行范围", "Default Run Scope"),
                    tr(
                        "无选中文本时按 ⌘⏎ 执行光标所在语句还是整个脚本",
                        "When nothing is selected, whether ⌘⏎ runs the statement at cursor or the full script",
                    ),
                    run_ctrl,
                    true,
                    p,
                    t,
                )),
                t,
            ))
            .into_any_element()
    }

    pub(super) fn render_settings_safety(
        &self,
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = &self.data.settings;

        let timeout_ctrl = settings_segmented(
            [
                (10_u64, tr("10s", "10s")),
                (30_u64, tr("30s", "30s")),
                (60_u64, tr("60s", "60s")),
                (120_u64, tr("120s", "120s")),
                (0_u64, tr("不限时", "Off")),
            ]
            .into_iter()
            .map(|(secs, label)| {
                (
                    SharedString::from(label),
                    s.query_timeout_secs == secs,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.data.settings.query_timeout_secs = secs;
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    }))
                        as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
                )
            })
            .collect(),
            "set-timeout-seg",
            false,
            None,
            p,
            t,
        );

        let safe_banner = div()
            .px(px(16.0))
            .py(px(12.0))
            .rounded(px(11.0))
            .bg(if s.safe_mode {
                t.green_soft
            } else {
                t.amber_soft
            })
            .border_1()
            .border_color(with_alpha(
                if s.safe_mode { t.green } else { t.amber },
                0.28,
            ))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(hgi(
                if s.safe_mode { "shield-check" } else { "alert" },
                16.0,
                if s.safe_mode { t.green } else { t.amber },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(t.fs_sm())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if s.safe_mode { t.green } else { t.amber })
                    .child(if s.safe_mode {
                        tr(
                            "写操作保护已启用：表格增删改均进入暂存区，预览 SQL 确认后再提交。",
                            "Write protection is active: table edits are staged for review before committing.",
                        )
                    } else {
                        tr(
                            "安全模式已关闭：请留意生产环境表数据的变更操作。",
                            "Safe mode is disabled: exercise caution when editing production tables.",
                        )
                    }),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(20.0))
            .child(safe_banner)
            .child(settings_section(
                tr("写操作保护", "WRITE PROTECTION"),
                settings_card(p, t).child(settings_row(
                    tr("安全模式（暂存修改）", "Safe Mode (Stage Edits)"),
                    tr(
                        "默认将表格增删改写入暂存区，手动提交后才执行写入",
                        "Stage table edits by default and execute only when explicitly committed",
                    ),
                    self.toggle_pill(
                        "set-safe-mode",
                        s.safe_mode,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.data.settings.safe_mode = !this.data.settings.safe_mode;
                            save_settings(&this.data.settings);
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
                tr("查询超时控制", "QUERY TIMEOUT"),
                settings_card(p, t).child(settings_row(
                    tr("SQL 查询超时", "SQL Query Timeout"),
                    tr(
                        "超过指定时间后自动中止 SQL 工作台查询，避免长查询拖慢连接",
                        "Automatically cancel SQL workbench queries after this duration",
                    ),
                    timeout_ctrl,
                    true,
                    p,
                    t,
                )),
                t,
            ))
            .into_any_element()
    }

    pub(super) fn render_settings_keys(
        &self,
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let font_family = cx.theme().mono_font_family.to_string();

        let groups: [(&'static str, &[(&'static str, &'static str)]); 5] = [
            (
                tr("导航与搜索", "NAVIGATION & SEARCH"),
                &[
                    (
                        tr(
                            "全局命令面板（搜表 / 切库 / 切连接 / 命令）",
                            "Command Palette (Tables / DBs / Connections / Commands)",
                        ),
                        "⌘ K",
                    ),
                    (
                        tr("全局跨表数据搜索", "Global Cross-Table Data Search"),
                        "⌘ ⇧ F",
                    ),
                    (
                        tr("全局执行日志", "Global Execution Log"),
                        "⌘ ⇧ H",
                    ),
                    (
                        tr("在当前数据表结果中查找", "Find in Current Table / Results"),
                        "⌘ F",
                    ),
                    (
                        tr("切换侧栏 / 切换右侧检视器", "Toggle Sidebar / Toggle Inspector"),
                        "⌘ B / ⌘ J",
                    ),
                    (tr("打开偏好设置", "Open Preferences"), "⌘ ,"),
                ],
            ),
            (
                tr("标签页与窗口", "TABS & WINDOWS"),
                &[
                    (tr("新建 SQL 标签页", "New SQL Tab"), "⌘ T"),
                    (
                        tr(
                            "关闭当前标签页 / 重新打开关闭的标签页",
                            "Close Tab / Reopen Closed Tab",
                        ),
                        "⌘ W / ⌘ ⇧ T",
                    ),
                    (
                        tr(
                            "切换第 1–9 个标签页 / 前后切换",
                            "Switch to Tab 1–9 / Prev & Next Tab",
                        ),
                        "⌘ 1–9 / ⌘ ⇧ [ ]",
                    ),
                    (
                        tr("新建独立窗口 / 新建连接", "New Window / New Connection"),
                        "⌘ N / ⌘ ⇧ N",
                    ),
                    (
                        tr("关闭弹窗或取消编辑", "Dismiss Modal or Cancel Edit"),
                        "Esc",
                    ),
                ],
            ),
            (
                tr("SQL 与数据操作", "SQL & DATA ACTIONS"),
                &[
                    (
                        tr("运行 SQL 查询 / 停止运行", "Run SQL Query / Stop Query"),
                        "⌘ ⏎ / ⌘ .",
                    ),
                    (
                        tr(
                            "查看执行计划 (EXPLAIN) / 格式化 SQL",
                            "Run EXPLAIN / Format SQL",
                        ),
                        "⌘ ⇧ E / ⌘ ⇧ L",
                    ),
                    (
                        tr("打开 / 保存 SQL 文件", "Open / Save SQL File"),
                        "⌘ O / ⌘ S",
                    ),
                    (
                        tr(
                            "刷新当前数据 / 监控 / ER 图",
                            "Refresh Data / Monitor / ER Diagram",
                        ),
                        "⌘ R",
                    ),
                    (
                        tr(
                            "网格内联编辑单元格 / 快速预览检视器",
                            "Edit Cell Inline / Quick Inspector Preview",
                        ),
                        "Enter / Space",
                    ),
                ],
            ),
            (
                tr("SQL 编辑器", "SQL EDITOR"),
                &[
                    (
                        tr("切换行注释 / 块注释", "Toggle Line / Block Comment"),
                        "⌘ / / ⌘ ⌥ /",
                    ),
                    (
                        tr(
                            "复制当前行或选区 / 删除当前行",
                            "Duplicate Line or Selection / Delete Line",
                        ),
                        "⌘ D / ⌘ ⇧ K",
                    ),
                    (
                        tr("上移 / 下移当前行", "Move Line Up / Down"),
                        "⌥ ↑ / ⌥ ↓",
                    ),
                    (
                        tr("选中当前行 / 切换大小写", "Select Line / Toggle Case"),
                        "⌘ L / ⌘ ⇧ U",
                    ),
                    (
                        tr("缩进 / 取消缩进", "Indent / Outdent"),
                        "⌘ ] / ⌘ [",
                    ),
                    (
                        tr("触发 SQL 自动补全", "Trigger SQL Completions"),
                        "⌃ Space",
                    ),
                    (
                        tr("编辑器内查找 / 替换", "Find / Replace in Editor"),
                        "⌘ F / ⌘ ⇧ F",
                    ),
                    (
                        tr("上下添加多光标", "Add Cursor Above / Below"),
                        "⌘ ⌥ ↑ / ⌘ ⌥ ↓",
                    ),
                ],
            ),
            (
                tr("终端与 SSH", "TERMINAL & SSH"),
                &[
                    (
                        tr("切换主页 / 资源工作台", "Toggle Home / Resources"),
                        "⌘ 0",
                    ),
                    (
                        tr("新建本地终端", "New Local Terminal"),
                        "⌘ ⌥ T",
                    ),
                    (
                        tr("向右 / 向下分屏终端", "Split Terminal Right / Down"),
                        "⌘ D / ⌘ ⇧ D",
                    ),
                    (
                        tr("终端内容查找", "Find in Terminal"),
                        "⌘ F",
                    ),
                    (
                        tr("打开文件抽屉 (SFTP / 本地)", "Toggle Files Drawer"),
                        "⌘ ⇧ E",
                    ),
                    (
                        tr("打开文件管理", "Open File Manager"),
                        "⌘ ⌥ F",
                    ),
                ],
            ),
        ];

        div()
            .flex()
            .flex_col()
            .gap(px(20.0))
            .children(groups.into_iter().map(|(title, items)| {
                let len = items.len();
                settings_section(
                    title,
                    settings_card(p, t).children(items.iter().enumerate().map(|(i, &(name, k))| {
                        let is_last = i + 1 == len;
                        div()
                            .px(px(18.0))
                            .py(px(11.0))
                            .when(!is_last, |d| d.border_b_1().border_color(p.card_divider))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(16.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(t.fs_md())
                                    .text_color(t.text_1)
                                    .child(name),
                            )
                            .child(div().flex_shrink_0().child(render_keycaps(k, &font_family, p, t)))
                    })),
                    t,
                )
            }))
            .into_any_element()
    }

}
