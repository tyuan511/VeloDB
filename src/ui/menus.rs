use super::app::VeloDbApp;
use super::state::{ActiveModal, TabKind};
use gpui::{
    actions, prelude::*, App, Context, Div, KeyBinding, Menu, MenuItem, OsAction, Stateful,
    SystemMenuType,
};
use gpui_component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};

actions!(
    velodb,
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
        CommandPalette,
        GlobalSearch,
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
    ]
);

pub fn init(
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

    cx.bind_keys([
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
        KeyBinding::new("cmd-b", ToggleSidebar, None),
        KeyBinding::new("cmd-j", ToggleInspector, None),
        KeyBinding::new("cmd-r", Refresh, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("ctrl-cmd-f", FullScreen, None),
        KeyBinding::new("cmd-w", CloseTab, None),
        KeyBinding::new("cmd-shift-t", ReopenClosedTab, None),
        KeyBinding::new("cmd-shift-w", CloseWindow, None),
    ]);

    cx.set_menus([
        Menu::new("VeloDB").items([
            MenuItem::action("偏好设置…", Preferences),
            MenuItem::action("检查更新…", CheckForUpdates),
            MenuItem::separator(),
            MenuItem::os_submenu("服务", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("隐藏 VeloDB", Hide),
            MenuItem::action("隐藏其他应用", HideOthers),
            MenuItem::action("全部显示", ShowAll),
            MenuItem::separator(),
            MenuItem::action("退出 VeloDB", Quit),
        ]),
        Menu::new("连接").items([
            MenuItem::action("新建数据库连接…", NewConnection),
            MenuItem::action("管理连接…", ManageConnections),
            MenuItem::separator(),
            MenuItem::action("断开当前连接", Disconnect),
        ]),
        Menu::new("编辑").items([
            MenuItem::os_action("撤销", Undo, OsAction::Undo),
            MenuItem::os_action("重做", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("剪切", Cut, OsAction::Cut),
            MenuItem::os_action("复制", Copy, OsAction::Copy),
            MenuItem::os_action("粘贴", Paste, OsAction::Paste),
            MenuItem::os_action("全选", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("查询").items([
            MenuItem::action("新建 SQL 查询", NewQuery),
            MenuItem::action("打开 SQL 文件…", OpenSqlFile),
            MenuItem::action("保存 SQL 文件", SaveSqlFile),
            MenuItem::separator(),
            MenuItem::action("运行 SQL", RunQuery),
            MenuItem::action("停止运行", CancelQuery),
            MenuItem::action("查看执行计划（EXPLAIN）", ExplainQuery),
            MenuItem::action("格式化 SQL", FormatQuery),
            MenuItem::action("SQL 片段…", SqlSnippets),
        ]),
        Menu::new("显示").items([
            MenuItem::action("命令面板…", CommandPalette),
            MenuItem::action("全局跨表搜索…", GlobalSearch),
            MenuItem::action("刷新当前视图", Refresh),
            MenuItem::action("数据库监控", Monitor),
            MenuItem::action("表关系 ER 图", ErDiagram),
            MenuItem::separator(),
            MenuItem::action("显示或隐藏侧栏", ToggleSidebar),
            MenuItem::action("显示或隐藏检视器", ToggleInspector),
        ]),
        Menu::new("窗口").items([
            MenuItem::action("新建窗口", NewWindow),
            MenuItem::action("显示主窗口", ShowMainWindow),
            MenuItem::action("最小化", Minimize),
            MenuItem::action("切换全屏", FullScreen),
            MenuItem::separator(),
            MenuItem::action("关闭标签页", CloseTab),
            MenuItem::action("重新打开关闭的标签页", ReopenClosedTab),
            MenuItem::action("关闭窗口", CloseWindow),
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
            }));
        if !self.data.is_connected {
            return root;
        }

        let tab = self.active_tab();
        let kind = tab.map(|t| t.kind);
        root.on_action(cx.listener(|this, _: &Disconnect, _, cx| this.disconnect(cx)))
            .on_action(cx.listener(|this, _: &NewQuery, window, cx| this.add_sql_tab(window, cx)))
            .on_action(cx.listener(|this, _: &OpenSqlFile, _, cx| this.open_sql_file(cx)))
            .when(self.active_driver().supports_monitor(), |el| {
                el.on_action(cx.listener(|this, _: &Monitor, _, cx| this.open_monitor_tab(cx)))
            })
            .when(!self.active_driver().uses_json(), |el| {
                el.on_action(
                    cx.listener(|this, _: &ErDiagram, window, cx| {
                        this.open_er_diagram_tab(window, cx)
                    }),
                )
            })
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
            .when(!self.active_driver().uses_json(), |el| {
                el.on_action(cx.listener(|this, _: &GlobalSearch, window, cx| {
                    this.open_global_search_modal(window, cx);
                }))
            })
            .when(!self.recently_closed_tabs.is_empty(), |el| {
                el.on_action(cx.listener(|this, _: &ReopenClosedTab, window, cx| {
                    this.reopen_last_closed_tab(window, cx);
                }))
            })
            .when(tab.is_some(), |el| {
                el.on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                    let id = this.data.active_tab_id.clone();
                    this.close_tab(&id, window, cx);
                }))
            })
            .when(
                matches!(kind, Some(TabKind::Table | TabKind::Monitor | TabKind::ErDiagram)),
                |el| {
                    el.on_action(cx.listener(|this, _: &Refresh, _, cx| {
                        match this.active_tab().map(|tab| tab.kind) {
                            Some(TabKind::Table) => this.reload_active_table(cx),
                            Some(TabKind::Monitor) => this.refresh_monitor(cx),
                            Some(TabKind::ErDiagram) => this.refresh_er_diagram(cx),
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
                    this.focus_handle.focus(window, cx);
                    this.data.active_modal = ActiveModal::SnippetsManager;
                    cx.notify();
                }))
                .when(sql.is_loading, |el| {
                    el.on_action(cx.listener(|this, _: &CancelQuery, _, cx| {
                        this.cancel_active_sql(cx);
                    }))
                })
                .when(!sql.is_loading, |el| {
                    el.on_action(cx.listener(|this, _: &RunQuery, window, cx| {
                        this.run_active_sql(window, cx)
                    }))
                        .on_action(
                            cx.listener(|this, _: &ExplainQuery, window, cx| {
                                this.explain_active_sql(window, cx)
                            }),
                        )
                })
            })
    }
}
