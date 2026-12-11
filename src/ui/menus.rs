use super::app::VeloDbApp;
use super::state::{ActiveModal, TabKind, TerminalDrawerTab};
use super::terminal::pane_tree::SplitAxis;
use super::terminal::session::TerminalStatus;
use crate::i18n::tr;
use gpui::{
    actions, prelude::*, App, Context, Div, KeyBinding, Menu, MenuItem, OsAction, Stateful,
    SystemMenuType,
};
use gpui_component::input::{Copy, Cut, Paste, Redo, SelectAll, ShowCompletions, Undo};

actions!(velodeck,
    [
        Preferences,
        CheckForUpdates,
        Hide,
        HideOthers,
        ShowAll,
        Quit,
        NewConnection,
        ManageConnections,
        Disconnect,
        NewQuery,
        OpenSqlFile,
        SaveSqlFile,
        RunQuery,
        CancelQuery,
        ExplainQuery,
        FormatQuery,
        SqlSnippets,
        ToggleLineComment,
        ToggleBlockComment,
        DuplicateLine,
        DeleteLine,
        MoveLineUp,
        MoveLineDown,
        SelectLine,
        ToggleCase,
        CommandPalette,
        GlobalSearch,
        ExecutionLog,
        Refresh,
        Monitor,
        ErDiagram,
        ToggleSidebar,
        ToggleInspector,
        NewWindow,
        ShowMainWindow,
        Minimize,
        FullScreen,
        CloseTab,
        ReopenClosedTab,
        CloseWindow,
        ToggleHomeTab,
        NewLocalTerminal,
        OpenFileManager,
        SplitTerminalRight,
        SplitTerminalDown,
        TerminalFind,
    ]
);

const fn platform_key(mac: &'static str, other: &'static str) -> &'static str {
    #[cfg(target_os = "macos")]
    {
        let _ = other;
        mac
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = mac;
        other
    }
}

pub(crate) fn default_key_bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("cmd-,", Preferences, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-n", NewWindow, None),
        KeyBinding::new("cmd-shift-n", NewConnection, None),
        KeyBinding::new("cmd-t", NewQuery, None),
        KeyBinding::new("cmd-o", OpenSqlFile, None),
        KeyBinding::new("cmd-s", SaveSqlFile, None),
        KeyBinding::new("cmd-enter", RunQuery, None),
        KeyBinding::new("cmd-.", CancelQuery, None),
        KeyBinding::new("cmd-shift-e", ExplainQuery, None),
        KeyBinding::new("cmd-shift-l", FormatQuery, None),
        KeyBinding::new("cmd-k", CommandPalette, None),
        KeyBinding::new("cmd-shift-f", GlobalSearch, None),
        KeyBinding::new("cmd-shift-h", ExecutionLog, None),
        KeyBinding::new("cmd-b", ToggleSidebar, None),
        KeyBinding::new("cmd-j", ToggleInspector, None),
        KeyBinding::new("cmd-r", Refresh, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("ctrl-cmd-f", FullScreen, None),
        KeyBinding::new("cmd-w", CloseTab, None),
        KeyBinding::new("cmd-shift-t", ReopenClosedTab, None),
        KeyBinding::new("cmd-shift-w", CloseWindow, None),
        KeyBinding::new("cmd-0", ToggleHomeTab, None),
        KeyBinding::new("cmd-alt-t", NewLocalTerminal, None),
        KeyBinding::new(platform_key("cmd-alt-f", "ctrl-alt-f"), OpenFileManager, None),
        KeyBinding::new("cmd-d", SplitTerminalRight, Some("TerminalPane")),
        KeyBinding::new("cmd-shift-d", SplitTerminalDown, Some("TerminalPane")),
        KeyBinding::new("cmd-f", TerminalFind, Some("TerminalPane")),
        KeyBinding::new(
            platform_key("cmd-/", "ctrl-/"),
            ToggleLineComment,
            Some("Input"),
        ),
        KeyBinding::new(
            platform_key("cmd-alt-/", "ctrl-alt-/"),
            ToggleBlockComment,
            Some("Input"),
        ),
        KeyBinding::new(
            platform_key("cmd-d", "ctrl-d"),
            DuplicateLine,
            Some("Input"),
        ),
        KeyBinding::new(
            platform_key("cmd-shift-k", "ctrl-shift-k"),
            DeleteLine,
            Some("Input"),
        ),
        KeyBinding::new("alt-up", MoveLineUp, Some("Input")),
        KeyBinding::new("alt-down", MoveLineDown, Some("Input")),
        KeyBinding::new(
            platform_key("cmd-l", "ctrl-l"),
            SelectLine,
            Some("Input"),
        ),
        KeyBinding::new(
            platform_key("cmd-shift-u", "ctrl-shift-u"),
            ToggleCase,
            Some("Input"),
        ),
        KeyBinding::new("ctrl-space", ShowCompletions, Some("Input")),
    ]
}

pub fn register_actions(
    cx: &mut App,
    show_main_window: impl Fn(&mut App) + 'static,
    new_window: impl Fn(&mut App) + 'static,
) {
    cx.on_action(|_: &Hide, cx| cx.hide())
        .on_action(|_: &HideOthers, cx| cx.hide_other_apps())
        .on_action(|_: &ShowAll, cx| cx.unhide_other_apps())
        .on_action(|_: &Quit, cx| cx.quit())
        .on_action(move |_: &ShowMainWindow, cx| show_main_window(cx))
        .on_action(move |_: &NewWindow, cx| new_window(cx));

    cx.bind_keys(default_key_bindings());
}

pub fn refresh_menus(cx: &mut App) {
    cx.set_menus([
        Menu::new("VeloDeck").items([
            MenuItem::action(tr("偏好设置…", "Preferences…"), Preferences),
            MenuItem::action(tr("检查更新…", "Check for Updates…"), CheckForUpdates),
            MenuItem::separator(),
            MenuItem::os_submenu(tr("服务", "Services"), SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(tr("隐藏 VeloDeck", "Hide VeloDeck"), Hide),
            MenuItem::action(tr("隐藏其他应用", "Hide Others"), HideOthers),
            MenuItem::action(tr("全部显示", "Show All"), ShowAll),
            MenuItem::separator(),
            MenuItem::action(tr("退出 VeloDeck", "Quit VeloDeck"), Quit),
        ]),
        Menu::new(tr("连接", "Connection")).items([
            MenuItem::action(tr("新建数据库连接…", "New Connection…"), NewConnection),
            MenuItem::action(tr("新建本地终端", "New Local Terminal"), NewLocalTerminal),
            MenuItem::action(tr("打开文件管理", "Open File Manager"), OpenFileManager),
            MenuItem::action(tr("管理连接…", "Manage Connections…"), ManageConnections),
            MenuItem::separator(),
            MenuItem::action(tr("断开当前连接", "Disconnect"), Disconnect),
        ]),
        Menu::new(tr("编辑", "Edit")).items([
            MenuItem::os_action(tr("撤销", "Undo"), Undo, OsAction::Undo),
            MenuItem::os_action(tr("重做", "Redo"), Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action(tr("剪切", "Cut"), Cut, OsAction::Cut),
            MenuItem::os_action(tr("复制", "Copy"), Copy, OsAction::Copy),
            MenuItem::os_action(tr("粘贴", "Paste"), Paste, OsAction::Paste),
            MenuItem::os_action(tr("全选", "Select All"), SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action(tr("切换行注释", "Toggle Line Comment"), ToggleLineComment),
            MenuItem::action(tr("切换块注释", "Toggle Block Comment"), ToggleBlockComment),
            MenuItem::action(tr("复制行或选区", "Duplicate Line or Selection"), DuplicateLine),
            MenuItem::action(tr("删除当前行", "Delete Line"), DeleteLine),
            MenuItem::action(tr("上移当前行", "Move Line Up"), MoveLineUp),
            MenuItem::action(tr("下移当前行", "Move Line Down"), MoveLineDown),
            MenuItem::action(tr("选中当前行", "Select Line"), SelectLine),
            MenuItem::action(tr("切换大小写", "Toggle Case"), ToggleCase),
        ]),
        Menu::new(tr("查询", "Query")).items([
            MenuItem::action(tr("新建 SQL 查询", "New SQL Query"), NewQuery),
            MenuItem::action(tr("打开 SQL 文件…", "Open SQL File…"), OpenSqlFile),
            MenuItem::action(tr("保存 SQL 文件", "Save SQL File"), SaveSqlFile),
            MenuItem::separator(),
            MenuItem::action(tr("运行 SQL", "Run SQL"), RunQuery),
            MenuItem::action(tr("停止运行", "Cancel Query"), CancelQuery),
            MenuItem::action(
                tr("查看执行计划（EXPLAIN）", "Explain Query (EXPLAIN)"),
                ExplainQuery,
            ),
            MenuItem::action(tr("格式化 SQL", "Format SQL"), FormatQuery),
            MenuItem::action(tr("SQL 片段…", "SQL Snippets…"), SqlSnippets),
        ]),
        Menu::new(tr("显示", "View")).items([
            MenuItem::action(tr("主页 / 资源工作台", "Home / Resources"), ToggleHomeTab),
            MenuItem::action(tr("命令面板…", "Command Palette…"), CommandPalette),
            MenuItem::action(tr("全局跨表搜索…", "Global Cross-Table Search…"), GlobalSearch),
            MenuItem::action(tr("全局执行日志…", "Global Execution Log…"), ExecutionLog),
            MenuItem::action(tr("刷新当前视图", "Refresh Current View"), Refresh),
            MenuItem::action(tr("数据库监控", "Database Monitor"), Monitor),
            MenuItem::action(tr("表关系 ER 图", "ER Diagram"), ErDiagram),
            MenuItem::separator(),
            MenuItem::action(tr("显示或隐藏侧栏", "Toggle Sidebar"), ToggleSidebar),
            MenuItem::action(tr("显示或隐藏检视器", "Toggle Inspector"), ToggleInspector),
        ]),
        Menu::new(tr("窗口", "Window")).items([
            MenuItem::action(tr("新建窗口", "New Window"), NewWindow),
            MenuItem::action(tr("显示主窗口", "Show Main Window"), ShowMainWindow),
            MenuItem::action(tr("最小化", "Minimize"), Minimize),
            MenuItem::action(tr("切换全屏", "Toggle Full Screen"), FullScreen),
            MenuItem::separator(),
            MenuItem::action(tr("关闭标签页", "Close Tab"), CloseTab),
            MenuItem::action(
                tr("重新打开关闭的标签页", "Reopen Closed Tab"),
                ReopenClosedTab,
            ),
            MenuItem::action(tr("关闭窗口", "Close Window"), CloseWindow),
        ]),
    ]);
}

impl VeloDbApp {
    pub(super) fn menu_actions(&self, root: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        let root = root
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &FullScreen, window, _| window.toggle_fullscreen())
            .on_action(|_: &CloseWindow, window, _| window.remove_window());

        // AppKit validates each item against the handlers in the focused window.
        if self.data.active_modal != ActiveModal::None {
            return root;
        }
        let root = root
            .on_action(cx.listener(|this, _: &Preferences, window, cx| {
                this.focus_handle.focus(window, cx);
                this.data.active_modal = ActiveModal::Settings;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CheckForUpdates, window, cx| {
                this.focus_handle.focus(window, cx);
                this.open_updates(cx);
                this.check_updates(cx);
            }))
            .on_action(cx.listener(|this, _: &CommandPalette, window, cx| {
                this.open_command_palette(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewConnection, window, cx| {
                this.focus_handle.focus(window, cx);
                this.open_new_connection_modal(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ManageConnections, window, cx| {
                this.focus_handle.focus(window, cx);
                this.data.active_modal = ActiveModal::ConnectionManager;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ExecutionLog, window, cx| {
                this.open_execution_log_modal(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewLocalTerminal, window, cx| {
                this.open_local_terminal_tab(None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenFileManager, window, cx| {
                this.open_local_files_tab(None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewQuery, window, cx| {
                let open_term = !this.data.is_connected
                    || this.data.show_home_tab
                    || this.active_tab().is_some_and(|t| t.kind.is_non_db_workspace());
                if open_term {
                    this.open_local_terminal_tab(None, window, cx);
                } else {
                    this.add_sql_tab(window, cx);
                }
            }));

        let has_workspace = self.has_workspace_sessions();
        let tab = self.active_tab();
        let kind = tab.map(|t| t.kind);
        let in_active_tab = !self.data.show_home_tab && tab.is_some();
        let in_terminal_tab = !self.data.show_home_tab && kind.is_some_and(|k| k.is_terminal());
        let in_db_tab = self.data.is_connected && !self.data.show_home_tab;

        let root = root
            .when(has_workspace, |el| {
                el.on_action(cx.listener(|this, _: &ToggleHomeTab, window, cx| {
                    this.toggle_home_tab(window, cx);
                }))
                .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                    this.toggle_sidebar(cx);
                }))
            })
            .when(in_active_tab, |el| {
                el.on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                    if let Some(tv) = this.active_terminal_view().cloned() {
                        if tv.update(cx, |v, cx| v.close_focused_pane(window, cx)) {
                            return;
                        }
                    }
                    let id = this.data.active_tab_id.clone();
                    this.close_tab(&id, window, cx);
                }))
            })
            .when(in_terminal_tab, |el| {
                el.on_action(cx.listener(|this, _: &SplitTerminalRight, window, cx| {
                    let is_dark = this.theme(window).is_dark;
                    let settings = this.data.settings.clone();
                    if let Some(tv) = this.active_terminal_view().cloned() {
                        tv.update(cx, |v, cx| {
                            v.split_focused(SplitAxis::Horizontal, &settings, is_dark, window, cx);
                        });
                    }
                }))
                .on_action(cx.listener(|this, _: &SplitTerminalDown, window, cx| {
                    let is_dark = this.theme(window).is_dark;
                    let settings = this.data.settings.clone();
                    if let Some(tv) = this.active_terminal_view().cloned() {
                        tv.update(cx, |v, cx| {
                            v.split_focused(SplitAxis::Vertical, &settings, is_dark, window, cx);
                        });
                    }
                }))
                .on_action(cx.listener(|this, _: &TerminalFind, window, cx| {
                    if let Some(tv) = this.active_terminal_view().cloned() {
                        tv.update(cx, |v, cx| v.toggle_search_focused(window, cx));
                    }
                }))
                .on_action(cx.listener(|this, _: &ExplainQuery, _, cx| {
                    this.toggle_terminal_drawer(TerminalDrawerTab::Files, None, cx);
                }))
                .on_action(cx.listener(|this, _: &Refresh, window, cx| {
                    if let Some(tv) = this.active_terminal_view().cloned() {
                        let status = tv.read(cx).active_status(cx);
                        if matches!(
                            status,
                            Some(TerminalStatus::Exited(_) | TerminalStatus::Error(_))
                        ) {
                            tv.update(cx, |v, cx| v.reconnect_focused(window, cx));
                        }
                    }
                }))
            });

        if !self.data.is_connected {
            return root;
        }

        let tab = self.active_tab();
        let kind = tab.map(|t| t.kind);
        root.on_action(cx.listener(|this, _: &Disconnect, _, cx| this.disconnect(cx)))
            .when(in_db_tab, |el| {
                el.on_action(cx.listener(|this, _: &OpenSqlFile, _, cx| this.open_sql_file(cx)))
                    .when(self.active_driver().supports_monitor(), |el| {
                        el.on_action(
                            cx.listener(|this, _: &Monitor, _, cx| this.open_monitor_tab(cx)),
                        )
                    })
                    .when(!self.active_driver().uses_json(), |el| {
                        el.on_action(cx.listener(|this, _: &ErDiagram, window, cx| {
                            this.open_er_diagram_tab(window, cx)
                        }))
                        .on_action(cx.listener(|this, _: &GlobalSearch, window, cx| {
                            this.open_global_search_modal(window, cx);
                        }))
                    })
                    .when(!self.recently_closed_tabs.is_empty(), |el| {
                        el.on_action(cx.listener(|this, _: &ReopenClosedTab, window, cx| {
                            this.reopen_last_closed_tab(window, cx);
                        }))
                    })
                    .when(
                        matches!(
                            kind,
                            Some(
                                TabKind::Table
                                    | TabKind::Monitor
                                    | TabKind::ErDiagram
                                    | TabKind::FileManager
                            )
                        ),
                        |el| {
                            el.on_action(cx.listener(|this, _: &Refresh, _, cx| {
                                match this.active_tab().map(|tab| tab.kind) {
                                    Some(TabKind::Table) => this.reload_active_table(cx),
                                    Some(TabKind::Monitor) => this.refresh_monitor(cx),
                                    Some(TabKind::ErDiagram) => this.refresh_er_diagram(cx),
                                    Some(TabKind::FileManager) => {
                                        this.refresh_active_file_manager(cx)
                                    }
                                    _ => {}
                                }
                            }))
                        },
                    )
                    .when(matches!(kind, Some(TabKind::Table | TabKind::Sql)), |el| {
                        el.on_action(cx.listener(|this, _: &ToggleInspector, window, cx| {
                            this.toggle_inspector(window, cx);
                        }))
                        .on_action(cx.listener(|this, _: &Copy, window, cx| {
                            if this.is_any_text_input_focused(window, cx) {
                                cx.propagate();
                            } else {
                                this.copy_active_cell(cx);
                            }
                        }))
                    })
                    .when_some(tab.and_then(|t| t.sql_state.as_ref()), |el, sql| {
                        el.on_action(cx.listener(|this, _: &SaveSqlFile, _, cx| {
                            this.save_sql_file(cx);
                        }))
                        .on_action(cx.listener(|this, _: &FormatQuery, window, cx| {
                            this.format_active_sql(window, cx);
                        }))
                        .on_action(cx.listener(|this, _: &SqlSnippets, window, cx| {
                            this.open_snippets_modal(window, cx);
                        }))
                        .when(sql.is_loading, |el| {
                            el.on_action(cx.listener(|this, _: &CancelQuery, _, cx| {
                                this.cancel_active_sql(cx);
                            }))
                        })
                        .when(!sql.is_loading, |el| {
                            let can_explain = self.active_driver().supports_explain();
                            el.on_action(cx.listener(|this, _: &RunQuery, window, cx| {
                                this.run_active_sql(window, cx)
                            }))
                            .when(can_explain, |el| {
                                el.on_action(cx.listener(|this, _: &ExplainQuery, window, cx| {
                                    this.explain_active_sql(window, cx)
                                }))
                            })
                        })
                    })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::default_key_bindings;

    #[test]
    fn default_key_bindings_parse_cleanly() {
        let bindings = default_key_bindings();
        assert!(!bindings.is_empty());
        for spec in [
            "cmd-/",
            "ctrl-/",
            "cmd-alt-/",
            "ctrl-alt-/",
            "cmd-d",
            "ctrl-d",
            "cmd-shift-k",
            "ctrl-shift-k",
            "alt-up",
            "alt-down",
            "cmd-l",
            "ctrl-l",
            "cmd-shift-u",
            "ctrl-shift-u",
            "ctrl-space",
            "cmd-0",
            "cmd-alt-t",
            "cmd-alt-f",
            "ctrl-alt-f",
            "cmd-shift-d",
            "cmd-f",
        ] {
            assert!(
                gpui::Keystroke::parse(spec).is_ok(),
                "failed to parse keystroke {spec}"
            );
        }
    }
}
