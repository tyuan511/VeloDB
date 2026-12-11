use super::{
    app::VeloDbApp,
    icons::app_icon,
    settings_modal::{settings_card, settings_pill_badge, SettingsPalette},
    state::{ActiveModal, SettingsCategory},
    theme::VeloTheme,
};
use crate::i18n::tr;
use crate::tf;
use crate::updater::{self, DownloadOutcome, PreparedUpdate, Progress, Release};
use gpui::{div, img, prelude::*, px, AnyElement, Context, FontWeight};
use gpui_component::{
    button::{Button, ButtonVariants},
    Sizable,
};
use std::path::PathBuf;
use tokio::sync::{oneshot, watch};

#[derive(Default)]
pub(super) enum UpdateState {
    #[default]
    Idle,
    Checking,
    Current,
    Failed(String),
    Available {
        release: Release,
        target: Option<PathBuf>,
        error: Option<String>,
    },
    Downloading {
        percent: u8,
        cancel: Option<oneshot::Sender<()>>,
    },
    Preparing,
    Ready {
        version: String,
        update: PreparedUpdate,
    },
    Restarting,
}

impl UpdateState {
    pub(super) fn badge(&self) -> Option<&'static str> {
        match self {
            Self::Available { .. } => Some(tr("发现新版", "Update Available")),
            Self::Downloading { .. } | Self::Preparing => Some(tr("正在更新", "Updating")),
            Self::Ready { .. } => Some(tr("更新已就绪", "Update Ready")),
            _ => None,
        }
    }
}

impl VeloDbApp {
    pub(super) fn open_updates(&mut self, cx: &mut Context<Self>) {
        self.data.active_modal = ActiveModal::Settings;
        self.data.settings_cat = SettingsCategory::Updates;
        self.data.open_dropdown = None;
        cx.notify();
    }

    pub(super) fn check_updates(&mut self, cx: &mut Context<Self>) {
        if !matches!(
            self.update_state,
            UpdateState::Idle | UpdateState::Current | UpdateState::Failed(_)
        ) {
            return;
        }
        self.update_state = UpdateState::Checking;
        let task = self.rt.spawn(updater::check());
        cx.spawn(async move |this, cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update(cx, |app, cx| {
                app.update_state = match result {
                    Ok(Some(release)) => UpdateState::Available {
                        target: release
                            .asset
                            .as_ref()
                            .and_then(|_| updater::installed_bundle()),
                        release,
                        error: None,
                    },
                    Ok(None) => UpdateState::Current,
                    Err(error) => UpdateState::Failed(format!("{error:#}")),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn download_update(&mut self, cx: &mut Context<Self>) {
        let UpdateState::Available {
            release,
            target: Some(target),
            ..
        } = &self.update_state
        else {
            return;
        };
        let release = release.clone();
        let target = target.clone();
        let (tx, mut rx) = watch::channel(Progress::Download(0));
        let (cancel, cancelled) = oneshot::channel();
        self.update_state = UpdateState::Downloading {
            percent: 0,
            cancel: Some(cancel),
        };
        let task = self.rt.spawn(updater::prepare(
            release.clone(),
            target.clone(),
            tx,
            cancelled,
        ));
        cx.spawn(async move |this, cx| {
            while rx.changed().await.is_ok() {
                let progress = *rx.borrow_and_update();
                if this
                    .update(cx, |app, cx| {
                        match progress {
                            Progress::Download(n) => {
                                if let UpdateState::Downloading { percent, .. } =
                                    &mut app.update_state
                                {
                                    *percent = n;
                                }
                            }
                            Progress::Preparing => app.update_state = UpdateState::Preparing,
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update(cx, |app, cx| {
                app.update_state = match result {
                    Ok(DownloadOutcome::Ready(update)) => UpdateState::Ready {
                        version: release.version.to_string(),
                        update,
                    },
                    Ok(DownloadOutcome::Manual) => UpdateState::Available {
                        release,
                        target: None,
                        error: None,
                    },
                    Ok(DownloadOutcome::Cancelled) => UpdateState::Available {
                        release,
                        target: Some(target),
                        error: None,
                    },
                    Err(e) => UpdateState::Available {
                        release,
                        target: Some(target),
                        error: Some(format!("{e:#}")),
                    },
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn update_action(&mut self, cx: &mut Context<Self>) {
        match &mut self.update_state {
            UpdateState::Idle | UpdateState::Current | UpdateState::Failed(_) => {
                self.check_updates(cx)
            }
            UpdateState::Available {
                release,
                target: None,
                ..
            } => cx.open_url(&release.page()),
            UpdateState::Available { .. } => self.download_update(cx),
            UpdateState::Downloading { cancel, .. } => {
                if let Some(tx) = cancel.take() {
                    let _ = tx.send(());
                }
                cx.notify();
            }
            UpdateState::Ready { update, .. } => match update.restart() {
                Ok(()) => {
                    self.update_state = UpdateState::Restarting;
                    cx.quit();
                }
                Err(e) => self.show_toast(format!("{e:#}"), cx),
            },
            _ => {}
        }
    }

    pub(super) fn render_update_status(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let (status, action): (String, Option<&'static str>) = match &self.update_state {
            UpdateState::Idle => (
                tr(
                    "从 GitHub Release 检查稳定版本。",
                    "Check GitHub Releases for stable versions.",
                )
                .into(),
                Some(tr("检查更新", "Check for Updates")),
            ),
            UpdateState::Checking => (tr("正在检查更新…", "Checking for updates…").into(), None),
            UpdateState::Current => (
                tr("已是最新版本", "You're up to date").into(),
                Some(tr("重新检查", "Check Again")),
            ),
            UpdateState::Failed(e) => (
                tf!("检查失败：{e}", "Update check failed: {e}"),
                Some(tr("重新检查", "Check Again")),
            ),
            UpdateState::Available {
                release,
                target,
                error,
            } => {
                let ver = &release.version;
                if let Some(e) = error {
                    (
                        tf!("下载 v{ver} 失败：{e}", "Failed to download v{ver}: {e}"),
                        Some(tr("重新下载", "Retry Download")),
                    )
                } else if target.is_none() {
                    (
                        tf!(
                            "发现 v{ver}，请从发布页下载适用的安装包。",
                            "v{ver} is available. Download the installer from the release page."
                        ),
                        Some(tr("打开发布页", "Open Release Page")),
                    )
                } else {
                    (
                        tf!("v{ver} 可供下载", "v{ver} is available"),
                        Some(tr("下载更新", "Download Update")),
                    )
                }
            }
            UpdateState::Downloading { percent, cancel } => (
                tf!("正在下载更新 · {percent}%", "Downloading update · {percent}%"),
                cancel.as_ref().map(|_| tr("取消下载", "Cancel")),
            ),
            UpdateState::Preparing => (
                tr("正在验证并准备安装…", "Verifying and preparing update…").into(),
                None,
            ),
            UpdateState::Ready { version, .. } => (
                tf!(
                    "v{version} 已就绪。请先保存 SQL 并处理暂存改动，再重启安装。",
                    "v{version} is ready. Save your SQL and staged changes before restarting."
                ),
                Some(tr("重启并安装", "Restart & Install")),
            ),
            UpdateState::Restarting => (tr("正在重启…", "Restarting…").into(), None),
        };
        let p = SettingsPalette::from_theme(t);
        let download_pct: Option<u8> = match &self.update_state {
            UpdateState::Downloading { percent, .. } => Some(*percent),
            _ => None,
        };
        let state_badge: Option<(&'static str, gpui::Hsla, gpui::Hsla)> = match &self.update_state {
            UpdateState::Current => Some((tr("已是最新", "Up to Date"), t.green_soft, t.green)),
            UpdateState::Available { .. } => {
                Some((tr("有新版本", "Update Available"), t.accent_soft, t.accent))
            }
            UpdateState::Ready { .. } => Some((tr("待重启", "Ready"), t.green_soft, t.green)),
            UpdateState::Failed(_) => Some((tr("检查失败", "Failed"), t.red_soft, t.red)),
            _ => None,
        };

        settings_card(&p, t)
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(14.0))
                            .child(
                                img(app_icon())
                                    .size(px(48.0))
                                    .rounded(px(12.0))
                                    .shadow_md()
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(t.fs_xl())
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(t.text_1)
                                                    .child("VeloDeck"),
                                            )
                                            .child(settings_pill_badge(
                                                format!("v{}", updater::CURRENT),
                                                p.track_bg,
                                                t.text_2,
                                                t,
                                            ))
                                            .when_some(state_badge, |row, (lbl, bg, fg)| {
                                                row.child(settings_pill_badge(lbl, bg, fg, t))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.fs_sm())
                                            .text_color(t.text_2)
                                            .child(status),
                                    ),
                            ),
                    )
                    .when_some(action, |row, title| {
                        row.child(
                            Button::new("update-action")
                                .accessibility_label(title)
                                .small()
                                .primary()
                                .child(
                                    div()
                                        .text_size(t.fs_md())
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(title),
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.update_action(cx))),
                        )
                    }),
            )
            .when_some(download_pct, |card, pct| {
                let frac = (pct.min(100) as f32) / 100.0;
                card.child(
                    div()
                        .w_full()
                        .h(px(6.0))
                        .rounded_full()
                        .bg(p.track_bg)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(frac))
                                .rounded_full()
                                .bg(t.accent),
                        ),
                )
            })
            .into_any_element()
    }
}
