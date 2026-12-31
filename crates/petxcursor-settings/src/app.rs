use crate::fonts;
use crate::i18n::Lang;
use crate::ipc_client::SettingsIpcBridge;
use crate::preview::{render_style_avatar_image, PetPreviewState};
use crate::theme::{layout, palette};
use crate::widgets::{
    centered_column, coat_avatar_button, compact_pill_button, draw_cat_logo_mark,
    ghost_circle_button, ghost_circle_button_tinted, hairline_section, header_pill_button,
    paint_circular_avatar, paint_close_icon, paint_speaker_icon, paint_star_icon, paint_trash_icon,
    paint_truncated_text, pill_button, pointer_style_picker, segmented_control,
    segmented_control_sized, segmented_control_width, studio_slider, studio_text_input,
    studio_toggle, AvatarRingState,
};
use crate::SoundAuditionCallback;
use egui::{
    Color32, ColorImage, CornerRadius, Margin, RichText, Stroke, TextureHandle, TextureOptions, Ui,
    Vec2,
};
use petxcursor_core::blacklist::{COMMON_CREATIVE_APPS, COMMON_GAME_APPS};
use petxcursor_core::config::{
    AppConfig, CursorMode, Language, OcclusionFadeStyle, OcclusionMode, PointerStyle,
};
use petxcursor_core::ipc::{MainToSettings, SettingsToMain};
use petxcursor_core::state_machine::PetAction;
use petxcursor_core::update::{
    open_releases_page, reveal_in_file_manager, AvailableUpdate, DownloadedUpdate,
    UpdateCheckResult, UpdateEvent, UpdateWorker,
};
use petxcursor_pack::{
    builtin_pack_light, delete_pack_from_dir, export_pack_template, format_pack_error,
    import_pack_to_dir, is_builtin_v2_pack_id, list_all_pack_summaries, load_pack,
    load_with_fallback, LoadedPetPack, PackSummary, RigVoice, BUILTIN_BLACK_CAT_ID,
    BUILTIN_CALICO_CAT_ID, BUILTIN_ORANGE_CAT_ID, BUILTIN_SHIBA_BLACK_ID, BUILTIN_SHIBA_YELLOW_ID,
    BUILTIN_TUXEDO_CAT_ID,
};
use petxcursor_platform::{apply_app_icon_png, Autostart, PlatformAutostart};
use petxcursor_render::{
    pixmap_to_straight_rgba, render_pack_app_icon_pixmap, ProceduralCoat, ProceduralStyle,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing::{info, warn};

const GITHUB_REPO_URL: &str = "https://github.com/rankangkang/petxcursor";
const CREATE_PET_GUIDE_URL: &str = "https://github.com/rankangkang/petxcursor#custom-petpacks";

fn avatar_cache_key(style: Option<&ProceduralStyle>) -> u64 {
    style.map_or(0, |style| style.cache_hash())
}

/// Compatibility alias kept for callers expecting the previous theme helper name.
pub fn apply_modern_theme(ctx: &egui::Context) {
    crate::theme::apply_studio_theme(ctx);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StudioView {
    Stage,
    Settings,
    Packs,
}

#[derive(Debug, Clone)]
enum FeedbackBanner {
    Success(String),
    Error { title: String, lines: Vec<String> },
}

/// Main `eframe::App` powering the warm minimalist `--settings` studio window.
pub struct SettingsApp {
    config: AppConfig,
    config_path: Option<PathBuf>,
    packs_dir: Option<PathBuf>,
    packs: Vec<PackSummary>,
    active_pack: LoadedPetPack,
    icon_textures: HashMap<String, (u64, TextureHandle)>,
    app_icon_textures: HashMap<String, TextureHandle>,
    last_applied_app_icon_pack_id: Option<String>,
    active_view: StudioView,
    preview: PetPreviewState,
    ipc: SettingsIpcBridge,
    on_test_sound: Option<SoundAuditionCallback>,
    resident_paused: bool,
    resident_pointer_style: Option<PointerStyle>,
    resident_cursor_mode: Option<CursorMode>,
    auto_paused_reason: Option<String>,
    autostart: Option<PlatformAutostart>,
    autostart_status_note: Option<String>,
    feedback: Option<FeedbackBanner>,
    pending_delete_pack_id: Option<String>,
    hotkey_draft: String,
    hotkey_valid: bool,
    blacklist_draft: String,
    last_title_lang: Option<Lang>,
    has_unpersisted_config: bool,
    update_worker: UpdateWorker,
    update_status: UpdateUiStatus,
    available_update: Option<AvailableUpdate>,
    downloaded_update: Option<DownloadedUpdate>,
}

#[derive(Debug, Clone)]
enum UpdateUiStatus {
    Idle,
    Checking,
    UpToDate { latest_version: String },
    Available { version: String },
    NoPlatformAsset { latest_version: String },
    Downloading { version: String },
    Downloaded { version: String, path: PathBuf },
    Failed { message: String },
}

impl SettingsApp {
    pub fn new(
        mut initial_config: AppConfig,
        config_path: Option<PathBuf>,
        packs_dir: Option<PathBuf>,
        ipc: SettingsIpcBridge,
        on_test_sound: Option<SoundAuditionCallback>,
    ) -> Self {
        initial_config.sanitize();
        let packs = list_all_pack_summaries(packs_dir.as_deref());
        let active_pack =
            load_pack_for_preview(&initial_config.active_pack_id, packs_dir.as_deref());
        initial_config.active_pack_id = active_pack.id().to_string();

        let autostart = match PlatformAutostart::new() {
            Ok(a) => {
                if let Ok(enabled) = a.is_enabled() {
                    initial_config.autostart = enabled;
                }
                Some(a)
            }
            Err(err) => {
                warn!(error = %err, "failed to initialize platform autostart controller");
                None
            }
        };

        let hotkey_draft = display_hotkey_for_os(&initial_config.pause_hotkey);

        Self {
            config: initial_config,
            config_path,
            packs_dir,
            packs,
            active_pack,
            icon_textures: HashMap::new(),
            app_icon_textures: HashMap::new(),
            last_applied_app_icon_pack_id: None,
            active_view: StudioView::Stage,
            preview: PetPreviewState::new(),
            ipc,
            on_test_sound,
            resident_paused: false,
            resident_pointer_style: None,
            resident_cursor_mode: None,
            auto_paused_reason: None,
            autostart,
            autostart_status_note: None,
            feedback: None,
            pending_delete_pack_id: None,
            hotkey_draft,
            hotkey_valid: true,
            blacklist_draft: String::new(),
            last_title_lang: None,
            has_unpersisted_config: false,
            update_worker: UpdateWorker::new(),
            update_status: UpdateUiStatus::Idle,
            available_update: None,
            downloaded_update: None,
        }
    }

    fn trigger_sound_audition(&mut self, action: PetAction) {
        let preview_dur = match action {
            PetAction::PawLeft | PetAction::PawRight | PetAction::PawBoth => 0.48,
            PetAction::Roll => 0.64,
            PetAction::Meow => 1.1,
            PetAction::Fall => 3.2,
            PetAction::Purr => 2.4,
            _ => 0.85,
        };
        self.preview.trigger_simulated(action, preview_dur);
        if self.ipc.is_enabled() {
            self.ipc.send(&SettingsToMain::TestSound { action });
            self.ipc.send(&SettingsToMain::PreviewAction { action });
        } else if let Some(cb) = &self.on_test_sound {
            cb(action, self.config.sound_volume, &self.active_pack);
        }
    }

    fn add_blacklist_entries(&mut self, entries: &[&str]) -> bool {
        let before = self.config.blacklist_apps.len();
        for &raw in entries {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !self
                .config
                .blacklist_apps
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(trimmed))
            {
                self.config.blacklist_apps.push(trimmed.to_string());
            }
        }
        self.config.blacklist_apps.len() != before
    }

    fn lang(&self) -> Lang {
        Lang::resolve(self.config.language)
    }

    fn refresh_pack_list(&mut self) {
        self.packs = list_all_pack_summaries(self.packs_dir.as_deref());
        self.icon_textures.clear();
        self.app_icon_textures.clear();
        self.last_applied_app_icon_pack_id = None;
    }

    fn select_pack(&mut self, pack_id: &str) {
        let loaded = load_pack_for_preview(pack_id, self.packs_dir.as_deref());
        self.config.active_pack_id = loaded.id().to_string();
        self.active_pack = loaded;
        self.preview.invalidate_render_cache();
        self.on_config_changed(true);
    }

    fn on_config_changed(&mut self, immediate: bool) {
        self.config.sanitize();
        self.ipc.queue_config_sync(self.config.clone(), immediate);
        if immediate {
            self.has_unpersisted_config = false;
            if let Some((cfg, persist)) = self.ipc.flush_if_due(true) {
                if persist && !self.ipc.is_enabled() {
                    self.save_config_atomic(&cfg);
                }
            }
        } else {
            self.has_unpersisted_config = true;
        }
    }

    fn save_config_atomic(&self, cfg: &AppConfig) {
        if let Some(path) = &self.config_path {
            if let Err(err) = cfg.save_atomic(path) {
                warn!(path = %path.display(), error = %err, "settings failed to save config.toml");
            }
        }
    }

    fn handle_import_path(&mut self, source: &Path) {
        let lang = self.lang();
        self.pending_delete_pack_id = None;
        let target_dir = self
            .packs_dir
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join("petxcursor-packs"));
        match import_pack_to_dir(source, &target_dir) {
            Ok(summary) => {
                let pack_id = summary.meta.id.clone();
                let display_name = pack_display_name(&summary, lang);
                info!(pack_id = %pack_id, source = %source.display(), "imported custom PetPack v1");
                self.icon_textures.remove(&pack_id);
                self.app_icon_textures.remove(&pack_id);
                self.refresh_pack_list();
                self.active_pack = load_pack_for_preview(&pack_id, self.packs_dir.as_deref());
                self.preview.invalidate_render_cache();
                self.config.active_pack_id = pack_id.clone();
                if !self.ipc.is_enabled() {
                    self.save_config_atomic(&self.config);
                }
                self.ipc.send(&SettingsToMain::ReloadPacks {
                    select: Some(pack_id),
                });
                self.active_view = StudioView::Packs;
                self.feedback = Some(FeedbackBanner::Success(if lang.is_zh() {
                    format!("已导入并启用：{display_name}")
                } else {
                    format!("Imported and active: {display_name}")
                }));
            }
            Err(err) => {
                warn!(source = %source.display(), error = %err, "pet pack import validation failed");
                let lines = format_pack_error(&err, lang.is_zh());
                self.active_view = StudioView::Packs;
                self.feedback = Some(FeedbackBanner::Error {
                    title: lang
                        .t("宠物包校验失败", "Pack validation failed")
                        .to_string(),
                    lines,
                });
            }
        }
    }

    fn handle_delete_pack(&mut self, pack_id: &str) {
        let lang = self.lang();
        let Some(packs_dir) = self.packs_dir.clone() else {
            self.pending_delete_pack_id = None;
            return;
        };
        let Some(summary) = self
            .packs
            .iter()
            .find(|summary| !summary.builtin && summary.meta.id == pack_id)
            .cloned()
        else {
            self.pending_delete_pack_id = None;
            return;
        };
        let display_name = pack_display_name(&summary, lang);
        match delete_pack_from_dir(pack_id, &packs_dir) {
            Ok(()) => {
                info!(pack_id = %pack_id, "deleted custom PetPack v1");
                let active_changed = self.config.active_pack_id == pack_id;
                let icon_changed = self.config.app_icon_pack_id.as_deref() == Some(pack_id);
                if active_changed {
                    self.config.active_pack_id = BUILTIN_BLACK_CAT_ID.to_string();
                }
                if icon_changed {
                    self.config.app_icon_pack_id = None;
                }
                self.icon_textures.remove(pack_id);
                self.app_icon_textures.remove(pack_id);
                self.refresh_pack_list();
                if active_changed {
                    self.active_pack = load_pack_for_preview(
                        &self.config.active_pack_id,
                        self.packs_dir.as_deref(),
                    );
                    self.preview.invalidate_render_cache();
                }
                if active_changed || icon_changed {
                    self.on_config_changed(true);
                }
                self.ipc.send(&SettingsToMain::ReloadPacks { select: None });
                self.feedback = Some(FeedbackBanner::Success(if lang.is_zh() {
                    format!("已删除：{display_name}")
                } else {
                    format!("Deleted: {display_name}")
                }));
            }
            Err(err) => {
                warn!(pack_id = %pack_id, error = %err, "failed to delete custom PetPack v1");
                let lines = format_pack_error(&err, lang.is_zh());
                self.feedback = Some(FeedbackBanner::Error {
                    title: lang.t("删除失败", "Delete failed").to_string(),
                    lines,
                });
            }
        }
        self.pending_delete_pack_id = None;
    }

    fn handle_export_template(&mut self) {
        let lang = self.lang();
        let builtin_id =
            if petxcursor_pack::builtin_pack_ids().contains(&self.config.active_pack_id.as_str()) {
                self.config.active_pack_id.clone()
            } else {
                BUILTIN_BLACK_CAT_ID.to_string()
            };

        let picked = rfd::FileDialog::new()
            .set_title(lang.t("选择导出模板目录", "Choose Template Folder"))
            .pick_folder();
        let Some(base_dir) = picked else {
            return;
        };

        let dest = base_dir.join(format!("petxcursor-template-{builtin_id}"));
        match export_pack_template(&builtin_id, &dest) {
            Ok(exported) => {
                info!(dest = %exported.root_dir.display(), "exported creator template from settings");
                self.feedback = Some(FeedbackBanner::Success(if lang.is_zh() {
                    format!("已导出模板：{}", exported.root_dir.display())
                } else {
                    format!("Exported template to {}", exported.root_dir.display())
                }));
            }
            Err(err) => {
                let lines = format_pack_error(&err, lang.is_zh());
                self.feedback = Some(FeedbackBanner::Error {
                    title: lang
                        .t("宠物包校验失败", "Pack validation failed")
                        .to_string(),
                    lines,
                });
            }
        }
    }

    fn start_update_check(&mut self) {
        if self.update_worker.start_check(env!("CARGO_PKG_VERSION")) {
            self.update_status = UpdateUiStatus::Checking;
        }
    }

    fn start_update_download(&mut self) {
        let Some(update) = self.available_update.clone() else {
            return;
        };
        let dest_dir = AppConfig::default_updates_dir()
            .unwrap_or_else(|| std::env::temp_dir().join("petxcursor-updates"));
        if self
            .update_worker
            .start_download(env!("CARGO_PKG_VERSION"), dest_dir)
        {
            self.update_status = UpdateUiStatus::Downloading {
                version: update.version,
            };
        }
    }

    fn poll_update_worker(&mut self, ctx: &egui::Context) {
        let events = self.update_worker.poll();
        if events.is_empty() {
            if self.update_worker.is_busy() {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
            return;
        }
        for event in events {
            match event {
                UpdateEvent::Check(Ok(UpdateCheckResult::UpToDate { latest_version })) => {
                    self.available_update = None;
                    self.update_status = UpdateUiStatus::UpToDate { latest_version };
                }
                UpdateEvent::Check(Ok(UpdateCheckResult::Available(update))) => {
                    self.update_status = UpdateUiStatus::Available {
                        version: update.version.clone(),
                    };
                    self.available_update = Some(update);
                }
                UpdateEvent::Check(Ok(UpdateCheckResult::NoPlatformAsset {
                    latest_version,
                    ..
                })) => {
                    self.available_update = None;
                    self.update_status = UpdateUiStatus::NoPlatformAsset { latest_version };
                }
                UpdateEvent::Check(Err(err)) => {
                    if let Some(downloaded) = &self.downloaded_update {
                        self.update_status = UpdateUiStatus::Downloaded {
                            version: downloaded.version.clone(),
                            path: downloaded.path.clone(),
                        };
                    } else {
                        self.update_status = UpdateUiStatus::Failed {
                            message: err.to_string(),
                        };
                    }
                }
                UpdateEvent::Download(Ok(downloaded)) => {
                    reveal_in_file_manager(&downloaded.path);
                    self.update_status = UpdateUiStatus::Downloaded {
                        version: downloaded.version.clone(),
                        path: downloaded.path.clone(),
                    };
                    self.downloaded_update = Some(downloaded);
                }
                UpdateEvent::Download(Err(err)) => {
                    self.update_status = UpdateUiStatus::Failed {
                        message: err.to_string(),
                    };
                }
            }
        }
        ctx.request_repaint();
    }

    fn process_incoming_ipc(&mut self, ctx: &egui::Context) {
        for msg in self.ipc.poll_incoming() {
            match msg {
                MainToSettings::Focus => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                MainToSettings::ConfigSync { mut config } => {
                    config.sanitize();
                    let pack_changed = config.active_pack_id != self.config.active_pack_id;
                    self.config = config;
                    self.hotkey_draft = display_hotkey_for_os(&self.config.pause_hotkey);
                    if pack_changed {
                        self.active_pack = load_pack_for_preview(
                            &self.config.active_pack_id,
                            self.packs_dir.as_deref(),
                        );
                        self.preview.invalidate_render_cache();
                    }
                }
                MainToSettings::StatusUpdate {
                    active_pack_id,
                    pointer_style,
                    cursor_mode,
                    paused,
                    auto_paused_reason,
                } => {
                    self.resident_paused = paused;
                    self.resident_pointer_style = Some(pointer_style);
                    self.resident_cursor_mode = Some(cursor_mode);
                    self.auto_paused_reason = auto_paused_reason;
                    self.config.pointer_style = pointer_style;
                    if active_pack_id != self.config.active_pack_id {
                        self.config.active_pack_id = active_pack_id;
                        self.active_pack = load_pack_for_preview(
                            &self.config.active_pack_id,
                            self.packs_dir.as_deref(),
                        );
                        self.preview.invalidate_render_cache();
                    }
                }
                MainToSettings::Shutdown => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn ensure_pack_avatar(
        &mut self,
        ctx: &egui::Context,
        pack_id: &str,
        source_path: Option<&Path>,
    ) -> Option<egui::TextureId> {
        let summary_style = self
            .packs
            .iter()
            .find(|summary| summary.meta.id == pack_id)
            .and_then(ProceduralStyle::from_summary)
            .or_else(|| ProceduralCoat::from_pack_id(pack_id).map(ProceduralStyle::from_coat));
        let summary_hash = avatar_cache_key(summary_style.as_ref());
        if let Some((cached_hash, tex)) = self.icon_textures.get(pack_id) {
            if *cached_hash == summary_hash {
                return Some(tex.id());
            }
        }

        let loaded = if summary_style.is_none() {
            source_path.and_then(|path| load_pack(path).ok())
        } else {
            None
        };
        let style = summary_style.or_else(|| loaded.as_ref().and_then(ProceduralStyle::from_pack));
        let cache_hash = avatar_cache_key(style.as_ref());
        if let Some((cached_hash, tex)) = self.icon_textures.get(pack_id) {
            if *cached_hash == cache_hash {
                return Some(tex.id());
            }
        }

        let color_img = if let Some(style) = style {
            render_style_avatar_image(style, 128)?
        } else {
            let icon_frame = loaded.and_then(|p| p.icon)?;
            ColorImage::from_rgba_premultiplied(
                [icon_frame.width as usize, icon_frame.height as usize],
                &icon_frame.premul_rgba,
            )
        };

        let handle = ctx.load_texture(
            format!("pet_avatar_{pack_id}"),
            color_img,
            TextureOptions::LINEAR,
        );
        let id = handle.id();
        self.icon_textures
            .insert(pack_id.to_string(), (cache_hash, handle));
        Some(id)
    }

    fn ensure_app_icon_texture(
        &mut self,
        ctx: &egui::Context,
        pack_id: &str,
        source_path: Option<&Path>,
    ) -> Option<egui::TextureId> {
        if let Some(tex) = self.app_icon_textures.get(pack_id) {
            return Some(tex.id());
        }

        let pack = load_pack_for_app_icon(pack_id, source_path, self.packs_dir.as_deref())?;
        let pm = render_pack_app_icon_pixmap(&pack, 128)?;
        let color_img = ColorImage::from_rgba_premultiplied(
            [pm.width() as usize, pm.height() as usize],
            pm.data(),
        );
        let handle = ctx.load_texture(
            format!("app_icon_badge_{pack_id}"),
            color_img,
            TextureOptions::LINEAR,
        );
        let id = handle.id();
        self.app_icon_textures.insert(pack_id.to_string(), handle);
        Some(id)
    }

    fn sync_window_app_icon_if_changed(&mut self, ctx: &egui::Context) {
        let desired = self.config.effective_app_icon_pack_id().to_string();
        if self.last_applied_app_icon_pack_id.as_deref() == Some(desired.as_str()) {
            return;
        }
        self.last_applied_app_icon_pack_id = Some(desired.clone());

        if let Some(pack) = load_pack_for_app_icon(&desired, None, self.packs_dir.as_deref()) {
            if let Some(pm) = render_pack_app_icon_pixmap(&pack, 256) {
                let icon_data = egui::IconData {
                    rgba: pixmap_to_straight_rgba(&pm),
                    width: pm.width(),
                    height: pm.height(),
                };
                ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(Arc::new(icon_data))));
                if cfg!(target_os = "macos") {
                    if let Ok(png) = pm.encode_png() {
                        if let Err(err) = apply_app_icon_png(&png) {
                            warn!(pack_id = %desired, error = %err, "failed to apply macOS settings app icon");
                        }
                    }
                }
            }
        }
    }

    fn render_header(&mut self, ui: &mut Ui) {
        let lang = self.lang();
        let mut clicked_pack: Option<String> = None;

        let (header_rect, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), layout::HEADER_H),
            egui::Sense::hover(),
        );
        let btn_d = layout::HEADER_CONTROL_H;

        // Pre-measure right toolbar width so the center nav can sit truly dead-center
        // without colliding at minimum window width (880px).
        let lang_pill_label = if lang.is_zh() { "EN" } else { "中文" };
        let lang_galley = ui.painter().layout_no_wrap(
            lang_pill_label.to_owned(),
            egui::FontId::proportional(12.5),
            palette::INK,
        );
        let lang_pill_w = (lang_galley.size().x + 24.0).max(btn_d);
        let avatar_gap = 5.0_f32;
        let group_gap = 8.0_f32;
        let coats_count = 6.0_f32;
        let right_w = btn_d
            + group_gap
            + coats_count * btn_d
            + (coats_count - 1.0) * avatar_gap
            + group_gap
            + lang_pill_w;
        let right_start_x = (header_rect.max.x - right_w).max(header_rect.min.x);

        // Pre-measure center navigation control width.
        let nav_options: [(StudioView, &str); 3] = [
            (StudioView::Stage, lang.t("舞台", "Stage")),
            (StudioView::Settings, lang.t("偏好", "Settings")),
            (StudioView::Packs, lang.t("宠物包", "Packs")),
        ];
        let nav_seg_pad_x = 24.0_f32;
        let nav_min_seg_w = 58.0_f32;
        let nav_w = segmented_control_width(ui, &nav_options, nav_seg_pad_x, nav_min_seg_w);

        // Left zone: Live selected app entry logo emblem + wordmark (+ restrained status pill when paused).
        let cy = header_rect.center().y;
        let logo_size = 32.0_f32;
        let logo_rect = egui::Rect::from_center_size(
            egui::pos2(header_rect.min.x + logo_size * 0.5, cy),
            Vec2::splat(logo_size),
        );
        let icon_pack_id = self.config.effective_app_icon_pack_id().to_string();
        if let Some(tex_id) = self.ensure_app_icon_texture(ui.ctx(), &icon_pack_id, None) {
            ui.painter().image(
                tex_id,
                logo_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            draw_cat_logo_mark(ui.painter(), logo_rect);
        }

        let wordmark_x = logo_rect.max.x + 6.0;
        let wordmark_font = fonts::semibold_font(19.0);
        let wordmark_g = ui.painter().layout_no_wrap(
            "petxcursor".to_owned(),
            wordmark_font.clone(),
            palette::INK,
        );
        ui.painter().text(
            egui::pos2(wordmark_x, cy),
            egui::Align2::LEFT_CENTER,
            "petxcursor",
            wordmark_font,
            palette::INK,
        );
        let mut left_end_x = wordmark_x + wordmark_g.size().x;

        // Compute ideal centered X for navigation bar so status pill can truncate cleanly if needed.
        let nav_ideal_x = (header_rect.center().x - nav_w * 0.5)
            .min(right_start_x - nav_w - 12.0)
            .max(left_end_x + 12.0);

        if self.resident_paused || self.auto_paused_reason.is_some() {
            let max_badge_w = (nav_ideal_x - left_end_x - 20.0).max(0.0);
            if max_badge_w >= 48.0 {
                let raw_label = if self.resident_paused {
                    lang.t("已暂停", "Paused").to_string()
                } else if let Some(reason) = &self.auto_paused_reason {
                    if lang.is_zh() {
                        format!("暂停 · {reason}")
                    } else {
                        format!("Paused · {reason}")
                    }
                } else {
                    String::new()
                };
                let badge_font = egui::FontId::proportional(12.0);
                let badge_pad_x = 10.0_f32;
                let badge_text_max = (max_badge_w - badge_pad_x * 2.0).max(20.0);
                let full_w = ui
                    .painter()
                    .layout_no_wrap(raw_label.clone(), badge_font.clone(), palette::INK)
                    .size()
                    .x;
                let badge_w = (full_w + badge_pad_x * 2.0).min(max_badge_w);
                let badge_rect = egui::Rect::from_min_size(
                    egui::pos2(left_end_x + 10.0, cy - 12.0),
                    Vec2::new(badge_w, 24.0),
                );
                ui.painter()
                    .rect_filled(badge_rect, CornerRadius::same(12), palette::AMBER_SOFT);
                paint_truncated_text(
                    ui.painter(),
                    egui::pos2(badge_rect.center().x, cy),
                    egui::Align2::CENTER_CENTER,
                    &raw_label,
                    badge_font,
                    palette::INK,
                    badge_text_max,
                );
                left_end_x = badge_rect.max.x;
            }
        }

        // Center zone: Truly centered segmented navigation (`Stage` | `Settings` | `Packs`).
        let nav_x = (header_rect.center().x - nav_w * 0.5).clamp(
            left_end_x + 12.0,
            (right_start_x - nav_w - 12.0).max(left_end_x + 12.0),
        );
        let nav_rect =
            egui::Rect::from_min_size(egui::pos2(nav_x, cy - btn_d * 0.5), Vec2::new(nav_w, btn_d));
        let mut nav_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(nav_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        segmented_control_sized(
            &mut nav_ui,
            &mut self.active_view,
            &nav_options,
            btn_d,
            nav_seg_pad_x,
            nav_min_seg_w,
        );

        // Right zone: Mute circle, 6 circular coat avatars, language toggle pill — all 36px high.
        let right_rect = egui::Rect::from_min_size(
            egui::pos2(right_start_x, cy - btn_d * 0.5),
            Vec2::new(right_w, btn_d),
        );
        let mut right_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(right_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        right_ui.spacing_mut().item_spacing.x = 0.0;

        let muted = !self.config.sound_enabled;
        if ghost_circle_button(&mut right_ui, btn_d, |p, c, r, col| {
            paint_speaker_icon(p, c, r, col, muted);
        })
        .on_hover_text(if muted {
            lang.t("开启音效", "Unmute sound")
        } else {
            lang.t("静音", "Mute sound")
        })
        .clicked()
        {
            self.config.sound_enabled = !self.config.sound_enabled;
            self.on_config_changed(true);
        }

        right_ui.add_space(group_gap);

        let coats: [(&str, &str, &str, Color32); 6] = [
            (BUILTIN_BLACK_CAT_ID, "小黑猫", "Midnight Cat", palette::INK),
            (
                BUILTIN_ORANGE_CAT_ID,
                "小橘猫",
                "Marmalade Cat",
                Color32::from_rgb(0xEE, 0x8E, 0x35),
            ),
            (
                BUILTIN_TUXEDO_CAT_ID,
                "奶牛猫",
                "Tuxedo Cat",
                Color32::from_rgb(0x1C, 0x1B, 0x1E),
            ),
            (
                BUILTIN_CALICO_CAT_ID,
                "三花猫",
                "Calico Cat",
                Color32::from_rgb(0xF6, 0xEE, 0xDF),
            ),
            (
                BUILTIN_SHIBA_YELLOW_ID,
                "黄柴犬",
                "Shiba Inu",
                Color32::from_rgb(0xDD, 0x8A, 0x3B),
            ),
            (
                BUILTIN_SHIBA_BLACK_ID,
                "黑豆柴",
                "Black Mameshiba",
                Color32::from_rgb(0x24, 0x20, 0x1D),
            ),
        ];

        for (idx, (pack_id, zh, en, fallback)) in coats.into_iter().enumerate() {
            if idx > 0 {
                right_ui.add_space(avatar_gap);
            }
            let active = self.config.active_pack_id == pack_id;
            let tex = self.ensure_pack_avatar(right_ui.ctx(), pack_id, None);
            if coat_avatar_button(&mut right_ui, btn_d, tex, active, fallback, lang.t(zh, en))
                .clicked()
                && !active
            {
                clicked_pack = Some(pack_id.to_string());
            }
        }

        right_ui.add_space(group_gap);

        if header_pill_button(&mut right_ui, lang_pill_label, false)
            .on_hover_text(lang.t("切换语言", "Switch language"))
            .clicked()
        {
            self.config.language = if lang.is_zh() {
                Language::EnUs
            } else {
                Language::ZhCn
            };
            self.on_config_changed(true);
        }

        if let Some(pack_id) = clicked_pack {
            self.select_pack(&pack_id);
        }
    }

    fn render_stage_view(&mut self, ui: &mut Ui) {
        let lang = self.lang();
        let events = self
            .preview
            .ui(ui, &self.active_pack, &mut self.config, lang);
        if events.config_changed {
            self.on_config_changed(true);
        }
        if let Some(action) = events.action {
            self.ipc.send(&SettingsToMain::PreviewAction { action });
        }
    }

    fn render_settings_view(&mut self, ui: &mut Ui) {
        let lang = self.lang();
        let mut changed_slider = false;
        let mut changed_immediate = false;
        let mut audition_action: Option<PetAction> = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                centered_column(ui, 720.0, |ui| {
                    // 1. Pointer Style
                    let pointer_subtitle = if self.config.pointer_style.is_custom()
                        && self.resident_pointer_style == Some(self.config.pointer_style)
                        && self.resident_cursor_mode == Some(CursorMode::Companion)
                    {
                        lang.t(
                            "当前环境无法隐藏系统光标，已安全回退到系统光标",
                            "System cursor hiding is unavailable; safely using the native cursor",
                        )
                    } else {
                        match self.config.pointer_style {
                            PointerStyle::System => lang.t(
                                "保留系统光标，宠物在指针旁跟随互动",
                                "Keeps the native cursor while your pet follows alongside",
                            ),
                            PointerStyle::SoftDot => lang.t(
                                "隐藏系统光标，显示柔和圆点；暂停或异常时自动恢复系统光标",
                                "Replaces the cursor with a soft dot and restores the system cursor on pause or failure",
                            ),
                            PointerStyle::LaserDot => lang.t(
                                "隐藏系统光标，显示可拖尾、点击增强的红色激光点；异常时自动恢复",
                                "Replaces the cursor with a trailing red laser dot and restores the system cursor on failure",
                            ),
                            PointerStyle::YarnBall => lang.t(
                                "隐藏系统光标，显示随移动滚动、按压变形的毛线球；异常时自动恢复",
                                "Replaces the cursor with a rolling, squishy yarn ball and restores the system cursor on failure",
                            ),
                            PointerStyle::Bone => lang.t(
                                "隐藏系统光标，显示随移动摆动、点击轻弹的小骨头；异常时自动恢复",
                                "Replaces the cursor with a springy dog bone and restores the system cursor on failure",
                            ),
                        }
                    };
                    hairline_section(
                        ui,
                        true,
                        lang.t("指针样式", "Pointer style"),
                        Some(pointer_subtitle),
                        |ui| {
                            if pointer_style_picker(
                                ui,
                                &mut self.config.pointer_style,
                                lang,
                                false,
                            ) {
                                changed_immediate = true;
                            }

                            if self.config.pointer_style.is_custom() {
                                ui.add_space(6.0);
                                indented_block(ui, |ui| {
                                    if slider_row_indented(
                                        ui,
                                        lang.t("指针大小", "Pointer size"),
                                        &mut self.config.pointer_scale,
                                        0.70..=1.60,
                                        0.05,
                                        |v| format!("{v:.2}x"),
                                        &mut changed_slider,
                                    ) {
                                        changed_immediate = true;
                                    }

                                    if toggle_row(
                                        ui,
                                        lang.t(
                                            "输入 / 缩放时自动切回系统光标",
                                            "Auto-switch to native cursor (text / resize)",
                                        ),
                                        &mut self.config.pointer_semantic_morph,
                                    ) {
                                        changed_immediate = true;
                                    }
                                });
                            }
                        },
                    );

                    // 2. Scale, Distance, Speed & Offset
                    hairline_section(
                        ui,
                        false,
                        lang.t("尺寸与跟随", "Size & motion"),
                        None,
                        |ui| {
                            if slider_row(
                                ui,
                                lang.t("宠物尺寸", "Scale"),
                                &mut self.config.scale,
                                0.4..=3.0,
                                0.05,
                                |v| format!("{v:.2}x"),
                                &mut changed_slider,
                            ) {
                                changed_immediate = true;
                            }

                            if slider_row(
                                ui,
                                lang.t("跟随距离", "Follow distance"),
                                &mut self.config.follow_distance,
                                0.3..=3.0,
                                0.05,
                                |v| format!("{v:.2}x"),
                                &mut changed_slider,
                            ) {
                                changed_immediate = true;
                            }

                            if slider_row(
                                ui,
                                lang.t("移动速度", "Follow speed"),
                                &mut self.config.follow_speed,
                                0.25..=3.0,
                                0.05,
                                |v| format!("{v:.2}x"),
                                &mut changed_slider,
                            ) {
                                changed_immediate = true;
                            }

                            let mut responsiveness_pct =
                                (self.config.follow_responsiveness * 100.0).round();
                            let mut responsiveness_changed = false;
                            let responsiveness_released = slider_row(
                                ui,
                                lang.t("跟手程度", "Follow responsiveness"),
                                &mut responsiveness_pct,
                                0.0..=100.0,
                                5.0,
                                |v| format!("{v:.0}%"),
                                &mut responsiveness_changed,
                            );
                            if responsiveness_changed {
                                self.config.follow_responsiveness =
                                    (responsiveness_pct / 100.0).clamp(0.0, 1.0);
                                changed_slider = true;
                            }
                            if responsiveness_released {
                                changed_immediate = true;
                            }

                            if slider_row(
                                ui,
                                lang.t("水平偏移 X", "Offset X"),
                                &mut self.config.offset[0],
                                -256.0..=256.0,
                                1.0,
                                |v| format!("{v:.0} px"),
                                &mut changed_slider,
                            ) {
                                changed_immediate = true;
                            }

                            if slider_row(
                                ui,
                                lang.t("垂直偏移 Y", "Offset Y"),
                                &mut self.config.offset[1],
                                -256.0..=256.0,
                                1.0,
                                |v| format!("{v:.0} px"),
                                &mut changed_slider,
                            ) {
                                changed_immediate = true;
                            }

                            ui.add_space(4.0);
                            if compact_pill_button(
                                ui,
                                lang.t("重置尺寸与偏移", "Reset size & offset"),
                                false,
                            )
                            .clicked()
                            {
                                self.config.scale = 1.0;
                                self.config.follow_distance = 1.0;
                                self.config.follow_speed = 1.0;
                                self.config.follow_responsiveness = 0.85;
                                self.config.offset = [0.0, 0.0];
                                changed_immediate = true;
                            }
                        },
                    );

                    // 3. Occlusion, Fade Style & Text Auto-Shrink
                    hairline_section(
                        ui,
                        false,
                        lang.t("遮挡与避让", "Occlusion & avoidance"),
                        Some(lang.t(
                            "避免宠物遮挡按钮、文字与操作落点",
                            "Keep buttons, text, and targets unobstructed",
                        )),
                        |ui| {
                            if segmented_row(
                                ui,
                                lang.t("避让模式", "Avoidance mode"),
                                &mut self.config.occlusion_mode,
                                &[
                                    (OcclusionMode::Off, lang.t("关闭", "Off")),
                                    (OcclusionMode::Fade, lang.t("半透明", "Fade")),
                                    (OcclusionMode::Dodge, lang.t("让路", "Dodge")),
                                    (OcclusionMode::DodgeAndFade, lang.t("让路+透明", "Smart")),
                                ],
                            ) {
                                changed_immediate = true;
                            }

                            let show_fade = matches!(
                                self.config.occlusion_mode,
                                OcclusionMode::Fade | OcclusionMode::DodgeAndFade
                            );
                            if self.config.occlusion_mode != OcclusionMode::Off {
                                ui.add_space(2.0);
                                indented_block(ui, |ui| {
                                    if show_fade {
                                        let mut opacity_pct =
                                            (self.config.occlusion_opacity * 100.0).round();
                                        let mut opacity_changed = false;
                                        let opacity_released = slider_row_indented(
                                            ui,
                                            lang.t("遮挡不透明度", "Occlusion opacity"),
                                            &mut opacity_pct,
                                            10.0..=85.0,
                                            1.0,
                                            |v| format!("{v:.0}%"),
                                            &mut opacity_changed,
                                        );
                                        if opacity_changed {
                                            self.config.occlusion_opacity =
                                                (opacity_pct / 100.0).clamp(0.10, 0.85);
                                            changed_slider = true;
                                        }
                                        if opacity_released {
                                            changed_immediate = true;
                                        }

                                        if segmented_row(
                                            ui,
                                            lang.t("淡出样式", "Fade style"),
                                            &mut self.config.occlusion_fade_style,
                                            &[
                                                (
                                                    OcclusionFadeStyle::Whole,
                                                    lang.t("整体淡出", "Whole pet"),
                                                ),
                                                (
                                                    OcclusionFadeStyle::Spotlight,
                                                    lang.t("局部淡出", "Near cursor"),
                                                ),
                                            ],
                                        ) {
                                            changed_immediate = true;
                                        }
                                    }

                                    if toggle_row(
                                        ui,
                                        lang.t(
                                            "鼠标靠近宠物时避让",
                                            "Avoid when pointer nears pet",
                                        ),
                                        &mut self.config.occlusion_on_hover,
                                    ) {
                                        changed_immediate = true;
                                    }
                                    if toggle_row(
                                        ui,
                                        lang.t(
                                            "悬停按钮、文本或拖拽时避让",
                                            "Avoid on links, text, or drag",
                                        ),
                                        &mut self.config.occlusion_on_interactive_cursor,
                                    ) {
                                        changed_immediate = true;
                                    }
                                    if show_fade
                                        && toggle_row(
                                            ui,
                                            lang.t(
                                                "静坐或睡觉时轻度半透明",
                                                "Soft fade while resting",
                                            ),
                                            &mut self.config.occlusion_on_rest,
                                        )
                                    {
                                        changed_immediate = true;
                                    }
                                });
                            }

                            ui.add_space(2.0);
                            if toggle_row(
                                ui,
                                lang.t(
                                    "文本 / 精细区域自动缩小",
                                    "Auto-shrink in text & precision zones",
                                ),
                                &mut self.config.text_auto_shrink,
                            ) {
                                changed_immediate = true;
                            }
                            if self.config.text_auto_shrink {
                                indented_block(ui, |ui| {
                                    if slider_row_indented(
                                        ui,
                                        lang.t("缩小比例", "Shrink scale"),
                                        &mut self.config.text_shrink_scale,
                                        0.40..=0.95,
                                        0.02,
                                        |v| format!("{v:.2}x"),
                                        &mut changed_slider,
                                    ) {
                                        changed_immediate = true;
                                    }
                                });
                            }
                        },
                    );

                    // 4. Visuals & Audio
                    hairline_section(
                        ui,
                        false,
                        lang.t("视觉与音效", "Visuals & sound"),
                        None,
                        |ui| {
                            if toggle_row(
                                ui,
                                lang.t("地面阴影", "Ground shadow"),
                                &mut self.config.shadow_enabled,
                            ) {
                                changed_immediate = true;
                            }
                            if toggle_row(
                                ui,
                                lang.t("交互特效", "Interaction effects"),
                                &mut self.config.effects_enabled,
                            ) {
                                changed_immediate = true;
                            }
                            if toggle_row(
                                ui,
                                lang.t("静置节能", "Low-power idle"),
                                &mut self.config.low_power_idle,
                            ) {
                                changed_immediate = true;
                            }
                            if toggle_row(
                                ui,
                                lang.t("交互音效", "Sound effects"),
                                &mut self.config.sound_enabled,
                            ) {
                                changed_immediate = true;
                            }

                            let mut vol_pct = (self.config.sound_volume * 100.0).round();
                            let mut vol_changed = false;
                            let vol_released = slider_row_accent(
                                ui,
                                lang.t("音量", "Volume"),
                                &mut vol_pct,
                                0.0..=100.0,
                                1.0,
                                |v| format!("{v:.0}%"),
                                true,
                                &mut vol_changed,
                            );
                            if vol_changed {
                                self.config.sound_volume = (vol_pct / 100.0).clamp(0.0, 1.0);
                                changed_slider = true;
                            }
                            if vol_released {
                                changed_immediate = true;
                            }

                            ui.horizontal(|ui| {
                                ui.set_min_height(layout::ROW_H);
                                ui.label(
                                    RichText::new(lang.t("试听", "Audition"))
                                        .size(14.0)
                                        .color(palette::INK),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let voice =
                                            ProceduralStyle::from_pack(&self.active_pack)
                                                .map(|style| style.profile.voice)
                                                .unwrap_or(RigVoice::Cat);
                                        let (meow_zh, meow_en, purr_zh, purr_en) = match voice {
                                            RigVoice::Dog => ("汪叫", "Bark", "喘气", "Pant"),
                                            RigVoice::Squeak => {
                                                ("吱吱", "Squeak", "呼噜", "Chirp")
                                            }
                                            RigVoice::Cat => ("喵叫", "Meow", "呼噜", "Purr"),
                                        };
                                        let cues = [
                                            (PetAction::Fall, "摔倒", "Fall"),
                                            (PetAction::Roll, "翻滚", "Roll"),
                                            (PetAction::Meow, meow_zh, meow_en),
                                            (PetAction::Purr, purr_zh, purr_en),
                                            (PetAction::PawLeft, "拍爪", "Pat"),
                                        ];
                                        for (action, zh, en) in cues {
                                            if compact_pill_button(ui, lang.t(zh, en), false)
                                                .clicked()
                                            {
                                                audition_action = Some(action);
                                            }
                                        }
                                    },
                                );
                            });
                        },
                    );

                    // 5. Focus & App Blacklist
                    hairline_section(
                        ui,
                        false,
                        lang.t("专注与黑名单", "Focus & blacklist"),
                        Some(lang.t(
                            "匹配应用名、Bundle ID 或 exe",
                            "Matches app name, Bundle ID, or exe",
                        )),
                        |ui| {
                            if toggle_row(
                                ui,
                                lang.t("全屏应用自动暂停", "Pause in fullscreen apps"),
                                &mut self.config.pause_on_fullscreen,
                            ) {
                                changed_immediate = true;
                            }

                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.set_min_height(layout::CONTROL_H);
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let add_label = lang.t("添加", "Add");
                                let add_w = (ui
                                    .painter()
                                    .layout_no_wrap(
                                        add_label.to_owned(),
                                        egui::FontId::proportional(13.5),
                                        palette::INK,
                                    )
                                    .size()
                                    .x
                                    + 28.0)
                                    .max(layout::CONTROL_H);
                                let input_w = (ui.available_width() - add_w - 8.0).max(160.0);
                                let edit = studio_text_input(
                                    ui,
                                    &mut self.blacklist_draft,
                                    lang.t("输入应用名，如 Blender", "App name, e.g. Blender"),
                                    input_w,
                                );
                                let enter = edit.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                let add_btn = pill_button(
                                    ui,
                                    add_label,
                                    !self.blacklist_draft.trim().is_empty(),
                                );
                                if (add_btn.clicked() || enter)
                                    && !self.blacklist_draft.trim().is_empty()
                                {
                                    let entry = self.blacklist_draft.trim().to_string();
                                    if self.add_blacklist_entries(&[entry.as_str()]) {
                                        changed_immediate = true;
                                    }
                                    self.blacklist_draft.clear();
                                }
                            });

                            ui.add_space(2.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                                if compact_pill_button(
                                    ui,
                                    lang.t("+ 常见创作软件", "+ Creative apps"),
                                    false,
                                )
                                .clicked()
                                    && self.add_blacklist_entries(COMMON_CREATIVE_APPS)
                                {
                                    changed_immediate = true;
                                }
                                if compact_pill_button(
                                    ui,
                                    lang.t("+ 常见游戏", "+ Common games"),
                                    false,
                                )
                                .clicked()
                                    && self.add_blacklist_entries(COMMON_GAME_APPS)
                                {
                                    changed_immediate = true;
                                }
                                if !self.config.blacklist_apps.is_empty()
                                    && compact_pill_button(ui, lang.t("清空", "Clear"), false)
                                        .clicked()
                                {
                                    self.config.blacklist_apps.clear();
                                    changed_immediate = true;
                                }
                            });

                            if !self.config.blacklist_apps.is_empty() {
                                ui.add_space(4.0);
                                let mut remove_idx: Option<usize> = None;
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                                    for (idx, item) in
                                        self.config.blacklist_apps.iter().enumerate()
                                    {
                                        let label = format!("{item}  ×");
                                        if compact_pill_button(ui, &label, false)
                                            .on_hover_text(lang.t("移除", "Remove"))
                                            .clicked()
                                        {
                                            remove_idx = Some(idx);
                                        }
                                    }
                                });
                                if let Some(idx) = remove_idx {
                                    self.config.blacklist_apps.remove(idx);
                                    changed_immediate = true;
                                }
                            }
                        },
                    );

                    // 5.5. App Logo Icon picker (built-in & custom packs)
                    hairline_section(
                        ui,
                        false,
                        lang.t("应用图标", "App icon"),
                        Some(lang.t(
                            "选择任意宠物作为应用 Logo（Dock / 窗口 / 托盘）",
                            "Pick any pet as the app logo (Dock / window / tray)",
                        )),
                        |ui| {
                            let follow_active = self.config.app_icon_pack_id.is_none();
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                                if pill_button(
                                    ui,
                                    lang.t("跟随当前宠物", "Follow active pet"),
                                    follow_active,
                                )
                                .clicked()
                                    && !follow_active
                                {
                                    self.config.app_icon_pack_id = None;
                                    changed_immediate = true;
                                }
                            });

                            ui.add_space(10.0);

                            let summaries = self.packs.clone();
                            let selected_icon_id =
                                self.config.effective_app_icon_pack_id().to_string();
                            let mut picked_icon: Option<String> = None;

                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
                                for summary in &summaries {
                                    let id = &summary.meta.id;
                                    let tex = self.ensure_app_icon_texture(
                                        ui.ctx(),
                                        id,
                                        summary.source_path.as_deref(),
                                    );
                                    let is_selected = selected_icon_id == *id;
                                    let name = pack_display_name(summary, lang);
                                    let (rect, resp) = ui.allocate_exact_size(
                                        Vec2::splat(60.0),
                                        egui::Sense::click(),
                                    );
                                    let resp = resp
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(&name);

                                    if ui.is_rect_visible(rect) {
                                        if let Some(tex_id) = tex {
                                            let img_rect = rect.shrink(3.5);
                                            ui.painter().image(
                                                tex_id,
                                                img_rect,
                                                egui::Rect::from_min_max(
                                                    egui::pos2(0.0, 0.0),
                                                    egui::pos2(1.0, 1.0),
                                                ),
                                                Color32::WHITE,
                                            );
                                        } else {
                                            ui.painter().rect_filled(
                                                rect.shrink(4.0),
                                                CornerRadius::same(13),
                                                palette::PAPER,
                                            );
                                        }

                                        if is_selected {
                                            ui.painter().rect_stroke(
                                                rect.shrink(1.25),
                                                CornerRadius::same(15),
                                                Stroke::new(2.5, palette::AMBER),
                                                egui::StrokeKind::Inside,
                                            );
                                        } else if resp.hovered() {
                                            ui.painter().rect_stroke(
                                                rect.shrink(1.25),
                                                CornerRadius::same(15),
                                                Stroke::new(1.8, palette::DOT_INACTIVE),
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                    }

                                    if resp.clicked() {
                                        picked_icon = Some(id.clone());
                                    }
                                }
                            });

                            if let Some(id) = picked_icon {
                                self.config.app_icon_pack_id = Some(id);
                                changed_immediate = true;
                            }
                        },
                    );

                    // 6. System & Hotkey
                    hairline_section(
                        ui,
                        false,
                        lang.t("系统与快捷键", "System"),
                        None,
                        |ui| {
                            // Global pause hotkey row aligned to the shared label column & right edge.
                            ui.horizontal(|ui| {
                                ui.set_min_height(layout::CONTROL_H);
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let (label_rect, _) = ui.allocate_exact_size(
                                    Vec2::new(layout::SETTINGS_LABEL_W, layout::CONTROL_H),
                                    egui::Sense::hover(),
                                );
                                ui.painter().text(
                                    egui::pos2(label_rect.min.x, label_rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    lang.t("暂停快捷键", "Pause shortcut"),
                                    egui::FontId::proportional(14.0),
                                    palette::INK,
                                );

                                let apply_label = lang.t("应用", "Apply");
                                let default_label = lang.t("默认", "Default");
                                let btn_w = |text: &str| {
                                    (ui.painter()
                                        .layout_no_wrap(
                                            text.to_owned(),
                                            egui::FontId::proportional(13.5),
                                            palette::INK,
                                        )
                                        .size()
                                        .x
                                        + 28.0)
                                        .max(layout::CONTROL_H)
                                };
                                let buttons_total = btn_w(apply_label) + 8.0 + btn_w(default_label);
                                let input_w =
                                    (ui.available_width() - buttons_total - 8.0).max(140.0);

                                let edit = studio_text_input(
                                    ui,
                                    &mut self.hotkey_draft,
                                    default_os_hotkey(),
                                    input_w,
                                );
                                if edit.changed() {
                                    self.hotkey_valid = is_valid_hotkey_spec(&self.hotkey_draft);
                                }
                                let can_apply =
                                    self.hotkey_valid && !self.hotkey_draft.trim().is_empty();
                                let changed_draft = self.hotkey_draft.trim()
                                    != display_hotkey_for_os(&self.config.pause_hotkey);
                                if pill_button(ui, apply_label, can_apply && changed_draft)
                                    .clicked()
                                    && can_apply
                                {
                                    self.config.pause_hotkey =
                                        self.hotkey_draft.trim().to_string();
                                    changed_immediate = true;
                                }
                                if pill_button(ui, default_label, false).clicked() {
                                    self.config.pause_hotkey = default_os_hotkey().to_string();
                                    self.hotkey_draft = self.config.pause_hotkey.clone();
                                    self.hotkey_valid = true;
                                    changed_immediate = true;
                                }
                            });
                            if !self.hotkey_valid {
                                indented_label_offset(ui, |ui| {
                                    ui.label(
                                        RichText::new(lang.t(
                                            "格式示例：Cmd+Option+Ctrl+P 或 Ctrl+Alt+Shift+P",
                                            "Example: Cmd+Option+Ctrl+P or Ctrl+Alt+Shift+P",
                                        ))
                                        .size(12.0)
                                        .color(palette::ERROR_FG),
                                    );
                                });
                            }

                            // Autostart toggle.
                            let mut autostart_val = self.config.autostart;
                            if toggle_row(
                                ui,
                                lang.t("开机自动启动", "Launch at login"),
                                &mut autostart_val,
                            ) {
                                if let Some(ctrl) = &mut self.autostart {
                                    match ctrl.set_enabled(autostart_val) {
                                        Ok(()) => {
                                            self.config.autostart = autostart_val;
                                            self.autostart_status_note = Some(
                                                if autostart_val {
                                                    lang.t("已开启开机自启", "Enabled at login")
                                                } else {
                                                    lang.t("已关闭开机自启", "Disabled at login")
                                                }
                                                .to_string(),
                                            );
                                            changed_immediate = true;
                                        }
                                        Err(err) => {
                                            warn!(error = %err, "failed to toggle platform autostart");
                                            self.autostart_status_note = Some(if lang.is_zh() {
                                                format!("设置失败：{err}")
                                            } else {
                                                format!("Failed: {err}")
                                            });
                                        }
                                    }
                                } else {
                                    self.config.autostart = autostart_val;
                                    changed_immediate = true;
                                }
                            }
                            if let Some(note) = &self.autostart_status_note {
                                ui.label(
                                    RichText::new(note)
                                        .size(12.0)
                                        .color(palette::INK_MUTED),
                                );
                            }

                            // Language segmented switch aligned flush-right.
                            if segmented_row(
                                ui,
                                lang.t("界面语言", "Language"),
                                &mut self.config.language,
                                &[
                                    (Language::Auto, lang.t("自动", "Auto")),
                                    (Language::ZhCn, "中文"),
                                    (Language::EnUs, "EN"),
                                ],
                            ) {
                                changed_immediate = true;
                            }

                            ui.add_space(6.0);
                            if compact_pill_button(
                                ui,
                                lang.t("恢复全部默认设置", "Restore defaults"),
                                false,
                            )
                            .clicked()
                            {
                                let keep_autostart = self.config.autostart;
                                self.config = AppConfig {
                                    autostart: keep_autostart,
                                    ..Default::default()
                                };
                                self.hotkey_draft =
                                    display_hotkey_for_os(&self.config.pause_hotkey);
                                self.hotkey_valid = true;
                                self.active_pack = load_pack_for_preview(
                                    &self.config.active_pack_id,
                                    self.packs_dir.as_deref(),
                                );
                                self.preview.invalidate_render_cache();
                                changed_immediate = true;
                            }
                        },
                    );

                    // 7. About & GitHub
                    hairline_section(
                        ui,
                        false,
                        lang.t("关于", "About"),
                        None,
                        |ui| {
                            ui.horizontal(|ui| {
                                ui.set_min_height(layout::ROW_H);
                                ui.label(
                                    RichText::new(format!(
                                        "petxcursor v{}",
                                        env!("CARGO_PKG_VERSION")
                                    ))
                                    .size(13.5)
                                    .color(palette::INK_MUTED),
                                );

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        ui.add(
                                            egui::Hyperlink::from_label_and_url(
                                                RichText::new(lang.t(
                                                    "在 GitHub 点个 Star ↗",
                                                    "Star on GitHub ↗",
                                                ))
                                                .size(13.5)
                                                .strong(),
                                                GITHUB_REPO_URL,
                                            )
                                            .open_in_new_tab(true),
                                        );
                                        let (star_rect, _) = ui.allocate_exact_size(
                                            Vec2::splat(14.0),
                                            egui::Sense::hover(),
                                        );
                                        paint_star_icon(
                                            ui.painter(),
                                            star_rect.center(),
                                            6.2,
                                            palette::AMBER,
                                        );
                                        ui.label(
                                            RichText::new(lang.t(
                                                "觉得好玩的话，欢迎",
                                                "Enjoying it?",
                                            ))
                                            .size(13.0)
                                            .color(palette::INK_MUTED),
                                        );
                                    },
                                );
                            });

                            ui.add_space(8.0);
                            if toggle_row(
                                ui,
                                lang.t("自动检查更新", "Automatically check for updates"),
                                &mut self.config.auto_check_updates,
                            ) {
                                changed_immediate = true;
                            }

                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(update_status_label(&self.update_status, lang))
                                    .size(13.0)
                                    .color(palette::INK_MUTED),
                            );
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let busy = self.update_worker.is_busy();
                                if compact_pill_button(
                                    ui,
                                    lang.t("检查更新", "Check for updates"),
                                    false,
                                )
                                .clicked()
                                    && !busy
                                {
                                    self.start_update_check();
                                }
                                if self.available_update.is_some()
                                    && compact_pill_button(
                                        ui,
                                        lang.t("下载更新", "Download update"),
                                        true,
                                    )
                                    .clicked()
                                    && !busy
                                {
                                    self.start_update_download();
                                }
                                if let Some(downloaded) = &self.downloaded_update {
                                    if compact_pill_button(
                                        ui,
                                        lang.t("打开下载文件", "Show downloaded file"),
                                        false,
                                    )
                                    .clicked()
                                    {
                                        reveal_in_file_manager(&downloaded.path);
                                    }
                                }
                                if compact_pill_button(
                                    ui,
                                    lang.t("打开发布页", "Open releases"),
                                    false,
                                )
                                .clicked()
                                {
                                    open_releases_page();
                                }
                            });

                            ui.add_space(24.0);
                        },
                    );
                });
            });

        if changed_immediate {
            self.on_config_changed(true);
        } else if changed_slider {
            self.on_config_changed(false);
        }

        if let Some(action) = audition_action {
            self.trigger_sound_audition(action);
        }
    }

    fn render_packs_view(&mut self, ui: &mut Ui) {
        let lang = self.lang();
        let mut clicked_pack: Option<String> = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                centered_column(ui, 840.0, |ui| {
                    let max_w = ui.available_width();

                    // Top uncluttered PetPack v1 toolbar spanning exact grid width.
                    ui.horizontal(|ui| {
                        ui.set_width(max_w);
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);

                        if pill_button(ui, lang.t("导入宠物目录", "Import folder"), false).clicked()
                        {
                            if let Some(dir) = rfd::FileDialog::new()
                                .set_title(lang.t("选择宠物包目录", "Select PetPack Folder"))
                                .pick_folder()
                            {
                                self.handle_import_path(&dir);
                            }
                        }

                        if pill_button(
                            ui,
                            lang.t("导入 .petpack / .zip", "Import .petpack / .zip"),
                            false,
                        )
                        .clicked()
                        {
                            if let Some(file) = rfd::FileDialog::new()
                                .set_title(lang.t("选择宠物包文件", "Select PetPack Archive"))
                                .add_filter("PetPack", &["petpack", "zip"])
                                .pick_file()
                            {
                                self.handle_import_path(&file);
                            }
                        }

                        if pill_button(ui, lang.t("导出创作者模板", "Export template"), false)
                            .clicked()
                        {
                            self.handle_export_template();
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if pill_button(ui, lang.t("刷新", "Refresh"), false).clicked() {
                                self.pending_delete_pack_id = None;
                                self.refresh_pack_list();
                            }
                        });
                    });

                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                        ui.label(
                            RichText::new(lang.t(
                                "支持直接将 PetPack v1 目录或压缩包拖入窗口",
                                "Drag & drop a PetPack v1 folder or archive anywhere on this window",
                            ))
                            .size(12.5)
                            .color(palette::INK_MUTED),
                        );
                    });

                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                        ui.label(
                            RichText::new(lang.t(
                                "想创建自己的宠物？用 create-petpack skill 让 AI 生成后导入。",
                                "Want your own pet? Ask an AI to build one with the create-petpack skill, then import it.",
                            ))
                            .size(12.5)
                            .color(palette::INK_MUTED),
                        );
                        ui.add(
                            egui::Hyperlink::from_label_and_url(
                                RichText::new(lang.t("查看创建指南 ↗", "View creation guide ↗"))
                                    .size(12.5)
                                    .strong(),
                                CREATE_PET_GUIDE_URL,
                            )
                            .open_in_new_tab(true),
                        );
                        ui.label(RichText::new("·").size(12.5).color(palette::INK_MUTED));
                        let (star_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
                        paint_star_icon(ui.painter(), star_rect.center(), 5.2, palette::AMBER);
                        ui.add(
                            egui::Hyperlink::from_label_and_url(
                                RichText::new("GitHub Star ↗")
                                    .size(12.5)
                                    .color(palette::INK_MUTED),
                                GITHUB_REPO_URL,
                            )
                            .open_in_new_tab(true),
                        );
                    });

                    // Full-width feedback banner (clean warm toast, zero borders, tinted dismiss icon).
                    let mut clear_banner = false;
                    if let Some(banner) = &self.feedback {
                        ui.add_space(4.0);
                        match banner {
                            FeedbackBanner::Success(msg) => {
                                egui::Frame::NONE
                                    .fill(palette::SUCCESS_BG)
                                    .corner_radius(CornerRadius::same(14))
                                    .inner_margin(Margin::symmetric(14, 10))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(msg)
                                                    .color(palette::SUCCESS_FG)
                                                    .size(13.0),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ghost_circle_button_tinted(
                                                        ui,
                                                        26.0,
                                                        palette::SUCCESS_FG,
                                                        Color32::from_rgba_unmultiplied(
                                                            39, 86, 50, 24,
                                                        ),
                                                        Color32::from_rgba_unmultiplied(
                                                            39, 86, 50, 42,
                                                        ),
                                                        paint_close_icon,
                                                    )
                                                    .clicked()
                                                    {
                                                        clear_banner = true;
                                                    }
                                                },
                                            );
                                        });
                                    });
                            }
                            FeedbackBanner::Error { title, lines } => {
                                egui::Frame::NONE
                                    .fill(palette::ERROR_BG)
                                    .corner_radius(CornerRadius::same(14))
                                    .inner_margin(Margin::symmetric(14, 10))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(title)
                                                    .strong()
                                                    .color(palette::ERROR_FG),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ghost_circle_button_tinted(
                                                        ui,
                                                        26.0,
                                                        palette::ERROR_FG,
                                                        Color32::from_rgba_unmultiplied(
                                                            148, 41, 41, 24,
                                                        ),
                                                        Color32::from_rgba_unmultiplied(
                                                            148, 41, 41, 42,
                                                        ),
                                                        paint_close_icon,
                                                    )
                                                    .clicked()
                                                    {
                                                        clear_banner = true;
                                                    }
                                                },
                                            );
                                        });
                                        for line in lines {
                                            ui.label(
                                                RichText::new(format!("• {line}"))
                                                    .color(palette::ERROR_FG)
                                                    .size(12.5),
                                            );
                                        }
                                    });
                            }
                        }
                    }
                    if clear_banner {
                        self.feedback = None;
                    }

                    if self.pending_delete_pack_id.as_deref().is_some_and(|id| {
                        !self
                            .packs
                            .iter()
                            .any(|summary| !summary.builtin && summary.meta.id == id)
                    }) {
                        self.pending_delete_pack_id = None;
                    }
                    if self.pending_delete_pack_id.is_some()
                        && ui.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        self.pending_delete_pack_id = None;
                        ui.ctx().request_repaint();
                    }

                    ui.add_space(10.0);

                    // Borderless warm studio pack grid (2 columns, uniform 14px gap).
                    let summaries = self.packs.clone();
                    let active_id = self.config.active_pack_id.clone();
                    let effective_icon_id = self.config.effective_app_icon_pack_id().to_string();
                    let pending_delete_id = self.pending_delete_pack_id.clone();
                    let mut clicked_set_icon: Option<String> = None;
                    let mut clicked_delete: Option<String> = None;
                    let mut confirm_delete: Option<String> = None;
                    let mut cancel_delete = false;
                    let gap = 14.0_f32;
                    let tile_w = ((max_w - gap) * 0.5).max(260.0);
                    let tile_h = 94.0_f32;
                    let avatar_d = 62.0_f32;

                    ui.spacing_mut().item_spacing.y = gap;
                    let classic_group: Vec<PackSummary> = summaries
                        .iter()
                        .filter(|s| s.builtin && !is_builtin_v2_pack_id(&s.meta.id))
                        .cloned()
                        .collect();
                    let v2_group: Vec<PackSummary> = summaries
                        .iter()
                        .filter(|s| s.builtin && is_builtin_v2_pack_id(&s.meta.id))
                        .cloned()
                        .collect();
                    let custom_group: Vec<PackSummary> =
                        summaries.iter().filter(|s| !s.builtin).cloned().collect();
                    let groups = [
                        (lang.t("经典猫狗", "Classic Cats & Dogs"), classic_group),
                        (lang.t("萌宠与幻想", "Critters & Floaters"), v2_group),
                        (lang.t("我的宠物包", "My PetPacks"), custom_group),
                    ];
                    let mut rendered_any_group = false;
                    for (group_title, group_items) in groups {
                        if group_items.is_empty() {
                            continue;
                        }
                        if rendered_any_group {
                            ui.add_space(6.0);
                        }
                        rendered_any_group = true;
                        ui.label(
                            RichText::new(group_title)
                                .font(fonts::semibold_font(13.0))
                                .color(palette::INK_MUTED),
                        );
                        for row_pair in group_items.chunks(2) {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for summary in row_pair {
                                let is_active = summary.meta.id == active_id;
                                let is_app_icon = summary.meta.id == effective_icon_id;
                                let is_confirming_delete = !summary.builtin
                                    && pending_delete_id.as_deref()
                                        == Some(summary.meta.id.as_str());
                                let tex = self.ensure_pack_avatar(
                                    ui.ctx(),
                                    &summary.meta.id,
                                    summary.source_path.as_deref(),
                                );
                                let is_3d = summary.is_procedural();

                                let (rect, resp) = ui.allocate_exact_size(
                                    Vec2::new(tile_w, tile_h),
                                    egui::Sense::click(),
                                );
                                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);

                                let bg = if is_confirming_delete {
                                    Color32::from_rgb(0xFA, 0xF3, 0xF2)
                                } else if is_active {
                                    palette::PAPER
                                } else if resp.is_pointer_button_down_on() {
                                    palette::WARM_HOVER
                                } else if resp.hovered() {
                                    palette::PAPER
                                } else {
                                    palette::TILE_IDLE
                                };
                                ui.painter().rect_filled(rect, CornerRadius::same(20), bg);

                                // Circular portrait using the shared header avatar geometry.
                                let avatar_c = egui::pos2(rect.min.x + 48.0, rect.center().y);
                                paint_circular_avatar(
                                    ui.painter(),
                                    avatar_c,
                                    avatar_d,
                                    tex,
                                    palette::GROUND,
                                    if is_active {
                                        AvatarRingState::Active
                                    } else {
                                        AvatarRingState::Idle
                                    },
                                );

                                // Right-aligned inline action pills all share `rect.center().y` and 26px height,
                                // keeping the primary `设为图标` pill locked to one crisp column across all cards.
                                let pill_h = 26.0_f32;
                                let action_gap = 8.0_f32;
                                let badge_w = if lang.is_zh() { 68.0 } else { 66.0 };
                                let delete_d = pill_h;
                                let confirm_w = if lang.is_zh() { 68.0 } else { 64.0 };
                                let cancel_w = if lang.is_zh() { 48.0 } else { 54.0 };

                                let text_x = rect.min.x + 94.0;
                                let right_reserve = if is_confirming_delete {
                                    26.0 + confirm_w + action_gap + cancel_w
                                } else if !summary.builtin {
                                    26.0 + badge_w + action_gap + delete_d
                                } else {
                                    26.0 + badge_w
                                };
                                let text_max_w = (rect.max.x - right_reserve - text_x).max(0.0);

                                let name = pack_display_name(summary, lang);
                                let subtitle = if is_confirming_delete {
                                    lang.t("将移除本机宠物包文件", "Removes installed pack files")
                                        .to_string()
                                } else if is_3d {
                                    lang.t("3D 程序化 · 16 种动作", "3D Procedural · 16 actions")
                                        .to_string()
                                } else {
                                    format!(
                                        "{} · {} {}",
                                        lang.t("自定义包", "Custom pack"),
                                        summary.animation_count,
                                        lang.t("动作", "clips")
                                    )
                                };

                                if text_max_w >= 16.0 {
                                    let name_font = fonts::semibold_font(15.0);
                                    let sub_font = egui::FontId::proportional(12.5);
                                    let name_h = ui
                                        .painter()
                                        .layout_no_wrap(
                                            name.clone(),
                                            name_font.clone(),
                                            palette::INK,
                                        )
                                        .size()
                                        .y;
                                    let sub_color = if is_confirming_delete {
                                        palette::ERROR_FG
                                    } else {
                                        palette::INK_MUTED
                                    };
                                    let sub_h = ui
                                        .painter()
                                        .layout_no_wrap(
                                            subtitle.clone(),
                                            sub_font.clone(),
                                            sub_color,
                                        )
                                        .size()
                                        .y;
                                    let line_gap = 4.0_f32;
                                    let block_top =
                                        rect.center().y - (name_h + line_gap + sub_h) * 0.5;

                                    paint_truncated_text(
                                        ui.painter(),
                                        egui::pos2(text_x, block_top),
                                        egui::Align2::LEFT_TOP,
                                        &name,
                                        name_font,
                                        palette::INK,
                                        text_max_w,
                                    );
                                    paint_truncated_text(
                                        ui.painter(),
                                        egui::pos2(text_x, block_top + name_h + line_gap),
                                        egui::Align2::LEFT_TOP,
                                        &subtitle,
                                        sub_font,
                                        sub_color,
                                        text_max_w,
                                    );
                                }

                                if is_confirming_delete {
                                    let confirm_rect = egui::Rect::from_center_size(
                                        egui::pos2(
                                            rect.max.x - 16.0 - confirm_w * 0.5,
                                            rect.center().y,
                                        ),
                                        Vec2::new(confirm_w, pill_h),
                                    );
                                    let cancel_rect = egui::Rect::from_center_size(
                                        egui::pos2(
                                            confirm_rect.min.x - action_gap - cancel_w * 0.5,
                                            rect.center().y,
                                        ),
                                        Vec2::new(cancel_w, pill_h),
                                    );
                                    let confirm_resp = ui
                                        .interact(
                                            confirm_rect,
                                            ui.scope_id()
                                                .with(("pack_delete_confirm", &summary.meta.id)),
                                            egui::Sense::click(),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let cancel_resp = ui
                                        .interact(
                                            cancel_rect,
                                            ui.scope_id()
                                                .with(("pack_delete_cancel", &summary.meta.id)),
                                            egui::Sense::click(),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);

                                    let cancel_bg = if cancel_resp.hovered() {
                                        palette::WARM_HOVER
                                    } else {
                                        Color32::from_rgb(0xE6, 0xE6, 0xE1)
                                    };
                                    ui.painter().rect_filled(
                                        cancel_rect,
                                        CornerRadius::same(13),
                                        cancel_bg,
                                    );
                                    ui.painter().text(
                                        cancel_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        lang.t("取消", "Cancel"),
                                        egui::FontId::proportional(11.5),
                                        if cancel_resp.hovered() {
                                            palette::INK
                                        } else {
                                            palette::INK_SUBTLE
                                        },
                                    );

                                    let confirm_bg = if confirm_resp.hovered() {
                                        Color32::from_rgb(0xEC, 0xCE, 0xCB)
                                    } else {
                                        palette::ERROR_BG
                                    };
                                    ui.painter().rect_filled(
                                        confirm_rect,
                                        CornerRadius::same(13),
                                        confirm_bg,
                                    );
                                    ui.painter().text(
                                        confirm_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        lang.t("确认删除", "Delete"),
                                        egui::FontId::proportional(11.5),
                                        palette::ERROR_FG,
                                    );

                                    if confirm_resp.clicked() {
                                        confirm_delete = Some(summary.meta.id.clone());
                                    } else if cancel_resp.clicked() || resp.clicked() {
                                        cancel_delete = true;
                                    }
                                } else {
                                    let badge_label = if is_app_icon {
                                        lang.t("当前图标", "Logo")
                                    } else {
                                        lang.t("设为图标", "Set logo")
                                    };
                                    let badge_rect = egui::Rect::from_center_size(
                                        egui::pos2(
                                            rect.max.x - 16.0 - badge_w * 0.5,
                                            rect.center().y,
                                        ),
                                        Vec2::new(badge_w, pill_h),
                                    );
                                    let badge_resp = ui
                                        .interact(
                                            badge_rect,
                                            ui.scope_id().with(("pack_logo_btn", &summary.meta.id)),
                                            egui::Sense::click(),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let badge_bg = if is_app_icon {
                                        palette::AMBER
                                    } else if badge_resp.hovered() {
                                        palette::WARM_HOVER
                                    } else {
                                        Color32::from_rgb(0xE6, 0xE6, 0xE1)
                                    };
                                    ui.painter().rect_filled(
                                        badge_rect,
                                        CornerRadius::same(13),
                                        badge_bg,
                                    );
                                    ui.painter().text(
                                        badge_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        badge_label,
                                        egui::FontId::proportional(11.5),
                                        if is_app_icon || badge_resp.hovered() {
                                            palette::INK
                                        } else {
                                            palette::INK_MUTED
                                        },
                                    );

                                    let mut delete_clicked = false;
                                    if !summary.builtin {
                                        let delete_rect = egui::Rect::from_center_size(
                                            egui::pos2(
                                                badge_rect.min.x - action_gap - delete_d * 0.5,
                                                rect.center().y,
                                            ),
                                            Vec2::splat(delete_d),
                                        );
                                        let delete_resp = ui
                                            .interact(
                                                delete_rect,
                                                ui.scope_id()
                                                    .with(("pack_delete_btn", &summary.meta.id)),
                                                egui::Sense::click(),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text(
                                                lang.t("删除已导入宠物", "Delete imported pet"),
                                            );
                                        let delete_bg = if delete_resp.hovered() {
                                            palette::ERROR_BG
                                        } else {
                                            Color32::from_rgb(0xE6, 0xE6, 0xE1)
                                        };
                                        ui.painter().circle_filled(
                                            delete_rect.center(),
                                            delete_d * 0.5,
                                            delete_bg,
                                        );
                                        paint_trash_icon(
                                            ui.painter(),
                                            delete_rect.center(),
                                            5.5,
                                            if delete_resp.hovered() {
                                                palette::ERROR_FG
                                            } else {
                                                palette::INK_MUTED
                                            },
                                        );
                                        delete_clicked = delete_resp.clicked();
                                    }

                                    if delete_clicked {
                                        clicked_delete = Some(summary.meta.id.clone());
                                    } else if badge_resp.clicked() {
                                        clicked_set_icon = Some(summary.meta.id.clone());
                                        cancel_delete = true;
                                    } else if resp.clicked() {
                                        cancel_delete = true;
                                        if !is_active {
                                            clicked_pack = Some(summary.meta.id.clone());
                                        }
                                    }
                                }
                            }
                        });
                    }
                    }

                    let primary_clicked = ui.input(|i| i.pointer.primary_clicked());
                    if let Some(pack_id) = confirm_delete {
                        self.handle_delete_pack(&pack_id);
                        ui.ctx().request_repaint();
                    } else if let Some(pack_id) = clicked_delete {
                        self.pending_delete_pack_id = Some(pack_id);
                        self.feedback = None;
                        ui.ctx().request_repaint();
                    } else if (cancel_delete || primary_clicked)
                        && self.pending_delete_pack_id.is_some()
                    {
                        self.pending_delete_pack_id = None;
                        ui.ctx().request_repaint();
                    }
                    if let Some(pack_id) = clicked_set_icon {
                        self.config.app_icon_pack_id = Some(pack_id);
                        self.on_config_changed(true);
                    }

                    ui.add_space(20.0);
                });
            });

        if let Some(pack_id) = clicked_pack {
            self.select_pack(&pack_id);
        }
    }
}

impl eframe::App for SettingsApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_incoming_ipc(ctx);
        self.poll_update_worker(ctx);
        if matches!(self.update_status, UpdateUiStatus::Idle) && self.config.auto_check_updates {
            self.start_update_check();
        }
        self.sync_window_app_icon_if_changed(ctx);

        let current_lang = self.lang();
        if self.last_title_lang != Some(current_lang) {
            self.last_title_lang = Some(current_lang);
            let title = current_lang
                .t("petxcursor — 宠物工作室", "petxcursor — Studio")
                .to_string();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }

        if let Some((cfg, persist)) = self.ipc.flush_if_due(false) {
            if persist && !self.ipc.is_enabled() {
                self.save_config_atomic(&cfg);
            }
        } else if self.ipc.has_pending_config() {
            ctx.request_repaint_after(std::time::Duration::from_millis(25));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        // Handle drag & drop of pet pack directories or .petpack/.zip archives.
        let dropped: Vec<PathBuf> = ui.ctx().input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        for path in dropped {
            self.handle_import_path(&path);
        }

        // Borderless warm studio top bar (`#EAEAEA`, zero bottom stroke).
        egui::Panel::top("studio_header")
            .frame(
                egui::Frame::NONE
                    .fill(palette::GROUND)
                    .inner_margin(Margin::symmetric(layout::PAGE_PAD_X as i8, 14)),
            )
            .show(ui, |ui| {
                self.render_header(ui);
            });

        // Frameless central studio workspace on `#EAEAEA` ground.
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(palette::GROUND)
                    .inner_margin(Margin {
                        left: layout::PAGE_PAD_X as i8,
                        right: layout::PAGE_PAD_X as i8,
                        top: 8,
                        bottom: 22,
                    }),
            )
            .show(ui, |ui| {
                if self.active_view != StudioView::Packs {
                    self.pending_delete_pack_id = None;
                }
                match self.active_view {
                    StudioView::Stage => self.render_stage_view(ui),
                    StudioView::Settings => self.render_settings_view(ui),
                    StudioView::Packs => self.render_packs_view(ui),
                }
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.has_unpersisted_config || self.ipc.has_pending_config() {
            self.on_config_changed(true);
        }
        if let Some((cfg, persist)) = self.ipc.send_closing() {
            if persist && !self.ipc.is_enabled() {
                self.save_config_atomic(&cfg);
            }
        }
        info!("petxcursor --settings subprocess exiting cleanly");
    }
}

fn update_status_label(status: &UpdateUiStatus, lang: Lang) -> String {
    match status {
        UpdateUiStatus::Idle => lang
            .t(
                "可检查 GitHub Releases，有新版本时下载对应平台安装包。",
                "Check GitHub Releases and download the matching platform archive.",
            )
            .to_string(),
        UpdateUiStatus::Checking => lang
            .t("正在检查 GitHub Releases...", "Checking GitHub Releases...")
            .to_string(),
        UpdateUiStatus::UpToDate { latest_version } => {
            if lang.is_zh() {
                format!("已是最新版本（v{latest_version}）。")
            } else {
                format!("You're up to date (v{latest_version}).")
            }
        }
        UpdateUiStatus::Available { version } => {
            if lang.is_zh() {
                format!("发现新版本 v{version}，可以下载对应平台的安装包。")
            } else {
                format!("Version v{version} is available to download.")
            }
        }
        UpdateUiStatus::NoPlatformAsset { latest_version } => {
            if lang.is_zh() {
                format!("发现新版本 v{latest_version}，但当前平台没有对应安装包。")
            } else {
                format!(
                    "Version v{latest_version} is available, but no archive matches this platform."
                )
            }
        }
        UpdateUiStatus::Downloading { version } => {
            if lang.is_zh() {
                format!("正在下载并校验 v{version}...")
            } else {
                format!("Downloading and verifying v{version}...")
            }
        }
        UpdateUiStatus::Downloaded { version, path } => {
            if lang.is_zh() {
                format!("已下载 v{version}：{}", path.display())
            } else {
                format!("Downloaded v{version}: {}", path.display())
            }
        }
        UpdateUiStatus::Failed { message } => {
            if lang.is_zh() {
                format!("更新失败：{message}")
            } else {
                format!("Update failed: {message}")
            }
        }
    }
}

fn indented_block(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    let inner_w = (ui.available_width() - layout::SETTINGS_INDENT_X).max(160.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(layout::SETTINGS_INDENT_X);
        ui.vertical(|ui| {
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            add_contents(ui);
        });
    });
}

fn indented_label_offset(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    let indent = layout::SETTINGS_LABEL_W + 8.0;
    let inner_w = (ui.available_width() - indent).max(120.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(indent);
        ui.vertical(|ui| {
            ui.set_width(inner_w);
            add_contents(ui);
        });
    });
}

fn centered_row(ui: &mut Ui, height: f32, body: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_height(height);
            body(ui);
        },
    );
}

fn toggle_row(ui: &mut Ui, label: &str, value: &mut bool) -> bool {
    let mut changed = false;
    centered_row(ui, layout::ROW_H, |ui| {
        ui.label(RichText::new(label).size(14.0).color(palette::INK));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if studio_toggle(ui, value).changed() {
                changed = true;
            }
        });
    });
    changed
}

fn segmented_row<T: Copy + PartialEq>(
    ui: &mut Ui,
    label: &str,
    current: &mut T,
    options: &[(T, &str)],
) -> bool {
    let mut changed = false;
    centered_row(ui, layout::CONTROL_H, |ui| {
        ui.label(RichText::new(label).size(14.0).color(palette::INK));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if segmented_control(ui, current, options, layout::CONTROL_H) {
                changed = true;
            }
        });
    });
    changed
}

#[allow(clippy::too_many_arguments)]
fn slider_row(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    fmt_readout: impl FnOnce(f32) -> String,
    changed_slider: &mut bool,
) -> bool {
    slider_row_impl(
        ui,
        label,
        layout::SETTINGS_LABEL_W,
        value,
        range,
        step,
        fmt_readout,
        false,
        changed_slider,
    )
}

#[allow(clippy::too_many_arguments)]
fn slider_row_indented(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    fmt_readout: impl FnOnce(f32) -> String,
    changed_slider: &mut bool,
) -> bool {
    slider_row_impl(
        ui,
        label,
        layout::SETTINGS_LABEL_W - layout::SETTINGS_INDENT_X,
        value,
        range,
        step,
        fmt_readout,
        false,
        changed_slider,
    )
}

#[allow(clippy::too_many_arguments)]
fn slider_row_accent(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    fmt_readout: impl FnOnce(f32) -> String,
    amber_fill: bool,
    changed_slider: &mut bool,
) -> bool {
    slider_row_impl(
        ui,
        label,
        layout::SETTINGS_LABEL_W,
        value,
        range,
        step,
        fmt_readout,
        amber_fill,
        changed_slider,
    )
}

#[allow(clippy::too_many_arguments)]
fn slider_row_impl(
    ui: &mut Ui,
    label: &str,
    label_w: f32,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    fmt_readout: impl FnOnce(f32) -> String,
    amber_fill: bool,
    changed_slider: &mut bool,
) -> bool {
    let mut immediate = false;
    let row_w = ui.available_width();
    let gap = 8.0_f32;
    let readout_w = layout::SETTINGS_READOUT_W;
    let slider_w = (row_w - label_w - readout_w - gap * 2.0).max(120.0);

    ui.horizontal(|ui| {
        ui.set_min_height(layout::ROW_H);
        ui.spacing_mut().item_spacing.x = gap;

        let (label_rect, _) =
            ui.allocate_exact_size(Vec2::new(label_w, layout::ROW_H), egui::Sense::hover());
        ui.painter().text(
            egui::pos2(label_rect.min.x, label_rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(14.0),
            palette::INK,
        );

        let resp = studio_slider(ui, value, range, step, slider_w, amber_fill);
        if resp.changed() {
            *changed_slider = true;
        }
        if resp.drag_stopped() || resp.clicked() {
            immediate = true;
        }

        let readout = fmt_readout(*value);
        let (readout_rect, _) =
            ui.allocate_exact_size(Vec2::new(readout_w, layout::ROW_H), egui::Sense::hover());
        ui.painter().text(
            egui::pos2(readout_rect.max.x, readout_rect.center().y),
            egui::Align2::RIGHT_CENTER,
            readout,
            egui::FontId::proportional(13.0),
            palette::INK_MUTED,
        );
    });
    immediate
}

fn pack_display_name(summary: &PackSummary, lang: Lang) -> String {
    if lang.is_zh() {
        if let Some(zh) = &summary.meta.name_zh {
            if !zh.trim().is_empty() {
                return zh.clone();
            }
        }
    }
    summary.meta.name.clone()
}

fn load_pack_for_app_icon(
    pack_id: &str,
    source_path: Option<&Path>,
    packs_dir: Option<&Path>,
) -> Option<LoadedPetPack> {
    if let Some(pack) = builtin_pack_light(pack_id) {
        return Some(pack);
    }
    if let Some(path) = source_path {
        if let Ok(pack) = load_pack(path) {
            return Some(pack);
        }
    }
    let dir = packs_dir?;
    for candidate in [
        dir.join(pack_id),
        dir.join(format!("{pack_id}.petpack")),
        dir.join(format!("{pack_id}.zip")),
    ] {
        if candidate.exists() {
            if let Ok(pack) = load_pack(&candidate) {
                return Some(pack);
            }
        }
    }
    None
}

/// Renders an `egui::IconData` window/taskbar icon for the specified pet pack ID.
pub fn build_window_icon_data(pack_id: &str, packs_dir: Option<&Path>) -> Option<egui::IconData> {
    let pack = load_pack_for_app_icon(pack_id, None, packs_dir)?;
    let pm = render_pack_app_icon_pixmap(&pack, 256)?;
    Some(egui::IconData {
        rgba: pixmap_to_straight_rgba(&pm),
        width: pm.width(),
        height: pm.height(),
    })
}

fn load_pack_for_preview(pack_id: &str, packs_dir: Option<&Path>) -> LoadedPetPack {
    if let Some(pack) = builtin_pack_light(pack_id) {
        return pack;
    }
    let candidate = packs_dir.map(|dir| {
        let unpacked = dir.join(pack_id);
        if unpacked.is_dir() {
            return unpacked;
        }
        let petpack = dir.join(format!("{pack_id}.petpack"));
        if petpack.is_file() {
            return petpack;
        }
        let zip = dir.join(format!("{pack_id}.zip"));
        if zip.is_file() {
            return zip;
        }
        unpacked
    });
    load_with_fallback(candidate.as_deref(), BUILTIN_BLACK_CAT_ID).0
}

fn default_os_hotkey() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "Cmd+Option+Ctrl+P"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Ctrl+Alt+Shift+P"
    }
}

fn display_hotkey_for_os(configured: &str) -> String {
    let trimmed = configured.trim();
    if trimmed.is_empty() {
        return default_os_hotkey().to_string();
    }
    #[cfg(target_os = "macos")]
    if trimmed.eq_ignore_ascii_case("Ctrl+Alt+Shift+P") {
        return default_os_hotkey().to_string();
    }
    trimmed.to_string()
}

fn is_valid_hotkey_spec(spec: &str) -> bool {
    let mut has_key = false;
    for raw in spec.split('+') {
        let token = raw.trim().to_ascii_lowercase();
        if token.is_empty() {
            return false;
        }
        match token.as_str() {
            "ctrl" | "control" | "alt" | "option" | "opt" | "shift" | "cmd" | "command"
            | "super" | "meta" | "win" => {}
            "space" | "f1" | "f2" | "f3" | "f4" | "f5" | "f6" | "f7" | "f8" | "f9" | "f10"
            | "f11" | "f12" => {
                has_key = true;
            }
            s if s.len() == 1 && s.bytes().all(|b| b.is_ascii_alphanumeric()) => {
                has_key = true;
            }
            _ => return false,
        }
    }
    has_key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_spec_validator_accepts_platform_defaults_and_rejects_garbage() {
        assert!(is_valid_hotkey_spec("Cmd+Option+Ctrl+P"));
        assert!(is_valid_hotkey_spec("Ctrl+Alt+Shift+P"));
        assert!(is_valid_hotkey_spec("Ctrl+F12"));
        assert!(!is_valid_hotkey_spec(""));
        assert!(!is_valid_hotkey_spec("Ctrl+Alt"));
        assert!(!is_valid_hotkey_spec("Ctrl+InvalidKey"));
    }

    #[test]
    fn avatar_cache_key_tracks_all_v2_style_fields() {
        use petxcursor_core::{RigArchetype, WalkStance};

        let base = ProceduralStyle::from_coat(ProceduralCoat::Black);
        let mut archetype = base.clone();
        archetype.profile.archetype = RigArchetype::Critter;
        let mut walk_stance = base.clone();
        walk_stance.profile.walk_stance = WalkStance::Biped;
        let mut cheek_puff = base.clone();
        cheek_puff.profile.cheek_puff = 0.75;
        let mut torso_pear = base.clone();
        torso_pear.profile.torso_pear = 0.5;
        let mut leg_scale = base.clone();
        leg_scale.profile.leg_scale = 0.8;

        let base_key = avatar_cache_key(Some(&base));
        assert_ne!(base_key, 0);
        assert_eq!(avatar_cache_key(None), 0);
        for style in [archetype, walk_stance, cheek_puff, torso_pear, leg_scale] {
            assert_ne!(avatar_cache_key(Some(&style)), base_key);
        }
    }

    #[test]
    fn rig_only_pack_resolves_for_window_icon() {
        let dir = tempfile::tempdir().expect("tempdir");
        let pack_dir = dir.path().join("custom-rig-hamster");
        std::fs::create_dir_all(&pack_dir).expect("mkdir rig pack");
        std::fs::write(
            pack_dir.join("pack.toml"),
            r##"schema_version = 1

[meta]
id = "custom-rig-hamster"
name = "Golden Hamster"

[rig]
preset = "hamster"
fur = "#D99242"
voice = "squeak"
"##,
        )
        .expect("write rig manifest");

        let icon = build_window_icon_data("custom-rig-hamster", Some(dir.path()))
            .expect("custom rig window icon");
        assert_eq!(icon.width, 256);
        assert_eq!(icon.height, 256);
        assert!(icon.rgba.as_chunks::<4>().0.iter().any(|px| px[3] > 32));
    }
}
