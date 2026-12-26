use crate::i18n::Lang;
use crate::ipc_client::SettingsIpcBridge;
use crate::preview::PetPreviewState;
use crate::SoundAuditionCallback;
use egui::{
    Color32, ColorImage, CornerRadius, Margin, RichText, Stroke, TextureHandle, TextureOptions,
    Vec2,
};
use petcursor_core::blacklist::{COMMON_CREATIVE_APPS, COMMON_GAME_APPS};
use petcursor_core::config::{AppConfig, CursorMode, Language};
use petcursor_core::ipc::{MainToSettings, SettingsToMain};
use petcursor_core::state_machine::PetAction;
use petcursor_pack::{
    builtin_pack, export_pack_template, format_pack_error, import_pack_to_dir,
    list_all_pack_summaries, load_pack, load_with_fallback, LoadedPetPack, PackSummary,
    BUILTIN_BLACK_CAT_ID,
};
use petcursor_platform::{Autostart, PlatformAutostart};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tracing::{info, warn};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Library,
    Behavior,
    AudioFocus,
    System,
}

#[derive(Debug, Clone)]
enum FeedbackBanner {
    Success(String),
    Error(Vec<String>),
}

/// Applies a crisp, modern light-studio theme with subtle elevation and high-contrast typography.
pub fn apply_modern_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::light();
    visuals.window_fill = Color32::from_rgb(248, 250, 252);
    visuals.panel_fill = Color32::from_rgb(248, 250, 252);
    visuals.faint_bg_color = Color32::from_rgb(241, 245, 249);
    visuals.extreme_bg_color = Color32::WHITE;
    visuals.selection.bg_fill = Color32::from_rgb(37, 99, 235);
    visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.noninteractive.bg_fill = Color32::WHITE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(226, 232, 240));
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(241, 245, 249);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(203, 213, 225));
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(226, 232, 240);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(148, 163, 184));
    visuals.widgets.active.bg_fill = Color32::from_rgb(219, 234, 254);
    visuals.widgets.active.bg_stroke = Stroke::new(1.5, Color32::from_rgb(37, 99, 235));
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);
    let mut style = (*ctx.style_of(egui::Theme::Light)).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.slider_width = 190.0;
    ctx.set_style_of(egui::Theme::Light, style);
    ctx.set_theme(egui::Theme::Light);
}

/// Main `eframe::App` powering the on-demand `--settings` configuration & preview window.
pub struct SettingsApp {
    config: AppConfig,
    config_path: Option<PathBuf>,
    packs_dir: Option<PathBuf>,
    packs: Vec<PackSummary>,
    active_pack: LoadedPetPack,
    icon_textures: HashMap<String, TextureHandle>,
    active_tab: SettingsTab,
    preview: PetPreviewState,
    ipc: SettingsIpcBridge,
    on_test_sound: Option<SoundAuditionCallback>,
    resident_paused: bool,
    auto_paused_reason: Option<String>,
    autostart: Option<PlatformAutostart>,
    autostart_status_note: Option<String>,
    feedback: Option<FeedbackBanner>,
    hotkey_draft: String,
    hotkey_valid: bool,
    blacklist_draft: String,
    last_title_lang: Option<Lang>,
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
            active_tab: SettingsTab::Library,
            preview: PetPreviewState::new(),
            ipc,
            on_test_sound,
            resident_paused: false,
            auto_paused_reason: None,
            autostart,
            autostart_status_note: None,
            feedback: None,
            hotkey_draft,
            hotkey_valid: true,
            blacklist_draft: String::new(),
            last_title_lang: None,
        }
    }

    fn trigger_sound_audition(&mut self, action: PetAction) {
        let preview_dur = match action {
            PetAction::PawLeft | PetAction::PawRight | PetAction::PawBoth => 0.45,
            PetAction::Roll => 0.55,
            PetAction::Meow => 0.9,
            PetAction::Fall => 1.15,
            PetAction::Purr => 1.25,
            _ => 0.8,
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
    }

    fn select_pack(&mut self, pack_id: &str) {
        let loaded = load_pack_for_preview(pack_id, self.packs_dir.as_deref());
        self.config.active_pack_id = loaded.id().to_string();
        self.active_pack = loaded;
        self.on_config_changed(true);
    }

    fn on_config_changed(&mut self, immediate: bool) {
        self.config.sanitize();
        self.ipc.queue_config_sync(self.config.clone());
        if immediate {
            if let Some(cfg) = self.ipc.flush_if_due(true) {
                self.save_config_atomic(&cfg);
            }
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
        let target_dir = self
            .packs_dir
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join("petcursor-packs"));
        match import_pack_to_dir(source, &target_dir) {
            Ok(summary) => {
                let pack_id = summary.meta.id.clone();
                let display_name = pack_display_name(&summary, lang);
                info!(pack_id = %pack_id, source = %source.display(), "imported custom PetPack v1");
                self.refresh_pack_list();
                self.active_pack = load_pack_for_preview(&pack_id, self.packs_dir.as_deref());
                self.config.active_pack_id = pack_id.clone();
                self.save_config_atomic(&self.config);
                self.ipc.send(&SettingsToMain::ReloadPacks {
                    select: Some(pack_id),
                });
                self.feedback = Some(FeedbackBanner::Success(if lang.is_zh() {
                    format!("已成功导入并切换宠物包：{display_name}")
                } else {
                    format!("Imported and activated pet pack: {display_name}")
                }));
            }
            Err(err) => {
                warn!(source = %source.display(), error = %err, "pet pack import validation failed");
                let lines = format_pack_error(&err, lang.is_zh());
                self.feedback = Some(FeedbackBanner::Error(lines));
            }
        }
    }

    fn handle_export_template(&mut self) {
        let lang = self.lang();
        let builtin_id =
            if petcursor_pack::builtin_pack_ids().contains(&self.config.active_pack_id.as_str()) {
                self.config.active_pack_id.clone()
            } else {
                BUILTIN_BLACK_CAT_ID.to_string()
            };

        let picked = rfd::FileDialog::new()
            .set_title(lang.t(
                "选择导出创作者模板的目标目录",
                "Choose Folder for Creator Template",
            ))
            .pick_folder();
        let Some(base_dir) = picked else {
            return;
        };

        let dest = base_dir.join(format!("petcursor-template-{builtin_id}"));
        match export_pack_template(&builtin_id, &dest) {
            Ok(exported) => {
                info!(dest = %exported.root_dir.display(), "exported creator template from settings");
                self.feedback = Some(FeedbackBanner::Success(if lang.is_zh() {
                    format!("已导出创作者模板至：{}", exported.root_dir.display())
                } else {
                    format!(
                        "Exported creator template to: {}",
                        exported.root_dir.display()
                    )
                }));
            }
            Err(err) => {
                let lines = format_pack_error(&err, lang.is_zh());
                self.feedback = Some(FeedbackBanner::Error(lines));
            }
        }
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
                    }
                }
                MainToSettings::StatusUpdate {
                    active_pack_id,
                    cursor_mode,
                    paused,
                    auto_paused_reason,
                } => {
                    self.resident_paused = paused;
                    self.auto_paused_reason = auto_paused_reason;
                    self.config.cursor_mode = cursor_mode;
                    if active_pack_id != self.config.active_pack_id {
                        self.config.active_pack_id = active_pack_id;
                        self.active_pack = load_pack_for_preview(
                            &self.config.active_pack_id,
                            self.packs_dir.as_deref(),
                        );
                    }
                }
                MainToSettings::Shutdown => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn ensure_icon_texture(
        &mut self,
        ctx: &egui::Context,
        summary: &PackSummary,
    ) -> Option<egui::TextureId> {
        if let Some(tex) = self.icon_textures.get(&summary.meta.id) {
            return Some(tex.id());
        }
        let icon_frame = if summary.builtin {
            builtin_pack(&summary.meta.id).and_then(|p| p.icon)
        } else {
            summary
                .source_path
                .as_deref()
                .and_then(|p| load_pack(p).ok())
                .and_then(|p| p.icon)
        }?;

        let color_img = ColorImage::from_rgba_premultiplied(
            [icon_frame.width as usize, icon_frame.height as usize],
            &icon_frame.premul_rgba,
        );
        let handle = ctx.load_texture(
            format!("pet_icon_{}", summary.meta.id),
            color_img,
            TextureOptions::LINEAR,
        );
        let id = handle.id();
        self.icon_textures.insert(summary.meta.id.clone(), handle);
        Some(id)
    }

    fn render_top_bar(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("PetCursor")
                    .strong()
                    .size(18.0)
                    .color(Color32::from_rgb(30, 41, 59)),
            );
            ui.label(
                RichText::new(lang.t("设置与实时预览", "Settings & Live Preview"))
                    .size(13.5)
                    .color(Color32::from_rgb(100, 116, 139)),
            );

            ui.add_space(10.0);
            let (badge_text, badge_bg, badge_fg): (String, Color32, Color32) =
                if self.resident_paused {
                    (
                        lang.t("已暂停", "Paused").to_string(),
                        Color32::from_rgb(254, 243, 199),
                        Color32::from_rgb(146, 64, 14),
                    )
                } else if let Some(reason) = &self.auto_paused_reason {
                    (
                        if lang.is_zh() {
                            format!("自动暂停 · {reason}")
                        } else {
                            format!("Auto-Paused · {reason}")
                        },
                        Color32::from_rgb(255, 237, 213),
                        Color32::from_rgb(154, 52, 18),
                    )
                } else {
                    match self.config.cursor_mode {
                        CursorMode::Companion => (
                            lang.t("伴随模式", "Companion").to_string(),
                            Color32::from_rgb(220, 252, 231),
                            Color32::from_rgb(22, 101, 52),
                        ),
                        CursorMode::Replace => (
                            lang.t("光标替换模式", "Replace Mode").to_string(),
                            Color32::from_rgb(219, 234, 254),
                            Color32::from_rgb(30, 64, 175),
                        ),
                    }
                };
            egui::Frame::NONE
                .fill(badge_bg)
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::symmetric(10, 3))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(badge_text)
                            .size(11.5)
                            .strong()
                            .color(badge_fg),
                    );
                });

            if self.ipc.is_enabled() {
                egui::Frame::NONE
                    .fill(Color32::from_rgb(238, 242, 255))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(lang.t("实时热同步", "Live IPC"))
                                .size(11.0)
                                .color(Color32::from_rgb(67, 56, 202)),
                        );
                    });
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for (pref, label) in [
                    (Language::EnUs, "EN"),
                    (Language::ZhCn, "中文"),
                    (Language::Auto, lang.t("自动", "Auto")),
                ] {
                    if ui
                        .selectable_label(self.config.language == pref, label)
                        .clicked()
                    {
                        self.config.language = pref;
                        self.on_config_changed(true);
                    }
                }
            });
        });
    }

    fn render_tabs(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (SettingsTab::Library, lang.t("宠物库与导入", "Pet Library")),
                (
                    SettingsTab::Behavior,
                    lang.t("模式与行为", "Mode & Behavior"),
                ),
                (
                    SettingsTab::AudioFocus,
                    lang.t("音效与防打扰", "Audio & Focus"),
                ),
                (
                    SettingsTab::System,
                    lang.t("系统与快捷键", "System & Hotkey"),
                ),
            ] {
                let selected = self.active_tab == tab;
                let text = RichText::new(label).size(13.5).strong();
                if ui.selectable_label(selected, text).clicked() {
                    self.active_tab = tab;
                }
            }
        });
        ui.separator();
    }

    fn render_library_tab(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();

        // Action toolbar: Import folder, Import archive, Export template, Refresh.
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(lang.t("导入宠物目录...", "Import Folder..."))
                .clicked()
            {
                if let Some(dir) = rfd::FileDialog::new()
                    .set_title(lang.t("选择包含 pack.toml 的宠物包目录", "Select PetPack Folder"))
                    .pick_folder()
                {
                    self.handle_import_path(&dir);
                }
            }

            if ui
                .button(lang.t("导入 .petpack / .zip...", "Import .petpack / .zip..."))
                .clicked()
            {
                if let Some(file) = rfd::FileDialog::new()
                    .set_title(lang.t("选择宠物包压缩文件", "Select PetPack Archive"))
                    .add_filter("PetPack", &["petpack", "zip"])
                    .pick_file()
                {
                    self.handle_import_path(&file);
                }
            }

            if ui
                .button(lang.t("导出创作者模板...", "Export Template..."))
                .clicked()
            {
                self.handle_export_template();
            }

            if ui.button(lang.t("刷新", "Refresh")).clicked() {
                self.refresh_pack_list();
            }
        });

        ui.label(
            RichText::new(lang.t(
                "提示：也可以直接将宠物包目录或 .petpack/.zip 文件拖放到窗口中导入并实时校验。",
                "Tip: Drag & drop a PetPack folder or .petpack/.zip archive onto this window to validate and import.",
            ))
            .size(11.5)
            .color(Color32::from_rgb(100, 116, 139)),
        );

        // Feedback banner (validation errors or import/export confirmation).
        let mut clear_banner = false;
        if let Some(banner) = &self.feedback {
            ui.add_space(4.0);
            match banner {
                FeedbackBanner::Success(msg) => {
                    egui::Frame::NONE
                        .fill(Color32::from_rgb(236, 253, 245))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(110, 231, 183)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(msg)
                                        .color(Color32::from_rgb(6, 95, 70))
                                        .size(12.5),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("×").clicked() {
                                            clear_banner = true;
                                        }
                                    },
                                );
                            });
                        });
                }
                FeedbackBanner::Error(lines) => {
                    egui::Frame::NONE
                        .fill(Color32::from_rgb(254, 242, 242))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(252, 165, 165)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(
                                        lang.t("宠物包校验未通过", "Pack Validation Failed"),
                                    )
                                    .strong()
                                    .color(Color32::from_rgb(153, 27, 27)),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("×").clicked() {
                                            clear_banner = true;
                                        }
                                    },
                                );
                            });
                            for line in lines {
                                ui.label(
                                    RichText::new(format!("• {line}"))
                                        .color(Color32::from_rgb(185, 28, 28))
                                        .size(12.0),
                                );
                            }
                        });
                }
            }
        }
        if clear_banner {
            self.feedback = None;
        }

        ui.add_space(6.0);

        // Pet cards grid (built-in cats + custom imported packs) with pixel-aligned 2-column rows.
        let summaries = self.packs.clone();
        let active_id = self.config.active_pack_id.clone();
        let mut clicked_pack: Option<String> = None;

        let card_outer_w = ((ui.available_width() - 10.0) * 0.5).clamp(210.0, 330.0);
        for row_pair in summaries.chunks(2) {
            ui.horizontal_top(|ui| {
                for summary in row_pair {
                    let is_active = summary.meta.id == active_id;
                    let icon_id = self.ensure_icon_texture(ui.ctx(), summary);
                    let border = if is_active {
                        Stroke::new(2.0, Color32::from_rgb(37, 99, 235))
                    } else {
                        Stroke::new(1.0, Color32::from_rgb(226, 232, 240))
                    };
                    let fill = if is_active {
                        Color32::from_rgb(239, 246, 255)
                    } else {
                        Color32::WHITE
                    };

                    let card_resp = egui::Frame::NONE
                        .fill(fill)
                        .stroke(border)
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(card_outer_w - 22.0);
                            ui.set_min_height(64.0);
                            ui.horizontal(|ui| {
                                if let Some(tex_id) = icon_id {
                                    ui.add(
                                        egui::Image::new(egui::load::SizedTexture::new(
                                            tex_id,
                                            Vec2::splat(54.0),
                                        ))
                                        .corner_radius(CornerRadius::same(8)),
                                    );
                                } else {
                                    let (r, _) = ui.allocate_exact_size(
                                        Vec2::splat(54.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(
                                        r,
                                        CornerRadius::same(8),
                                        Color32::from_rgb(226, 232, 240),
                                    );
                                }

                                ui.vertical(|ui| {
                                    let name = pack_display_name(summary, lang);
                                    ui.label(RichText::new(name).strong().size(13.5));

                                    let tag = if summary.builtin {
                                        lang.t("内置宠物", "Built-in")
                                    } else {
                                        lang.t("自定义包", "Custom Pack")
                                    };
                                    ui.label(
                                        RichText::new(format!(
                                            "{tag} · {} {}",
                                            summary.animation_count,
                                            lang.t("动作", "clips")
                                        ))
                                        .size(11.5)
                                        .color(Color32::from_rgb(100, 116, 139)),
                                    );

                                    ui.horizontal(|ui| {
                                        if is_active {
                                            ui.label(
                                                RichText::new(lang.t("● 当前使用", "● Active"))
                                                    .strong()
                                                    .size(11.5)
                                                    .color(Color32::from_rgb(37, 99, 235)),
                                            );
                                        } else if ui
                                            .small_button(lang.t("切换使用", "Use Pet"))
                                            .clicked()
                                        {
                                            clicked_pack = Some(summary.meta.id.clone());
                                        }
                                    });
                                });
                            });
                        })
                        .response
                        .interact(egui::Sense::click());

                    if card_resp.clicked() && !is_active {
                        clicked_pack = Some(summary.meta.id.clone());
                    }
                }
            });
            ui.add_space(2.0);
        }

        if let Some(pack_id) = clicked_pack {
            self.select_pack(&pack_id);
        }
    }

    fn render_behavior_tab(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();
        let mut changed_slider = false;
        let mut changed_immediate = false;

        // 1. Cursor mode selector cards.
        section_card(
            ui,
            lang.t("光标交互模式", "Cursor Interaction Mode"),
            |ui| {
                ui.columns(2, |cols| {
                let comp_selected = self.config.cursor_mode == CursorMode::Companion;
                let comp_frame = egui::Frame::NONE
                    .fill(if comp_selected {
                        Color32::from_rgb(239, 246, 255)
                    } else {
                        Color32::from_rgb(248, 250, 252)
                    })
                    .stroke(if comp_selected {
                        Stroke::new(2.0, Color32::from_rgb(37, 99, 235))
                    } else {
                        Stroke::new(1.0, Color32::from_rgb(203, 213, 225))
                    })
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(10));
                let r1 = comp_frame
                    .show(&mut cols[0], |ui| {
                        ui.radio_value(
                            &mut self.config.cursor_mode,
                            CursorMode::Companion,
                            RichText::new(lang.t("伴随模式（推荐）", "Companion Mode (Default)"))
                                .strong(),
                        );
                        ui.label(
                            RichText::new(lang.t(
                                "保留原生系统光标，小猫在指针旁灵敏伴随与拍爪互动，零侵入。",
                                "Keeps native OS cursor visible while your pet follows alongside.",
                            ))
                            .size(11.5)
                            .color(Color32::from_rgb(71, 85, 105)),
                        );
                    })
                    .response
                    .interact(egui::Sense::click());
                if r1.clicked() && self.config.cursor_mode != CursorMode::Companion {
                    self.config.cursor_mode = CursorMode::Companion;
                    changed_immediate = true;
                }

                let rep_selected = self.config.cursor_mode == CursorMode::Replace;
                let rep_frame = egui::Frame::NONE
                    .fill(if rep_selected {
                        Color32::from_rgb(239, 246, 255)
                    } else {
                        Color32::from_rgb(248, 250, 252)
                    })
                    .stroke(if rep_selected {
                        Stroke::new(2.0, Color32::from_rgb(37, 99, 235))
                    } else {
                        Stroke::new(1.0, Color32::from_rgb(203, 213, 225))
                    })
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(10));
                let r2 = rep_frame
                    .show(&mut cols[1], |ui| {
                        ui.radio_value(
                            &mut self.config.cursor_mode,
                            CursorMode::Replace,
                            RichText::new(lang.t("隐藏系统光标替换模式", "Replace System Cursor"))
                                .strong(),
                        );
                        ui.label(
                            RichText::new(lang.t(
                                "隐藏系统指针，使用平滑热点圆点与形态变形，具备休眠/异常自动恢复保护。",
                                "Hides native cursor with smooth hotspot morphing & auto-recovery.",
                            ))
                            .size(11.5)
                            .color(Color32::from_rgb(71, 85, 105)),
                        );
                    })
                    .response
                    .interact(egui::Sense::click());
                if r2.clicked() && self.config.cursor_mode != CursorMode::Replace {
                    self.config.cursor_mode = CursorMode::Replace;
                    changed_immediate = true;
                }

                if (comp_selected != (self.config.cursor_mode == CursorMode::Companion))
                    || (rep_selected != (self.config.cursor_mode == CursorMode::Replace))
                {
                    changed_immediate = true;
                }
            });
            },
        );

        ui.add_space(8.0);

        // 2. Size, distance & offset sliders.
        section_card(
            ui,
            lang.t("尺寸、跟随距离与偏移", "Size, Distance & Offset"),
            |ui| {
                egui::Grid::new("behavior_sliders_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(lang.t("宠物尺寸缩放", "Pet Size Scale"));
                        let resp = ui.add(
                            egui::Slider::new(&mut self.config.scale, 0.4..=3.0)
                                .step_by(0.05)
                                .suffix("x"),
                        );
                        if resp.changed() {
                            changed_slider = true;
                        }
                        if resp.drag_stopped() {
                            changed_immediate = true;
                        }
                        ui.end_row();

                        ui.label(lang.t("跟随停靠距离", "Follow Distance"));
                        let resp = ui.add(
                            egui::Slider::new(&mut self.config.follow_distance, 0.3..=3.0)
                                .step_by(0.05)
                                .suffix("x"),
                        );
                        if resp.changed() {
                            changed_slider = true;
                        }
                        if resp.drag_stopped() {
                            changed_immediate = true;
                        }
                        ui.end_row();

                        ui.label(lang.t("水平偏移 X", "Offset X"));
                        let resp = ui.add(
                            egui::Slider::new(&mut self.config.offset[0], -256.0..=256.0)
                                .step_by(1.0)
                                .suffix(" px"),
                        );
                        if resp.changed() {
                            changed_slider = true;
                        }
                        if resp.drag_stopped() {
                            changed_immediate = true;
                        }
                        ui.end_row();

                        ui.label(lang.t("垂直偏移 Y", "Offset Y"));
                        let resp = ui.add(
                            egui::Slider::new(&mut self.config.offset[1], -256.0..=256.0)
                                .step_by(1.0)
                                .suffix(" px"),
                        );
                        if resp.changed() {
                            changed_slider = true;
                        }
                        if resp.drag_stopped() {
                            changed_immediate = true;
                        }
                        ui.end_row();

                        ui.label(lang.t("移动速度与灵敏度", "Follow Speed & Sensitivity"));
                        let resp = ui.add(
                            egui::Slider::new(&mut self.config.follow_speed, 0.25..=3.0)
                                .step_by(0.05)
                                .suffix("x"),
                        );
                        if resp.changed() {
                            changed_slider = true;
                        }
                        if resp.drag_stopped() {
                            changed_immediate = true;
                        }
                        ui.end_row();
                    });

                ui.add_space(4.0);
                if ui
                    .small_button(lang.t("重置尺寸与偏移", "Reset Scale & Offset"))
                    .clicked()
                {
                    self.config.scale = 1.0;
                    self.config.follow_distance = 1.0;
                    self.config.offset = [0.0, 0.0];
                    self.config.follow_speed = 1.0;
                    changed_immediate = true;
                }
            },
        );

        ui.add_space(8.0);

        // 3. Visual effects & performance switches.
        section_card(
            ui,
            lang.t("视觉效果与节能", "Visuals & Power"),
            |ui| {
                if ui
                    .checkbox(
                        &mut self.config.shadow_enabled,
                        lang.t("显示宠物落地柔和阴影", "Show soft ground shadow"),
                    )
                    .changed()
                {
                    changed_immediate = true;
                }
                if ui
                    .checkbox(
                        &mut self.config.effects_enabled,
                        lang.t(
                            "显示交互特效（拍爪冲击线、睡眠 Zzz、呼噜爱心、晕星）",
                            "Show overlay effects (paw impact, Zzz, purr hearts, dizzy stars)",
                        ),
                    )
                    .changed()
                {
                    changed_immediate = true;
                }
                if ui
                    .checkbox(
                        &mut self.config.low_power_idle,
                        lang.t(
                            "静置自动降频节能（待机/坐下/睡眠时降低刷新率）",
                            "Low-power idle throttling (reduce refresh rate while resting)",
                        ),
                    )
                    .changed()
                {
                    changed_immediate = true;
                }
            },
        );

        if changed_immediate {
            self.on_config_changed(true);
        } else if changed_slider {
            self.on_config_changed(false);
        }
    }

    fn render_audio_focus_tab(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();
        let mut changed_slider = false;
        let mut changed_immediate = false;
        let mut audition_action: Option<PetAction> = None;

        // 1. On-demand sound effects & volume control + audition buttons.
        section_card(
            ui,
            lang.t("按需交互音效与试听", "On-Demand Interaction Audio"),
            |ui| {
                if ui
                .checkbox(
                    &mut self.config.sound_enabled,
                    lang.t(
                        "启用交互音效（优先使用宠物包音效，缺省使用内置柔和合成音）",
                        "Enable interaction sounds (uses pack audio when provided, otherwise soft built-in synth)",
                    ),
                )
                .changed()
            {
                changed_immediate = true;
            }

                ui.label(
                RichText::new(lang.t(
                    "空闲 5 秒后自动释放音频输出流与音频线程，待机时零音频设备占用。",
                    "Audio output stream and worker thread auto-release after 5s idle (zero idle audio footprint).",
                ))
                .size(11.5)
                .color(Color32::from_rgb(100, 116, 139)),
            );

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(lang.t("音量", "Volume"));
                    let mut vol_pct = (self.config.sound_volume * 100.0).round();
                    let resp = ui.add(
                        egui::Slider::new(&mut vol_pct, 0.0..=100.0)
                            .step_by(1.0)
                            .suffix("%"),
                    );
                    if resp.changed() {
                        self.config.sound_volume = (vol_pct / 100.0).clamp(0.0, 1.0);
                        changed_slider = true;
                    }
                    if resp.drag_stopped() {
                        changed_immediate = true;
                    }
                });

                ui.add_space(6.0);
                ui.label(
                    RichText::new(lang.t("点击试听各项交互音效：", "Audition interaction sounds:"))
                        .size(12.0)
                        .color(Color32::from_rgb(71, 85, 105)),
                );
                ui.horizontal_wrapped(|ui| {
                    for (action, zh_label, en_label) in [
                        (PetAction::PawLeft, "拍爪 Pat", "Pat"),
                        (PetAction::Purr, "呼噜 Purr", "Purr"),
                        (PetAction::Meow, "喵叫 Meow", "Meow"),
                        (PetAction::Roll, "翻滚 Roll", "Roll"),
                        (PetAction::Fall, "摔倒 Fall", "Fall"),
                    ] {
                        if ui.button(lang.t(zh_label, en_label)).clicked() {
                            audition_action = Some(action);
                        }
                    }
                });
            },
        );

        ui.add_space(8.0);

        // 2. Fullscreen & Application Blacklist auto-pause rules.
        section_card(
            ui,
            lang.t(
                "应用黑名单与全屏独占自动暂停",
                "App Blacklist & Fullscreen Auto-Pause",
            ),
            |ui| {
                if ui
                    .checkbox(
                        &mut self.config.pause_on_fullscreen,
                        lang.t(
                            "检测到全屏独占应用时自动暂停（隐藏宠物并立即还原原生系统光标）",
                            "Auto-pause for fullscreen apps (hides overlay & restores native system cursor)",
                        ),
                    )
                    .changed()
                {
                    changed_immediate = true;
                }

                ui.add_space(6.0);
                ui.label(
                    RichText::new(lang.t(
                        "黑名单支持大小写不敏感匹配：macOS Bundle ID（如 com.apple.TextEdit）、应用名称（如 TextEdit / Blender）或可执行文件名（如 blender.exe）。命中后立即隐藏悬浮层并恢复系统光标，切离后自动恢复。",
                        "Case-insensitive match on macOS Bundle ID (e.g. com.apple.TextEdit), app name (TextEdit / Blender), or executable (blender.exe). Immediately hides overlay & restores native cursor while focused.",
                    ))
                    .size(11.5)
                    .color(Color32::from_rgb(100, 116, 139)),
                );

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut self.blacklist_draft)
                            .desired_width(240.0)
                            .hint_text(lang.t(
                                "输入应用名 / Bundle ID / exe...",
                                "App name / Bundle ID / exe...",
                            )),
                    );
                    let enter_pressed =
                        edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let add_clicked = ui
                        .add_enabled(
                            !self.blacklist_draft.trim().is_empty(),
                            egui::Button::new(lang.t("添加到黑名单", "Add to Blacklist")),
                        )
                        .clicked();
                    if (add_clicked || enter_pressed) && !self.blacklist_draft.trim().is_empty() {
                        let entry = self.blacklist_draft.trim().to_string();
                        if self.add_blacklist_entries(&[entry.as_str()]) {
                            changed_immediate = true;
                        }
                        self.blacklist_draft.clear();
                    }
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .small_button(
                            lang.t("+ 将常见创作软件加入黑名单", "+ Add Common Creative Apps"),
                        )
                        .clicked()
                        && self.add_blacklist_entries(COMMON_CREATIVE_APPS)
                    {
                        changed_immediate = true;
                    }
                    if ui
                        .small_button(lang.t("+ 将常见游戏加入黑名单", "+ Add Common Games"))
                        .clicked()
                        && self.add_blacklist_entries(COMMON_GAME_APPS)
                    {
                        changed_immediate = true;
                    }
                    if !self.config.blacklist_apps.is_empty()
                        && ui.small_button(lang.t("清空黑名单", "Clear All")).clicked()
                    {
                        self.config.blacklist_apps.clear();
                        changed_immediate = true;
                    }
                });

                ui.add_space(6.0);
                if self.config.blacklist_apps.is_empty() {
                    ui.label(
                        RichText::new(lang.t(
                            "当前黑名单为空。你可以手动添加应用（例如 TextEdit），或点击上方按钮一键添加常见游戏与创作软件。",
                            "Blacklist is empty. Add an app above (e.g. TextEdit) or use a preset button for common games & creative tools.",
                        ))
                        .italics()
                        .size(11.5)
                        .color(Color32::from_rgb(148, 163, 184)),
                    );
                } else {
                    let mut remove_idx: Option<usize> = None;
                    ui.horizontal_wrapped(|ui| {
                        for (idx, item) in self.config.blacklist_apps.iter().enumerate() {
                            egui::Frame::NONE
                                .fill(Color32::from_rgb(241, 245, 249))
                                .stroke(Stroke::new(1.0, Color32::from_rgb(203, 213, 225)))
                                .corner_radius(CornerRadius::same(14))
                                .inner_margin(Margin::symmetric(10, 4))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        ui.label(
                                            RichText::new(item)
                                                .size(12.0)
                                                .color(Color32::from_rgb(30, 41, 59)),
                                        );
                                        if ui
                                            .small_button("×")
                                            .on_hover_text(lang.t("移出黑名单", "Remove"))
                                            .clicked()
                                        {
                                            remove_idx = Some(idx);
                                        }
                                    });
                                });
                        }
                    });
                    if let Some(idx) = remove_idx {
                        self.config.blacklist_apps.remove(idx);
                        changed_immediate = true;
                    }
                }
            },
        );

        if changed_immediate {
            self.on_config_changed(true);
        } else if changed_slider {
            self.on_config_changed(false);
        }

        if let Some(action) = audition_action {
            self.trigger_sound_audition(action);
        }
    }

    fn render_system_tab(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();
        let mut changed = false;

        // 1. Global hotkey section.
        section_card(
            ui,
            lang.t("全局暂停 / 恢复快捷键", "Global Pause / Show Hotkey"),
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(lang.t("当前快捷键：", "Active shortcut:"));
                    egui::Frame::NONE
                        .fill(Color32::from_rgb(241, 245, 249))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(203, 213, 225)))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(display_hotkey_for_os(&self.config.pause_hotkey))
                                    .monospace()
                                    .strong(),
                            );
                        });
                });

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(lang.t("自定义组合：", "Custom binding:"));
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut self.hotkey_draft)
                            .desired_width(180.0)
                            .hint_text(default_os_hotkey()),
                    );
                    if edit.changed() {
                        self.hotkey_valid = is_valid_hotkey_spec(&self.hotkey_draft);
                    }
                    if ui
                        .add_enabled(
                            self.hotkey_valid && !self.hotkey_draft.trim().is_empty(),
                            egui::Button::new(lang.t("应用", "Apply")),
                        )
                        .clicked()
                    {
                        self.config.pause_hotkey = self.hotkey_draft.trim().to_string();
                        changed = true;
                    }
                    if ui.button(lang.t("恢复默认", "Default")).clicked() {
                        self.config.pause_hotkey = default_os_hotkey().to_string();
                        self.hotkey_draft = self.config.pause_hotkey.clone();
                        self.hotkey_valid = true;
                        changed = true;
                    }
                });

                if !self.hotkey_valid {
                    ui.label(
                        RichText::new(lang.t(
                            "格式示例：Cmd+Option+Ctrl+P 或 Ctrl+Alt+Shift+P",
                            "Expected format: e.g. Cmd+Option+Ctrl+P or Ctrl+Alt+Shift+P",
                        ))
                        .size(11.5)
                        .color(Color32::from_rgb(185, 28, 28)),
                    );
                } else {
                    ui.label(
                    RichText::new(lang.t(
                        "任何时候按下该快捷键均可立即隐藏宠物并恢复系统原生光标。",
                        "Pressing this shortcut immediately pauses the pet and restores the native OS cursor.",
                    ))
                    .size(11.5)
                    .color(Color32::from_rgb(100, 116, 139)),
                );
                }
            },
        );

        ui.add_space(8.0);

        // 2. Autostart & OS behavior.
        section_card(
            ui,
            lang.t("启动与系统集成", "Startup & System Integration"),
            |ui| {
                let mut autostart_val = self.config.autostart;
                let autostart_label = if cfg!(target_os = "macos") {
                    lang.t(
                        "登录 macOS 时自动启动（SMAppService / LaunchAgent）",
                        "Launch at macOS login (SMAppService / LaunchAgent)",
                    )
                } else if cfg!(target_os = "windows") {
                    lang.t(
                        "登录 Windows 时自动启动（HKCU\\...\\Run）",
                        "Launch at Windows login (HKCU\\...\\Run)",
                    )
                } else {
                    lang.t("开机自动启动", "Launch at login")
                };

                if ui.checkbox(&mut autostart_val, autostart_label).changed() {
                    if let Some(ctrl) = &mut self.autostart {
                        match ctrl.set_enabled(autostart_val) {
                            Ok(()) => {
                                self.config.autostart = autostart_val;
                                self.autostart_status_note = Some(if autostart_val {
                                    lang.t("已写入系统开机自启项", "Autostart entry registered")
                                        .to_string()
                                } else {
                                    lang.t("已移除系统开机自启项", "Autostart entry removed")
                                        .to_string()
                                });
                                changed = true;
                            }
                            Err(err) => {
                                warn!(error = %err, "failed to toggle platform autostart");
                                self.autostart_status_note = Some(if lang.is_zh() {
                                    format!("设置开机自启失败：{err}")
                                } else {
                                    format!("Failed to update autostart: {err}")
                                });
                            }
                        }
                    } else {
                        self.config.autostart = autostart_val;
                        changed = true;
                    }
                }

                if let Some(note) = &self.autostart_status_note {
                    ui.label(
                        RichText::new(note)
                            .size(11.5)
                            .color(Color32::from_rgb(71, 85, 105)),
                    );
                }

                ui.add_space(4.0);
                if ui
                    .checkbox(
                        &mut self.config.pause_on_fullscreen,
                        lang.t(
                            "检测到全屏独占应用时自动暂停（保护游戏与演示体验）",
                            "Auto-pause in fullscreen apps",
                        ),
                    )
                    .changed()
                {
                    changed = true;
                }
            },
        );

        ui.add_space(8.0);

        // 3. Config file info & reset.
        section_card(
            ui,
            lang.t("配置与进程架构", "Configuration & Process Info"),
            |ui| {
                if let Some(path) = &self.config_path {
                    ui.label(
                        RichText::new(format!(
                            "{}: {}",
                            lang.t("配置文件", "Config file"),
                            path.display()
                        ))
                        .monospace()
                        .size(11.5)
                        .color(Color32::from_rgb(71, 85, 105)),
                    );
                }
                ui.label(
                RichText::new(lang.t(
                    "关闭本设置窗口后，--settings 子进程会立即退出并 100% 释放界面与字体内存，常驻主进程继续低内存运行。",
                    "Closing this window cleanly terminates the --settings subprocess so the OS reclaims 100% of UI & font memory.",
                ))
                .size(11.5)
                .color(Color32::from_rgb(100, 116, 139)),
            );

                ui.add_space(6.0);
                if ui
                    .button(lang.t("恢复全部默认设置", "Restore All Defaults"))
                    .clicked()
                {
                    let keep_autostart = self.config.autostart;
                    self.config = AppConfig {
                        autostart: keep_autostart,
                        ..Default::default()
                    };
                    self.hotkey_draft = display_hotkey_for_os(&self.config.pause_hotkey);
                    self.hotkey_valid = true;
                    self.active_pack = load_pack_for_preview(
                        &self.config.active_pack_id,
                        self.packs_dir.as_deref(),
                    );
                    changed = true;
                }
            },
        );

        if changed {
            self.on_config_changed(true);
        }
    }
}

impl eframe::App for SettingsApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_incoming_ipc(ctx);

        // Keep the native window title synchronized with the active language setting.
        let current_lang = self.lang();
        if self.last_title_lang != Some(current_lang) {
            self.last_title_lang = Some(current_lang);
            let title = current_lang
                .t("PetCursor — 设置与预览", "PetCursor — Settings & Preview")
                .to_string();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }

        // Flush throttled slider updates smoothly every 50 ms.
        if let Some(cfg) = self.ipc.flush_if_due(false) {
            self.save_config_atomic(&cfg);
        } else if self.ipc.has_pending_config() {
            ctx.request_repaint_after(std::time::Duration::from_millis(25));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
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

        // Top header bar.
        egui::Panel::top("settings_top_bar")
            .frame(
                egui::Frame::NONE
                    .fill(Color32::WHITE)
                    .stroke(Stroke::new(1.0, Color32::from_rgb(226, 232, 240)))
                    .inner_margin(Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| {
                self.render_top_bar(ui);
            });

        // Persistent right-side live interactive preview panel.
        let lang = self.lang();
        let mut emitted_preview_action = None;
        egui::Panel::right("settings_preview_panel")
            .default_size(365.0)
            .min_size(320.0)
            .frame(
                egui::Frame::NONE
                    .fill(Color32::from_rgb(241, 245, 249))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(226, 232, 240)))
                    .inner_margin(Margin::same(14)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    emitted_preview_action =
                        self.preview.ui(ui, &self.active_pack, &self.config, lang);
                });
            });

        if let Some(action) = emitted_preview_action {
            self.ipc.send(&SettingsToMain::PreviewAction { action });
        }

        // Main left/center settings workspace.
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(Color32::from_rgb(248, 250, 252))
                    .inner_margin(Margin::same(16)),
            )
            .show(ui, |ui| {
                self.render_tabs(ui);
                egui::ScrollArea::vertical().show(ui, |ui| match self.active_tab {
                    SettingsTab::Library => self.render_library_tab(ui),
                    SettingsTab::Behavior => self.render_behavior_tab(ui),
                    SettingsTab::AudioFocus => self.render_audio_focus_tab(ui),
                    SettingsTab::System => self.render_system_tab(ui),
                });
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(cfg) = self.ipc.send_closing() {
            self.save_config_atomic(&cfg);
        }
        info!("PetCursor --settings subprocess exiting cleanly");
    }
}

fn section_card(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::NONE
        .fill(Color32::WHITE)
        .stroke(Stroke::new(1.0, Color32::from_rgb(226, 232, 240)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(title)
                    .strong()
                    .size(13.5)
                    .color(Color32::from_rgb(30, 41, 59)),
            );
            ui.add_space(6.0);
            body(ui);
        });
}

fn pack_display_name(summary: &PackSummary, lang: Lang) -> String {
    if lang.is_zh() {
        if let Some(zh) = &summary.meta.name_zh {
            if !zh.trim().is_empty() {
                return format!("{zh} ({})", summary.meta.name);
            }
        }
    }
    summary.meta.name.clone()
}

fn load_pack_for_preview(pack_id: &str, packs_dir: Option<&Path>) -> LoadedPetPack {
    if let Some(pack) = builtin_pack(pack_id) {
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
}
