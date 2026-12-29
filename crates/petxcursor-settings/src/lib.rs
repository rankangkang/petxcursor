pub mod app;
pub mod fonts;
pub mod i18n;
pub mod ipc_client;
pub mod preview;
pub mod theme;
pub mod widgets;

use petxcursor_core::config::AppConfig;
use petxcursor_core::state_machine::PetAction;
use petxcursor_pack::LoadedPetPack;
use std::path::PathBuf;
use std::sync::Arc;

/// Optional local audio audition callback used when `--settings` runs standalone (without IPC).
pub type SoundAuditionCallback = Arc<dyn Fn(PetAction, f32, &LoadedPetPack) + Send + Sync>;

/// Launch configuration for the on-demand `--settings` `eframe + egui` subprocess.
#[derive(Clone, Default)]
pub struct SettingsLaunchOptions {
    pub config_path: Option<PathBuf>,
    pub packs_dir: Option<PathBuf>,
    /// Explicitly forces JSON-Lines stdin/stdout IPC mode (auto-detected when stdio is piped).
    pub ipc_enabled: Option<bool>,
    /// Optional local sound audition callback invoked when IPC is inactive.
    pub on_test_sound: Option<SoundAuditionCallback>,
}

/// Starts the on-demand settings & live preview GUI subprocess and blocks until its window closes.
///
/// This module is only invoked from the `--settings` CLI branch so the resident desktop pet process
/// never initializes `eframe`, OpenGL/GPU contexts, or system CJK fonts.
pub fn run_settings_window(opts: SettingsLaunchOptions) -> Result<(), String> {
    let config_path = opts.config_path.or_else(AppConfig::default_config_path);
    let packs_dir = opts.packs_dir.or_else(AppConfig::default_packs_dir);

    let initial_config = config_path
        .as_deref()
        .and_then(|p| AppConfig::load_from_path(p).ok())
        .unwrap_or_default();

    let ipc_enabled = opts
        .ipc_enabled
        .unwrap_or_else(ipc_client::detect_piped_ipc_mode);
    let on_test_sound = opts.on_test_sound;

    let initial_lang = i18n::Lang::resolve(initial_config.language);
    let initial_title = initial_lang.t("petxcursor — 宠物工作室", "petxcursor — Studio");
    let initial_icon_pack_id = initial_config.effective_app_icon_pack_id().to_string();
    let initial_icon_data =
        app::build_window_icon_data(&initial_icon_pack_id, packs_dir.as_deref());

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(initial_title)
        .with_inner_size([1080.0, 700.0])
        .with_min_inner_size([880.0, 580.0]);
    if let Some(icon_data) = initial_icon_data {
        viewport = viewport.with_icon(Arc::new(icon_data));
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "petxcursor Studio",
        native_options,
        Box::new(move |cc| {
            fonts::install_system_cjk_fonts(&cc.egui_ctx);
            theme::apply_studio_theme(&cc.egui_ctx);
            let ipc = ipc_client::SettingsIpcBridge::start(ipc_enabled, cc.egui_ctx.clone());
            Ok(Box::new(app::SettingsApp::new(
                initial_config,
                config_path,
                packs_dir,
                ipc,
                on_test_sound,
            )))
        }),
    )
    .map_err(|err| format!("failed to run petxcursor settings window: {err}"))
}
