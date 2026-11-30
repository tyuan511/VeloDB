use super::{
    app::VeloDbApp,
    state::{ActiveModal, SettingsCategory},
    theme::VeloTheme,
};
use crate::updater::{self, DownloadOutcome, PreparedUpdate, Progress, Release};
use gpui::{div, prelude::*, px, AnyElement, Context};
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
            Self::Available { .. } => Some("发现新版"),
            Self::Downloading { .. } | Self::Preparing => Some("正在更新"),
            Self::Ready { .. } => Some("更新已就绪"),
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
        let (status, action) = match &self.update_state {
            UpdateState::Idle => ("从 GitHub Release 检查稳定版本。".into(), Some("检查更新")),
            UpdateState::Checking => ("正在检查更新…".into(), None),
            UpdateState::Current => ("已是最新版本".into(), Some("重新检查")),
            UpdateState::Failed(e) => (format!("检查失败：{e}"), Some("重新检查")),
            UpdateState::Available {
                release,
                target,
                error,
            } => {
                if let Some(e) = error {
                    (
                        format!("下载 v{} 失败：{e}", release.version),
                        Some("重新下载"),
                    )
                } else if target.is_none() {
                    (
                        format!("发现 v{}，请从发布页下载适用的安装包。", release.version),
                        Some("打开发布页"),
                    )
                } else {
                    (format!("v{} 可供下载", release.version), Some("下载更新"))
                }
            }
            UpdateState::Downloading { percent, cancel } => (
                format!("正在下载更新 · {percent}%"),
                cancel.as_ref().map(|_| "取消下载"),
            ),
            UpdateState::Preparing => ("正在验证并准备安装…".into(), None),
            UpdateState::Ready { version, .. } => (
                format!("v{version} 已就绪。请先保存 SQL 并处理暂存改动，再重启安装。"),
                Some("重启并安装"),
            ),
            UpdateState::Restarting => ("正在重启…".into(), None),
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .p(px(14.0))
            .border_b_1()
            .border_color(t.border)
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(t.fs_lg())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(format!("VeloDB v{}", updater::CURRENT)),
                    )
                    .child(
                        div()
                            .text_size(t.fs_md())
                            .text_color(t.text_2)
                            .child(status),
                    ),
            )
            .when_some(action, |row, title| {
                row.child(
                    Button::new("update-action")
                        .small()
                        .primary()
                        .label(title)
                        .on_click(cx.listener(|this, _, _, cx| this.update_action(cx))),
                )
            })
            .into_any_element()
    }
}
