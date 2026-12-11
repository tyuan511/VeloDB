use super::{
    app::VeloDbApp, checkbox::checkbox_row, icons::hgi, modals::dialog_button, state::ActiveModal,
    theme::VeloTheme,
};
use crate::config::{
    config_dir,
    connection_import::{import_choices, save_selected, ImportChoice, Source},
};
use crate::i18n::tr;
use crate::tf;
use gpui::{div, img, prelude::*, px, Anchor, AnyElement, Context, Image, ImageFormat, Task};
use gpui_component::{
    button::Button,
    menu::{DropdownMenu, PopupMenuItem},
    Disableable,
};
use std::sync::{Arc, OnceLock};

#[derive(Default)]
pub(super) struct ImportDialog {
    from_manager: bool,
    preview: Option<(Source, Vec<ImportChoice>)>,
    error: Option<String>,
    reading: Option<Task<()>>,
}

impl VeloDbApp {
    pub(super) fn import_menu(
        &self,
        id: &'static str,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.import_menu_with_style(id, px(t.font_size + 23.0), t.fs_lg(), px(8.0), px(14.0), t, cx)
    }

    pub(super) fn import_menu_sized(
        &self,
        id: &'static str,
        height: gpui::Pixels,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.import_menu_with_style(id, height, t.fs_md(), px(7.0), px(10.0), t, cx)
    }

    fn import_menu_with_style(
        &self,
        id: &'static str,
        height: gpui::Pixels,
        font_size: gpui::Pixels,
        radius: gpui::Pixels,
        pad_x: gpui::Pixels,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let app = cx.weak_entity();
        let reading = self.connection_import.reading.is_some();
        let label: gpui::SharedString = if reading {
            tr("正在读取…", "Reading…")
        } else {
            tr("导入连接", "Import")
        }
        .into();
        let item_fs = t.fs_md();
        let text_color = t.text_1;
        Button::new(id)
            .accessibility_id(id)
            .accessibility_label(label.clone())
            .outline()
            .child(
                div()
                    .text_size(font_size)
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(text_color)
                    .child(label),
            )
            .child(hgi("arrow-down", 12.0, t.text_2))
            .h(height)
            .px(pad_x)
            .rounded(radius)
            .disabled(reading)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                menu = menu.min_w(px(224.0)).scrollable(true);
                for source in [
                    Source::DBeaver,
                    Source::DataGrip,
                    Source::Navicat,
                    Source::TablePlus,
                    Source::MySqlWorkbench,
                    Source::PgAdmin,
                    Source::SequelAce,
                    Source::SequelPro,
                ] {
                    let app = app.clone();
                    menu = menu.item(
                        PopupMenuItem::element(move |_, _| {
                            div()
                                .id(source.name())
                                .role(gpui::Role::Label)
                                .aria_label(source.name())
                                .h(px(34.0))
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .text_size(item_fs)
                                .text_color(text_color)
                                .child(img(source_icon(source)).size(px(22.0)))
                                .child(source.name())
                        })
                        .on_click(move |_, _, cx| {
                            let _ = app.update(cx, |app, cx| app.read_app_connections(source, cx));
                        }),
                    );
                }
                let app_ssh = app.clone();
                let app_portus = app.clone();
                menu = menu
                    .separator()
                    .item(
                        PopupMenuItem::new(tr("导入 ~/.ssh/config 主机", "Import ~/.ssh/config"))
                            .on_click(move |_, _, cx| {
                                let _ = app_ssh.update(cx, |app, cx| {
                                    app.import_ssh_config_action(cx);
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new(tr("从 Portus 导入主机/片段/隧道", "Import from Portus"))
                            .on_click(move |_, _, cx| {
                                let _ = app_portus.update(cx, |app, cx| {
                                    app.import_portus_action(cx);
                                });
                            }),
                    );
                menu
            })
            .into_any_element()
    }

    fn read_app_connections(&mut self, source: Source, cx: &mut Context<Self>) {
        let origin = self.data.active_modal.clone();
        self.data.toast = None;
        self.connection_import = ImportDialog {
            from_manager: origin == ActiveModal::ConnectionManager,
            ..Default::default()
        };
        self.connection_import.reading = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { source.read_local() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.connection_import.reading = None;
                if app.data.active_modal != origin
                    || (origin == ActiveModal::None && app.data.is_connected)
                {
                    cx.notify();
                    return;
                }
                let src_name = source.name();
                match result {
                    Ok(entries) if entries.is_empty() => {
                        app.show_toast(
                            tf!(
                                "在这台 Mac 上没有找到 {src_name} 的已保存连接",
                                "No saved {src_name} connections found on this Mac"
                            ),
                            cx,
                        );
                    }
                    Ok(entries) => {
                        let choices = import_choices(entries, &app.data.connections);
                        if choices.is_empty() {
                            app.show_toast(
                                tf!(
                                    "{src_name} 没有可导入的新连接",
                                    "No new connections to import from {src_name}"
                                ),
                                cx,
                            );
                            return;
                        }
                        app.connection_import.preview = Some((source, choices));
                        app.data.active_modal = ActiveModal::ImportConnections;
                        cx.notify();
                    }
                    Err(e) => app.show_toast(
                        tf!(
                            "读取 {src_name} 连接失败：{e:#}",
                            "Failed to read {src_name} connections: {e:#}"
                        ),
                        cx,
                    ),
                }
            });
        }));
        cx.notify();
    }

    pub(super) fn dismiss_active_modal(&mut self, cx: &mut Context<Self>) {
        let return_to_manager = self.data.active_modal == ActiveModal::ImportConnections
            && self.connection_import.from_manager;
        if self.data.active_modal == ActiveModal::SchemaDiff {
            self.schema_diff_state = None;
        }
        if self.data.active_modal == ActiveModal::ConfirmDangerousSql {
            self.data.pending_dangerous_sql = None;
        }
        if self.data.active_modal == ActiveModal::SqlParameters {
            self.sql_param_state = None;
        }
        if self.data.active_modal == ActiveModal::GlobalSearch {
            self.cancel_global_search(cx);
            self.global_search_state = None;
        }
        if self.data.active_modal == ActiveModal::DatabaseDump {
            self.cancel_db_dump(cx);
            self.db_dump_state = None;
        }
        if matches!(self.data.active_modal, ActiveModal::ExportImport { .. }) {
            self.data.import_state = crate::ui::state::ImportModalState::default();
        }
        if self.data.active_modal == ActiveModal::CreateTable {
            self.create_table_state = None;
        }
        if self.data.active_modal == ActiveModal::AlterStructure {
            self.alter_structure_state = None;
        }
        if self.data.active_modal == ActiveModal::RedisKeyEditor {
            self.redis_key_state = None;
        }
        if self.data.active_modal == ActiveModal::MongoDocEditor {
            self.mongo_doc_state = None;
        }
        if self.data.active_modal == ActiveModal::Settings {
            self.sync_inputs = None;
        }
        if matches!(self.data.active_modal, ActiveModal::NewConnection { .. }) {
            self.nc_inputs = None;
        }
        self.data.open_dropdown = None;
        self.connection_import = ImportDialog::default();
        self.data.active_modal = if return_to_manager {
            ActiveModal::ConnectionManager
        } else {
            ActiveModal::None
        };
        cx.notify();
    }

    fn save_import_selection(&mut self, cx: &mut Context<Self>) {
        let Some((_, entries)) = &self.connection_import.preview else {
            return;
        };
        let (saved, count) = match save_selected(&config_dir(), entries) {
            Ok(result) => result,
            Err(err) => {
                self.connection_import.error =
                    Some(tf!("保存连接失败：{err}", "Failed to save connections: {err}"));
                cx.notify();
                return;
            }
        };
        self.data.connections = saved;
        if count > 0 {
            self.maybe_auto_push_sync(cx);
        }
        self.dismiss_active_modal(cx);
        self.show_toast(
            tf!("已导入 {count} 个连接", "Imported {count} connection(s)"),
            cx,
        );
    }

    fn import_row(
        &self,
        index: usize,
        entry: &ImportChoice,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let config = &entry.config;
        let detail = format!(
            "{}  ·  {}",
            config.driver.display_name(),
            config.display_host()
        );
        let size = (t.font_size + 4.0).clamp(16.0, 20.0);
        let cfg_name = &config.name;
        checkbox_row(
            ("import-select", index),
            tf!("{cfg_name}，{detail}", "{cfg_name}, {detail}"),
            entry.selected,
            size,
            t,
            cx.listener(move |app, &selected, _, cx| {
                if let Some((_, entries)) = &mut app.connection_import.preview {
                    entries[index].selected = selected;
                    cx.notify();
                }
            }),
        )
        .gap(px(12.0))
        .px(px(12.0))
        .py(px(9.0))
        .rounded(px(7.0))
        .hover(|s| s.bg(t.surface_2))
        .when(entry.selected, |d| d.bg(t.row_selected))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(t.fs_lg())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(t.text_1)
                            .child(config.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(t.fs_sm())
                            .text_color(t.text_2)
                            .child(detail),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn modal_connection_import(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut body = div()
            .px(px(20.0))
            .py(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0));
        let Some((source, entries)) = &self.connection_import.preview else {
            return div().into_any_element();
        };
        let selected = entries.iter().filter(|e| e.selected).count();
        body = body
            .child(
                div()
                    .text_size(t.fs_md())
                    .text_color(t.text_2)
                    .child(tr(
                        "勾选要导入的连接。需要密码的连接可在导入后补填。",
                        "Select connections to import. Passwords can be added afterward.",
                    )),
            )
            .child(
                div().flex().flex_col().gap(px(3.0)).children(
                    entries
                        .iter()
                        .enumerate()
                        .map(|(i, e)| self.import_row(i, e, t, cx)),
                ),
            );
        let cancel = dialog_button("import-cancel", tr("取消", "Cancel"), false, t)
            .on_click(cx.listener(|app, _, _, cx| app.dismiss_active_modal(cx)));
        let save = dialog_button(
            "import-save",
            tf!("导入 {selected} 个连接", "Import {selected}"),
            true,
            t,
        )
            .disabled(selected == 0)
            .on_click(cx.listener(|app, _, _, cx| app.save_import_selection(cx)));
        let select_all = selected < entries.len();
        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(
                dialog_button(
                    "import-select-all",
                    if select_all {
                        tr("全选", "Select All")
                    } else {
                        tr("取消全选", "Deselect All")
                    },
                    false,
                    t,
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    if let Some((_, entries)) = &mut app.connection_import.preview {
                        for e in entries.iter_mut() {
                            e.selected = select_all;
                        }
                        cx.notify();
                    }
                })),
            )
            .child(div().flex().gap(px(10.0)).child(cancel).child(save));
        if let Some(error) = &self.connection_import.error {
            body = body.child(
                div()
                    .text_size(t.fs_md())
                    .text_color(t.red)
                    .child(error.clone()),
            );
        }
        let src_name = source.name();
        self.modal_shell(
            "connection-import",
            600.0,
            tf!("从 {src_name} 导入连接", "Import from {src_name}"),
            body.into_any_element(),
            Some(footer.into_any_element()),
            t,
            cx,
        )
    }
}

fn source_icon(source: Source) -> Arc<Image> {
    macro_rules! icon {
        ($name:literal) => {{
            static IMAGE: OnceLock<Arc<Image>> = OnceLock::new();
            IMAGE
                .get_or_init(|| {
                    Arc::new(Image::from_bytes(
                        ImageFormat::Png,
                        include_bytes!(concat!("../../assets/import-apps/", $name, ".png"))
                            .to_vec(),
                    ))
                })
                .clone()
        }};
    }
    match source {
        Source::DBeaver => icon!("dbeaver"),
        Source::DataGrip => icon!("datagrip"),
        Source::Navicat => icon!("navicat"),
        Source::TablePlus => icon!("tableplus"),
        Source::MySqlWorkbench => icon!("mysql-workbench"),
        Source::PgAdmin => icon!("pgadmin"),
        Source::SequelAce => icon!("sequel-ace"),
        Source::SequelPro => icon!("sequel-pro"),
    }
}
