use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::checkbox_control;
use crate::ui::kit::alert_banner;
use crate::ui::modals::dialog_button;
use crate::ui::state::ActiveModal;
use crate::ui::syntax_highlighter::highlight_sql_styled_text;
use crate::ui::theme::{VeloTheme, with_alpha};
use gpui::{
    AnyElement, App, Context, InteractiveElement, ParentElement, Styled, Window, div, prelude::*,
    px,
};
use gpui_component::ActiveTheme as _;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use velodb_sql::privileges::{
    AccountAction, AccountPrivilegeRow, DbAccount, build_account_action_sql,
    list_account_grants_sql, list_accounts_sql, parse_accounts_from_result,
    parse_grants_from_result, supports_privilege_manager,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PrivilegePanelTab {
    Grants,
    CreateUser,
}

pub struct PrivilegeModalState {
    pub accounts: Vec<DbAccount>,
    pub selected_idx: Option<usize>,
    pub grants: Vec<AccountPrivilegeRow>,
    pub grants_req_id: u64,
    pub tab: PrivilegePanelTab,
    pub busy: bool,
    pub error: Option<String>,
    pub status: Option<String>,
    pub confirm_drop_user: Option<(String, String)>,
    // Create user form
    pub new_user_input: gpui::Entity<InputState>,
    pub new_host_input: gpui::Entity<InputState>,
    pub new_pass_input: gpui::Entity<InputState>,
    pub new_superuser: bool,
    // Grant/revoke form
    pub grant_table_input: gpui::Entity<InputState>,
    pub grant_privs: Vec<(&'static str, bool)>,
    pub is_revoke: bool,
}

impl VeloDbApp {
    pub fn open_privilege_manager_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !supports_privilege_manager(self.active_driver()) {
            self.show_toast(
                tr(
                    "当前数据库暂不支持账号与权限管理（支持 PostgreSQL / MySQL / MariaDB / SQL Server）",
                    "Account manager supports PostgreSQL, MySQL, MariaDB, and SQL Server",
                ),
                cx,
            );
            return;
        }
        let mk_input =
            |ph: &'static str, def: &str, window: &mut Window, cx: &mut Context<Self>| {
                let inp = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(ph)
                        .default_value(def)
                });
                cx.subscribe(&inp, |_, _, ev: &InputEvent, cx| {
                    if matches!(ev, InputEvent::Change) {
                        cx.notify();
                    }
                })
                .detach();
                inp
            };
        let new_user_input = mk_input(
            tr("用户名，如 analyst", "Username, e.g. analyst"),
            "",
            window,
            cx,
        );
        let new_host_input = mk_input(
            tr("主机，如 % 或 localhost", "Host, e.g. % or localhost"),
            "%",
            window,
            cx,
        );
        let new_pass_input = mk_input(tr("初始密码", "Initial password"), "", window, cx);
        let grant_table_input = mk_input(
            tr("表名（* 表示全部表）", "Table name (* for all)"),
            "*",
            window,
            cx,
        );

        self.privilege_state = Some(PrivilegeModalState {
            accounts: Vec::new(),
            selected_idx: None,
            grants: Vec::new(),
            grants_req_id: 0,
            tab: PrivilegePanelTab::Grants,
            busy: false,
            error: None,
            status: None,
            confirm_drop_user: None,
            new_user_input,
            new_host_input,
            new_pass_input,
            new_superuser: false,
            grant_table_input,
            grant_privs: vec![
                ("SELECT", true),
                ("INSERT", false),
                ("UPDATE", false),
                ("DELETE", false),
                ("ALL PRIVILEGES", false),
            ],
            is_revoke: false,
        });
        self.data.active_modal = ActiveModal::PrivilegeManager;
        self.refresh_privilege_accounts(cx);
    }

    pub fn refresh_privilege_accounts(&mut self, cx: &mut Context<Self>) {
        if self.privilege_state.as_ref().is_some_and(|st| st.busy) {
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let Some(sql) = list_accounts_sql(adapter.driver()) else {
            return;
        };
        if let Some(st) = self.privilege_state.as_mut() {
            st.busy = true;
            st.error = None;
        }
        cx.notify();
        let rt = self.rt.clone();
        let session = self.session_generation;
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.execute_sql(sql, true).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let mut load_first = None;
                if let Some(st) = app.privilege_state.as_mut() {
                    st.busy = false;
                    match res {
                        Ok(Ok(qr)) => {
                            st.accounts = parse_accounts_from_result(&qr);
                            if !st.accounts.is_empty() {
                                let idx = st.selected_idx.unwrap_or(0).min(st.accounts.len() - 1);
                                st.selected_idx = Some(idx);
                                load_first = Some((
                                    st.accounts[idx].username.clone(),
                                    st.accounts[idx].host.clone(),
                                ));
                            } else {
                                st.selected_idx = None;
                                st.grants.clear();
                            }
                        }
                        Ok(Err(e)) => st.error = Some(e.to_string()),
                        Err(e) => st.error = Some(e.to_string()),
                    }
                }
                if let Some((u, h)) = load_first {
                    app.load_account_grants(u, h, cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn load_account_grants(&mut self, username: String, host: String, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let driver = adapter.driver();
        let Some(sql) = list_account_grants_sql(driver, &username, &host) else {
            return;
        };
        let req_id = if let Some(st) = self.privilege_state.as_mut() {
            st.grants_req_id = st.grants_req_id.wrapping_add(1);
            st.grants_req_id
        } else {
            return;
        };
        let rt = self.rt.clone();
        let session = self.session_generation;
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.execute_sql(&sql, true).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                if let Some(st) = app.privilege_state.as_mut() {
                    if st.grants_req_id != req_id {
                        return;
                    }
                    match res {
                        Ok(Ok(qr)) => {
                            st.grants = parse_grants_from_result(driver, &qr);
                        }
                        Ok(Err(e)) => {
                            st.grants.clear();
                            st.error = Some(e.to_string());
                        }
                        Err(e) => st.error = Some(e.to_string()),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn current_privilege_action(&self, cx: &App) -> Option<AccountAction> {
        let st = self.privilege_state.as_ref()?;
        match st.tab {
            PrivilegePanelTab::CreateUser => Some(AccountAction::CreateUser {
                username: st.new_user_input.read(cx).value().to_string(),
                host: st.new_host_input.read(cx).value().to_string(),
                password: st.new_pass_input.read(cx).value().to_string(),
                superuser: st.new_superuser,
            }),
            PrivilegePanelTab::Grants => {
                let acc = st.selected_idx.and_then(|i| st.accounts.get(i))?;
                let privs: Vec<String> = st
                    .grant_privs
                    .iter()
                    .filter(|(_, on)| *on)
                    .map(|(p, _)| (*p).to_string())
                    .collect();
                let table = st.grant_table_input.read(cx).value().to_string();
                if st.is_revoke {
                    Some(AccountAction::RevokePrivileges {
                        username: acc.username.clone(),
                        host: acc.host.clone(),
                        database: self.data.current_db.clone(),
                        schema: self.data.current_schema.clone(),
                        table,
                        privileges: privs,
                    })
                } else {
                    Some(AccountAction::GrantPrivileges {
                        username: acc.username.clone(),
                        host: acc.host.clone(),
                        database: self.data.current_db.clone(),
                        schema: self.data.current_schema.clone(),
                        table,
                        privileges: privs,
                    })
                }
            }
        }
    }

    pub fn execute_privilege_action(&mut self, action: AccountAction, cx: &mut Context<Self>) {
        if self.privilege_state.as_ref().is_some_and(|st| st.busy) {
            return;
        }
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            if let Some(st) = self.privilege_state.as_mut() {
                st.error = Some(
                    tr(
                        "只读模式禁止修改账号与权限",
                        "Cannot modify accounts in read-only mode",
                    )
                    .into(),
                );
            }
            cx.notify();
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let stmts = match build_account_action_sql(adapter.driver(), &action) {
            Ok(s) => s,
            Err(e) => {
                if let Some(st) = self.privilege_state.as_mut() {
                    st.error = Some(e);
                }
                cx.notify();
                return;
            }
        };
        if let Some(st) = self.privilege_state.as_mut() {
            st.busy = true;
            st.error = None;
            st.status = None;
            st.confirm_drop_user = None;
        }
        cx.notify();
        let rt = self.rt.clone();
        let session = self.session_generation;
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    for s in &stmts {
                        adapter
                            .execute_sql(s, false)
                            .await
                            .map_err(|e| e.to_string())?;
                    }
                    Ok::<(), String>(())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let mut should_refresh = false;
                if let Some(st) = app.privilege_state.as_mut() {
                    st.busy = false;
                    match res {
                        Ok(Ok(())) => {
                            st.status = Some(
                                tr("✓ 权限操作执行成功", "✓ Privilege statement executed").into(),
                            );
                            st.tab = PrivilegePanelTab::Grants;
                            should_refresh = true;
                        }
                        Ok(Err(e)) => st.error = Some(e),
                        Err(e) => st.error = Some(e.to_string()),
                    }
                }
                if should_refresh {
                    app.refresh_privilege_accounts(cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::ui) fn modal_privilege_manager(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = self.privilege_state.as_ref() else {
            return div().into_any_element();
        };
        let driver = self.active_driver();
        let is_mysql = driver.is_mysql_family();
        let preview_action = if let Some((u, h)) = st.confirm_drop_user.as_ref() {
            Some(AccountAction::DropUser {
                username: u.clone(),
                host: h.clone(),
            })
        } else {
            self.current_privilege_action(cx)
        };
        let preview_sql = preview_action
            .and_then(|act| build_account_action_sql(driver, &act).ok())
            .map(|stmts| stmts.join("\n"));

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .when_some(st.error.as_ref(), |d, e| d.child(alert_banner(true, e.clone(), t)))
            .when_some(st.status.as_ref(), |d, s| {
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(t.green_soft)
                        .text_size(t.fs_sm())
                        .text_color(t.green)
                        .child(s.clone()),
                )
            })
            .child(
                div()
                    .h(px(360.0))
                    .flex()
                    .gap(px(12.0))
                    .child(
                        div()
                            .w(px(230.0))
                            .h_full()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(t.fs_xs())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.text_2)
                                            .child(tf!(
                                                "账号列表 ({})",
                                                "Accounts ({})",
                                                st.accounts.len()
                                            )),
                                    )
                                    .child(
                                        div()
                                            .id("priv-new-user-btn")
                                            .px(px(7.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(t.accent_soft)
                                            .text_size(t.fs_xs())
                                            .text_color(t.accent)
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(st) = this.privilege_state.as_mut() {
                                                    st.tab = PrivilegePanelTab::CreateUser;
                                                    st.confirm_drop_user = None;
                                                }
                                                cx.notify();
                                            }))
                                            .child(tr("+ 新建", "+ New")),
                                    ),
                            )
                            .child(
                                div()
                                    .id("priv-accounts-list")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scrollbar()
                                    .rounded(px(6.0))
                                    .border_1()
                                    .border_color(t.border)
                                    .bg(t.surface_1)
                                    .p(px(4.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .children(st.accounts.iter().enumerate().map(|(i, acc)| {
                                        let selected = st.selected_idx == Some(i);
                                        let label = if acc.host.is_empty() {
                                            acc.username.clone()
                                        } else {
                                            format!("{}@{}", acc.username, acc.host)
                                        };
                                        let u = acc.username.clone();
                                        let h = acc.host.clone();
                                        div()
                                            .id(("priv-acc", i))
                                            .px(px(8.0))
                                            .py(px(5.0))
                                            .rounded(px(5.0))
                                            .bg(if selected { t.accent_soft } else { gpui::transparent_black() })
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(4.0))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(st) = this.privilege_state.as_mut() {
                                                    st.selected_idx = Some(i);
                                                    st.tab = PrivilegePanelTab::Grants;
                                                    st.confirm_drop_user = None;
                                                }
                                                this.load_account_grants(u.clone(), h.clone(), cx);
                                            }))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(t.fs_sm())
                                                    .text_color(if selected { t.accent } else { t.text_1 })
                                                    .child(label),
                                            )
                                            .when(acc.is_superuser, |d| {
                                                d.child(
                                                    div()
                                                        .px(px(4.0))
                                                        .rounded(px(3.0))
                                                        .bg(t.amber_soft)
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.amber)
                                                        .child("SUPER"),
                                                )
                                            })
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .when(st.tab == PrivilegePanelTab::CreateUser, |p| {
                                p.child(
                                    div()
                                        .p(px(10.0))
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(t.border)
                                        .bg(t.surface_1)
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(t.fs_sm())
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .child(tr("新建数据库账号", "Create Database Account")),
                                        )
                                        .child(
                                            div()
                                                .h(t.control_h())
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(t.panel_bg)
                                                .border_1()
                                                .border_color(t.border)
                                                .flex()
                                                .items_center()
                                                .child(Input::new(&st.new_user_input).appearance(false).px_0().py_0().h(px(24.0)).text_size(t.fs_sm())),
                                        )
                                        .when(is_mysql, |d| {
                                            d.child(
                                                div()
                                                    .h(t.control_h())
                                                    .px(px(8.0))
                                                    .rounded(px(6.0))
                                                    .bg(t.panel_bg)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .flex()
                                                    .items_center()
                                                    .child(Input::new(&st.new_host_input).appearance(false).px_0().py_0().h(px(24.0)).text_size(t.fs_sm())),
                                            )
                                        })
                                        .child(
                                            div()
                                                .h(t.control_h())
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(t.panel_bg)
                                                .border_1()
                                                .border_color(t.border)
                                                .flex()
                                                .items_center()
                                                .child(Input::new(&st.new_pass_input).appearance(false).px_0().py_0().h(px(24.0)).text_size(t.fs_sm())),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(checkbox_control(
                                                    "priv-new-super",
                                                    tr("授予管理员权限", "Grant superuser").to_string(),
                                                    st.new_superuser,
                                                    t,
                                                    cx.listener(|this, &v, _, cx| {
                                                        if let Some(st) = this.privilege_state.as_mut() {
                                                            st.new_superuser = v;
                                                        }
                                                        cx.notify();
                                                    }),
                                                ))
                                                .child(div().text_size(t.fs_sm()).child(tr("授予超级管理员 / db_owner 权限", "Grant superuser / db_owner"))),
                                        ),
                                )
                            })
                            .when(st.tab == PrivilegePanelTab::Grants, |p| {
                                let sel_acc = st.selected_idx.and_then(|i| st.accounts.get(i));
                                p.child(
                                    div()
                                        .p(px(10.0))
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(t.border)
                                        .bg(t.surface_1)
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .child(
                                                            div()
                                                                .id("priv-mode-grant")
                                                                .px(px(8.0))
                                                                .py(px(2.0))
                                                                .rounded(px(4.0))
                                                                .bg(if !st.is_revoke { t.accent_soft } else { t.surface_2 })
                                                                .text_size(t.fs_xs())
                                                                .text_color(if !st.is_revoke { t.accent } else { t.text_2 })
                                                                .cursor_pointer()
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    if let Some(st) = this.privilege_state.as_mut() {
                                                                        st.is_revoke = false;
                                                                    }
                                                                    cx.notify();
                                                                }))
                                                                .child("GRANT"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("priv-mode-revoke")
                                                                .px(px(8.0))
                                                                .py(px(2.0))
                                                                .rounded(px(4.0))
                                                                .bg(if st.is_revoke { t.red_soft } else { t.surface_2 })
                                                                .text_size(t.fs_xs())
                                                                .text_color(if st.is_revoke { t.red } else { t.text_2 })
                                                                .cursor_pointer()
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    if let Some(st) = this.privilege_state.as_mut() {
                                                                        st.is_revoke = true;
                                                                    }
                                                                    cx.notify();
                                                                }))
                                                                .child("REVOKE"),
                                                        ),
                                                )
                                                .when_some(sel_acc, |d, acc| {
                                                    let u = acc.username.clone();
                                                    let h = acc.host.clone();
                                                    let armed = st
                                                        .confirm_drop_user
                                                        .as_ref()
                                                        .is_some_and(|(cu, ch)| cu == &u && ch == &h);
                                                    d.child(
                                                        div()
                                                            .id("priv-drop-user")
                                                            .px(px(8.0))
                                                            .py(px(2.0))
                                                            .rounded(px(4.0))
                                                            .bg(if armed { t.red } else { t.red_soft })
                                                            .text_size(t.fs_xs())
                                                            .text_color(if armed { gpui::white() } else { t.red })
                                                            .when(st.busy, |b| b.opacity(0.45))
                                                            .when(!st.busy, |b| b.cursor_pointer())
                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                if this.privilege_state.as_ref().is_some_and(|s| s.busy) {
                                                                    return;
                                                                }
                                                                if armed {
                                                                    this.execute_privilege_action(
                                                                        AccountAction::DropUser {
                                                                            username: u.clone(),
                                                                            host: h.clone(),
                                                                        },
                                                                        cx,
                                                                    );
                                                                } else if let Some(st) = this.privilege_state.as_mut() {
                                                                    st.confirm_drop_user = Some((u.clone(), h.clone()));
                                                                    cx.notify();
                                                                }
                                                            }))
                                                            .child(if armed {
                                                                tr("确认删除该账号？", "Confirm Drop User?")
                                                            } else {
                                                                tr("删除账号", "Drop User")
                                                            }),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .h(t.control_h())
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(t.panel_bg)
                                                .border_1()
                                                .border_color(t.border)
                                                .flex()
                                                .items_center()
                                                .child(Input::new(&st.grant_table_input).appearance(false).px_0().py_0().h(px(24.0)).text_size(t.fs_sm())),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .gap(px(8.0))
                                                .children(st.grant_privs.iter().enumerate().map(|(pi, (name, on))| {
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(4.0))
                                                        .text_size(t.fs_xs())
                                                        .child(checkbox_control(
                                                            ("priv-chk", pi),
                                                            (*name).to_string(),
                                                            *on,
                                                            t,
                                                            cx.listener(move |this, &v, _, cx| {
                                                                if let Some(st) = this.privilege_state.as_mut() {
                                                                    if st.busy {
                                                                        return;
                                                                    }
                                                                    st.confirm_drop_user = None;
                                                                    let toggled_is_all = st
                                                                        .grant_privs
                                                                        .get(pi)
                                                                        .is_some_and(|(n, _)| *n == "ALL PRIVILEGES");
                                                                    if let Some(entry) = st.grant_privs.get_mut(pi) {
                                                                        entry.1 = v;
                                                                    }
                                                                    if v && toggled_is_all {
                                                                        for (idx, (_, on)) in st.grant_privs.iter_mut().enumerate() {
                                                                            if idx != pi {
                                                                                *on = false;
                                                                            }
                                                                        }
                                                                    } else if v && !toggled_is_all {
                                                                        for (name, on) in st.grant_privs.iter_mut() {
                                                                            if *name == "ALL PRIVILEGES" {
                                                                                *on = false;
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                                cx.notify();
                                                            }),
                                                        ))
                                                        .child(*name)
                                                })),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("priv-grants-list")
                                        .h(px(105.0))
                                        .overflow_y_scrollbar()
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(t.border)
                                        .bg(t.surface_1)
                                        .p(px(8.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.0))
                                        .when(st.grants.is_empty(), |l| {
                                            l.child(
                                                div()
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_3)
                                                    .child(tr("暂无对象级授权记录", "No object grants found")),
                                            )
                                        })
                                        .children(st.grants.iter().take(100).map(|g| {
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .text_size(t.fs_xs())
                                                .child(
                                                    div()
                                                        .px(px(4.0))
                                                        .rounded(px(3.0))
                                                        .bg(t.accent_soft)
                                                        .text_color(t.accent)
                                                        .child(g.privilege.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_color(t.text_2)
                                                        .child(format!("{}.{}", g.scope, g.object)),
                                                )
                                        })),
                                )
                            })
                            .when_some(preview_sql, |p, sql| {
                                p.child(
                                    div()
                                        .id("priv-sql-preview")
                                        .flex_1()
                                        .min_h(px(64.0))
                                        .overflow_y_scrollbar()
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(with_alpha(t.border, 0.9))
                                        .bg(t.surface_1)
                                        .p(px(8.0))
                                        .font_family(cx.theme().mono_font_family.clone())
                                        .text_size(t.fs_xs())
                                        .child(highlight_sql_styled_text(
                                            sql,
                                            cx.theme().highlight_theme.as_ref(),
                                        )),
                                )
                            }),
                    ),
            )
            .into_any_element();

        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(
                dialog_button("priv-close", tr("关闭", "Close"), false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        this.privilege_state = None;
                        cx.notify();
                    },
                )),
            )
            .child(
                dialog_button(
                    "priv-exec",
                    if st.busy {
                        tr("执行中…", "Executing…")
                    } else {
                        tr("预览并执行 SQL", "Execute SQL")
                    },
                    true,
                    t,
                )
                .when(st.busy, |b| b.opacity(0.45))
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.privilege_state.as_ref().is_some_and(|s| s.busy) {
                        return;
                    }
                    if let Some(act) = this.current_privilege_action(cx) {
                        this.execute_privilege_action(act, cx);
                    }
                })),
            )
            .into_any_element();

        self.modal_shell(
            "privilege-manager-modal",
            760.0,
            tr("账号与权限管理", "Users & Privileges").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }
}
