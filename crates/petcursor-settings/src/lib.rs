pub mod app;
pub mod fonts;
pub mod i18n;
pub mod ipc_client;
pub mod preview;

use petcursor_core::config::AppConfig;
use std::path::PathBuf;

/// Launch configuration for the on-demand `--settings` `eframe + egui` subprocess.
#[derive(Debug, Clone, Default)]
pub struct SettingsLaunchOptions {
    pub config_path: Option<PathBuf>,
    pub packs_dir: Option<PathBuf>,
    /// Explicitly forces JSON-Lines stdin/stdout IPC mode (auto-detected when stdio is piped).
    pub ipc_enabled: Option<bool>,
}

/// Starts the on-demand settings & live preview GUI subprocess and blocks until its window closes.
///
/// This module is only invoked from the `--settings` CLI branch so the resident desktop pet process
/// never initializes `eframe`, OpenGL/GPU contexts, or system CJK fonts.
pub fn run_settings_window(opts: SettingsLaunchOptions) -> Result<(), String> {
    let config_path = opts
        .config_path
        .or_else(AppConfig::default_config_path);
    let packs_dir = opts
        .packs_dir
        .or_else(AppConfig::default_packs_dir);

    let initial_config = config_path
        .as_deref()
        .and_then(|p| AppConfig::load_from_path(p).ok())
        .unwrap_or_default();

    let ipc_enabled = opts
        .ipc_enabled
        .unwrap_or_else(ipc_client::detect_piped_ipc_mode);

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PetCursor — 设置与预览 / Settings & Preview")
            .with_inner_size([1060.0, 700.0])
            .with_min_inner_size([860.0, 560.0]),
        ..Default::default()
    };

    eframe::run_native(
        "PetCursor Settings",
        native_options,
        Box::new(move |cc| {
            fonts::install_system_cjk_fonts(&cc.egui_ctx);
            app::apply_modern_theme(&cc.egui_ctx);
            let ipc = ipc_client::SettingsIpcBridge::start(ipc_enabled, cc.egui_ctx.clone());
            Ok(Box::new(app::SettingsApp::new(
                initial_config,
                config_path,
                packs_dir,
                ipc,
            )))
        }),
    )
    .map_err(|err| format!("failed to run PetCursor settings window: {err}"))
}
