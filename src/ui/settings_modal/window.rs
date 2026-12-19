use super::*;
use crate::ui::app::{forced_dark_preference, VeloDbApp};
use crate::ui::menus::{CloseTab, CloseWindow, FullScreen, Minimize};
use crate::ui::platform::{apply_window_surface, window_background_appearance};
use gpui::{
    point, size, AnyWindowHandle, App, Bounds, Context, FocusHandle, Focusable, InteractiveElement,
    KeyDownEvent, ParentElement, Render, Styled, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
};
use gpui_component::input::{InputEvent, InputState};

pub(in crate::ui) struct SettingsWindowView {
    app: gpui::WeakEntity<VeloDbApp>,
    focus_handle: FocusHandle,
    last_surface: Option<(bool, u8, Option<bool>)>,
}

impl Focusable for SettingsWindowView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SettingsWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.focus_handle.clone();
        let last_surface = self.last_surface;
        let rendered = self.app.update(cx, |app, app_cx| {
            let surface_key = (
                app.data.settings.vibrancy,
                app.data.settings.effective_window_opacity(),
                forced_dark_preference(app.data.settings.theme.as_str()),
            );
            if last_surface != Some(surface_key) {
                apply_window_surface(window, surface_key.0, surface_key.1, surface_key.2);
            }
            let t = app.theme(window);
            let toast = app.data.toast.clone();
            let content = app.render_settings_window(&t, window, app_cx);

            let body = div()
                .id("settings-window-root")
                .track_focus(&focus)
                .size_full()
                .relative()
                .overflow_hidden()
                .on_key_down(app_cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                    if ev.keystroke.key == "escape" {
                        if this.data.open_dropdown.is_some() {
                            this.data.open_dropdown = None;
                            cx.notify();
                        } else {
                            this.sync_inputs = None;
                            this.settings_window = None;
                            window.remove_window();
                        }
                    }
                }))
                .on_action(app_cx.listener(|this, _: &CloseTab, window, _| {
                    this.sync_inputs = None;
                    this.settings_window = None;
                    window.remove_window();
                }))
                .on_action(app_cx.listener(|this, _: &CloseWindow, window, _| {
                    this.sync_inputs = None;
                    this.settings_window = None;
                    window.remove_window();
                }))
                .on_action(|_: &Minimize, window, _| window.minimize_window())
                .on_action(|_: &FullScreen, window, _| window.toggle_fullscreen())
                .child(content)
                .when_some(toast, |d, msg| {
                    d.child(
                        div()
                            .absolute()
                            .bottom(px(18.0))
                            .left_0()
                            .right_0()
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(7.0))
                                    .rounded_full()
                                    .bg(t.popover_bg())
                                    .border_1()
                                    .border_color(t.glass_rim_strong())
                                    .shadow(t.island_shadow())
                                    .text_size(t.fs_sm())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text_1)
                                    .child(msg),
                            ),
                    )
                })
                .into_any_element();
            (surface_key, body)
        });

        match rendered {
            Ok((surface_key, el)) => {
                self.last_surface = Some(surface_key);
                el
            }
            Err(_) => div().into_any_element(),
        }
    }
}

impl VeloDbApp {
    pub fn open_settings_window(
        &mut self,
        category: Option<SettingsCategory>,
        cx: &mut Context<Self>,
    ) {
        if let Some(cat) = category {
            self.data.settings_cat = cat;
        }
        self.data.open_dropdown = None;
        let app_weak = cx.entity().downgrade();

        // Defer window creation/activation so VeloDbApp is never double-leased
        // when the new window's builder closure initializes Settings controls.
        cx.defer(move |cx| {
            let Some(app_entity) = app_weak.upgrade() else {
                return;
            };
            let (existing, initial_vibrancy, initial_opacity, initial_forced_dark, title) = {
                let app = app_entity.read(cx);
                (
                    app.settings_window,
                    app.data.settings.vibrancy,
                    app.data.settings.effective_window_opacity(),
                    forced_dark_preference(app.data.settings.theme.as_str()),
                    tr("偏好设置", "Settings").to_owned(),
                )
            };

            if let Some(handle) = existing {
                let alive = handle.update(cx, |_, win, cx| {
                    win.activate_window();
                    apply_window_surface(
                        win,
                        initial_vibrancy,
                        initial_opacity,
                        initial_forced_dark,
                    );
                    cx.refresh_windows();
                });
                if alive.is_ok() {
                    let _ = app_entity.update(cx, |_, cx| cx.notify());
                    return;
                }
                let _ = app_entity.update(cx, |app, _| {
                    app.settings_window = None;
                });
            }

            let _ = app_entity.update(cx, |app, _| {
                app.sync_inputs = None;
            });

            let initial_bg = window_background_appearance(initial_vibrancy, initial_opacity);
            let bounds = Bounds::centered(None, size(px(880.0), px(620.0)), cx);
            let app_entity_for_open = app_entity.clone();
            let app_weak_for_win = app_entity.downgrade();

            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_background: initial_bg,
                    titlebar: Some(TitlebarOptions {
                        title: Some(title.into()),
                        appears_transparent: cfg!(target_os = "macos"),
                        traffic_light_position: cfg!(target_os = "macos")
                            .then(|| point(px(20.0), px(20.0))),
                    }),
                    app_owns_titlebar_drag: cfg!(target_os = "macos"),
                    window_min_size: Some(size(px(720.0), px(480.0))),
                    focus: true,
                    show: true,
                    ..Default::default()
                },
                move |window, cx| {
                    let focus_handle = cx.focus_handle();
                    let new_font_search = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder(tr("搜索已安装字体…", "Search installed fonts…"))
                    });
                    let new_opacity_slider = cx.new(|_| {
                        gpui_component::slider::SliderState::new()
                            .min(f32::from(crate::config::MIN_WINDOW_OPACITY))
                            .max(f32::from(crate::config::MAX_WINDOW_OPACITY))
                            .step(1.0)
                            .default_value(f32::from(initial_opacity))
                    });
                    let app_entity_for_view = app_entity_for_open.clone();
                    let settings_view = cx.new(|cx| {
                        let v = SettingsWindowView {
                            app: app_weak_for_win.clone(),
                            focus_handle: focus_handle.clone(),
                            last_surface: None,
                        };
                        cx.observe(&app_entity_for_view, |_, _, cx| cx.notify())
                            .detach();
                        cx.observe_window_appearance(window, {
                            let app_weak = app_weak_for_win.clone();
                            move |_, window, cx| {
                                let _ = app_weak.update(cx, |app, cx| {
                                    app.sync_component_theme(window, cx);
                                    app.notify_all_views(cx);
                                });
                            }
                        })
                        .detach();
                        v
                    });
                    let this_handle = window.window_handle();
                    let _ = app_entity_for_open.update(cx, |app, app_cx| {
                        app.settings_window = Some(this_handle);
                        app.font_search_input = new_font_search.clone();
                        app.opacity_slider = new_opacity_slider.clone();
                        app_cx
                            .subscribe(&new_font_search, |this, _, ev: &InputEvent, cx| {
                                if matches!(ev, InputEvent::Change) {
                                    this.notify_settings_window(cx);
                                    cx.notify();
                                }
                            })
                            .detach();
                        app_cx
                            .subscribe_in(
                                &new_opacity_slider,
                                window,
                                |this, _, ev: &gpui_component::slider::SliderEvent, window, cx| {
                                    if let gpui_component::slider::SliderEvent::Change(val) = ev {
                                        let next = val
                                            .end()
                                            .round()
                                            .clamp(
                                                f32::from(crate::config::MIN_WINDOW_OPACITY),
                                                f32::from(crate::config::MAX_WINDOW_OPACITY),
                                            )
                                            as u8;
                                        let next_vibrancy =
                                            next < crate::config::MAX_WINDOW_OPACITY;
                                        if this.data.settings.window_opacity != next
                                            || this.data.settings.vibrancy != next_vibrancy
                                        {
                                            this.data.settings.window_opacity = next;
                                            this.data.settings.vibrancy = next_vibrancy;
                                            this.sync_component_theme(window, cx);
                                            apply_window_surface(
                                                window,
                                                next_vibrancy,
                                                next,
                                                forced_dark_preference(
                                                    this.data.settings.theme.as_str(),
                                                ),
                                            );
                                            save_settings(&this.data.settings);
                                            this.sync_other_window_surfaces(
                                                Some(window.window_handle()),
                                                cx,
                                            );
                                            this.notify_all_views(cx);
                                        }
                                    }
                                },
                            )
                            .detach();
                    });

                    let root_view = cx.new(|cx| {
                        let mut root = gpui_component::Root::new(settings_view, window, cx);
                        root.style().background = Some(gpui::transparent_black().into());
                        root
                    });
                    apply_window_surface(
                        window,
                        initial_vibrancy,
                        initial_opacity,
                        initial_forced_dark,
                    );
                    root_view
                },
            );

            match opened {
                Ok(win_handle) => {
                    let any_handle: AnyWindowHandle = win_handle.into();
                    let _ = any_handle.update(cx, |_, win, cx| {
                        win.activate_window();
                        cx.refresh_windows();
                    });
                }
                Err(err) => {
                    let _ = app_entity.update(cx, |app, cx| {
                        app.show_toast(
                            tf!("无法打开设置窗口：{err}", "Could not open Settings: {err}"),
                            cx,
                        );
                    });
                }
            }
        });
        cx.notify();
    }

    pub(in crate::ui) fn sync_other_window_surfaces(
        &self,
        skip: Option<AnyWindowHandle>,
        cx: &mut gpui::App,
    ) {
        let (vibrancy, opacity, forced_dark) = (
            self.data.settings.vibrancy,
            self.data.settings.effective_window_opacity(),
            forced_dark_preference(self.data.settings.theme.as_str()),
        );
        let main = self.main_window.filter(|h| skip != Some(*h));
        let settings = self.settings_window.filter(|h| skip != Some(*h));
        cx.defer(move |cx| {
            if let Some(h) = main {
                let _ = h.update(cx, |_, win, _| {
                    apply_window_surface(win, vibrancy, opacity, forced_dark);
                });
            }
            if let Some(h) = settings {
                let _ = h.update(cx, |_, win, _| {
                    apply_window_surface(win, vibrancy, opacity, forced_dark);
                });
            }
        });
    }

    pub(in crate::ui) fn notify_settings_window(&self, cx: &mut gpui::App) {
        if self.settings_window.is_some() {
            cx.refresh_windows();
        }
    }
}
