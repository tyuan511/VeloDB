use gpui::{
    div, prelude::*, px, AnyElement, Context, Focusable, InteractiveElement, ParentElement, Styled,
    Window,
};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::ActiveTheme as _;
use velodeck_core::i18n::{display_env_label, tr};
use velodeck_core::resource::{ObjectStorageConfig, ObjectStorageProvider};
use velodeck_files::S3FileProvider;

use super::dialog_button;
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::{checkbox_row, checkbox_size};
use crate::ui::icons::hgi;
use crate::ui::kit::{
    alert_banner, field_label, form_section, icon_action_btn, labeled_input, small_action_btn,
};
use crate::ui::state::{ActiveModal, NewS3Form, NewS3Inputs};
use crate::ui::theme::{parse_hex, with_alpha, VeloTheme};

const S3_ACCENT_COLORS: [&str; 7] = [
    "#f59e0b", "#06b6d4", "#10b981", "#3b82f6", "#8b5cf6", "#ef4444", "#ec4899",
];

pub(crate) fn preview_s3_endpoint_url(
    provider: ObjectStorageProvider,
    endpoint: &str,
    region: &str,
    bucket: &str,
    prefix: &str,
    force_path_style: bool,
) -> String {
    let reg = region.trim();
    let eff_region = if reg.is_empty() {
        match provider {
            ObjectStorageProvider::CloudflareR2 => "auto",
            ObjectStorageProvider::AliyunOss => "cn-hangzhou",
            _ => "us-east-1",
        }
    } else {
        reg
    };

    let ep = endpoint.trim().trim_end_matches('/');
    let base = if !ep.is_empty() {
        ep.to_owned()
    } else {
        match provider {
            ObjectStorageProvider::AwsS3 => format!("https://s3.{eff_region}.amazonaws.com"),
            ObjectStorageProvider::AliyunOss => format!("https://oss-{eff_region}.aliyuncs.com"),
            ObjectStorageProvider::CloudflareR2 => {
                "https://<account-id>.r2.cloudflarestorage.com".to_owned()
            }
            ObjectStorageProvider::Minio => "http://127.0.0.1:9000".to_owned(),
            ObjectStorageProvider::GenericS3 => "https://s3.example.com".to_owned(),
        }
    };

    let (scheme, authority) = if let Some(rest) = base.strip_prefix("https://") {
        ("https://", rest)
    } else if let Some(rest) = base.strip_prefix("http://") {
        ("http://", rest)
    } else {
        ("https://", base.as_str())
    };

    let bkt = bucket.trim();
    let bucket_seg = if bkt.is_empty() { "<bucket>" } else { bkt };
    let clean_prefix = prefix.trim().trim_matches('/');

    let root = if force_path_style {
        format!("{scheme}{authority}/{bucket_seg}")
    } else {
        format!("{scheme}{bucket_seg}.{authority}")
    };

    if clean_prefix.is_empty() {
        format!("{root}/")
    } else {
        format!("{root}/{clean_prefix}/")
    }
}

impl VeloDbApp {
    fn init_new_s3_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let f = &self.data.new_s3;
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(f.name.clone())
                .placeholder(tr("名称，如 Prod Logs / MinIO", "Display name, e.g. Prod Logs"))
        });
        let endpoint = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(f.endpoint.clone())
                .placeholder("https://s3.amazonaws.com / http://127.0.0.1:9000")
        });
        let region = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(f.region.clone())
                .placeholder("us-east-1 / auto / cn-hangzhou")
        });
        let bucket = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(f.bucket.clone())
                .placeholder("my-bucket")
        });
        let prefix = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(f.prefix.clone())
                .placeholder(tr("可选起始前缀，如 logs/prod", "Optional root prefix, e.g. logs/prod"))
        });
        let access_key_id = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(f.access_key_id.clone())
                .placeholder("AKIA...")
        });
        let secret_access_key = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(f.secret_access_key.clone())
                .masked(!f.show_secrets)
                .placeholder("Secret Access Key")
        });
        let session_token = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(f.session_token.clone())
                .masked(!f.show_secrets)
                .placeholder(tr("可选 STS Session Token", "Optional STS session token"))
        });
        let group = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(f.group.clone())
                .placeholder(tr("分组，如 Production", "Group, e.g. Production"))
        });

        let mut subs = Vec::with_capacity(4);
        for entity in [&endpoint, &region, &bucket, &prefix] {
            subs.push(cx.subscribe(entity, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.notify_modal(cx);
                }
            }));
        }

        self.new_s3_inputs = Some(NewS3Inputs {
            name,
            endpoint,
            region,
            bucket,
            prefix,
            access_key_id,
            secret_access_key,
            session_token,
            group,
            _subs: subs,
        });
    }

    pub fn ensure_new_s3_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_s3_inputs.is_none() {
            self.init_new_s3_inputs(window, cx);
        }
    }

    pub fn open_new_s3_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let default_group = match &self.data.launcher_filter {
            crate::ui::state::LauncherGroupFilter::Group(g)
                if !self.has_workspace_sessions() || self.data.show_home_tab =>
            {
                Some(g.clone())
            }
            _ => None,
        };
        self.open_new_s3_modal_in_group(default_group, window, cx);
    }

    pub fn open_new_s3_modal_in_group(
        &mut self,
        group: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.new_s3 = NewS3Form {
            group: group.unwrap_or_default(),
            ..NewS3Form::default()
        };
        self.init_new_s3_inputs(window, cx);
        self.data.active_modal = ActiveModal::NewObjectStorage;
        if let Some(inputs) = &self.new_s3_inputs {
            inputs.name.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    pub fn open_edit_s3_modal(
        &mut self,
        store: &ObjectStorageConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.new_s3 = NewS3Form::from_resource(store);
        self.init_new_s3_inputs(window, cx);
        self.data.active_modal = ActiveModal::NewObjectStorage;
        if let Some(inputs) = &self.new_s3_inputs {
            inputs.name.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    pub fn duplicate_s3_resource(&mut self, store_id: &str, cx: &mut Context<Self>) {
        let Some(orig) = self
            .data
            .object_storage_resources
            .iter()
            .find(|s| s.id == store_id)
            .cloned()
        else {
            return;
        };
        let mut copy = orig;
        copy.id = format!("s3-{}", uuid::Uuid::new_v4());
        copy.name = format!("{} (Copy)", copy.display_title());
        copy.pinned = false;
        copy.last_connected_at = None;
        self.data.object_storage_resources.push(copy);
        velodeck_config::save_object_storage_resources(&self.data.object_storage_resources);
        self.refresh_resource_groups();
        self.sync_file_manager_copy_targets(cx);
        self.maybe_auto_push_sync(cx);
        self.notify_sidebar(cx);
        self.show_toast(tr("已复制对象存储配置", "Duplicated object storage"), cx);
        cx.notify();
    }

    pub fn delete_s3_resource(&mut self, store_id: &str, cx: &mut Context<Self>) {
        self.data
            .object_storage_resources
            .retain(|s| s.id != store_id);
        velodeck_config::secrets::delete_object_storage_secrets(store_id);
        velodeck_config::save_object_storage_resources(&self.data.object_storage_resources);
        self.refresh_resource_groups();
        self.sync_file_manager_copy_targets(cx);
        self.maybe_auto_push_sync(cx);
        self.notify_sidebar(cx);
        self.show_toast(tr("已删除对象存储", "Deleted object storage"), cx);
        cx.notify();
    }

    pub fn toggle_pin_s3_resource(&mut self, store_id: &str, cx: &mut Context<Self>) {
        if let Some(store) = self
            .data
            .object_storage_resources
            .iter_mut()
            .find(|s| s.id == store_id)
        {
            store.pinned = !store.pinned;
        }
        velodeck_config::save_object_storage_resources(&self.data.object_storage_resources);
        self.notify_sidebar(cx);
        cx.notify();
    }

    fn sync_new_s3_inputs(&mut self, cx: &Context<Self>) {
        let Some(inputs) = &self.new_s3_inputs else {
            return;
        };
        let f = &mut self.data.new_s3;
        f.name = inputs.name.read(cx).value().to_string();
        f.endpoint = inputs.endpoint.read(cx).value().to_string();
        f.region = inputs.region.read(cx).value().to_string();
        f.bucket = inputs.bucket.read(cx).value().to_string();
        f.prefix = inputs.prefix.read(cx).value().to_string();
        f.access_key_id = inputs.access_key_id.read(cx).value().to_string();
        f.secret_access_key = inputs.secret_access_key.read(cx).value().to_string();
        f.session_token = inputs.session_token.read(cx).value().to_string();
        f.group = inputs.group.read(cx).value().to_string();
    }

    fn build_s3_config_from_form(&mut self, cx: &Context<Self>) -> Result<ObjectStorageConfig, String> {
        self.sync_new_s3_inputs(cx);
        let f = &self.data.new_s3;
        let bucket = f.bucket.trim().to_owned();
        if bucket.is_empty() {
            return Err(tr("请填写 Bucket 名称", "Bucket name is required").to_owned());
        }
        let endpoint = f.endpoint.trim().to_owned();
        if endpoint.is_empty() && f.provider != ObjectStorageProvider::AwsS3 {
            return Err(tr("请填写 Endpoint 地址", "Endpoint URL is required").to_owned());
        }
        let access_key_id = f.access_key_id.trim().to_owned();
        let secret_access_key = f.secret_access_key.trim().to_owned();
        if access_key_id.is_empty() || secret_access_key.is_empty() {
            return Err(
                tr("请填写 Access Key ID 与 Secret Access Key", "Access Key ID and Secret are required")
                    .to_owned(),
            );
        }

        let existing = f
            .editing_id
            .as_deref()
            .and_then(|id| self.data.object_storage_resources.iter().find(|s| s.id == id));

        let name = {
            let trimmed = f.name.trim();
            if trimmed.is_empty() {
                bucket.clone()
            } else {
                trimmed.to_owned()
            }
        };
        let region = {
            let trimmed = f.region.trim();
            if trimmed.is_empty() {
                if f.provider == ObjectStorageProvider::CloudflareR2 {
                    "auto".to_owned()
                } else {
                    "us-east-1".to_owned()
                }
            } else {
                trimmed.to_owned()
            }
        };
        let session_token = {
            let t = f.session_token.trim();
            if t.is_empty() { None } else { Some(t.to_owned()) }
        };
        let group = {
            let g = f.group.trim();
            if g.is_empty() { None } else { Some(g.to_owned()) }
        };

        Ok(ObjectStorageConfig {
            id: f
                .editing_id
                .clone()
                .unwrap_or_else(|| format!("s3-{}", uuid::Uuid::new_v4())),
            name,
            provider: f.provider,
            endpoint,
            region,
            bucket,
            prefix: f.prefix.trim().trim_matches('/').to_owned(),
            access_key_id,
            secret_access_key,
            session_token,
            force_path_style: f.force_path_style,
            env: f.env.clone(),
            label: existing.map(|s| s.label.clone()).unwrap_or_default(),
            color: f.color.clone(),
            group,
            tags: existing.map(|s| s.tags.clone()).unwrap_or_default(),
            pinned: existing.is_some_and(|s| s.pinned),
            read_only: f.read_only,
            mcp_allowed: f.mcp_allowed,
            last_connected_at: existing.and_then(|s| s.last_connected_at),
        })
    }

    fn discover_s3_buckets_from_form(&mut self, cx: &mut Context<Self>) {
        self.sync_new_s3_inputs(cx);
        let f = &self.data.new_s3;
        let endpoint = f.endpoint.trim().to_owned();
        if endpoint.is_empty() && f.provider != ObjectStorageProvider::AwsS3 {
            self.data.new_s3.error =
                Some(tr("请先填写 Endpoint 地址", "Endpoint URL is required").to_owned());
            cx.notify();
            return;
        }
        let access_key_id = f.access_key_id.trim().to_owned();
        let secret_access_key = f.secret_access_key.trim().to_owned();
        if access_key_id.is_empty() || secret_access_key.is_empty() {
            self.data.new_s3.error = Some(
                tr(
                    "请先填写 Access Key ID 与 Secret Access Key",
                    "Access Key ID and Secret are required",
                )
                .to_owned(),
            );
            cx.notify();
            return;
        }
        let region = {
            let trimmed = f.region.trim();
            if trimmed.is_empty() {
                match f.provider {
                    ObjectStorageProvider::CloudflareR2 => "auto".to_owned(),
                    ObjectStorageProvider::AliyunOss => "cn-hangzhou".to_owned(),
                    _ => "us-east-1".to_owned(),
                }
            } else {
                trimmed.to_owned()
            }
        };
        let session_token = {
            let t = f.session_token.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_owned())
            }
        };

        let probe_cfg = ObjectStorageConfig {
            id: "probe".into(),
            name: "probe".into(),
            provider: f.provider,
            endpoint,
            region,
            bucket: "probe".into(),
            prefix: String::new(),
            access_key_id,
            secret_access_key,
            session_token,
            force_path_style: f.force_path_style,
            env: f.env.clone(),
            label: String::new(),
            color: f.color.clone(),
            group: None,
            tags: Vec::new(),
            pinned: false,
            read_only: true,
            mcp_allowed: false,
            last_connected_at: None,
        };

        self.data.new_s3.error = None;
        self.data.new_s3.discovering_buckets = true;
        cx.notify();

        let (tx, rx) = async_channel::bounded(1);
        self.rt.spawn(async move {
            let res = match S3FileProvider::new(probe_cfg) {
                Ok(provider) => provider.list_buckets().await.map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(res).await;
        });

        cx.spawn(async move |this, cx| {
            let Ok(result) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |app, cx| {
                app.data.new_s3.discovering_buckets = false;
                match result {
                    Ok(buckets) => {
                        if buckets.is_empty() {
                            app.data.new_s3.test_status = Some(Ok(
                                tr("账号下暂未发现可用存储桶", "No buckets found on account")
                                    .to_owned(),
                            ));
                        } else {
                            app.data.new_s3.test_status = Some(Ok(format!(
                                "{} ({})",
                                tr("已发现存储桶", "Discovered buckets"),
                                buckets.len()
                            )));
                        }
                        app.data.new_s3.discovered_buckets = buckets;
                    }
                    Err(err) => {
                        app.data.new_s3.error = Some(err);
                    }
                }
                app.notify_modal(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn test_s3_connection_from_form(&mut self, cx: &mut Context<Self>) {
        let cfg = match self.build_s3_config_from_form(cx) {
            Ok(cfg) => cfg,
            Err(err) => {
                self.data.new_s3.error = Some(err);
                self.data.new_s3.test_status = None;
                cx.notify();
                return;
            }
        };
        self.data.new_s3.error = None;
        self.data.new_s3.testing = true;
        self.data.new_s3.test_status = None;
        cx.notify();

        let (tx, rx) = async_channel::bounded(1);
        self.rt.spawn(async move {
            let res = match S3FileProvider::new(cfg) {
                Ok(provider) => provider
                    .test_connection()
                    .await
                    .map(|_| {
                        tr("连接成功：凭证与存储桶权限验证通过", "Connected: credentials & bucket verified")
                            .to_owned()
                    })
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(res).await;
        });

        cx.spawn(async move |this, cx| {
            let Ok(result) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |app, cx| {
                app.data.new_s3.testing = false;
                app.data.new_s3.test_status = Some(result);
                app.notify_modal(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn save_s3_from_form(&mut self, and_browse: bool, window: &mut Window, cx: &mut Context<Self>) {
        let cfg = match self.build_s3_config_from_form(cx) {
            Ok(cfg) => cfg,
            Err(err) => {
                self.data.new_s3.error = Some(err);
                cx.notify();
                return;
            }
        };

        if let Some(slot) = self
            .data
            .object_storage_resources
            .iter_mut()
            .find(|s| s.id == cfg.id)
        {
            *slot = cfg.clone();
        } else {
            self.data.object_storage_resources.push(cfg.clone());
        }

        velodeck_config::save_object_storage_resources(&self.data.object_storage_resources);
        self.refresh_resource_groups();
        self.sync_file_manager_copy_targets(cx);
        self.maybe_auto_push_sync(cx);
        self.data.active_modal = ActiveModal::None;
        self.new_s3_inputs = None;
        self.data.new_s3.error = None;
        self.data.new_s3.test_status = None;

        if and_browse {
            self.open_s3_files_tab(cfg, window, cx);
        } else {
            self.notify_sidebar(cx);
            self.show_toast(tr("已保存对象存储配置", "Saved object storage"), cx);
            cx.notify();
        }
    }

    fn apply_s3_provider_preset(
        &mut self,
        provider: ObjectStorageProvider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_new_s3_inputs(cx);
        self.data.new_s3.provider = provider;
        self.data.new_s3.test_status = None;
        match provider {
            ObjectStorageProvider::AwsS3 => {
                self.data.new_s3.force_path_style = false;
                if self.data.new_s3.region.trim().is_empty()
                    || self.data.new_s3.region == "auto"
                {
                    self.data.new_s3.region = "us-east-1".into();
                }
            }
            ObjectStorageProvider::CloudflareR2 => {
                self.data.new_s3.force_path_style = true;
                self.data.new_s3.region = "auto".into();
            }
            ObjectStorageProvider::Minio | ObjectStorageProvider::GenericS3 => {
                self.data.new_s3.force_path_style = true;
                if self.data.new_s3.region.trim().is_empty() {
                    self.data.new_s3.region = "us-east-1".into();
                }
            }
            ObjectStorageProvider::AliyunOss => {
                self.data.new_s3.force_path_style = false;
                if self.data.new_s3.region.trim().is_empty()
                    || self.data.new_s3.region == "auto"
                {
                    self.data.new_s3.region = "cn-hangzhou".into();
                }
            }
        }
        if let Some(inputs) = &self.new_s3_inputs {
            let reg = self.data.new_s3.region.clone();
            inputs.region.update(cx, |s, cx| s.set_value(reg, window, cx));
        }
        cx.notify();
    }

    pub fn modal_new_s3(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(inputs) = &self.new_s3_inputs else {
            return div().into_any_element();
        };
        let mono_font = cx.theme().mono_font_family.clone();
        let f = &self.data.new_s3;
        let is_edit = f.editing_id.is_some();
        let live_endpoint = inputs.endpoint.read(cx).value().to_string();
        let live_region = inputs.region.read(cx).value().to_string();
        let live_bucket = inputs.bucket.read(cx).value().to_string();
        let live_prefix = inputs.prefix.read(cx).value().to_string();
        let endpoint_preview = preview_s3_endpoint_url(
            f.provider,
            &live_endpoint,
            &live_region,
            &live_bucket,
            &live_prefix,
            f.force_path_style,
        );
        let secret_entity = inputs.secret_access_key.clone();
        let session_entity = inputs.session_token.clone();

        let providers = [
            ObjectStorageProvider::AwsS3,
            ObjectStorageProvider::CloudflareR2,
            ObjectStorageProvider::Minio,
            ObjectStorageProvider::AliyunOss,
            ObjectStorageProvider::GenericS3,
        ];

        let provider_row = div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .children(providers.into_iter().enumerate().map(|(i, prov)| {
                let active = f.provider == prov;
                div()
                    .id(("s3-prov", i))
                    .h(px(28.0))
                    .px(px(10.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(if active { t.accent } else { t.border })
                    .bg(if active { t.accent_soft } else { t.panel_bg })
                    .text_size(t.fs_xs())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(if active { t.accent } else { t.text_2 })
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.accent))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_s3_provider_preset(prov, window, cx);
                    }))
                    .child(prov.display_name())
            }));

        let envs = ["dev", "staging", "prod", "custom"];
        let env_row = div().flex().items_center().gap(px(6.0)).children(
            envs.into_iter().enumerate().map(|(i, env_key)| {
                let active = f.env == env_key;
                div()
                    .id(("s3-env", i))
                    .h(px(26.0))
                    .px(px(9.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(if active { t.accent } else { t.border })
                    .bg(if active { t.accent_soft } else { t.panel_bg })
                    .text_size(t.fs_xs())
                    .text_color(if active { t.accent } else { t.text_2 })
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.data.new_s3.env = env_key.to_string();
                        cx.notify();
                    }))
                    .child(display_env_label(env_key))
            }),
        );

        let color_row = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .children(S3_ACCENT_COLORS.into_iter().enumerate().map(|(i, hex)| {
                let col = parse_hex(hex).unwrap_or(t.amber);
                let active = f.color.eq_ignore_ascii_case(hex);
                div()
                    .id(("s3-col", i))
                    .w(px(20.0))
                    .h(px(20.0))
                    .rounded_full()
                    .bg(col)
                    .border_2()
                    .border_color(if active { t.text_1 } else { gpui::transparent_black() })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.data.new_s3.color = hex.to_string();
                        cx.notify();
                    }))
            }));

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .when_some(f.error.clone(), |d, err| {
                d.child(alert_banner(true, err, t))
            })
            .when_some(f.test_status.clone(), |d, status| match status {
                Ok(ok) => d.child(
                    div()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(7.0))
                        .bg(t.green_soft)
                        .border_1()
                        .border_color(with_alpha(t.green, 0.35))
                        .text_size(t.fs_xs())
                        .text_color(t.green)
                        .child(ok),
                ),
                Err(err) => d.child(alert_banner(true, err, t)),
            })
            .child(
                form_section(tr("基本配置与服务商", "Basic & Provider"), t)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(field_label(tr("存储服务类型", "Provider"), t))
                            .child(provider_row),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(10.0))
                            .child(div().flex_1().child(labeled_input(
                                tr("名称", "Display Name"),
                                &inputs.name,
                                t,
                            )))
                            .child(div().w(px(180.0)).child(labeled_input(
                                tr("分组", "Group"),
                                &inputs.group,
                                t,
                            ))),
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
                                    .flex_col()
                                    .gap(px(5.0))
                                    .child(field_label(tr("环境标识", "Environment"), t))
                                    .child(env_row),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.0))
                                    .child(field_label(tr("卡片色标", "Accent Color"), t))
                                    .child(color_row),
                            ),
                    ),
            )
            .child(
                form_section(tr("存储端点与凭证", "Endpoint & Credentials"), t)
                    .child(
                        div()
                            .flex()
                            .gap(px(10.0))
                            .child(div().flex_1().child(labeled_input(
                                tr("Endpoint 地址", "Endpoint URL"),
                                &inputs.endpoint,
                                t,
                            )))
                            .child(div().w(px(150.0)).child(labeled_input(
                                tr("Region", "Region"),
                                &inputs.region,
                                t,
                            ))),
                    )
                    .child({
                        let bucket_entity = inputs.bucket.clone();
                        let discovering = f.discovering_buckets;
                        let discovered = f.discovered_buckets.clone();
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .items_end()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .items_end()
                                            .gap(px(6.0))
                                            .child(div().flex_1().child(labeled_input(
                                                "Bucket",
                                                &inputs.bucket,
                                                t,
                                            )))
                                            .child(
                                                div().mb(px(2.0)).child(
                                                    small_action_btn(
                                                        "s3-discover-buckets",
                                                        if discovering {
                                                            tr("获取中…", "Listing…")
                                                        } else {
                                                            tr("获取桶", "List")
                                                        },
                                                        t,
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        if !this.data.new_s3.discovering_buckets {
                                                            this.discover_s3_buckets_from_form(cx);
                                                        }
                                                    })),
                                                ),
                                            ),
                                    )
                                    .child(div().flex_1().child(labeled_input(
                                        tr("起始目录前缀 (可选)", "Root Prefix (Optional)"),
                                        &inputs.prefix,
                                        t,
                                    ))),
                            )
                            .when(!discovered.is_empty(), |col| {
                                col.child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(5.0))
                                        .children(discovered.into_iter().enumerate().map(|(bi, bname)| {
                                            let active = live_bucket.trim() == bname;
                                            let pick = bname.clone();
                                            let b_ent = bucket_entity.clone();
                                            div()
                                                .id(("s3-bkt-pick", bi))
                                                .px(px(7.0))
                                                .py(px(2.0))
                                                .rounded(px(5.0))
                                                .border_1()
                                                .border_color(if active { t.accent } else { t.border })
                                                .bg(if active { t.accent_soft } else { t.panel_bg })
                                                .cursor_pointer()
                                                .text_size(t.fs_xs())
                                                .text_color(if active { t.accent } else { t.text_2 })
                                                .hover(|s| s.border_color(t.accent))
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    let chosen = pick.clone();
                                                    this.data.new_s3.bucket = chosen.clone();
                                                    b_ent.update(cx, |s, cx| {
                                                        s.set_value(chosen, window, cx)
                                                    });
                                                    cx.notify();
                                                }))
                                                .child(bname)
                                        })),
                                )
                            })
                    })
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(7.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(hgi("link-up", 11.0, t.cyan))
                                    .child(tr("预览访问地址", "Resolved Endpoint Preview")),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .font_family(mono_font)
                                    .text_size(t.fs_xs())
                                    .text_color(t.cyan)
                                    .child(endpoint_preview),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap(px(8.0))
                            .child(div().flex_1().child(labeled_input(
                                "Access Key ID",
                                &inputs.access_key_id,
                                t,
                            )))
                            .child(div().flex_1().child(labeled_input(
                                "Secret Access Key",
                                &inputs.secret_access_key,
                                t,
                            )))
                            .child(
                                div().mb(px(2.0)).child(
                                    icon_action_btn(
                                        "s3-toggle-secrets",
                                        "view",
                                        12.5,
                                        if f.show_secrets { t.accent } else { t.text_2 },
                                        if f.show_secrets {
                                            tr("隐藏密钥", "Hide Secrets")
                                        } else {
                                            tr("显示密钥", "Show Secrets")
                                        },
                                        f.show_secrets,
                                        t,
                                    )
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let next = !this.data.new_s3.show_secrets;
                                        this.data.new_s3.show_secrets = next;
                                        secret_entity
                                            .update(cx, |s, cx| s.set_masked(!next, window, cx));
                                        session_entity
                                            .update(cx, |s, cx| s.set_masked(!next, window, cx));
                                        cx.notify();
                                    })),
                                ),
                            ),
                    )
                    .child(labeled_input(
                        tr("Session Token (可选 STS)", "Session Token (Optional STS)"),
                        &inputs.session_token,
                        t,
                    )),
            )
            .child(
                form_section(tr("访问与安全选项", "Access & Safety"), t).child(
                    div()
                        .pt(px(2.0))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(14.0))
                        .child(checkbox_row(
                            "s3-path-style",
                            tr("Path-Style 访问 (MinIO/内网建议开启)", "Force Path-Style"),
                            f.force_path_style,
                            checkbox_size(t),
                            t,
                            cx.listener(|this, &next, _, cx| {
                                this.data.new_s3.force_path_style = next;
                                cx.notify();
                            }),
                        ))
                        .child(checkbox_row(
                            "s3-ro",
                            tr("只读保护", "Read-only"),
                            f.read_only,
                            checkbox_size(t),
                            t,
                            cx.listener(|this, &next, _, cx| {
                                this.data.new_s3.read_only = next;
                                cx.notify();
                            }),
                        ))
                        .child(checkbox_row(
                            "s3-mcp",
                            tr("允许 MCP 访问元数据", "Allow MCP Listing"),
                            f.mcp_allowed,
                            checkbox_size(t),
                            t,
                            cx.listener(|this, &next, _, cx| {
                                this.data.new_s3.mcp_allowed = next;
                                cx.notify();
                            }),
                        )),
                ),
            )
            .into_any_element();

        let testing = f.testing;
        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        small_action_btn("s3-modal-cancel", tr("取消", "Cancel"), t).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.data.active_modal = ActiveModal::None;
                                this.new_s3_inputs = None;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        div()
                            .id("s3-modal-test")
                            .h(px(28.0))
                            .px(px(10.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border_strong)
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_2).border_color(t.accent))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.data.new_s3.testing {
                                    this.test_s3_connection_from_form(cx);
                                }
                            }))
                            .child(hgi("plug", 12.0, t.accent))
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.text_1)
                                    .child(if testing {
                                        tr("测试中…", "Testing…")
                                    } else {
                                        tr("测试连接", "Test Connection")
                                    }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        dialog_button("s3-modal-save", tr("保存", "Save"), false, t).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.save_s3_from_form(false, window, cx);
                            }),
                        ),
                    )
                    .child(
                        dialog_button("s3-modal-browse", tr("保存并浏览", "Save & Browse"), true, t)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_s3_from_form(true, window, cx);
                            })),
                    ),
            )
            .into_any_element();

        self.modal_shell(
            "new-s3-modal",
            600.0,
            if is_edit {
                tr("编辑 S3 / 对象存储", "Edit Object Storage (S3)").into()
            } else {
                tr("新建 S3 / 对象存储", "New Object Storage (S3)").into()
            },
            body,
            Some(footer),
            t,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::preview_s3_endpoint_url;
    use velodeck_core::resource::ObjectStorageProvider;

    #[test]
    fn previews_aws_virtual_hosted_and_prefix_normalization() {
        assert_eq!(
            preview_s3_endpoint_url(
                ObjectStorageProvider::AwsS3,
                "",
                "",
                "prod-logs",
                "",
                false,
            ),
            "https://prod-logs.s3.us-east-1.amazonaws.com/"
        );
        assert_eq!(
            preview_s3_endpoint_url(
                ObjectStorageProvider::AwsS3,
                "",
                "ap-northeast-1",
                "prod-logs",
                "/2026/events/",
                false,
            ),
            "https://prod-logs.s3.ap-northeast-1.amazonaws.com/2026/events/"
        );
    }

    #[test]
    fn previews_path_style_and_provider_defaults() {
        assert_eq!(
            preview_s3_endpoint_url(
                ObjectStorageProvider::Minio,
                "http://127.0.0.1:9000/",
                "",
                "local-data",
                "uploads",
                true,
            ),
            "http://127.0.0.1:9000/local-data/uploads/"
        );
        assert_eq!(
            preview_s3_endpoint_url(
                ObjectStorageProvider::CloudflareR2,
                "",
                "",
                "assets",
                "/v1/",
                true,
            ),
            "https://<account-id>.r2.cloudflarestorage.com/assets/v1/"
        );
    }
}
