use super::*;

impl VeloDbApp {
    pub(super) fn render_settings_sync(
        &self,
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sync = &self.data.sync_config;
        let busy = self.data.sync_busy;
        let conn_count = self.data.connections.len();
        let ssh_count = self.data.ssh_resources.len();
        let s3_count = self.data.object_storage_resources.len();
        let Some(si) = self.sync_inputs.as_ref() else {
            return div().into_any_element();
        };

        let field_box = |label: &'static str, input: &gpui::Entity<InputState>| {
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(t.fs_sm())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text_2)
                        .child(label),
                )
                .child(
                    div()
                        .rounded(px(8.0))
                        .bg(p.input_bg)
                        .border_1()
                        .border_color(p.card_border)
                        .px(px(10.0))
                        .py(px(2.0))
                        .child(
                            Input::new(input)
                                .appearance(false)
                                .px_0()
                                .py_0()
                                .h(t.control_h())
                                .text_size(t.fs_md()),
                        ),
                )
        };

        let provider_ctrl = settings_segmented(
            [SyncProvider::S3, SyncProvider::WebDav]
                .into_iter()
                .map(|prov| {
                    (
                        SharedString::from(prov.display_name()),
                        sync.provider == prov,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.sync_config.provider = prov;
                            save_sync_config(&this.data.sync_config);
                            cx.notify();
                        }))
                            as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
                    )
                })
                .collect(),
            "sync-prov-seg",
            false,
            None,
            p,
            t,
        );

        let provider_form: AnyElement = match sync.provider {
            SyncProvider::S3 => settings_section(
                tr(
                    "S3 兼容存储配置 · AWS S3 / R2 / MinIO / OSS / COS",
                    "S3-COMPATIBLE STORAGE · AWS S3 / R2 / MINIO / OSS / COS",
                ),
                settings_card(p, t)
                    .p(px(18.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap(px(12.0))
                            .children([
                                field_box(tr("Endpoint 地址", "Endpoint URL"), &si.s3_endpoint),
                                field_box(tr("Region 区域", "Region"), &si.s3_region),
                                field_box(tr("Bucket 存储桶", "Bucket"), &si.s3_bucket),
                                field_box(tr("远端对象路径 (Object Key)", "Object Key"), &si.s3_key),
                                field_box("Access Key ID", &si.s3_ak),
                                field_box("Secret Access Key", &si.s3_sk),
                            ]),
                    )
                    .child(field_box(
                        tr(
                            "Session Token（可选，临时凭证使用）",
                            "Session Token (Optional, for temporary credentials)",
                        ),
                        &si.s3_token,
                    ))
                    .child(
                        div()
                            .pt(px(10.0))
                            .border_t_1()
                            .border_color(p.card_divider)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(16.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(t.fs_md())
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .child(tr("Path-Style 路径风格访问", "Path-Style Access")),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.fs_sm())
                                            .text_color(t.text_3)
                                            .child(tr(
                                                "MinIO / R2 / 自建 S3 推荐开启；OSS 等可按需关闭",
                                                "Recommended for MinIO / R2 / self-hosted S3; disable if required by OSS",
                                            )),
                                    ),
                            )
                            .child(self.toggle_pill(
                                "set-sync-path-style",
                                sync.s3.path_style,
                                t,
                                cx.listener(|this, _, _, cx| {
                                    this.data.sync_config.s3.path_style =
                                        !this.data.sync_config.s3.path_style;
                                    save_sync_config(&this.data.sync_config);
                                    cx.notify();
                                }),
                            )),
                    ),
                t,
            )
            .into_any_element(),

            SyncProvider::WebDav => settings_section(
                tr(
                    "WebDAV 配置 · 坚果云 / Nextcloud / Synology / Alist",
                    "WEBDAV SETTINGS · NEXTCLOUD / OWNCLOUD / SYNOLOGY / ALIST",
                ),
                settings_card(p, t)
                    .p(px(18.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(field_box(tr("WebDAV 服务地址 (Endpoint URL)", "WebDAV Endpoint URL"), &si.dav_endpoint))
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap(px(12.0))
                            .child(field_box(tr("用户名", "Username"), &si.dav_user))
                            .child(field_box(tr("密码 / 应用专用密码", "Password / App Password"), &si.dav_pass)),
                    )
                    .child(field_box(
                        tr(
                            "远端文件路径（自动创建父目录）",
                            "Remote File Path (parent folders auto-created)",
                        ),
                        &si.dav_path,
                    )),
                t,
            )
            .into_any_element(),
        };

        let strategy_ctrl = settings_segmented(
            vec![
                (
                    tr("合并保留本地", "Merge").into(),
                    sync.pull_strategy == SyncPullStrategy::Merge,
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.sync_config.pull_strategy = SyncPullStrategy::Merge;
                        save_sync_config(&this.data.sync_config);
                        cx.notify();
                    })),
                ),
                (
                    tr("完全覆盖本地", "Overwrite").into(),
                    sync.pull_strategy == SyncPullStrategy::Overwrite,
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.sync_config.pull_strategy = SyncPullStrategy::Overwrite;
                        save_sync_config(&this.data.sync_config);
                        cx.notify();
                    })),
                ),
            ],
            "set-sync-strat-seg",
            false,
            None,
            p,
            t,
        );

        let status_text = self
            .data
            .sync_status_msg
            .clone()
            .unwrap_or_else(|| {
                tf!(
                    "当前本地共 {conn_count} 数据库 · {ssh_count} SSH · {s3_count} S3 · 同步文件保存于远端配置快照",
                    "{conn_count} DB · {ssh_count} SSH · {s3_count} S3 local resources · synced to remote snapshot"
                )
            });

        div()
            .flex()
            .flex_col()
            .gap(px(20.0))
            .child(settings_section(
                tr("同步服务", "SYNC SERVICE"),
                settings_card(p, t)
                    .child(settings_row(
                        tr("启用云端配置同步", "Enable Cloud Sync"),
                        tr(
                            "跨设备同步全部主机连接（含凭证与 SSH 配置）及应用偏好",
                            "Sync all connection profiles (including credentials & SSH) and preferences across devices",
                        ),
                        self.toggle_pill(
                            "set-sync-enabled",
                            sync.enabled,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.data.sync_config.enabled = !this.data.sync_config.enabled;
                                save_sync_config(&this.data.sync_config);
                                cx.notify();
                            }),
                        ),
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("存储后端协议", "Storage Provider"),
                        tr(
                            "选择 S3 对象存储或 WebDAV 网盘作为远端快照后端",
                            "Choose S3 object storage or WebDAV as your remote snapshot backend",
                        ),
                        provider_ctrl,
                        true,
                        p,
                        t,
                    )),
                t,
            ))
            .child(provider_form)
            .child(settings_section(
                tr("同步策略与自动化", "STRATEGY & AUTOMATION"),
                settings_card(p, t)
                    .child(settings_row(
                        tr("拉取冲突策略", "Pull Conflict Strategy"),
                        tr(
                            "从云端拉取时对本地连接列表的合并或覆盖策略",
                            "How to reconcile connections when pulling from cloud",
                        ),
                        strategy_ctrl,
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("同步 SQL 片段与收藏表", "Sync Snippets & Favorites"),
                        tr(
                            "除连接与偏好外，同时同步已保存的 SQL 片段与收藏表",
                            "Also sync saved SQL snippets and favorited tables",
                        ),
                        self.toggle_pill(
                            "set-sync-extras",
                            sync.sync_snippets && sync.sync_favorites,
                            t,
                            cx.listener(|this, _, _, cx| {
                                let next = !(this.data.sync_config.sync_snippets
                                    && this.data.sync_config.sync_favorites);
                                this.data.sync_config.sync_snippets = next;
                                this.data.sync_config.sync_favorites = next;
                                save_sync_config(&this.data.sync_config);
                                cx.notify();
                            }),
                        ),
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("同步 SSH 主机、片段与端口转发", "Sync SSH Hosts, Snippets & Forwards"),
                        tr(
                            "同步 SSH 资源配置、终端命令片段与端口转发规则",
                            "Sync SSH hosts, terminal shell snippets, and port forwarding rules",
                        ),
                        self.toggle_pill(
                            "set-sync-ssh",
                            sync.sync_ssh_resources
                                && sync.sync_shell_snippets
                                && sync.sync_port_forwards,
                            t,
                            cx.listener(|this, _, _, cx| {
                                let next = !(this.data.sync_config.sync_ssh_resources
                                    && this.data.sync_config.sync_shell_snippets
                                    && this.data.sync_config.sync_port_forwards);
                                this.data.sync_config.sync_ssh_resources = next;
                                this.data.sync_config.sync_shell_snippets = next;
                                this.data.sync_config.sync_port_forwards = next;
                                save_sync_config(&this.data.sync_config);
                                cx.notify();
                            }),
                        ),
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("同步 S3 对象存储配置", "Sync S3 Object Storages"),
                        tr(
                            "同步已保存的 S3 / R2 / OSS / MinIO 对象存储资源配置",
                            "Sync saved S3, R2, OSS, and MinIO object storage configurations",
                        ),
                        self.toggle_pill(
                            "set-sync-s3",
                            sync.sync_object_storages,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.data.sync_config.sync_object_storages =
                                    !this.data.sync_config.sync_object_storages;
                                save_sync_config(&this.data.sync_config);
                                cx.notify();
                            }),
                        ),
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("同步连接密码与密钥", "Include Passwords & Keys"),
                        tr(
                            "关闭时仅同步主机地址与元数据，上传快照前自动剥离密码与密钥",
                            "When off, strips passwords, passphrases, and secret keys before uploading snapshots",
                        ),
                        self.toggle_pill(
                            "set-sync-secrets",
                            sync.include_secrets,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.data.sync_config.include_secrets =
                                    !this.data.sync_config.include_secrets;
                                save_sync_config(&this.data.sync_config);
                                cx.notify();
                            }),
                        ),
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("启动时自动拉取配置", "Auto-Pull on Launch"),
                        tr(
                            "打开 VeloDeck 时自动从云端同步最新连接与设置",
                            "Automatically pull latest connections and settings on launch",
                        ),
                        self.toggle_pill(
                            "set-sync-auto-startup",
                            sync.auto_sync_on_startup,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.data.sync_config.auto_sync_on_startup =
                                    !this.data.sync_config.auto_sync_on_startup;
                                save_sync_config(&this.data.sync_config);
                                cx.notify();
                            }),
                        ),
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("变更时自动上传", "Auto-Push on Change"),
                        tr(
                            "编辑连接或调整设置后自动静默上传至云端",
                            "Silently push changes after editing connections or preferences",
                        ),
                        self.toggle_pill(
                            "set-sync-auto-push",
                            sync.auto_push_on_change,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.data.sync_config.auto_push_on_change =
                                    !this.data.sync_config.auto_push_on_change;
                                save_sync_config(&this.data.sync_config);
                                cx.notify();
                            }),
                        ),
                        true,
                        p,
                        t,
                    )),
                t,
            ))
            // Status strip + Action Bar Card
            .child(
                settings_card(p, t)
                    .p(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .size(px(7.0))
                                    .rounded_full()
                                    .bg(if sync.enabled { t.green } else { t.text_3 })
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_2)
                                    .child(status_text),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("sync-save-btn")
                                            .h(px(32.0))
                                            .px(px(13.0))
                                            .rounded(px(8.0))
                                            .bg(p.track_bg)
                                            .border_1()
                                            .border_color(p.card_border)
                                            .text_size(t.fs_md())
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(t.border_strong))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.save_sync_settings_from_inputs(cx);
                                            }))
                                            .child(tr("保存配置", "Save Settings")),
                                    )
                                    .child(
                                        div()
                                            .id("sync-test-btn")
                                            .h(px(32.0))
                                            .px(px(13.0))
                                            .rounded(px(8.0))
                                            .bg(p.track_bg)
                                            .border_1()
                                            .border_color(p.card_border)
                                            .text_size(t.fs_md())
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(t.border_strong))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.test_sync_connection_action(cx);
                                            }))
                                            .child(if busy {
                                                tr("处理中…", "Working…")
                                            } else {
                                                tr("测试连接", "Test Connection")
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("sync-pull-btn")
                                            .h(px(32.0))
                                            .px(px(13.0))
                                            .rounded(px(8.0))
                                            .bg(p.track_bg)
                                            .border_1()
                                            .border_color(t.border_strong)
                                            .text_size(t.fs_md())
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(p.nav_hover_bg))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.pull_sync_now(false, cx);
                                            }))
                                            .child(hgi("download", 13.5, t.text_1))
                                            .child(tr("从云端拉取", "Pull")),
                                    )
                                    .child(
                                        div()
                                            .id("sync-push-btn")
                                            .h(px(32.0))
                                            .px(px(14.0))
                                            .rounded(px(8.0))
                                            .bg(t.accent)
                                            .text_color(gpui::white())
                                            .text_size(t.fs_md())
                                            .font_weight(FontWeight::MEDIUM)
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.90))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.push_sync_now(false, cx);
                                            }))
                                            .child(hgi("upload", 13.5, gpui::white()))
                                            .child(tr("上传到云端", "Push")),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_settings_advanced(
        &self,
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = &self.data.settings;
        let toml_preview = s.to_toml_string();
        let toml_copy = toml_preview.clone();
        let font_family = cx.theme().mono_font_family.to_string();

        let config_card = settings_card(p, t)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(16.0))
                    .py(px(11.0))
                    .bg(p.code_header_bg)
                    .border_b_1()
                    .border_color(p.card_divider)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(hgi("file-code", 14.0, t.text_3))
                            .child(
                                div()
                                    .font_family(font_family.clone())
                                    .text_size(t.fs_sm())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text_2)
                                    .child("~/.config/velodeck/settings.toml"),
                            )
                            .child(settings_pill_badge("TOML", t.surface_2, t.text_3, t)),
                    )
                    .child(
                        div()
                            .id("copy-toml-btn")
                            .h(px(27.0))
                            .px(px(11.0))
                            .rounded(px(7.0))
                            .bg(t.accent_soft)
                            .border_1()
                            .border_color(with_alpha(t.accent, 0.25))
                            .text_color(t.accent)
                            .text_size(t.fs_sm())
                            .font_weight(FontWeight::MEDIUM)
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(with_alpha(t.accent, 0.22)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    toml_copy.clone(),
                                ));
                                this.show_toast(
                                    tr("已复制 settings.toml", "Copied settings.toml"),
                                    cx,
                                );
                            }))
                            .child(hgi("copy", 12.5, t.accent))
                            .child(tr("复制配置", "Copy")),
                    ),
            )
            .child(
                div()
                    .bg(p.code_bg)
                    .px(px(16.0))
                    .py(px(14.0))
                    .max_h(px(290.0))
                    .overflow_y_scrollbar()
                    .font_family(font_family)
                    .text_size(t.fs_sm())
                    .text_color(t.text_2)
                    .child(toml_preview),
            );

        let reset_card = div()
            .w_full()
            .rounded(px(12.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(with_alpha(t.red, if t.is_dark { 0.26 } else { 0.22 }))
            .px(px(18.0))
            .py(px(15.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(18.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_size(t.fs_md())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_1)
                            .child(tr("恢复默认偏好设置", "Reset All Preferences")),
                    )
                    .child(
                        div()
                            .text_size(t.fs_sm())
                            .text_color(t.text_3)
                            .child(tr(
                                "将外观、网格、编辑器与安全选项重置为出厂默认值（不影响已保存的数据库连接）",
                                "Restore appearance, grid, editor, and safety preferences to defaults without affecting saved connections",
                            )),
                    ),
            )
            .child(
                div()
                    .id("reset-settings-btn")
                    .h(px(32.0))
                    .px(px(14.0))
                    .rounded(px(8.0))
                    .bg(t.red_soft)
                    .border_1()
                    .border_color(with_alpha(t.red, 0.30))
                    .text_color(t.red)
                    .text_size(t.fs_md())
                    .font_weight(FontWeight::MEDIUM)
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .hover(|s| s.bg(with_alpha(t.red, 0.22)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.data.settings = AppSettings::default();
                        this.sync_component_theme(window, cx);
                        this.sync_all_editor_line_numbers(window, cx);
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        this.show_toast(
                            tr("已恢复默认设置", "Preferences reset to defaults"),
                            cx,
                        );
                        this.notify_all_views(cx);
                    }))
                    .child(hgi("refresh", 13.0, t.red))
                    .child(tr("恢复默认", "Reset")),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(22.0))
            .child(settings_section(
                tr("配置文件实时预览", "LIVE CONFIGURATION FILE"),
                config_card,
                t,
            ))
            .child(settings_section(
                tr("重置", "DANGER ZONE"),
                reset_card,
                t,
            ))
            .into_any_element()
    }
}
